//! 1 回の声のやりとり（仕様書 5 章の流れの 3〜5）：聞き取る → 返事を作る → 区切りごとに読み上げる。
//!
//! - 返事は文字の会話と同じく中継に直接頼み（[`crate::chat::reply_with`]）、声の決まり（2〜3 文・作業の提案の印）を足す
//! - 返事の区切りができたら、続きを待たずに VOICEVOX で合成して送る（VOICE-03）。合成は順に 1 つずつ
//! - 作業の提案に「はい」と答えたら作業を頼み、「いいえ」ならやめる（VOICE-04）
//! - 録音は残さない（聞き取ったらこの関数の中で捨てる。残すのは文字だけ）

use super::TurnTiming;
use super::audio;
use super::intent::{self, Answer, Proposal};
use super::split::{MarkerFilter, Splitter};
use crate::chat::{self, Event};
use crate::db::{Conversation, Message, Repo, Task};
use crate::server::Shared;
use crate::work::{self, EditRequest, Start};
use tokio::sync::mpsc;
use tokio::time::Instant;

/// 1 回のやりとりの頼み
pub struct TurnRequest {
    /// 続ける会話（なければ新しく始める）
    pub conversation_id: Option<String>,
    /// pc・vega
    pub origin: String,
    /// 「プロバイダー/モデル」（なければ既定）
    pub model: Option<String>,
    /// 録った声（16bit の PCM の WAV。16kHz・モノラルでなければ直す）
    pub wav: Vec<u8>,
    /// 話し終わりを待った時間（PC は無音の 0.8 秒）。最初の声までの時間に足す
    pub end_wait_ms: i64,
    /// もう聞き取ってある文（呼びかけに続けて言ったこと）。あれば wav は使わない
    pub heard: Option<String>,
    /// 返事のあとに続けて聞いた声か。聞き取れなければ「聞き取れませんでした」と言わずに黙って終える（物音で話し続けないため）
    pub follow: bool,
    /// 録音を始めた時刻（PC の連続聞き取りだけ。呼びかけの続きや Vega は None）
    pub listen_started_ms: Option<i64>,
}

/// やりとりの途中で送るもの（PC は流し、Vega には SSE で送る）
#[derive(Debug)]
// 1 回のやりとりで数十個しか流れないので、Done が大きくても箱に入れない
#[allow(clippy::large_enum_variant)]
pub enum Out {
    /// 聞き取った（text が空なら聞き取れなかった）
    Heard {
        conversation: Option<Conversation>,
        message: Option<Message>,
        text: String,
    },
    /// 返事の続き（作業の提案の印は抜いてある）
    Delta(String),
    /// 読み上げの区切りの声（24kHz の WAV）
    Audio {
        seq: u32,
        text: String,
        wav: Vec<u8>,
    },
    /// 終わり
    Done {
        message: Option<Message>,
        proposal: Option<Proposal>,
        task: Option<Task>,
        timing: TurnTiming,
    },
    /// 途中の失敗（画面に出す。やりとりは Done まで続く）
    Error(String),
    /// Web を検索している（検索の言葉）
    Searching(String),
}

/// 録った声を聞き取りに渡せる形（16kHz・モノラルの WAV）にする
pub fn normalize(wav: &[u8]) -> Result<Vec<u8>, String> {
    let pcm = audio::read_wav(wav).ok_or("声は WAV（16bit の PCM）で送ってください")?;
    let ms = pcm.duration_ms();
    if ms < 300 {
        return Err("短すぎて聞き取れません。もう少し長く話してください".into());
    }
    if ms > u64::from(audio::MAX_SPEECH_MS) + 1_000 {
        return Err("長すぎます。1 回に話せるのは 30 秒までです".into());
    }
    if pcm.rate == audio::STT_RATE && pcm.channels == 1 {
        return Ok(audio::wav_pcm16(&pcm.samples, audio::STT_RATE));
    }
    let f: Vec<f32> = pcm
        .samples
        .iter()
        .map(|&s| f32::from(s) / 32768.0)
        .collect();
    let mono = audio::downmix(&f, pcm.channels);
    Ok(audio::wav_pcm16(
        &audio::to_i16(&audio::resample(&mono, pcm.rate, audio::STT_RATE)),
        audio::STT_RATE,
    ))
}

/// 外部のモデルに名前を渡してよいリポジトリ（送り先が「ローカルだけ」のものは除く）
fn open_repos(app: &Shared) -> Vec<Repo> {
    app.store
        .repos()
        .unwrap_or_default()
        .into_iter()
        .filter(|r| r.destination != "local")
        .collect()
}

fn since(from: Option<i64>, to: Option<i64>) -> Option<i64> {
    Some(to? - from?)
}

/// 1 回のやりとり。途中は tx に送る（受け手が切れても最後まで作って残す）
pub async fn turn(app: &Shared, req: TurnRequest, tx: mpsc::Sender<Out>) {
    let hub = app.voice();
    let vs = app.settings().voice;
    let started = Instant::now();
    let mut timing = TurnTiming {
        origin: req.origin.clone(),
        at_ms: crate::now_ms(),
        end_wait_ms: req.end_wait_ms,
        ..Default::default()
    };
    let conv_hint = req.conversation_id.clone();
    let generation = hub.begin_turn();
    hub.state("hearing", conv_hint.as_deref());
    // 割り込まれたやりとりは、終わっても様子を出さない（次のやりとりの様子を消さないため）
    let finish = |conv: Option<&str>, text: &str, error: Option<String>| {
        if hub.live(generation) {
            hub.state("idle", conv);
            hub.emit(super::VoiceEvent::Done {
                conversation_id: conv.map(Into::into),
                text: text.into(),
                error,
            });
        }
    };

    // 聞き取りの間に、読み上げの部品も起こしておく
    let warm = app.clone();
    tokio::spawn(async move { warm.voice().engines.warm_tts().await });
    let text = if let Some(h) = req.heard.clone() {
        // 呼びかけのときに聞き取ってある
        timing.gpu = vs.gpu;
        h.trim().to_string()
    } else {
        let wav = match normalize(&req.wav) {
            Ok(w) => w,
            Err(e) => {
                let _ = tx.send(Out::Error(e.clone())).await;
                let _ = tx
                    .send(Out::Done {
                        message: None,
                        proposal: None,
                        task: None,
                        timing,
                    })
                    .await;
                finish(conv_hint.as_deref(), "", Some(e));
                return;
            }
        };
        drop(req.wav);
        let t = Instant::now();
        let heard = hub.engines.transcribe_scored(wav, vs.gpu).await;
        timing.stt_ms = t.elapsed().as_millis() as i64;
        match heard {
            Ok((text, gpu, logprob)) => {
                timing.gpu = gpu;
                let text = text.trim().to_string();
                // 物音・聞き違い・自分の声は捨てる（会話に入れない。黙って終える）
                let answer = intent::answer_of(&text) != Answer::Other
                    || super::ask::yes_no(&text).is_some()
                    || matches!(hub.pending_ask(), Some(super::ask::Ask::Choice { options, .. }) if super::ask::pick(&text, &options).is_some());
                if !text.is_empty()
                    && super::wake::is_noise(&text, &hub.prev_said(), logprob, req.follow, answer)
                {
                    tracing::info!(
                        "声: 聞き違いか物音とみなして捨てました（{} 文字・確からしさ {logprob:?}・問い待ち={}）",
                        text.chars().count(),
                        hub.pending_ask().is_some()
                    );
                    let _ = tx
                        .send(Out::Heard {
                            conversation: None,
                            message: None,
                            text: String::new(),
                        })
                        .await;
                    let _ = tx
                        .send(Out::Done {
                            message: None,
                            proposal: None,
                            task: None,
                            timing,
                        })
                        .await;
                    finish(conv_hint.as_deref(), "", None);
                    return;
                }
                text
            }
            Err(e) => {
                let _ = tx.send(Out::Error(e.clone())).await;
                let _ = tx
                    .send(Out::Done {
                        message: None,
                        proposal: None,
                        task: None,
                        timing,
                    })
                    .await;
                finish(conv_hint.as_deref(), "", Some(e));
                return;
            }
        }
    };
    if text.is_empty() && req.follow {
        tracing::info!(
            "声: 答えを聞きましたが空でした（問い待ち={}）",
            hub.pending_ask().is_some()
        );
        let _ = tx
            .send(Out::Heard {
                conversation: None,
                message: None,
                text: String::new(),
            })
            .await;
        let _ = tx
            .send(Out::Done {
                message: None,
                proposal: None,
                task: None,
                timing,
            })
            .await;
        finish(conv_hint.as_deref(), "", None);
        return;
    }
    if text.is_empty() {
        let _ = tx
            .send(Out::Heard {
                conversation: None,
                message: None,
                text: String::new(),
            })
            .await;
        fixed_reply(
            app,
            None,
            "聞き取れませんでした。もう一度どうぞ。",
            &tx,
            started,
            &mut timing,
        )
        .await;
        let _ = tx
            .send(Out::Done {
                message: None,
                proposal: None,
                task: None,
                timing,
            })
            .await;
        finish(conv_hint.as_deref(), "", None);
        return;
    }

    // 声で問いかけた承認（計画・コマンド・取り込み）への答えか（ask.rs）。
    // 「はい」だけで新しい会話を作らない：明示された会話か、いま続いている PC の声の会話があるときだけ残す（2026-12-02）
    let pending = hub.pending_ask().map(|a| {
        // ask の問いは、選択肢のどれかを言えば答え（yes は「答えた」の印）
        let yes = match &a {
            super::ask::Ask::Choice { options, .. } => {
                super::ask::pick(&text, options).map(|_| true)
            }
            _ => super::ask::yes_no(&text),
        };
        let open = super::ask::still_open(app, &a);
        let t = hub.pending_ask_times().unwrap_or_default();
        let heard_at = crate::now_ms();
        let listen_at = req.listen_started_ms;
        tracing::info!(
            "声の答え: 結果={} 問い={} 有効={} 文字=\"{}\" 問い合わせ={} 読み上げ開始={} 読み上げ終わり={} 聞き取り開始={} 答え={} 待ち={}ms 読み上げ={}ms 聞き取りまで={}ms 答えまで={}ms",
            match yes {
                Some(true) => "はい",
                Some(false) => "いいえ",
                None => "どれでもない",
            },
            a.kind(),
            open,
            text.chars().take(40).collect::<String>(),
            t.asked_at,
            t.spoken_at.unwrap_or(-1),
            t.done_at.unwrap_or(-1),
            listen_at.unwrap_or(-1),
            heard_at,
            since(Some(t.asked_at), t.spoken_at).unwrap_or(-1),
            since(t.spoken_at, t.done_at).unwrap_or(-1),
            since(t.done_at, listen_at).unwrap_or(-1),
            since(listen_at, Some(heard_at)).unwrap_or(-1),
        );
        (a, yes)
    });
    // 会話の道具の確認がもう閉じていたら（取り消し・時間切れ・画面で答えた）、はい・いいえもふつうの会話としてモデルに渡す。
    // 2026-12-07：道具の確認を取り消したあと、モデルが文で聞き直した「記録しますか？」への「はい」が古い問いに吸われ、記録されなかった
    let pending = match pending {
        Some((a, Some(_))) if a.kind() == "tool" && !super::ask::still_open(app, &a) => {
            hub.clear_ask();
            None
        }
        p => p,
    };
    if let Some((a, Some(yes))) = pending {
        hub.clear_ask();
        let pc = hub.pc_conversation();
        let conv = req
            .conversation_id
            .as_deref()
            .and_then(|id| app.store.conversation(id).ok().flatten())
            .or_else(|| pc.and_then(|id| app.store.conversation(&id).ok().flatten()));
        let mine = conv.as_ref().and_then(|c| {
            if req.origin == "pc" {
                hub.set_pc_conversation(&c.id);
            }
            app.store
                .add_message(&c.id, "user", &text, None, None, "ok")
                .ok()
        });
        let mine_id = mine.as_ref().map(|m| m.id);
        let _ = tx
            .send(Out::Heard {
                conversation: conv.clone(),
                message: mine,
                text: text.clone(),
            })
            .await;
        // 画面で先に答えていたら、声では答えない
        let reply = if super::ask::still_open(app, &a) {
            if matches!(a, super::ask::Ask::Choice { .. }) {
                super::ask::answer_choice(app, &a, &text)
            } else {
                super::ask::answer(app, &a, yes).await
            }
        } else {
            "それには、もう答えてあります。".to_string()
        };
        // 知らせへの答えは、モデルに渡す履歴に入れない
        if let Some(id) = mine_id {
            let _ = app.store.set_message_status(id, "notice");
        }
        let conversation_id = conv.as_ref().map(|c| c.id.as_str());
        let message = fixed_reply_with(
            app,
            conversation_id,
            &reply,
            &tx,
            started,
            &mut timing,
            true,
            "notice",
        )
        .await;
        let _ = tx
            .send(Out::Done {
                message,
                proposal: None,
                task: None,
                timing,
            })
            .await;
        finish(conversation_id, &text, None);
        return;
    }

    let conv = match conversation(app, req.conversation_id.as_deref(), &text) {
        Ok(c) => c,
        Err(e) => {
            let _ = tx.send(Out::Error(e.clone())).await;
            let _ = tx
                .send(Out::Done {
                    message: None,
                    proposal: None,
                    task: None,
                    timing,
                })
                .await;
            finish(conv_hint.as_deref(), &text, Some(e));
            return;
        }
    };
    if req.origin == "pc" {
        hub.set_pc_conversation(&conv.id);
    }
    let mine = app
        .store
        .add_message(&conv.id, "user", &text, None, None, "ok")
        .ok();
    let _ = tx
        .send(Out::Heard {
            conversation: Some(conv.clone()),
            message: mine,
            text: text.clone(),
        })
        .await;

    // 作業の提案への答えか（問いかけの直後だけ）
    if let Some(p) = hub.proposal(&conv.id)
        && crate::now_ms() - p.created_ms > intent::PROPOSAL_TTL_MS
    {
        hub.set_proposal(&conv.id, None);
    }
    if let Some(p) = hub.proposal(&conv.id) {
        // リポジトリが決まっていなければ、名前を言われたらそれで頼む
        let repos = open_repos(app);
        let named = if p.repo_id.is_none() {
            intent::repo_in_text(&text, &repos).map(|r| r.id.clone())
        } else {
            None
        };
        let answer = if named.is_some() {
            Answer::Yes
        } else {
            intent::answer_of(&text)
        };
        match answer {
            Answer::Yes if p.repo_id.is_none() && named.is_none() => {
                // 「画面で選んで」と繰り返さず、声で聞く（2026-12-01 に同じ失敗の返事が 4 回続いた）
                let names: Vec<&str> = repos.iter().map(|r| r.name.as_str()).collect();
                let reply = format!(
                    "どのリポジトリの作業ですか？{}のどれかを言ってください。",
                    names.join("、")
                );
                let message =
                    fixed_reply(app, Some(&conv.id), &reply, &tx, started, &mut timing).await;
                let _ = tx
                    .send(Out::Done {
                        message,
                        proposal: Some(p),
                        task: None,
                        timing,
                    })
                    .await;
                finish(Some(&conv.id), &text, None);
                return;
            }
            Answer::Yes => {
                let (reply, task) = match accept(app, &conv.id, named).await {
                    Ok(t) => {
                        let then = match t.status.as_str() {
                            "queued" => format!("今は料金が高い時間帯なので、{}。", t.result),
                            "planning" => "計画ができたら知らせます。".to_string(),
                            _ => "終わったら知らせます。".to_string(),
                        };
                        (format!("作業「{}」を頼みました。{then}", t.title), Some(t))
                    }
                    // 提案は残す（画面の「頼む」で選び直せる。3 分で消える）
                    Err(e) => (format!("頼めませんでした。{e}"), None),
                };
                let message =
                    fixed_reply(app, Some(&conv.id), &reply, &tx, started, &mut timing).await;
                let proposal = hub.proposal(&conv.id);
                let _ = tx
                    .send(Out::Done {
                        message,
                        proposal,
                        task,
                        timing,
                    })
                    .await;
                finish(Some(&conv.id), &text, None);
                return;
            }
            Answer::No => {
                hub.set_proposal(&conv.id, None);
                let message = fixed_reply(
                    app,
                    Some(&conv.id),
                    "分かりました。やめておきます。",
                    &tx,
                    started,
                    &mut timing,
                )
                .await;
                let _ = tx
                    .send(Out::Done {
                        message,
                        proposal: None,
                        task: None,
                        timing,
                    })
                    .await;
                finish(Some(&conv.id), &text, None);
                return;
            }
            // ほかの話をしたら、提案は捨てる
            Answer::Other => hub.set_proposal(&conv.id, None),
        }
    }

    if hub.live(generation) {
        hub.state("thinking", Some(&conv.id));
    }
    let repos = open_repos(app);
    let extra = intent::voice_system(&repos);
    let (ev_tx, mut ev_rx) = mpsc::channel::<Event>(64);
    let (app2, id2, model2) = (app.clone(), conv.id.clone(), req.model.clone());
    let making = tokio::spawn(async move {
        chat::reply_with(&app2, &id2, model2.as_deref(), Some(&extra), ev_tx).await
    });
    let (say_tx, say_rx) = mpsc::channel::<String>(64);
    let speaking = tokio::spawn(speak(
        app.clone(),
        vs.speaker,
        vs.speed,
        say_rx,
        tx.clone(),
        started,
        req.end_wait_ms,
        conv.id.clone(),
        generation,
    ));

    let after_stt = Instant::now();
    let mut filter = MarkerFilter::default();
    let mut splitter = Splitter::default();
    let mut shown = String::new();
    let mut spoke = false;
    let mut first_text = None;
    let mut feed = |v: &str, splitter: &mut Splitter, spoke: &mut bool| -> Vec<String> {
        let pieces = splitter.push(v);
        if !pieces.is_empty() && first_text.is_none() {
            first_text = Some(after_stt.elapsed().as_millis() as i64);
        }
        *spoke |= !pieces.is_empty();
        pieces
    };
    let mut told_search = false;
    // 返事が遅いときは、黙って待たせずに 1 回だけ謝る（2026-12-02 ユーザーの希望）
    let slow_at = tokio::time::Instant::now() + chat::SLOW_AFTER;
    let mut told_slow = false;
    loop {
        let next = if told_slow || spoke {
            ev_rx.recv().await
        } else {
            match tokio::time::timeout_at(slow_at, ev_rx.recv()).await {
                Ok(ev) => ev,
                Err(_) => {
                    told_slow = true;
                    let _ = say_tx.send(chat::SLOW_LINE.into()).await;
                    continue;
                }
            }
        };
        let Some(ev) = next else { break };
        let d = match ev {
            Event::Delta(d) => d,
            Event::Thinking => continue,
            // 調べている間、黙っていないように 1 回だけ言う
            Event::Searching(q) => {
                let _ = tx.send(Out::Searching(q)).await;
                if !told_search && !spoke {
                    told_search = true;
                    spoke = true;
                    let _ = say_tx.send("調べますね。".into()).await;
                }
                continue;
            }
            // 道具の確認：画面と同じ問いを声でも聞く（答えは次のひとことで受ける）
            // スクリプトは中身を見ずに声だけで通さない：画面で確かめてもらう（T5）
            Event::Confirm { tool, summary, .. } if tool == crate::tools::SCRIPT_TOOL => {
                let head = summary.lines().next().unwrap_or_default().to_string();
                app.voice().announce(
                    format!("{head}。中身を画面で確かめてから、実行するを押してください。"),
                    None,
                );
                continue;
            }
            Event::Confirm { id, summary, .. } => {
                app.voice().announce(
                    format!("{summary}。実行してよいですか？"),
                    Some(crate::voice::ask::Ask::Tool { id, summary }),
                );
                continue;
            }
            // ask：画面と同じ問いを声でも聞く（選択肢のどれかを次のひとことで受ける）
            Event::Ask {
                id,
                question,
                options,
            } => {
                app.voice().announce(
                    crate::voice::ask::choice_line(&question, &options),
                    Some(crate::voice::ask::Ask::Choice { id, options }),
                );
                continue;
            }
        };
        let v = filter.push(&d);
        if v.is_empty() {
            continue;
        }
        shown.push_str(&v);
        let _ = tx.send(Out::Delta(v.clone())).await;
        for p in feed(&v, &mut splitter, &mut spoke) {
            let _ = say_tx.send(p).await;
        }
    }
    let made = making.await;
    let (rest, marker) = filter.finish();
    if !rest.is_empty() {
        shown.push_str(&rest);
        let _ = tx.send(Out::Delta(rest.clone())).await;
        for p in feed(&rest, &mut splitter, &mut spoke) {
            let _ = say_tx.send(p).await;
        }
    }
    for p in splitter.finish() {
        if first_text.is_none() {
            first_text = Some(after_stt.elapsed().as_millis() as i64);
        }
        spoke = true;
        let _ = say_tx.send(p).await;
    }
    let mut message = match made {
        Ok(Ok(m)) => Some(m),
        Ok(Err(e)) => {
            tracing::error!("声: 返事を記録できません: {e}");
            None
        }
        Err(e) => {
            tracing::error!("声: 返事を作る仕事が落ちました: {e}");
            None
        }
    };
    if let Some(m) = message.as_ref().filter(|m| m.status == "ok") {
        crate::title::spawn(app.clone(), m.conversation_id.clone());
    }
    // 返事を作れなかったときは、その理由を読み上げる
    if !spoke && let Some(m) = message.as_ref().filter(|m| m.status != "ok") {
        let _ = say_tx.send(m.text.clone()).await;
    }
    drop(say_tx);
    let (first_tts, first_audio) = speaking.await.unwrap_or((None, None));
    timing.first_text_ms = first_text;
    timing.first_tts_ms = first_tts;
    timing.first_audio_ms = first_audio;

    let mut proposal = None;
    if let Some(mark) = marker
        && let Some(m) = message.as_mut()
    {
        // 出典（検索したとき）は残す
        let footer = m
            .text
            .find(crate::search::SOURCES_HEAD)
            .map(|i| m.text[i..].to_string())
            .unwrap_or_default();
        let clean = format!("{}{footer}", shown.trim());
        if let Err(e) = app.store.set_message_text(m.id, &clean) {
            tracing::warn!("声: 印を抜いた返事を残せません: {e}");
        }
        m.text = clean;
        proposal = intent::parse_marker(&mark, &repos, crate::now_ms());
        // もう頼んだ作業と同じ提案は捨てる（2026-12-01 に、雑談の返事がもう一度出した提案で、同じ作業がもう 1 つできた）
        if let Some(p) = &proposal
            && intent::already_requested(
                p,
                &app.store.tasks(None, None).unwrap_or_default(),
                crate::now_ms(),
            )
        {
            tracing::info!(
                "声: もう頼んだ作業と同じ提案なので捨てました（{}）",
                p.title
            );
            proposal = None;
        }
        hub.set_proposal(&conv.id, proposal.clone());
    }
    hub.record(timing.clone());
    let _ = tx
        .send(Out::Done {
            message,
            proposal,
            task: None,
            timing,
        })
        .await;
    finish(Some(&conv.id), &text, None);
}

fn conversation(app: &Shared, id: Option<&str>, text: &str) -> Result<Conversation, String> {
    match id {
        Some(id) => app
            .store
            .conversation(id)
            .map_err(|e| e.to_string())?
            .ok_or_else(|| "その会話はありません".to_string()),
        None => app
            .store
            .add_conversation(&chat::title_of(text), "voice")
            .map_err(|e| e.to_string()),
    }
}

/// 作業の知らせを読み上げる（ask.rs）。会話は新しく作らない：いま続いている PC の声の会話があるときだけ残し、1 文ずつ読み上げる。測った時間には入れない
pub async fn announce_turn(app: &Shared, text: String, tx: mpsc::Sender<Out>) {
    let hub = app.voice();
    let generation = hub.begin_turn();
    // 知らせのたびに会話を作ると、一覧が「○○を実行してよいですか？」で埋まる（2026-12-02）
    let conv = hub
        .pc_conversation()
        .and_then(|id| app.store.conversation(&id).ok().flatten());
    if let Some(c) = &conv {
        hub.set_pc_conversation(&c.id);
    }
    let _ = tx
        .send(Out::Heard {
            conversation: conv.clone(),
            message: None,
            text: String::new(),
        })
        .await;
    let mut timing = TurnTiming {
        origin: "announce".into(),
        at_ms: crate::now_ms(),
        ..Default::default()
    };
    let conversation_id = conv.as_ref().map(|c| c.id.as_str());
    let message = fixed_reply_with(
        app,
        conversation_id,
        &text,
        &tx,
        Instant::now(),
        &mut timing,
        false,
        "notice",
    )
    .await;
    let _ = tx
        .send(Out::Done {
            message,
            proposal: None,
            task: None,
            timing,
        })
        .await;
    if hub.live(generation) {
        hub.state("idle", conversation_id);
        hub.emit(super::VoiceEvent::Done {
            conversation_id: conversation_id.map(str::to_string),
            text: String::new(),
            error: None,
        });
    }
}

/// 決まった返事を残して読み上げる（会話がなければ残さない）
async fn fixed_reply(
    app: &Shared,
    conv: Option<&str>,
    text: &str,
    tx: &mpsc::Sender<Out>,
    started: Instant,
    timing: &mut TurnTiming,
) -> Option<Message> {
    fixed_reply_with(app, conv, text, tx, started, timing, true, "ok").await
}

/// status は会話に残す行の状態（作業の知らせとそれへの答えは "notice"。モデルに渡す履歴から外す）
// やりとりの部品をそのまま受け取る（ここだけで使う）
#[allow(clippy::too_many_arguments)]
async fn fixed_reply_with(
    app: &Shared,
    conv: Option<&str>,
    text: &str,
    tx: &mpsc::Sender<Out>,
    started: Instant,
    timing: &mut TurnTiming,
    record: bool,
    status: &str,
) -> Option<Message> {
    let message = conv.and_then(|c| {
        app.store
            .add_message(c, "assistant", text, None, None, status)
            .ok()
    });
    let _ = tx.send(Out::Delta(text.into())).await;
    let (say_tx, say_rx) = mpsc::channel::<String>(1);
    let vs = app.settings().voice;
    let generation = app.voice().current_gen();
    let h = tokio::spawn(speak(
        app.clone(),
        vs.speaker,
        vs.speed,
        say_rx,
        tx.clone(),
        started,
        timing.end_wait_ms,
        conv.unwrap_or("").to_string(),
        generation,
    ));
    let _ = say_tx.send(text.into()).await;
    drop(say_tx);
    let (first_tts, first_audio) = h.await.unwrap_or((None, None));
    timing.first_text_ms = Some(0);
    timing.first_tts_ms = first_tts;
    timing.first_audio_ms = first_audio;
    if record {
        app.voice().record(timing.clone());
    }
    message
}

/// 区切りを順に合成して送る。戻り値は最初の区切りの合成の時間と、話し終えてから最初の声までの時間
// 読み上げの係が使うものをそのまま受け取る（ここだけで使う）
#[allow(clippy::too_many_arguments)]
async fn speak(
    app: Shared,
    speaker: u32,
    speed: f32,
    mut rx: mpsc::Receiver<String>,
    tx: mpsc::Sender<Out>,
    started: Instant,
    end_wait_ms: i64,
    conv: String,
    generation: u64,
) -> (Option<i64>, Option<i64>) {
    let (mut seq, mut first_tts, mut first_audio, mut failed) = (0u32, None, None, false);
    while let Some(text) = rx.recv().await {
        // 割り込まれたら、残りは読み上げない（文字は会話に残る）
        if failed || !app.voice().live(generation) {
            continue;
        }
        let t = Instant::now();
        // 大きさは区切りごとに読む（話している途中に設定で変えても、次の区切りから効く）
        let volume = app.settings().voice.volume;
        match app
            .voice()
            .engines
            .synthesize(&text, speaker, speed, volume)
            .await
        {
            Ok(wav) => {
                if first_tts.is_none() {
                    first_tts = Some(t.elapsed().as_millis() as i64);
                    first_audio = Some(end_wait_ms + started.elapsed().as_millis() as i64);
                    if app.voice().live(generation) {
                        app.voice()
                            .state("speaking", (!conv.is_empty()).then_some(conv.as_str()));
                    }
                }
                app.voice().note_said(&text);
                let _ = tx.send(Out::Audio { seq, text, wav }).await;
                seq += 1;
            }
            Err(e) => {
                failed = true;
                let _ = tx
                    .send(Out::Error(format!("読み上げられません。{e}")))
                    .await;
            }
        }
    }
    (first_tts, first_audio)
}

/// 答えを待っている提案を作業にする（声の「はい」と、画面の「頼む」）。リポジトリは渡したものか、提案のもの
pub async fn accept(
    app: &Shared,
    conversation_id: &str,
    repo_id: Option<String>,
) -> Result<Task, String> {
    let hub = app.voice();
    let p = hub
        .proposal(conversation_id)
        .ok_or("答えを待っている作業の提案はありません")?;
    let repo_id = repo_id
        .or(p.repo_id.clone())
        .ok_or("どのリポジトリの作業か分からないので、画面で選んでください")?;
    let task = work::start_edit(
        app,
        EditRequest {
            repo_id,
            title: p.title.clone(),
            goal: p.goal.clone(),
            limit_yen: None,
            limit_min: None,
            start: Start::Now,
            after: None,
            conversation_id: Some(conversation_id.to_string()),
            model: None,
        },
    )
    .await
    .map_err(|e| e.to_string())?;
    hub.set_proposal(conversation_id, None);
    tracing::info!(
        "声: 会話 {conversation_id} の提案を作業 {} にしました",
        task.id
    );
    Ok(task)
}

/// 提案を断る（画面の「やめる」）
pub fn decline(app: &Shared, conversation_id: &str) -> bool {
    let had = app.voice().proposal(conversation_id).is_some();
    app.voice().set_proposal(conversation_id, None);
    had
}
