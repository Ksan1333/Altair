//! PC の声（仕様書 5 章。M3-1・M3-2）。窓を閉じていても使えるよう、録音と再生は本体で扱う。
//!
//! - ホットキー（設定の `voice.hotkey`。既定 Ctrl+Alt+Space）か、会話の画面の「話す」（`POST /api/voice/listen`）で録音を始める
//! - 録音中にもう一度押すと、そこで区切る。読み上げ中に押すと、読み上げを止めて録音を始める
//! - 話し終わり（無音 0.8 秒）で区切り、`altair_core::voice::flow::turn` に渡して、返ってきた声を順に流す
//! - 声の様子は窓に `altair:voice` の知らせで伝える（窓がなければ伝えない）
//! - マイク・スピーカーは Windows の既定のもの。録音は聞き取りに渡したら捨てる

use altair_core::server::Shared;
use altair_core::settings::Voice;
use altair_core::voice::audio::{self, Endpoint, Endpointer};
use altair_core::voice::flow::{self, Out, TurnRequest};
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicI64, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::time::{Duration, Instant};
use tauri::{AppHandle, Manager};
use tauri_plugin_global_shortcut::{GlobalShortcutExt, ShortcutState};

/// 録音中なら、区切るための旗
#[derive(Default)]
struct PcVoice {
    listening: Mutex<Option<Arc<AtomicBool>>>,
    player: Player,
    /// 呼びかけを待っている間の「続ける」旗（false にすると止まる）
    wake: Mutex<Option<Arc<AtomicBool>>>,
    /// 呼びかけのために聞いているか（false なら、やりとりの途中の割り込みのためだけに聞いている）
    wake_mode: AtomicBool,
}

/// トレイの「『アルタイル』の呼びかけを待つ」
pub struct WakeItem(pub tauri::menu::CheckMenuItem<tauri::Wry>);

/// ホットキーのプラグインと、声の入れ口をつなぐ
pub fn setup(app: &AppHandle, st: &Shared) -> tauri::Result<()> {
    app.manage(Arc::new(PcVoice::default()));
    app.plugin(
        tauri_plugin_global_shortcut::Builder::new()
            .with_handler(|app, _shortcut, event| {
                if event.state() == ShortcutState::Pressed {
                    toggle(app, None);
                }
            })
            .build(),
    )?;
    register_hotkey(app, st, &st.settings().voice);
    let h = app.clone();
    st.voice().on_listen(move |conv| toggle(&h, conv));
    let h = app.clone();
    st.voice()
        .on_stop(move || h.state::<Arc<PcVoice>>().player.stop());
    // 作業の知らせを読み上げる（voice/ask.rs）
    let h = app.clone();
    let weak = Arc::downgrade(st);
    st.voice().on_announce(move |text, ask| {
        if let Some(st) = weak.upgrade() {
            tauri::async_runtime::spawn(announce(h.clone(), st, text, ask));
        }
    });
    let h = app.clone();
    let weak = Arc::downgrade(st);
    st.voice().on_settings(move |v| {
        if let Some(st) = weak.upgrade() {
            register_hotkey(&h, &st, v);
            sync_wake(&h, &st, v);
        }
    });
    sync_wake(app, st, &st.settings().voice);
    // 声の様子を窓に伝える
    let mut rx = st.voice().subscribe();
    let h = app.clone();
    tauri::async_runtime::spawn(async move {
        loop {
            match rx.recv().await {
                Ok(e) => {
                    let detail = serde_json::to_string(&e).unwrap_or_default();
                    if let Some(w) = h.get_webview_window(crate::webview_data::MAIN) {
                        let _ = w.eval(format!("window.dispatchEvent(new CustomEvent('altair:voice',{{detail:{detail}}}))"));
                    }
                    let listening = matches!(&e, altair_core::voice::VoiceEvent::State { state, .. } if state == "listening");
                    tray_tip(&h, listening);
                }
                Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => continue,
                Err(_) => return,
            }
        }
    });
    Ok(())
}

/// 声を入れているときだけ、ホットキーを付ける
fn register_hotkey(app: &AppHandle, st: &Shared, v: &Voice) {
    let gs = app.global_shortcut();
    if let Err(e) = gs.unregister_all() {
        tracing::warn!("声: ホットキーを外せません: {e}");
    }
    // 声を切っている・ホットキーを空にした（使わない）
    if !v.enabled || v.hotkey.trim().is_empty() {
        st.voice().set_hotkey_error(None);
        return;
    }
    match gs.register(v.hotkey.as_str()) {
        Ok(()) => {
            tracing::info!("声: ホットキー {} で話しかけられます", v.hotkey);
            st.voice().set_hotkey_error(None);
        }
        Err(e) => {
            tracing::warn!(
                "声: ホットキー {} を付けられません（ほかのアプリが使っているかもしれません）: {e}",
                v.hotkey
            );
            let why = if e.to_string().contains("already registered") {
                format!(
                    "{} はほかのアプリが使っているので付けられませんでした。別のキーにするか、空にして使わないようにしてください",
                    v.hotkey
                )
            } else {
                format!(
                    "{} を付けられませんでした（{e}）。「Ctrl+Alt+A」のように書いてください",
                    v.hotkey
                )
            };
            st.voice().set_hotkey_error(Some(why));
        }
    }
}

/// 話しかける：録音中なら区切り、そうでなければ（読み上げを止めて）録音を始める
fn toggle(app: &AppHandle, conversation: Option<String>) {
    listen(app, conversation, false);
}

/// 録音を始める（録音中なら区切る）。follow は返事のあとに続けて聞くとき（6 秒話さなければ黙ってやめる）
fn listen(app: &AppHandle, conversation: Option<String>, follow: bool) {
    let Some(ctx) = app.try_state::<crate::Ctx>() else {
        return;
    };
    let st = ctx.state.clone();
    if !st.settings().voice.enabled {
        return;
    }
    let pc = app.state::<Arc<PcVoice>>().inner().clone();
    {
        let mut slot = pc.listening.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(flag) = slot.as_ref() {
            if !follow {
                flag.store(true, Ordering::Relaxed);
            }
            return;
        }
        // 考えている・読み上げている途中なら割り込む
        if st.voice().busy() || pc.player.busy(0) {
            st.voice().interrupt();
        }
        pc.player.stop();
        let flag = Arc::new(AtomicBool::new(false));
        *slot = Some(flag.clone());
        drop(slot);
        start(app.clone(), st, pc.clone(), flag, conversation, follow);
    }
}

fn start(
    app: AppHandle,
    st: Shared,
    pc: Arc<PcVoice>,
    stop: Arc<AtomicBool>,
    conversation: Option<String>,
    follow: bool,
) {
    let conversation = conversation.or_else(|| st.voice().pc_conversation());
    let listen_started_ms = altair_core::now_ms();
    st.voice().state("listening", conversation.as_deref());
    // 録っている間に、聞き取りと読み上げの部品を起こしておく
    let warm = st.clone();
    tauri::async_runtime::spawn(async move {
        let gpu = warm.settings().voice.gpu;
        warm.voice().engines.warm(gpu).await;
    });
    let end_ms = st.settings().voice.end_silence_ms;
    std::thread::spawn(move || {
        let got = capture(
            &stop,
            end_ms,
            if follow {
                audio::FOLLOW_WAIT_MS
            } else {
                audio::START_WAIT_MS
            },
            Some(&st),
        );
        *pc.listening.lock().unwrap_or_else(|e| e.into_inner()) = None;
        let (speech, by_silence) = match got {
            Ok(x) => x,
            Err(e) => {
                tracing::warn!("声: 録音できません: {e}");
                st.voice().state("idle", conversation.as_deref());
                st.voice().emit(altair_core::voice::VoiceEvent::Done {
                    conversation_id: conversation,
                    text: String::new(),
                    error: Some(e),
                });
                return;
            }
        };
        if speech.is_empty() {
            st.voice().state("idle", conversation.as_deref());
            // 続けて聞いていたときは、話さなければ黙ってやめる
            st.voice().emit(altair_core::voice::VoiceEvent::Done {
                conversation_id: conversation,
                text: String::new(),
                error: (!follow).then(|| "声が聞こえませんでした".into()),
            });
            return;
        }
        let wav = audio::wav_pcm16(&audio::to_i16(&speech), audio::STT_RATE);
        let req = TurnRequest {
            conversation_id: conversation,
            origin: "pc".into(),
            model: None,
            wav,
            end_wait_ms: if by_silence { i64::from(end_ms) } else { 0 },
            heard: None,
            follow,
            listen_started_ms: Some(listen_started_ms),
        };
        tauri::async_runtime::spawn(run_turn(app, st, pc, Job::Turn(req)));
    });
}

/// 回すもの：声のやりとりか、作業の知らせの読み上げ（voice/ask.rs）
enum Job {
    Turn(TurnRequest),
    Announce(String),
}

/// 作業の知らせを読み上げる。やりとりの途中なら終わるまで待つ（2 分まで。待ちきれなければ読まない。知らせは画面に残る）
async fn announce(
    app: AppHandle,
    st: Shared,
    text: String,
    ask: Option<altair_core::voice::ask::Ask>,
) {
    let pc = app.state::<Arc<PcVoice>>().inner().clone();
    for _ in 0..240 {
        let listening = pc
            .listening
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .is_some();
        if !(st.voice().busy() || pc.player.busy(0) || listening) {
            // 待っている間に画面で答えていたら読まない（2026-12-01 に「もう許可したのに声で聞かれる」と言われた）
            if let Some(a) = &ask
                && !altair_core::voice::ask::still_open(&st, a)
            {
                if st.voice().pending_ask().as_ref() == Some(a) {
                    st.voice().clear_ask();
                }
                return;
            }
            run_turn(app, st, pc, Job::Announce(text)).await;
            return;
        }
        tokio::time::sleep(Duration::from_millis(500)).await;
    }
    tracing::info!("声: やりとりが続いていたので、知らせを読み上げませんでした");
}

/// やりとりを進め、返ってきた声を順に流す
async fn run_turn(app: AppHandle, st: Shared, pc: Arc<PcVoice>, job: Job) {
    // やりとりの途中に話しかけられたら割り込めるよう、マイクを見張る（呼びかけを入れていなくても）
    let v = st.settings().voice;
    if v.enabled && v.barge_in {
        start_ear(&app, &st, &pc, v.gpu);
    }
    let (tx, mut rx) = tokio::sync::mpsc::channel::<Out>(64);
    let st2 = st.clone();
    let announcing = matches!(job, Job::Announce(_));
    tokio::spawn(async move {
        match job {
            Job::Turn(req) => flow::turn(&st2, req, tx).await,
            Job::Announce(text) => flow::announce_turn(&st2, text, tx).await,
        }
    });
    let epoch = pc.player.epoch();
    let mut heard = false;
    let mut spoke = false;
    let mut conv: Option<String> = None;
    let mut reply = String::new();
    while let Some(o) = rx.recv().await {
        // 止められた（割り込まれた）ら、このやりとりの残りの声は流さない
        if pc.player.epoch() != epoch {
            return;
        }
        match o {
            Out::Heard {
                text, conversation, ..
            } => {
                heard = !text.trim().is_empty();
                conv = conversation.map(|c| c.id);
                st.voice().emit(altair_core::voice::VoiceEvent::Heard {
                    conversation_id: conv.clone(),
                });
            }
            // 返事を会話の画面に先に出す
            Out::Delta(t) => {
                reply.push_str(&t);
                st.voice().emit(altair_core::voice::VoiceEvent::Reply {
                    conversation_id: conv.clone(),
                    text: reply.clone(),
                });
            }
            Out::Audio { wav, .. } => {
                if announcing && !spoke {
                    st.voice().mark_ask_spoken(altair_core::now_ms());
                }
                spoke = true;
                speak(&st, &pc, wav);
            }
            _ => {}
        }
    }
    // 答えが問いかけで終わったら、続けて少しの間聞く（名前を呼ばなくても答えられる。会話が終わる返事のあとは聞かない）。
    // 知らせで問いかけたときは、答えを聞く
    let v = st.settings().voice;
    let asked = announcing
        && st
            .voice()
            .pending_ask()
            .is_some_and(|a| altair_core::voice::ask::still_open(&st, &a));
    let follow = heard && v.follow_up && altair_core::voice::intent::asks_back(&reply);
    if !(spoke && v.enabled && (asked || follow)) {
        if asked || follow {
            tracing::info!(
                "声: 問いかけへの答えを聞きません（読み上げ={spoke} 声={} 問いかけ={asked} 続けて={follow}）",
                v.enabled
            );
        }
        return;
    }
    for _ in 0..1200 {
        if pc.player.epoch() != epoch {
            if asked {
                tracing::info!("声: 聞き取りを始めませんでした（次のやりとりが始まった）");
            }
            return;
        }
        if !pc.player.busy(0) {
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    if asked {
        st.voice().mark_ask_done(altair_core::now_ms());
    }
    // スピーカーの残りの音を拾わないよう、少し置いてから
    tokio::time::sleep(Duration::from_millis(300)).await;
    if pc.player.epoch() != epoch || st.voice().busy() || pc.player.busy(0) {
        if asked {
            tracing::info!("声: 聞き取りを始めませんでした（読み上げ中/次のやりとり）");
        }
        return;
    }
    listen(&app, None, true);
}

/// トレイの説明：聞いている・呼びかけを待っている・ふだん
fn tray_tip(app: &AppHandle, listening: bool) {
    let waiting = app
        .try_state::<Arc<PcVoice>>()
        .is_some_and(|pc| pc.wake_mode.load(Ordering::SeqCst));
    if let Some(tray) = app.tray_by_id(crate::TRAY) {
        let tip = if listening {
            "Altair（聞いています）"
        } else if waiting {
            "Altair（呼びかけを待っています）"
        } else {
            "Altair"
        };
        let _ = tray.set_tooltip(Some(tip));
    }
}

/// トレイから呼びかけを入れる・切る（声を入れていないときは入れない）
pub fn toggle_wake_from_tray(app: &AppHandle) {
    let Some(ctx) = app.try_state::<crate::Ctx>() else {
        return;
    };
    let st = ctx.state.clone();
    let cur = st.settings().voice;
    let next = !(cur.enabled && cur.wake_word);
    if next && !(cur.enabled && st.voice().engines.installed().ready()) {
        tracing::warn!(
            "声: 声を入れていないので、呼びかけは入れられません（設定の「声」で入れてください）"
        );
        sync_wake(app, &st, &cur);
        return;
    }
    match st.update_settings(|s| s.voice.wake_word = next) {
        Ok(s) => st.voice().settings_changed(&s.voice),
        Err(e) => tracing::warn!("声: 設定を書けません: {e}"),
    }
}

/// 呼びかけを待つのを、設定に合わせて始める・止める（トレイの印もそろえる）
fn sync_wake(app: &AppHandle, st: &Shared, v: &Voice) {
    let pc = app.state::<Arc<PcVoice>>().inner().clone();
    let want = v.enabled && v.wake_word;
    if want {
        if !pc.wake_mode.swap(true, Ordering::SeqCst) {
            tracing::info!("声: 呼びかけを待ちます");
        }
        start_ear(app, st, &pc, v.gpu);
    } else if pc.wake_mode.swap(false, Ordering::SeqCst) {
        // 呼びかけのために聞いていたなら止める（やりとりの途中の割り込みは、やりとりが終われば自分で止まる）
        if !(st.voice().busy() || pc.player.busy(0))
            && let Some(run) = pc.wake.lock().unwrap_or_else(|e| e.into_inner()).take()
        {
            run.store(false, Ordering::Relaxed);
        }
        tracing::info!("声: 呼びかけを待つのをやめました");
    }
    if let Some(item) = app.try_state::<WakeItem>() {
        let _ = item.0.set_checked(want);
    }
    tray_tip(app, false);
}

/// マイクの見張りを始める（もう動いていれば何もしない）。聞き取りの部品も起こしておく
fn start_ear(app: &AppHandle, st: &Shared, pc: &Arc<PcVoice>, gpu: bool) {
    let mut slot = pc.wake.lock().unwrap_or_else(|e| e.into_inner());
    if slot.is_some() {
        return;
    }
    let run = Arc::new(AtomicBool::new(true));
    *slot = Some(run.clone());
    let (a, s, p) = (app.clone(), st.clone(), pc.clone());
    std::thread::spawn(move || wake_loop(a, s, p, run));
    let warm = st.clone();
    tauri::async_runtime::spawn(async move { warm.voice().engines.warm(gpu).await });
}

/// 呼びかけを待つ・やりとりの途中の割り込みを聞く：マイクを開いたままにし、話し声の区切りごとに PC の中で聞き取る。
/// 呼びかけを入れていれば先頭の名前を探す。考えている・読み上げている間は、名前がなくても話しかけられたら割り込む（設定の bargeIn）。
/// 録音・聞き取りの間は休む。呼びかけを入れていなければ、やりとりが終わって 3 秒で止まる
fn wake_loop(app: AppHandle, st: Shared, pc: Arc<PcVoice>, run: Arc<AtomicBool>) {
    let checking = Arc::new(AtomicBool::new(false));
    let mut idle_since = Instant::now();
    while run.load(Ordering::Relaxed) {
        let (stream, rate, channels, rx) = match open_input() {
            Ok(x) => x,
            Err(e) => {
                tracing::warn!("声: 呼びかけを待つマイクを開けません: {e}");
                std::thread::sleep(Duration::from_secs(10));
                continue;
            }
        };
        let mut ep = wake_ep(&st);
        // 読み上げの途中で話し始めたらすぐ止める（2026-12-03）。barged は「人の声と決めて、続きを録っている」
        let mut gate = audio::BargeGate::default();
        let mut barged = false;
        // 物音（キーボードの音など）を引く（2026-12-03）。休んでいる間も通して、周りの音を覚えさせておく
        let mut denoise = audio::Denoiser::default();
        let early_slot: EarlySlot = Arc::default();
        let mut early: Option<u64> = None;
        let mut early_seq: u64 = 0;
        while run.load(Ordering::Relaxed) {
            let chunk = match rx.recv_timeout(Duration::from_millis(100)) {
                Ok(c) => c,
                Err(mpsc::RecvTimeoutError::Timeout) => continue,
                Err(mpsc::RecvTimeoutError::Disconnected) => break,
            };
            // 呼びかけを入れていなければ、やりとりが終わって 3 秒たったら止める
            if !pc.wake_mode.load(Ordering::SeqCst) {
                if st.voice().busy() || pc.player.busy(800) || checking.load(Ordering::Relaxed) {
                    idle_since = Instant::now();
                } else if idle_since.elapsed() > Duration::from_secs(3) {
                    let mut slot = pc.wake.lock().unwrap_or_else(|e| e.into_inner());
                    if slot.as_ref().is_some_and(|r| Arc::ptr_eq(r, &run)) {
                        *slot = None;
                    }
                    run.store(false, Ordering::Relaxed);
                    break;
                }
            }
            let mono = audio::resample(&audio::downmix(&chunk, channels), rate, audio::STT_RATE);
            let (mono, voice) = if st.settings().voice.noise_suppress {
                let (m, v) = denoise.push(&mono);
                (m, v.unwrap_or(0.0))
            } else {
                (mono, 1.0)
            };
            // 録音・聞き取りの間だけ休む。考えている・読み上げている間も聞き、話しかけられたら割り込む
            let paused = checking.load(Ordering::Relaxed)
                || pc
                    .listening
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .is_some()
                || (!barged && matches!(st.voice().current().as_str(), "listening" | "hearing"));
            if paused {
                ep = wake_ep(&st);
                gate = audio::BargeGate::default();
                barged = false;
                continue;
            }
            if st.settings().voice.barge_in && !barged {
                match gate.push(&mono, ep.level(), pc.player.sounding(), voice) {
                    audio::Gate::Pause => pc.player.pause(),
                    audio::Gate::Resume => {
                        // スピーカーの声を拾っただけ。戻して、拾った分は捨てる
                        pc.player.resume();
                        ep = wake_ep(&st);
                        continue;
                    }
                    audio::Gate::Confirmed => {
                        // 人の声らしい：読み上げは止めたまま（捨てずに）、続きを録音と同じ区切り方で録る（頭の声は残っている）。
                        // 聞き取って言葉になっていれば、そこでやりとりを止める。物音・自分の声なら続きを読む（check_wake。
                        // 2026-12-03：物音で止まったまま戻らなかった）
                        tracing::info!("声: 読み上げの途中で声がしたので、止めて聞きます");
                        barged = true;
                        ep.relax();
                        st.voice().emit(altair_core::voice::VoiceEvent::Wake);
                        st.voice()
                            .state("listening", st.voice().pc_conversation().as_deref());
                    }
                    audio::Gate::Keep => {}
                }
            }
            match ep.push(&mono) {
                Endpoint::Listening => {
                    // やりとりの途中でなく、名前だけを言って黙ったら先に聞き取る
                    let calm = !barged
                        && !st.voice().busy()
                        && !pc.player.busy(0)
                        && pc.wake_mode.load(Ordering::SeqCst)
                        && st.voice().wake_learned().is_none();
                    if calm
                        && early.is_none()
                        && ep.speaking()
                        && ep.silence_ms() >= EARLY_SILENCE_MS
                    {
                        let speech = ep.speech_so_far();
                        let n = speech.len();
                        if n >= audio::STT_RATE as usize * 3 / 10
                            && n <= audio::STT_RATE as usize * 3
                        {
                            early_seq += 1;
                            early = Some(early_seq);
                            let (s, slot, seq) = (st.clone(), early_slot.clone(), early_seq);
                            tauri::async_runtime::spawn(async move {
                                let v = s.settings().voice;
                                altair_core::voice::wake::set_names(&v.wake_name, &v.wake_words);
                                let wav =
                                    audio::wav_pcm16(&audio::to_i16(&speech), audio::STT_RATE);
                                let t = std::time::Instant::now();
                                let got = s
                                    .voice()
                                    .engines
                                    .transcribe_scored(wav, v.gpu)
                                    .await
                                    .ok();
                                let stt_ms = t.elapsed().as_millis() as i64;
                                let text = got.as_ref().map(|(t, _, _)| t.clone());
                                if let Some(txt) = &text {
                                    let lp = got.as_ref().and_then(|(_, _, lp)| *lp);
                                    let dist = altair_core::voice::wake::wake_distance(txt);
                                    let result = if txt.trim().is_empty() {
                                        "空"
                                    } else if altair_core::voice::wake::wake_split(txt).is_some() {
                                        "一致"
                                    } else if altair_core::voice::wake::near_wake(txt).is_some() {
                                        "近いが不一致"
                                    } else {
                                        "不一致"
                                    };
                                    wake_log("early", result, txt, lp, dist, stt_ms, false);
                                }
                                *slot.lock().unwrap_or_else(|e| e.into_inner()) = Some((seq, text));
                            });
                        }
                    }
                    if let Some(seq) = early {
                        if ep.silence_ms() == 0 {
                            // 続けて話し始めた：区切りまで待つ
                            early = None;
                        } else {
                            let got = early_slot
                                .lock()
                                .unwrap_or_else(|e| e.into_inner())
                                .take_if(|(s, _)| *s == seq)
                                .map(|(_, t)| t);
                            if let Some(text) = got {
                                early = None;
                                if text
                                    .as_deref()
                                    .and_then(altair_core::voice::wake::wake_split)
                                    .is_some_and(|r| r.is_empty())
                                {
                                    tracing::info!(
                                        "声: 呼びかけを聞きました（名前だけ・先に聞き取り）"
                                    );
                                    ep = wake_ep(&st);
                                    st.voice().emit(altair_core::voice::VoiceEvent::Wake);
                                    checking.store(true, Ordering::Relaxed);
                                    let (a, s, p, c) =
                                        (app.clone(), st.clone(), pc.clone(), checking.clone());
                                    tauri::async_runtime::spawn(async move {
                                        answer_name(&a, &s, &p).await;
                                        c.store(false, Ordering::Relaxed);
                                    });
                                }
                            }
                        }
                    }
                }
                // 話さないまま時間がたったら、周りの音を測り直して待ち続ける
                Endpoint::NoSpeech => {
                    ep = wake_ep(&st);
                    gate = audio::BargeGate::default();
                    if std::mem::take(&mut barged) {
                        st.voice().state("idle", None);
                    }
                }
                Endpoint::Done | Endpoint::TooLong => {
                    early = None;
                    early_slot.lock().unwrap_or_else(|e| e.into_inner()).take();
                    let speech = ep.take_speech();
                    ep = wake_ep(&st);
                    let was_barged = std::mem::take(&mut barged);
                    gate = audio::BargeGate::default();
                    // 一時停止したまま区切りが来た（人の声と決まる前）なら、聞き取って決め、割り込みでなければ戻す
                    let held = pc.player.busy(0) && !pc.player.sounding();
                    // 0.3 秒より短いものは物音とみなす
                    if speech.len() < audio::STT_RATE as usize * 3 / 10 {
                        continue;
                    }
                    checking.store(true, Ordering::Relaxed);
                    let (a, s, p, c) = (app.clone(), st.clone(), pc.clone(), checking.clone());
                    tauri::async_runtime::spawn(async move {
                        check_wake(a, s, p.clone(), speech, was_barged).await;
                        if held {
                            p.player.resume();
                        }
                        c.store(false, Ordering::Relaxed);
                    });
                }
            }
        }
        drop(stream);
        if run.load(Ordering::Relaxed) {
            // マイクが外れたなど。少し待って開き直す
            std::thread::sleep(Duration::from_secs(2));
        }
    }
}

/// 名前だけで呼ばれたとき：「はい」と返し、言い終わってから続きを聞く。「はい」は声ごとに作っておいたものを使う（2026-12-03：
/// 呼んでから応えるまでが遅いと言われた。合成の約 0.4 秒を省く）
async fn answer_name(app: &AppHandle, st: &Shared, pc: &Arc<PcVoice>) {
    type Hai = Option<((u32, u32, u32), Vec<u8>)>;
    static HAI: std::sync::Mutex<Hai> = std::sync::Mutex::new(None);
    let v = st.settings().voice;
    let key = (v.speaker, v.speed.to_bits(), v.volume);
    let cached = HAI
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .as_ref()
        .filter(|(k, _)| *k == key)
        .map(|(_, w)| w.clone());
    let wav = match cached {
        Some(w) => Some(w),
        None => match st
            .voice()
            .engines
            .synthesize("はい", v.speaker, v.speed, v.volume)
            .await
        {
            Ok(w) => {
                *HAI.lock().unwrap_or_else(|e| e.into_inner()) = Some((key, w.clone()));
                Some(w)
            }
            Err(_) => None,
        },
    };
    if let Some(w) = wav {
        speak(st, pc, w);
    }
    for _ in 0..60 {
        tokio::time::sleep(Duration::from_millis(50)).await;
        if !pc.player.busy(0) {
            break;
        }
    }
    toggle(app, None);
}

/// 名前だけを先に聞き取って応える（2026-12-03）：区切りの無音（1.5 秒）を待たず、0.45 秒黙ったところで聞き取り、
/// 名前だけなら（続けて話していなければ）すぐ「はい」と返す。続けて話したら、ふだんどおり区切りまで待つ
const EARLY_SILENCE_MS: u32 = 450;
type EarlySlot = Arc<std::sync::Mutex<Option<(u64, Option<String>)>>>;

/// 呼びかけの判定を記録に残す（原因究明用。ローカルのログだけ。文字は近いものだけ 40 文字まで）
fn wake_log(
    kind: &str,
    result: &str,
    text: &str,
    logprob: Option<f32>,
    dist: Option<usize>,
    stt_ms: i64,
    barged: bool,
) {
    let body: String = text.trim().chars().take(40).collect();
    let near = matches!(
        result,
        "一致" | "聞き違い" | "近いが不一致" | "割り込み却下"
    );
    let shown = if near || body.is_empty() {
        format!("文字=\"{body}\"")
    } else {
        format!("文字数={}", body.chars().count())
    };
    tracing::info!(
        "声の判定: 経路={kind} 結果={result} {shown} 距離={dist:?} 確からしさ={logprob:?} しきい値=距離<=1/近い<=2/割り込み>=-0.5/雑音>=-0.6 判定={stt_ms}ms 割り込み={barged}"
    );
}

/// 区切りを聞き取り、呼びかけなら応える。呼びかけでなければ文字ごと捨てる
async fn check_wake(app: AppHandle, st: Shared, pc: Arc<PcVoice>, speech: Vec<f32>, barged: bool) {
    let v = st.settings().voice;
    let wav = audio::wav_pcm16(&audio::to_i16(&speech), audio::STT_RATE);
    drop(speech);
    let t = Instant::now();
    altair_core::voice::wake::set_names(&v.wake_name, &v.wake_words);
    let Ok((text, _, logprob)) = st.voice().engines.transcribe_scored(wav, v.gpu).await else {
        return;
    };
    let stt_ms = t.elapsed().as_millis() as i64;
    let dist = altair_core::voice::wake::wake_distance(&text);
    // 呼び方を録音して覚えている間は、聞こえた言葉を覚えるだけ
    if st.voice().wake_learn_push(&text) {
        if barged {
            pc.player.resume();
        }
        return;
    }
    // 考えている・読み上げている途中なら割り込む。ただし自分の声を拾っただけなら無視する
    // 読み上げの途中で人の声と決めて止めたもの（2026-12-03）：言ったことをそのまま頼みにする（聞き取れなければ聞き直す）
    if barged {
        let said =
            altair_core::voice::wake::wake_split(&text).unwrap_or_else(|| text.trim().to_string());
        let empty = said.is_empty();
        let echo = !empty && altair_core::voice::wake::is_echo(&said, &st.voice().said());
        let noise = !empty && altair_core::voice::wake::is_noise(&said, "", logprob, false, false);
        if empty || noise || echo {
            let result = if empty {
                "空"
            } else if echo {
                "自分の声"
            } else {
                "物音"
            };
            wake_log("wake", result, &said, logprob, dist, stt_ms, true);
            // 物音か、自分の声を拾っただけ：続きを読む
            tracing::info!(
                "声: 途中の音は言葉ではなかったので、続きを読みます（{} 文字・確からしさ {:?}）",
                said.chars().count(),
                logprob
            );
            let going = pc.player.busy(0) || st.voice().busy();
            pc.player.resume();
            st.voice().state(
                if going { "speaking" } else { "idle" },
                st.voice().pc_conversation().as_deref(),
            );
            return;
        }
        wake_log("wake", "一致", &said, logprob, dist, stt_ms, true);
        tracing::info!(
            "声: 読み上げの途中で話しかけられたので止めました（{} 文字）",
            said.chars().count()
        );
        st.voice().interrupt();
        pc.player.stop();
        let req = TurnRequest {
            conversation_id: st.voice().pc_conversation(),
            origin: "pc".into(),
            model: None,
            wav: Vec::new(),
            end_wait_ms: i64::from(v.end_silence_ms) + stt_ms,
            heard: Some(said),
            follow: false,
            listen_started_ms: None,
        };
        run_turn(app, st, pc, Job::Turn(req)).await;
        return;
    }
    let barge = st.voice().busy() || pc.player.busy(0);
    if text.trim().is_empty()
        || barge && altair_core::voice::wake::is_echo(&text, &st.voice().said())
    {
        let result = if text.trim().is_empty() {
            "空"
        } else {
            "自分の声"
        };
        wake_log("wake", result, &text, logprob, dist, stt_ms, barge);
        return;
    }
    // 名前で始まれば呼びかけ。途中なら、名前がなくても割り込む（設定の bargeIn。2026-12-01 ユーザーの希望
    // 「切れて向こうが話し始めても、こっちが話しかけたら止めて聞いて」）
    // 名前なしの割り込みは、長い文か止める言葉で、自分の声でも聞き違いらしくもないものだけ（wake::barge_ok）
    let rest = match altair_core::voice::wake::wake_split(&text) {
        Some(r) if v.wake_word => r,
        _ if barge && v.barge_in => {
            if !altair_core::voice::wake::barge_ok(&text, &st.voice().said(), logprob) {
                wake_log(
                    "wake",
                    "割り込み却下",
                    &text,
                    logprob,
                    dist,
                    stt_ms,
                    barge,
                );
                tracing::info!(
                    "声: 途中の声を割り込みにしませんでした（{} 文字・確からしさ {:?}）",
                    text.chars().count(),
                    logprob
                );
                return;
            }
            text.trim().to_string()
        }
        _ => {
            if v.wake_word
                && let Some(head) = altair_core::voice::wake::near_wake(&text)
            {
                wake_log(
                    "wake",
                    "近いが不一致",
                    &head,
                    logprob,
                    dist,
                    stt_ms,
                    barge,
                );
                tracing::info!(
                    "声: 呼びかけに近い言葉を聞きましたが、認めませんでした（頭：{head}・確からしさ {logprob:?}）"
                );
            } else {
                wake_log("wake", "不一致", &text, logprob, dist, stt_ms, barge);
            }
            return;
        }
    };
    wake_log(
        "wake",
        "一致",
        if rest.is_empty() { &text } else { &rest },
        logprob,
        dist,
        stt_ms,
        barge,
    );
    tracing::info!(
        "声: 呼びかけを聞きました（続き {} 文字{}）",
        rest.chars().count(),
        if barge { "・割り込み" } else { "" }
    );
    // 画面の早見盤を波打たせる
    st.voice().emit(altair_core::voice::VoiceEvent::Wake);
    if barge {
        st.voice().interrupt();
        pc.player.stop();
    }
    if rest.is_empty() && barge {
        // 割り込んだときは「はい」を言わず、すぐ聞く
        toggle(&app, None);
    } else if rest.is_empty() {
        answer_name(&app, &st, &pc).await;
    } else {
        // 名前に続けて言ったことを、そのまま頼みとして受ける
        let req = TurnRequest {
            conversation_id: st.voice().pc_conversation(),
            origin: "pc".into(),
            model: None,
            wav: Vec::new(),
            end_wait_ms: i64::from(v.end_silence_ms.max(audio::WAKE_SILENCE_MS)) + stt_ms,
            heard: Some(rest),
            follow: false,
            listen_started_ms: None,
        };
        run_turn(app, st, pc, Job::Turn(req)).await;
    }
}

/// マイクは 1 つだけ開き、届いた音を受け取り手（呼びかけ待ちと録音）の全員に配る。
/// 2026-12-01：呼びかけ待ちがマイクを開いたまま録音がもう 1 つ開くと、WASAPI が 2 つ目の録り始めに切れ目の印を付け、
/// 「A buffer underrun or overrun occurred」が 2 日で 260 回ほど出ていた（1 つずつ開くと 0 回。重ねると開くたびに 1 回）
enum MicState {
    Closed,
    /// 開いている（速さ・チャンネル数）
    Open(u32, u16),
    /// 閉じている途中（閉じ終わるまで、次を開かない）
    Closing,
}

struct MicHub {
    state: MicState,
    subs: Vec<(u64, mpsc::Sender<Vec<f32>>)>,
    next: u64,
    /// マイクが外れた（受け取り手を切って、開き直してもらう）
    lost: bool,
}

static MIC: Mutex<MicHub> = Mutex::new(MicHub {
    state: MicState::Closed,
    subs: Vec::new(),
    next: 0,
    lost: false,
});

fn mic() -> std::sync::MutexGuard<'static, MicHub> {
    MIC.lock().unwrap_or_else(|e| e.into_inner())
}

/// 受け取りをやめる印。落とすと受け取り手から外れ、最後の 1 人ならマイクを閉じる
struct MicGuard(u64);

impl Drop for MicGuard {
    fn drop(&mut self) {
        mic().subs.retain(|(id, _)| *id != self.0);
    }
}

type Input = (MicGuard, u32, u16, mpsc::Receiver<Vec<f32>>);

/// 既定のマイクの音を受け取り始める（開いていなければ開く）。戻り値は受け取りの印・速さ・チャンネル数・届いた音
fn open_input() -> Result<Input, String> {
    let (tx, rx) = mpsc::channel::<Vec<f32>>();
    loop {
        let mut hub = mic();
        let (rate, channels) = match hub.state {
            MicState::Open(r, c) => (r, c),
            MicState::Closing => {
                drop(hub);
                std::thread::sleep(Duration::from_millis(20));
                continue;
            }
            MicState::Closed => {
                // 開くのはマイクの係のスレッド。開けたかを待つ間も鍵を持ち、ほかの受け取り手が二重に開かないようにする
                let (ready_tx, ready_rx) = mpsc::channel();
                std::thread::spawn(move || mic_thread(ready_tx));
                let (r, c) = ready_rx
                    .recv()
                    .map_err(|_| "マイクを開けません".to_string())??;
                hub.state = MicState::Open(r, c);
                hub.lost = false;
                (r, c)
            }
        };
        let id = hub.next;
        hub.next += 1;
        hub.subs.push((id, tx));
        return Ok((MicGuard(id), rate, channels, rx));
    }
}

/// マイクを開いて持ち、受け取り手がいなくなるか外れたら閉じる
fn mic_thread(ready: mpsc::Sender<Result<(u32, u16), String>>) {
    let opened = (|| -> Result<(cpal::Stream, u32, u16), String> {
        let host = cpal::default_host();
        let dev = host
            .default_input_device()
            .ok_or("マイクが見つかりません")?;
        let cfg = dev
            .default_input_config()
            .map_err(|e| format!("マイクの設定を読めません: {e}"))?;
        let (rate, channels) = (cfg.sample_rate(), cfg.channels());
        let stream = match cfg.sample_format() {
            cpal::SampleFormat::F32 => dev.build_input_stream::<f32, _, _>(
                cfg.config(),
                |d: &[f32], _| deliver(d.to_vec()),
                mic_error,
                None,
            ),
            cpal::SampleFormat::I16 => dev.build_input_stream::<i16, _, _>(
                cfg.config(),
                |d: &[i16], _| deliver(d.iter().map(|&s| f32::from(s) / 32768.0).collect()),
                mic_error,
                None,
            ),
            f => return Err(format!("このマイクの形（{f}）には対応していません")),
        }
        .map_err(|e| format!("マイクを開けません: {e}"))?;
        stream
            .play()
            .map_err(|e| format!("録音を始められません: {e}"))?;
        Ok((stream, rate, channels))
    })();
    let stream = match opened {
        Ok((s, r, c)) => {
            let _ = ready.send(Ok((r, c)));
            s
        }
        Err(e) => {
            let _ = ready.send(Err(e));
            return;
        }
    };
    loop {
        std::thread::sleep(Duration::from_millis(200));
        let mut hub = mic();
        if hub.subs.is_empty() || hub.lost {
            // 受け取り手を切ると、待っている側は「切れた」と分かって開き直す
            hub.subs.clear();
            hub.state = MicState::Closing;
            break;
        }
    }
    // 流れを閉じるのは鍵の外で（閉じる間に届いた音が鍵を待って止まらないように）
    drop(stream);
    mic().state = MicState::Closed;
}

/// 届いた音を受け取り手の全員に渡す（受け取らなくなった手は外す）
fn deliver(chunk: Vec<f32>) {
    let mut hub = mic();
    let n = hub.subs.len();
    if n == 0 {
        return;
    }
    let mut chunk = Some(chunk);
    let mut i = 0;
    hub.subs.retain(|(_, tx)| {
        i += 1;
        // 最後の手には写さずに渡す
        let c = if i == n {
            chunk.take().unwrap_or_default()
        } else {
            chunk.clone().unwrap_or_default()
        };
        tx.send(c).is_ok()
    });
}

/// マイクの流れのエラー。外れたら開き直してもらう。途切れは続けて出るので、1 分に 1 回、数をまとめて書く
fn mic_error(e: cpal::Error) {
    if matches!(
        e.kind(),
        cpal::ErrorKind::DeviceNotAvailable
            | cpal::ErrorKind::DeviceChanged
            | cpal::ErrorKind::StreamInvalidated
    ) {
        tracing::warn!("声: マイクが外れたか変わりました: {e}");
        mic().lost = true;
        return;
    }
    static COUNT: AtomicI64 = AtomicI64::new(0);
    static LAST_MS: AtomicI64 = AtomicI64::new(0);
    let n = COUNT.fetch_add(1, Ordering::Relaxed) + 1;
    let now = altair_core::now_ms();
    if now - LAST_MS.load(Ordering::Relaxed) >= 60_000 {
        LAST_MS.store(now, Ordering::Relaxed);
        COUNT.store(0, Ordering::Relaxed);
        tracing::warn!("声: 録音の途中で: {e}（この 1 分で {n} 回）");
    }
}

/// 既定のマイクで録り、話し終わりか区切りの旗まで待つ。戻り値は 16kHz・モノラルの声と、無音で区切ったか
/// 無音がこれだけ続いたら、話し終わりを待つ間に先に聞き取りを始める
const AHEAD_MS: u32 = 600;

fn capture(
    stop: &AtomicBool,
    end_ms: u32,
    start_wait_ms: u32,
    ahead: Option<&Shared>,
) -> Result<(Vec<f32>, bool), String> {
    let (stream, rate, channels, rx) = open_input()?;
    let mut ep = Endpointer::with(end_ms, start_wait_ms);
    // 間ごとに 1 回だけ先に聞き取る（話し続けたら次の間でまた）
    let mut ahead_done = false;
    let noise_suppress = ahead.is_none_or(|s| s.settings().voice.noise_suppress);
    let mut denoise = audio::Denoiser::default();
    let deadline = Instant::now()
        + Duration::from_millis(u64::from(audio::MAX_SPEECH_MS + start_wait_ms + 2_000));
    let by_silence = loop {
        if stop.load(Ordering::Relaxed) || Instant::now() > deadline {
            break false;
        }
        let chunk = match rx.recv_timeout(Duration::from_millis(100)) {
            Ok(c) => c,
            Err(mpsc::RecvTimeoutError::Timeout) => continue,
            // マイクが外れた（mic_thread が受け取り手を切った）
            Err(mpsc::RecvTimeoutError::Disconnected) => {
                return Err("録音の途中でマイクが外れました".into());
            }
        };
        let mono = audio::resample(&audio::downmix(&chunk, channels), rate, audio::STT_RATE);
        let mono = if noise_suppress {
            denoise.push(&mono).0
        } else {
            mono
        };
        match ep.push(&mono) {
            Endpoint::Listening => {}
            Endpoint::Done => break true,
            Endpoint::TooLong => break false,
            Endpoint::NoSpeech => return Ok((Vec::new(), false)),
        }
        let silence = ep.silence_ms();
        if silence < AHEAD_MS {
            ahead_done = false;
        } else if !ahead_done
            && end_ms > AHEAD_MS + 200
            && let Some(st) = ahead
        {
            // ここで区切れば同じ声になるので、先に聞き取っておく（engines.rs の transcribe_ahead）
            ahead_done = true;
            let wav = audio::wav_pcm16(&audio::to_i16(&ep.speech_so_far()), audio::STT_RATE);
            if let Ok(wav) = altair_core::voice::flow::normalize(&wav) {
                let (st, gpu) = (st.clone(), st.settings().voice.gpu);
                tauri::async_runtime::spawn(async move {
                    st.voice().engines.transcribe_ahead(wav, gpu).await
                });
            }
        }
    };
    drop(stream);
    Ok((ep.take_speech(), by_silence))
}

/// 声を流し、右下のキャラクターの口の動き（40 ms ごとの声の大きさ）を画面に知らせる
fn speak(st: &Shared, pc: &PcVoice, wav: Vec<u8>) {
    const STEP_MS: u32 = 40;
    let levels = audio::mouth_levels(&wav, STEP_MS);
    let at_ms = pc.player.play(wav);
    st.voice().emit(altair_core::voice::VoiceEvent::Mouth {
        speaker: st.settings().voice.speaker,
        at_ms,
        step_ms: STEP_MS,
        levels,
    });
}

enum Cmd {
    Play(Vec<u8>),
    Stop,
}

/// 一時停止の印（スピーカーへ流すところが見る。止めている間は無音を流し、残りは取っておく）
type Paused = Arc<AtomicBool>;

/// 声を順に流す（既定のスピーカー）。流すものがなくなって 3 秒たったら、出力を閉じる
struct Player {
    tx: mpsc::Sender<Cmd>,
    /// 流し終わる見込みの時刻（UNIX ミリ秒）。呼びかけを待つのを、その間休む
    busy_until: Arc<AtomicI64>,
    /// 止めた回数（止める前のやりとりの声を流さないため）
    epoch: AtomicI64,
    /// 一時停止（話し始めたらすぐ止め、スピーカーの声だったら戻す。2026-12-03）と、止めた時刻
    paused: Paused,
    paused_at: AtomicI64,
}

impl Default for Player {
    fn default() -> Self {
        let (tx, rx) = mpsc::channel::<Cmd>();
        let busy_until = Arc::new(AtomicI64::new(0));
        let paused: Paused = Arc::default();
        let p = paused.clone();
        std::thread::spawn(move || play_loop(rx, p));
        Self {
            tx,
            busy_until,
            epoch: AtomicI64::new(0),
            paused,
            paused_at: AtomicI64::new(0),
        }
    }
}

impl Player {
    /// 流す。戻り値は流れ始める見込みの時刻（UNIX ミリ秒）
    fn play(&self, wav: Vec<u8>) -> i64 {
        // 流し終わる時刻を先に延ばしておく（届いてから流れ始めるまでの間も休むため）
        let now = altair_core::now_ms();
        let from = self.busy_until.load(Ordering::Relaxed).max(now);
        if let Some(p) = audio::read_wav(&wav) {
            self.busy_until
                .store(from + p.duration_ms() as i64, Ordering::Relaxed);
        }
        let _ = self.tx.send(Cmd::Play(wav));
        from
    }

    fn epoch(&self) -> i64 {
        self.epoch.load(Ordering::SeqCst)
    }

    fn stop(&self) {
        self.epoch.fetch_add(1, Ordering::SeqCst);
        self.busy_until.store(0, Ordering::Relaxed);
        self.paused.store(false, Ordering::SeqCst);
        let _ = self.tx.send(Cmd::Stop);
    }

    /// 一時停止する（残りは取っておく）
    fn pause(&self) {
        if !self.paused.swap(true, Ordering::SeqCst) {
            self.paused_at
                .store(altair_core::now_ms(), Ordering::Relaxed);
        }
    }

    /// 一時停止を戻す（止めていた分だけ、流し終わる見込みを延ばす）
    fn resume(&self) {
        if self.paused.swap(false, Ordering::SeqCst) {
            let held = altair_core::now_ms() - self.paused_at.load(Ordering::Relaxed);
            self.busy_until.fetch_add(held.max(0), Ordering::Relaxed);
        }
    }

    /// 流している最中か（margin_ms は流し終わってからも休む長さ）。一時停止している間も流している最中とみなす
    fn busy(&self, margin_ms: i64) -> bool {
        self.paused.load(Ordering::SeqCst)
            || altair_core::now_ms() < self.busy_until.load(Ordering::Relaxed) + margin_ms
    }

    /// スピーカーから声が出ている最中か（一時停止している間は出ていない）
    fn sounding(&self) -> bool {
        !self.paused.load(Ordering::SeqCst)
            && altair_core::now_ms() < self.busy_until.load(Ordering::Relaxed)
    }
}

type Queue = Arc<Mutex<VecDeque<f32>>>;

fn play_loop(rx: mpsc::Receiver<Cmd>, paused: Paused) {
    let queue: Queue = Arc::default();
    let mut out: Option<(cpal::Stream, u32)> = None;
    let mut empty_since: Option<Instant> = None;
    loop {
        match rx.recv_timeout(Duration::from_millis(250)) {
            Ok(Cmd::Play(wav)) => {
                let Some(pcm) = audio::read_wav(&wav) else {
                    continue;
                };
                if out.is_none() {
                    match open_output(queue.clone(), paused.clone()) {
                        Ok(o) => out = Some(o),
                        Err(e) => {
                            tracing::warn!("声: スピーカーを開けません: {e}");
                            continue;
                        }
                    }
                }
                let rate = out.as_ref().map(|o| o.1).unwrap_or(pcm.rate);
                let f: Vec<f32> = pcm
                    .samples
                    .iter()
                    .map(|&s| f32::from(s) / 32768.0)
                    .collect();
                let mono = audio::downmix(&f, pcm.channels);
                queue
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .extend(audio::resample(&mono, pcm.rate, rate));
                empty_since = None;
            }
            Ok(Cmd::Stop) => queue.lock().unwrap_or_else(|e| e.into_inner()).clear(),
            Err(mpsc::RecvTimeoutError::Timeout) => {}
            Err(mpsc::RecvTimeoutError::Disconnected) => return,
        }
        if out.is_some() && queue.lock().unwrap_or_else(|e| e.into_inner()).is_empty() {
            let since = *empty_since.get_or_insert_with(Instant::now);
            if since.elapsed() > Duration::from_secs(3) {
                out = None;
                empty_since = None;
            }
        }
    }
}

/// 既定のスピーカーを開く。戻り値は出力と、その速さ（モノラルの声を全チャンネルに同じに流す）
fn open_output(queue: Queue, paused: Paused) -> Result<(cpal::Stream, u32), String> {
    let host = cpal::default_host();
    let dev = host
        .default_output_device()
        .ok_or("スピーカーが見つかりません")?;
    let cfg = dev.default_output_config().map_err(|e| e.to_string())?;
    let (rate, ch) = (cfg.sample_rate(), usize::from(cfg.channels().max(1)));
    let err = |e: cpal::Error| tracing::warn!("声: 再生の途中で: {e}");
    let paused2 = paused.clone();
    let stream = match cfg.sample_format() {
        cpal::SampleFormat::F32 => dev.build_output_stream::<f32, _, _>(
            cfg.config(),
            move |d: &mut [f32], _| {
                if paused.load(Ordering::Relaxed) {
                    d.fill(0.0);
                    return;
                }
                let mut q = queue.lock().unwrap_or_else(|e| e.into_inner());
                for frame in d.chunks_mut(ch) {
                    let s = q.pop_front().unwrap_or(0.0);
                    frame.fill(s);
                }
            },
            err,
            None,
        ),
        cpal::SampleFormat::I16 => dev.build_output_stream::<i16, _, _>(
            cfg.config(),
            move |d: &mut [i16], _| {
                if paused2.load(Ordering::Relaxed) {
                    d.fill(0);
                    return;
                }
                let mut q = queue.lock().unwrap_or_else(|e| e.into_inner());
                for frame in d.chunks_mut(ch) {
                    let s = q.pop_front().unwrap_or(0.0);
                    frame.fill((s.clamp(-1.0, 1.0) * 32767.0) as i16);
                }
            },
            err,
            None,
        ),
        f => return Err(format!("このスピーカーの形（{f}）には対応していません")),
    }
    .map_err(|e| e.to_string())?;
    stream.play().map_err(|e| e.to_string())?;
    Ok((stream, rate))
}

/// 呼びかけを待つときの区切り方（「アルタイル、」のあとの間で切らないよう、話し終わりの待ちより長め）
fn wake_ep(st: &Shared) -> Endpointer {
    Endpointer::with(
        st.settings()
            .voice
            .end_silence_ms
            .max(audio::WAKE_SILENCE_MS),
        audio::START_WAIT_MS,
    )
    .strict()
}
