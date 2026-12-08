//! 文字の会話（仕様書 5・10 章）。OpenCode を通さず、モデルへの中継に直接頼む（速さのため）。
//! 中継を通すので、鍵の付け替え・月の上限・支出の記録（会話の ID 付き）は作業と同じに効く。
//! リポジトリの中身は、モデルが道具（work::assist の repo_read など）で読んだときだけ送る。読めるのは送り先が「制限なし」の
//! リポジトリと KsanHub の clone だけ（仕事のコードを外部の AI に送らない決まりのため。2026-12-02）。

use crate::db::Message;
use crate::opencode::config::DEFAULT_MODEL;

/// 画面の「無料（自動）」が送るモデルの名前
pub const FREE_ONLY: &str = "free";
use crate::relay::CONVERSATION_HEADER;
use crate::server::{AppState, Shared};
use futures_util::StreamExt;
use serde_json::{Value, json};
use std::time::Duration;
use tokio::sync::mpsc;

/// 返事を作るときに前の会話をいくつまで送るか（多いほど高くなる）
const HISTORY: usize = 20;
/// 1 回に送れる文字の長さ
pub const TEXT_MAX: usize = 8_000;
/// 1 つの返事のために道具（検索・ファイルを読む・作業）を使わせる回数（そのあと 1 回、道具なしで答えさせる）。
/// ファイルを探して読むのに数回かかるので 2 から増やした（2026-12-02）
const SEARCH_ROUNDS: usize = 6;
/// リサーチ（2026-12-03 ユーザーの希望）：検索させる回の数と、検索の合計の上限（Tavily の回数を使いすぎないように）
const RESEARCH_ROUNDS: usize = 6;
/// ふだんの会話で 1 つの返事に検索させる上限（道具の回を増やしても、Tavily の回数は前と同じくらいに抑える）
const CHAT_SEARCHES: usize = 3;
const RESEARCH_SEARCHES: usize = 10;

/// リサーチのときに足す指示
const RESEARCH_SYSTEM: &str = "これはリサーチの頼みです。1 回調べて答えるのではなく、次の手順で調べて報告書にします。\n\
1. まず、頼みを 3〜6 個の観点（調べる問い）に分けます。\n\
2. 観点ごとに web_search を呼びます。1 回の返事で、言葉を変えた検索をいくつか同時に呼んで構いません（合計 5〜10 回。同じ言葉で繰り返さない。\
日本語で足りなければ英語でも調べます）。\n\
3. 結果が食い違う・古い・足りないときは、そこをもう一度調べます。\n\
4. 調べ終えたら、報告書を Markdown の文書のアーティファクト（kind=\"markdown\"）で書きます。中身は：最初に結論（3〜5 行）、観点ごとの見出しと説明、\
見比べるものがあれば表、分からなかったこと・確かでないこと。根拠にした検索の結果の番号（no）を、文の後ろに [1] [3] のように付けます（番号は検索の結果の no をそのまま使う）。\n\
5. アーティファクトのあとに、結論を 2〜3 文で言います。\n\
検索の結果にないことは書きません。調べている途中の長い説明は要りません（「〜を調べます」と短く言うだけ）。";

const SYSTEM: &str = "あなたは Altair です。持ち主の自宅の PC で動く、開発を手伝うアシスタントです。\n\
- 日本語で、短く答えます（ふつうは 2〜4 文。手順やコードを求められたときだけ長くします）。\n\
- 分からないことは分からないと言い、確かめていないことを確かめたように言いません。\n\
- 天気・ニュース・値段など新しい情報や、知らないことを聞かれたら、道具 web_search があれば使って調べてから答えます。\n\
- 前の返事に「[web_search で調べた結果をもとにした返事]」とあれば、それは実際に調べて答えたものです。調べていないと言ったり、取り消したりしません。\n\
- 物（製品・場所・料理など）を挙げて見比べる頼みや「写真を見せて」と言われたら、web_search で調べます。見つかった画像は画面に写真として出ます（画像は貼れないと言いません）。\n\
- 持ち主についての記憶は、指示に添えたもの以外にもあります。関係しそうなことを聞かれて添えた記憶で足りないときや、「覚えていない」と言う前に、道具 memory_search があれば使って探します。";

/// 履歴に入れる文。検索して答えた返事には、調べたことを書き添える（2026-12-01：検索して答えた次の返事で、
/// モデルが道具を使ったことを覚えておらず「検索して確かめたものではない」と取り消した）
fn history_text(role: &str, text: &str) -> String {
    if role == "assistant" && text.contains(crate::search::SOURCES_HEAD) {
        format!("[web_search で調べた結果をもとにした返事]\n{text}")
    } else {
        text.to_string()
    }
}

/// 画像を付けたひとことを、モデルに渡す形（文と image_url の並び）にする。`left` 枚を超えた分と、なくなった画像は名前だけ
fn image_content(store: &crate::db::Store, text: &str, left: &mut usize) -> Value {
    use base64::Engine as _;
    let mut out: Vec<Value> = Vec::new();
    let mut said = String::new();
    // 後ろの画像ほど新しいので、このひとことの中では後ろから数える
    let parts = crate::upload::parts(text);
    let images = parts.iter().filter(|p| p.1.is_some()).count();
    let mut skip = images.saturating_sub(*left);
    for (t, img) in parts {
        match img {
            None => said.push_str(&t),
            Some((id, name)) => {
                let got = if skip > 0 {
                    None
                } else {
                    store.upload(&id).ok().flatten()
                };
                skip = skip.saturating_sub(1);
                match got {
                    Some(u) => {
                        *left = left.saturating_sub(1);
                        if !said.trim().is_empty() {
                            out.push(json!({ "type": "text", "text": said.trim() }));
                        }
                        said.clear();
                        let b64 = base64::engine::general_purpose::STANDARD.encode(&u.data);
                        out.push(json!({ "type": "image_url", "image_url": { "url": format!("data:{};base64,{b64}", u.mime) } }));
                    }
                    None => said.push_str(&format!("［画像：{name}］")),
                }
            }
        }
    }
    if !said.trim().is_empty() {
        out.push(json!({ "type": "text", "text": said.trim() }));
    }
    // 画像を 1 枚も渡さないなら、ふつうの文にする
    if out.iter().all(|p| p["type"] == "text") {
        return Value::String(
            out.iter()
                .filter_map(|p| p["text"].as_str())
                .collect::<Vec<_>>()
                .join("\n"),
        );
    }
    Value::Array(out)
}

/// 中継への道（窓の側が中継を始めてから入れる）。合言葉を持つので Debug は付けない
#[derive(Clone)]
pub struct ChatLink {
    /// `http://127.0.0.1:<中継の番号>`
    pub base: String,
    pub token: String,
}

/// 返事を作る途中で画面に送るもの
#[derive(Debug, Clone, PartialEq)]
pub enum Event {
    /// 返事の続き
    Delta(String),
    /// Web を検索している（検索の言葉）
    Searching(String),
    /// モデルが返事を書く前に考えている（推論の途中。1 回の頼みにつき 1 度だけ送る）
    Thinking,
    /// 道具の実行の前に、持ち主の確認を待っている（2026-12-04）
    Confirm {
        id: String,
        tool: String,
        summary: String,
    },
    /// 道具 ask：選択肢つきで持ち主に聞き、答えを待っている（T1。2026-12-06）
    Ask {
        id: String,
        question: String,
        options: Vec<String>,
    },
}

/// 返事の最初の言葉がこれより遅いと「時間がかかってる」と伝える（声は読み上げ、文字は画面に出す。2026-12-02 ユーザーの希望）
pub const SLOW_AFTER: std::time::Duration = std::time::Duration::from_secs(6);
/// 遅いときに言う言葉
pub const SLOW_LINE: &str = "ごめんね、時間がかかってるよ。";

/// 出力の上限で止まったのに、本文がないときの文（2026-12-02：出力の上限を 8,192 にしたら、DeepSeek が考える部分で
/// 上限を使い切り、本文が空になった。上限は付けないことにした）
pub const CUT_EMPTY: &str = "考える量がモデルの上限に達して、返事を書く前に止まりました。頼みを小さく分けて、もう一度送ってください";
/// 「止める」で止めたときの文（2026-12-02）
pub const STOPPED_EMPTY: &str = "（返事を書く前に止めました）";
pub const STOPPED_NOTE: &str = "（ここで止めました）";
/// 出力の上限で、本文の途中で止まったときに足す文
pub const CUT_NOTE: &str = "（返事が長くなりすぎて、ここで止まりました）";

/// 会話にひとこと足して返事を作り、両方を記録する。返事の途中は `tx` に流す（画面が切れても最後まで作って残す）。
/// 戻り値は記録した返事（失敗したときは status が error で、text が理由）。
pub async fn reply(
    app: &Shared,
    conversation_id: &str,
    model: Option<&str>,
    tx: mpsc::Sender<Event>,
) -> crate::Result<Message> {
    reply_with(app, conversation_id, model, None, tx).await
}

/// [`reply`] に、決まりの指示のあとに足す指示（声の会話の決まりなど）を付けて頼む
pub async fn reply_with(
    app: &Shared,
    conversation_id: &str,
    model: Option<&str>,
    extra_system: Option<&str>,
    tx: mpsc::Sender<Event>,
) -> crate::Result<Message> {
    reply_full(app, conversation_id, model, extra_system, false, tx).await
}

/// リサーチ：何度も調べて、出典の番号を付けた報告書（文書のアーティファクト）にする
pub async fn reply_research(
    app: &Shared,
    conversation_id: &str,
    model: Option<&str>,
    tx: mpsc::Sender<Event>,
) -> crate::Result<Message> {
    reply_full(app, conversation_id, model, Some(RESEARCH_SYSTEM), true, tx).await
}

async fn reply_full(
    app: &Shared,
    conversation_id: &str,
    model: Option<&str>,
    extra_system: Option<&str>,
    research: bool,
    tx: mpsc::Sender<Event>,
) -> crate::Result<Message> {
    // 持ち主がモデルを選ばなかった会話（声など）は Model Router が決める（外へ出さない会話ならローカルのモデル。2026-12-04）
    // 使えるモデルがないときの断り（返事の代わりに残す。外のモデルにも送らない）
    let mut refuse: Option<String> = None;
    // 「無料（自動）」：0 円のモデル（無料枠のクラウド・ローカル）だけから選ぶ。有料は持ち主が「有料のモデルで答え直す」を押したときだけ
    // （2026-12-08 持ち主「会話は基本は無料プランを使うようにし、エスカレーションするボタンを押したときのみ有料を使って」）
    let free_only = model.map(str::trim) == Some(FREE_ONLY);
    let model = model.filter(|m| m.trim() != FREE_ONLY);
    let mut model = match model.map(str::trim).filter(|m| !m.is_empty()) {
        Some(m) => m.to_string(),
        None => {
            // ローカルのモデルで話していた会話の続き（声など）は、履歴を外へ出さないようローカルのモデルだけから選ぶ
            let used_local = app
                .store
                .messages(conversation_id)?
                .iter()
                .rev()
                .filter_map(|m| m.model.clone())
                .find(|m| m.starts_with("local/"));
            let local_only =
                used_local.is_some() || crate::memory::local_only(app, conversation_id);
            let d = crate::ai::route(
                app,
                crate::ai::router::Kind::Chat,
                local_only,
                used_local.as_deref(),
                crate::ai::personal_chat(app, conversation_id),
            );
            crate::ai::record(app, &d, None, Some(conversation_id));
            let chosen = if free_only {
                d.candidates
                    .iter()
                    .find(|c| c.ok && crate::pricing::free_by_rule(&c.model))
                    .map(|c| c.model.clone())
            } else {
                d.chosen.clone()
            };
            match chosen {
                Some(m) => m,
                None => {
                    let why = d
                        .candidates
                        .iter()
                        .map(|c| format!("{}：{}", c.model, c.why))
                        .collect::<Vec<_>>()
                        .join("／");
                    refuse = Some(if free_only {
                        format!("いま使える無料のモデルがありません。返事の下の「有料のモデルで答え直す」を押すと、DeepSeek で答えます（{why}）")
                    } else if local_only {
                        // 外へ出さない会話で使えるローカルのモデルがなければ、外のモデルには送らずに断る
                        format!(
                            "この会話はローカルのモデルで話している（または外へ出さない設定な）ので外へは送りませんが、使えるローカルのモデルがありません。設定の「モデル」で Ollama を確かめてください（{why}）"
                        )
                    } else {
                        // ふだんのモデルが残高切れ・今月の上限などで、代わりもない
                        format!("いま使えるモデルがありません（{why}）")
                    });
                    used_local.unwrap_or_else(|| DEFAULT_MODEL.to_string())
                }
            }
        }
    };
    let history = app.store.messages(conversation_id)?;
    // 渡す範囲に画像があれば、画像を読めるモデルに頼む（DeepSeek は読めない。2026-12-03）。
    // ローカルのモデルで話しているときは、画像を外のモデル（Kimi）へ回さない（外へ出さない。2026-12-04）
    let start = history.len().saturating_sub(HISTORY);
    let has_image = history[start..]
        .iter()
        .any(|m| m.role == "user" && m.text.contains("<image id=\""));
    let local_without_vision = has_image
        && model.starts_with("local/")
        && crate::ai::models(app)
            .get(&model)
            .is_none_or(|m| m.vision.value != Some(true));
    if refuse.is_none()
        && has_image
        && !model.starts_with("moonshotai/")
        && !model.starts_with("local/")
    {
        model = crate::upload::VISION_MODEL.to_string();
    }
    let model = model;
    let fail = |text: &str| {
        app.store.add_message(
            conversation_id,
            "assistant",
            text,
            Some(&model),
            None,
            "error",
        )
    };
    let last_user = history
        .iter()
        .rev()
        .find(|m| m.role == "user")
        .map(|m| m.text.clone())
        .unwrap_or_default();
    // 「覚えて」「忘れて」はモデルに頼まずに、その場で覚える・消す（MEM-02）
    if let Some(cmd) = crate::memory::command_of(&last_user) {
        let (said, learned) = match cmd {
            crate::memory::Command::Remember(body) => {
                crate::memory::remember_now(app, conversation_id, &body)?
            }
            crate::memory::Command::Forget(body) => (crate::memory::forget_now(app, &body)?, None),
        };
        let _ = tx.send(Event::Delta(said.clone())).await;
        let msg = app
            .store
            .add_message(conversation_id, "assistant", &said, None, None, "ok")?;
        if let Some(m) = learned {
            app.store.set_memory_message(m.id, msg.id)?;
        }
        return Ok(msg);
    }
    // 固定した記憶と、関係しそうな記憶を添える（MEM-03。送り先が「ローカルだけ」の会話では添えない）
    // 入力を学習に使うモデル（無料枠のクラウド）には記憶を添えない（T2）
    let mut used =
        if crate::memory::local_only(app, conversation_id) || crate::ai::trains(app, &model) {
            Vec::new()
        } else {
            crate::memory::related(app, &last_user)
        };
    let Some((provider, model_id)) = model.split_once('/') else {
        return fail("モデルの名前は「プロバイダー/モデル」の形で選んでください");
    };
    if let Some(r) = refuse {
        return fail(&r);
    }
    if local_without_vision {
        return fail(
            "このローカルのモデルは画像を読めません（画像を外のモデルへは送りません）。画像を読めるローカルのモデルを準備するか、画像を外して話しかけてください",
        );
    }
    let Some(link) = app.chat_link() else {
        return fail("モデルへの中継が動いていないので返事を作れません");
    };
    let mut system = match extra_system {
        Some(x) => format!(
            "{SYSTEM}\n{}\n{}\n{x}",
            crate::artifact::SYSTEM,
            now_line(crate::now_ms())
        ),
        None => format!(
            "{SYSTEM}\n{}\n{}",
            crate::artifact::SYSTEM,
            now_line(crate::now_ms())
        ),
    };
    if !research {
        system.push('\n');
        system.push_str(crate::work::assist::SYSTEM_LINE);
        system.push('\n');
        system.push_str(crate::apps::SYSTEM_LINE);
        system.push('\n');
        // 好みや条件を文の箇条書きで聞き返し、選択肢が出なかった（2026-12-08。おすすめのキーボード）
        system.push_str("- 持ち主に好みや条件を聞き返すときは、文で箇条書きにせず、必ず ask の道具で 1 問ずつ選択肢（2〜4 個）をつけて聞きます。いちばん答えが変わる点を 1 つだけ聞き、残りは決めつけずに幅を持たせて答えます。
");
        // 確認つきの道具を、モデルが文で「しますか？」と聞き返して呼ばないことがあった（2026-12-07。Kurashi の体重）
        system.push_str("- 確認が要る道具（記録する・開く・覚える・スクリプトなど）は、頼まれたら文で「しますか？」と聞き返さず、すぐ道具を呼びます。実行してよいかの確認は Altair が画面と声で出します。道具を呼んで結果が返る前に「記録しました」「受け付けました」「ボタンを押してください」とは言いません（呼んでいないなら、何もしていないと正直に言う）。");
    }
    if let Some(block) = crate::memory::system_block(&used) {
        system.push('\n');
        system.push_str(&block);
    }
    let mut messages = vec![json!({ "role": "system", "content": system })];
    // 画像は新しいものから数枚だけ中身ごと渡し、古いものは名前だけにする
    let mut images_left = crate::upload::IMAGES_SENT;
    // アーティファクトは、同じものなら履歴のいちばん後ろの版だけを中身ごと渡すので、後ろから作る
    let mut seen = std::collections::HashSet::new();
    let mut past = Vec::new();
    for m in history[start..].iter().rev() {
        // 作業の知らせとそれへの「はい・いいえ」は渡さない（雑談の返事が知らせに引きずられて混乱した。2026-12-01）
        if m.status == "error" || m.status == "notice" {
            continue;
        }
        if m.role == "user" && m.text.contains("<image id=\"") {
            past.push(json!({ "role": "user", "content": image_content(&app.store, &m.text, &mut images_left) }));
            continue;
        }
        let text = crate::artifact::expand_for_model(
            &app.store,
            &history_text(&m.role, &m.text),
            &mut seen,
        );
        past.push(json!({ "role": m.role, "content": text }));
    }
    messages.extend(past.into_iter().rev());
    // Web 検索の鍵があるときだけ、道具をモデルに見せる
    let keys = app.keys();
    let search_key = tokio::task::spawn_blocking(move || {
        keys.read(&crate::keys::target(crate::search::KEY_NAME))
    })
    .await
    .ok()
    .flatten();
    let search_base = app.search_base();
    if research && search_key.is_none() {
        return fail(
            "リサーチには Web 検索（Tavily）の鍵が要ります。設定の鍵の置き場で入れてください",
        );
    }
    let rounds = if research {
        RESEARCH_ROUNDS
    } else {
        SEARCH_ROUNDS
    };
    // 道具は 1 か所（tools）で決める。外へ出さない会話・ローカルのモデル・能力・設定の「使わない」で絞る（2026-12-04）
    let local_chat = crate::memory::local_only(app, conversation_id);
    let local_model = model.starts_with("local/");
    if research && (local_model || local_chat) {
        return fail(
            "リサーチは外の Web 検索を使うので、この PC のモデルの会話・外へ出さない会話ではできません",
        );
    }
    // 直近の持ち主の言葉から、渡す道具のキットを決める（基本は渡す。外れたら use_kit で足せる。2026-12-07）
    let hint: String = history
        .iter()
        .rev()
        .filter(|m| m.role == "user")
        .take(4)
        .map(|m| m.text.as_str())
        .collect::<Vec<_>>()
        .join("
");
    let kits = crate::toolkit::guess(&hint);
    let mut tools = crate::tools::specs(
        app,
        conversation_id,
        research,
        &model,
        search_key.is_some(),
        (!research).then_some(kits.as_slice()),
    );
    let mut searches = 0usize;
    let started = crate::now_ms();
    let client = reqwest::Client::builder()
        .no_proxy()
        .connect_timeout(Duration::from_secs(5))
        .read_timeout(Duration::from_secs(300))
        .build();
    let Ok(client) = client else {
        return fail("中継につなぐ準備ができませんでした");
    };

    let mut text = String::new();
    let mut hits: Vec<crate::search::Hit> = Vec::new();
    let mut images: Vec<String> = Vec::new();
    let mut broken = false;
    let mut cut = false;
    // 「止める」（2026-12-02）。前の返事で残った頼みは消してから始める
    let mut stopped = false;
    app.chat_stop_requested(conversation_id, false);
    for round in 0..=rounds {
        let mut body = json!({ "model": model_id, "stream": true, "stream_options": { "include_usage": true }, "messages": messages });
        if !tools.is_empty() {
            body["tools"] = Value::Array(tools.clone());
            // 最後の回は検索させず、ここまでの結果で答えさせる
            if round == rounds || searches >= RESEARCH_SEARCHES {
                body["tool_choice"] = json!("none");
            }
        }
        let resp = client
            .post(format!("{}/{provider}/chat/completions", link.base))
            .bearer_auth(&link.token)
            .header(CONVERSATION_HEADER, conversation_id)
            .header(reqwest::header::CONTENT_TYPE, "application/json")
            .body(body.to_string())
            .send()
            .await;
        let resp = match resp {
            Ok(r) => r,
            Err(e) => {
                tracing::warn!("会話: 中継につながりません: {e}");
                return fail("モデルへの中継につながりませんでした");
            }
        };
        if !resp.status().is_success() {
            let status = resp.status().as_u16();
            let body = resp.bytes().await.unwrap_or_default();
            return fail(&refusal_text(status, &body));
        }

        let mut said = String::new();
        let mut thought = String::new();
        let mut calls = ToolCalls::default();
        let mut pending = Vec::<u8>::new();
        let mut stream = resp.bytes_stream();
        let mut told_thinking = false;
        while let Some(chunk) = stream.next().await {
            let Ok(chunk) = chunk else {
                broken = true;
                break;
            };
            if app.chat_stop_requested(conversation_id, true) {
                stopped = true;
                break;
            }
            pending.extend_from_slice(&chunk);
            while let Some(pos) = pending.iter().position(|&b| b == b'\n') {
                let line: Vec<u8> = pending.drain(..=pos).collect();
                let line = String::from_utf8_lossy(&line);
                calls.push_line(&line);
                if finish_of(&line).as_deref() == Some("length") {
                    cut = true;
                }
                if let Some(r) = reasoning_of(&line) {
                    thought.push_str(&r);
                    if !told_thinking {
                        told_thinking = true;
                        let _ = tx.send(Event::Thinking).await;
                    }
                }
                if let Some(delta) = delta_of(&line) {
                    said.push_str(&delta);
                    // 画面が切れていても、返事は最後まで作って残す
                    let _ = tx.send(Event::Delta(delta)).await;
                }
            }
        }
        text.push_str(&said);
        if broken || stopped || calls.is_empty() || tools.is_empty() {
            break;
        }
        // 道具の呼び出し：検索して、結果を渡してもう一度頼む
        let list = calls.finish();
        let mut asked = json!({
            "role": "assistant",
            "content": if said.is_empty() { Value::Null } else { Value::String(said.clone()) },
            "tool_calls": list.iter().map(|c| json!({ "id": c.id, "type": "function", "function": { "name": c.name, "arguments": c.arguments } })).collect::<Vec<_>>(),
        });
        // 考えるモードで道具を呼んだ回は、考えた文も返す（返さないと次の頼みが 400 になる）
        if !thought.is_empty() {
            asked["reasoning_content"] = Value::String(thought);
        }
        messages.push(asked);
        for c in list.iter() {
            let tool_started = crate::now_ms();
            // キットを足す：次の回から、そのキットの道具も渡す
            if c.name == crate::toolkit::USE_KIT {
                let kit = serde_json::from_str::<Value>(&c.arguments).ok().and_then(|v| v["kit"].as_str().map(str::to_string)).unwrap_or_default();
                let more = crate::tools::kit_specs(app, conversation_id, &model, search_key.is_some(), &kit);
                let added = more.len();
                for s in more {
                    if !tools.contains(&s) {
                        tools.push(s);
                    }
                }
                tracing::info!("会話: 道具のキット {kit} を足しました（{added} 個）");
                let out = if added > 0 { json!({ "ok": true, "kit": kit, "note": "このキットの道具を使えるようにしました。続けて使ってください" }) } else { json!({ "error": "そのキットの道具はこの会話では使えません" }) };
                messages.push(json!({ "role": "tool", "tool_call_id": c.id, "content": out.to_string() }));
                continue;
            }
            let result = match (c.name.as_str(), crate::search::query_of(&c.arguments)) {
                (crate::search::TOOL, Some(q)) => {
                    let _ = tx.send(Event::Searching(q.clone())).await;
                    tracing::info!("会話: Web を検索する（{} 文字）", q.chars().count());
                    searches += 1;
                    let cap = if research {
                        RESEARCH_SEARCHES
                    } else {
                        CHAT_SEARCHES
                    };
                    if searches > cap {
                        let why = if research {
                            "検索の回数の上限です。ここまでの結果で報告書を書いてください"
                        } else {
                            "検索の回数の上限です。ここまでの結果で答えてください"
                        };
                        let elapsed = (crate::now_ms() - tool_started).max(0);
                        let _ = app.store.record_tool_event(
                            conversation_id,
                            &c.name,
                            tool_started,
                            elapsed,
                            0,
                            false,
                        );
                        messages.push(json!({ "role": "tool", "tool_call_id": c.id, "content": json!({ "error": why }).to_string() }));
                        continue;
                    }
                    match crate::search::search(
                        &search_base,
                        search_key.as_deref().unwrap_or_default(),
                        &q,
                        research,
                    )
                    .await
                    {
                        Ok(found) => {
                            hits.extend(found.hits.iter().cloned());
                            // 画像の通し番号は 1 から（この返事の中の検索をまたいで）
                            let first = images.len() + 1;
                            images.extend(found.images.iter().cloned());
                            if research {
                                // 出典の番号は、見つけた順（同じ URL は同じ番号）。返事の下の出典の並びと同じ
                                let mut order: Vec<&str> = Vec::new();
                                for h in &hits {
                                    if !order.contains(&h.url.as_str()) {
                                        order.push(&h.url);
                                    }
                                }
                                crate::search::tool_result_numbered(&found, |u| {
                                    order.iter().position(|x| *x == u).map_or(0, |i| i + 1)
                                })
                            } else {
                                crate::search::tool_result(&found, first)
                            }
                        }
                        Err(e) => json!({ "error": e }).to_string(),
                    }
                }
                (crate::memory::TOOL, _) => {
                    let (result, found) = crate::memory::tool_run(app, &c.arguments);
                    for m in found {
                        if !used.iter().any(|u| u.id == m.id) {
                            used.push(m);
                        }
                    }
                    result
                }
                (name, _) => {
                    crate::tools::run(app, name, &c.arguments, local_chat, conversation_id, &tx)
                        .await
                        .unwrap_or_else(|| json!({ "error": "その道具はありません" }).to_string())
                }
            };
            // Web 検索と記憶探しはここで記録する（ほかの道具は tools::run が記録する）
            if c.name == crate::search::TOOL || c.name == crate::memory::TOOL {
                let elapsed = (crate::now_ms() - tool_started).max(0);
                let ok = !result.trim_start().starts_with("{\"error\"");
                let _ = app.store.record_tool_event(
                    conversation_id,
                    &c.name,
                    tool_started,
                    elapsed,
                    result.len(),
                    ok,
                );
            }
            messages.push(json!({ "role": "tool", "tool_call_id": c.id, "content": result }));
        }
        if !text.is_empty() && !text.ends_with('\n') {
            // 「調べますね」のあとに答えが続くとき、つながって読めるように区切る
            text.push('\n');
            let _ = tx.send(Event::Delta("\n".into())).await;
        }
    }
    let (usd, calls) = app.store.conversation_usd_since(conversation_id, started)?;
    let usd = (calls > 0).then_some(usd);
    // 写真は、答えの中で [写真:番号] と選ばれたものだけ（2026-12-08。関係のない写真を出さない）
    let (picked_text, picks) = crate::search::take_image_picks(&text);
    text = picked_text;
    let images: Vec<String> = picks.iter().filter_map(|n| images.get(n.wrapping_sub(1)).cloned()).collect();
    let footer = if research {
        crate::search::sources_footer_with(&hits, &images, crate::search::RESEARCH_SOURCES, true)
    } else {
        crate::search::sources_footer(&hits, &images)
    };
    if stopped {
        app.chat_stop_requested(conversation_id, false);
        let note = if text.trim().is_empty() {
            STOPPED_EMPTY.to_string()
        } else {
            format!("{}\n{STOPPED_NOTE}", text.trim_end())
        };
        return add_reply(app, conversation_id, &note, &model, usd, "stopped");
    }
    if broken {
        let note = if text.is_empty() {
            "返事の途中でつながりが切れました".to_string()
        } else {
            text
        };
        return add_reply(app, conversation_id, &note, &model, usd, "stopped");
    }
    if text.trim().is_empty() {
        let why = if cut {
            CUT_EMPTY
        } else {
            "モデルが空の返事を返しました"
        };
        return app.store.add_message(
            conversation_id,
            "assistant",
            why,
            Some(&model),
            usd,
            "error",
        );
    }
    let text = if cut {
        format!("{}\n{CUT_NOTE}", text.trim_end())
    } else {
        text
    };
    let text = if footer.is_empty() {
        text
    } else {
        format!("{}{footer}", text.trim_end())
    };
    // 代わりのモデルが答えたとき（DeepSeek の残高切れなど）は、そのモデルを残す（2026-12-08。表示が DeepSeek のままだった）
    let shown = app.store.answered_by(conversation_id, started).ok().flatten().unwrap_or_else(|| model.clone());
    let msg = add_reply(app, conversation_id, &text, &shown, usd, "ok")?;
    if !used.is_empty() {
        let ids: Vec<i64> = used.iter().map(|m| m.id).collect();
        let _ = app.store.link_used_memories(msg.id, &ids);
    }
    Ok(msg)
}

/// 返事を残す：アーティファクトを取り出して版を足し、文の中を印にしてから記録し、版に返事を結ぶ
fn add_reply(
    app: &AppState,
    conversation_id: &str,
    text: &str,
    model: &str,
    usd: Option<f64>,
    status: &str,
) -> crate::Result<Message> {
    let (mut text, mut saved) = crate::artifact::store_reply(&app.store, conversation_id, text)?;
    // 道具（chart）がこの返事のあいだに作った版で、まだ返事に結ばれていないもの：印が文になければ後ろに足す（2026-12-07）
    let since = crate::now_ms() - 15 * 60_000;
    for a in app.store.artifacts_in(conversation_id).unwrap_or_default() {
        for v in app.store.artifact_versions(&a.id).unwrap_or_default() {
            if v.message_id.is_some() || v.created_ms < since || saved.contains(&(a.id.clone(), v.version)) {
                continue;
            }
            let m = crate::artifact::marker(&a.id, v.version);
            if !text.contains(&m) {
                text = format!("{}
{m}", text.trim_end());
            }
            saved.push((a.id.clone(), v.version));
        }
    }
    let msg = app.store.add_message(
        conversation_id,
        "assistant",
        &text,
        Some(model),
        usd,
        status,
    )?;
    for (id, v) in saved {
        app.store.set_artifact_message(&id, v, msg.id)?;
    }
    Ok(msg)
}

/// 指示に添える今の日時（日本時間）。「今日」「明日」を検索の言葉にできるように
fn now_line(ms: i64) -> String {
    use crate::clock::{JST_MS, weekday_utc, ymd};
    const DAYS: [&str; 7] = ["日", "月", "火", "水", "木", "金", "土"];
    let local = ms + JST_MS;
    let minutes = local.rem_euclid(86_400_000) / 60_000;
    format!(
        "- 今は {}（{}）{:02}:{:02}（日本時間）です。",
        ymd(ms, JST_MS),
        DAYS[weekday_utc(local) as usize],
        minutes / 60,
        minutes % 60
    )
}

/// 道具の呼び出し 1 つ
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ToolCall {
    pub id: String,
    pub name: String,
    pub arguments: String,
}

/// 流す答えに切れ切れに入ってくる道具の呼び出しを、番号ごとにつなぐ
#[derive(Debug, Default)]
pub struct ToolCalls(std::collections::BTreeMap<u64, ToolCall>);

impl ToolCalls {
    pub fn push_line(&mut self, line: &str) {
        let Some(data) = line.trim().strip_prefix("data:").map(str::trim) else {
            return;
        };
        let Ok(v) = serde_json::from_str::<Value>(data) else {
            return;
        };
        let Some(list) = v["choices"][0]["delta"]["tool_calls"].as_array() else {
            return;
        };
        for t in list {
            let c = self.0.entry(t["index"].as_u64().unwrap_or(0)).or_default();
            if let Some(id) = t["id"].as_str().filter(|s| !s.is_empty()) {
                c.id = id.to_string();
            }
            if let Some(n) = t["function"]["name"].as_str() {
                c.name.push_str(n);
            }
            if let Some(a) = t["function"]["arguments"].as_str() {
                c.arguments.push_str(a);
            }
        }
    }
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
    /// 1 回に 3 つまで（id がなければ作る）
    pub fn finish(self) -> Vec<ToolCall> {
        self.0
            .into_values()
            .take(3)
            .enumerate()
            .map(|(i, mut c)| {
                if c.id.is_empty() {
                    c.id = format!("call_{i}");
                }
                c
            })
            .collect()
    }
}

/// 流す答えの 1 行から、返事の文字を取り出す
pub fn delta_of(line: &str) -> Option<String> {
    let data = line.trim().strip_prefix("data:")?.trim();
    let v: Value = serde_json::from_str(data).ok()?;
    let s = v["choices"][0]["delta"]["content"].as_str()?;
    (!s.is_empty()).then(|| s.to_string())
}

/// SSE の 1 行から、返事が終わった理由（`finish_reason`。上限で止まったら "length"）を取り出す
pub fn finish_of(line: &str) -> Option<String> {
    let data = line.trim().strip_prefix("data:")?.trim();
    let v: Value = serde_json::from_str(data).ok()?;
    v["choices"][0]["finish_reason"]
        .as_str()
        .map(str::to_string)
}

/// SSE の 1 行が、考えている途中（`reasoning_content`）か
pub fn is_reasoning(line: &str) -> bool {
    reasoning_of(line).is_some()
}

/// SSE の 1 行の、考えている途中の文（`reasoning_content`）。道具を呼んだ回は、これを次の頼みに付けて返さないと
/// DeepSeek の考えるモードが 400 で断る（2026-12-02：ファイルを読んだあとの 3 回目で
/// 「The `reasoning_content` in the thinking mode must be passed back to the API」）
pub fn reasoning_of(line: &str) -> Option<String> {
    let data = line.trim().strip_prefix("data:")?.trim();
    let v: Value = serde_json::from_str(data).ok()?;
    let s = v["choices"][0]["delta"]["reasoning_content"].as_str()?;
    (!s.is_empty()).then(|| s.to_string())
}

/// 中継・上流が断ったときに会話に残す文（上流の文はアカウントの番号が入ることがあるので、中継の文だけを使う）
fn refusal_text(status: u16, body: &[u8]) -> String {
    let v: Value = serde_json::from_slice(body).unwrap_or(Value::Null);
    let from_relay = v["error"]["type"]
        .as_str()
        .is_some_and(|t| t.starts_with("altair_"));
    match (from_relay, v["error"]["message"].as_str()) {
        (true, Some(m)) => m.to_string(),
        _ if status == 429 => {
            "モデルが混んでいて断られました。少し待ってからもう一度送ってください".into()
        }
        _ => format!("モデルが断りました（{status}）"),
    }
}

/// 1 つのひとことに付けられるファイルの数と、1 つの長さ（文字）。2026-12-02 ユーザーの希望「ファイルを送る機能」
pub const FILES_MAX: usize = 5;
pub const FILE_MAX: usize = 100_000;

/// 送るファイル。文字のファイルは `text` に、画像・PDF は `data`（base64）に入れる（[`crate::upload`]）
#[derive(Debug, Clone, Default, serde::Deserialize)]
pub struct Attached {
    pub name: String,
    #[serde(default)]
    pub text: String,
    #[serde(default)]
    pub data: Option<String>,
}

/// ひとことにファイルを付けた文を作る。ファイルは `<file name="…">` で囲み、モデルにも画面にも同じ形で残す
pub fn with_files(text: &str, files: &[Attached]) -> std::result::Result<String, String> {
    if files.len() > FILES_MAX {
        return Err(format!("ファイルは 1 回に {FILES_MAX} つまでです"));
    }
    let mut out = text.trim().to_string();
    for f in files {
        let name: String = f
            .name
            .chars()
            .filter(|c| !c.is_control() && !"\"<>".contains(*c))
            .take(120)
            .collect();
        let name = name.trim();
        if name.is_empty() {
            return Err("ファイルの名前がありません".into());
        }
        if f.text.contains('\0') {
            return Err(format!(
                "「{name}」は文字のファイルではありません（画像などは送れません）"
            ));
        }
        if f.text.chars().count() > FILE_MAX {
            return Err(format!(
                "「{name}」が長すぎます（1 つ {FILE_MAX} 文字まで）"
            ));
        }
        // 中身に閉じの印があっても囲みが崩れないようにする
        let body = f.text.replace("\r\n", "\n").replace("</file>", "<\\/file>");
        if !out.is_empty() {
            out.push_str("\n\n");
        }
        out.push_str(&format!(
            "<file name=\"{name}\">\n{}\n</file>",
            body.trim_end_matches('\n')
        ));
    }
    Ok(out)
}

/// 会話の題名（最初のひとことの頭）
pub fn title_of(text: &str) -> String {
    let line = text
        .lines()
        .map(str::trim)
        .find(|l| !l.is_empty())
        .unwrap_or("会話");
    // ファイルだけを送ったときは、そのファイルの名前
    let line = line
        .strip_prefix("<file name=\"")
        .and_then(|l| l.strip_suffix("\">"))
        .unwrap_or(line);
    // 画像だけを送ったときは、その画像の名前
    let plain = crate::upload::plain(line);
    let line = plain.as_str();
    let mut t: String = line.chars().take(30).collect();
    if line.chars().count() > 30 {
        t.push('…');
    }
    t
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ファイルを囲んで付け_文字でないものと多すぎるものは断る() {
        let f = |name: &str, text: &str| Attached {
            name: name.into(),
            text: text.into(),
            data: None,
        };
        let s = with_files(" 見て ", &[f("a\".ts", "let x = 1;\r\n</file>\n")]).unwrap();
        assert_eq!(
            s,
            "見て\n\n<file name=\"a.ts\">\nlet x = 1;\n<\\/file>\n</file>"
        );
        assert_eq!(
            with_files("", &[f("b.md", "# 見出し")]).unwrap(),
            "<file name=\"b.md\">\n# 見出し\n</file>"
        );
        assert!(
            with_files("", &[f("c.png", "\u{0}PNG")])
                .unwrap_err()
                .contains("文字のファイルではありません")
        );
        assert!(with_files("", &[f("d.txt", &"あ".repeat(FILE_MAX + 1))]).is_err());
        assert!(with_files("", &vec![f("e.txt", "x"); FILES_MAX + 1]).is_err());
        assert!(with_files("", &[f("  ", "x")]).is_err());
        // ファイルだけなら、題名はファイルの名前
        assert_eq!(
            title_of(&with_files("", &[f("b.md", "# 見出し")]).unwrap()),
            "b.md"
        );
    }

    #[test]
    fn 検索して答えた返事は_履歴でそうと分かる() {
        let searched = format!(
            "晴れです。{}\n- 題 https://a.example",
            crate::search::SOURCES_HEAD
        );
        assert!(
            history_text("assistant", &searched)
                .starts_with("[web_search で調べた結果をもとにした返事]\n晴れです。")
        );
        assert_eq!(history_text("assistant", "こんにちは"), "こんにちは");
        assert_eq!(history_text("user", &searched), searched);
        assert!(SYSTEM.contains("取り消したりしません"));
    }

    #[test]
    fn 流す答えの行から文字だけを取り出す() {
        assert_eq!(
            delta_of(r#"data: {"choices":[{"delta":{"content":"こんにちは"}}]}"#).as_deref(),
            Some("こんにちは")
        );
        assert_eq!(
            delta_of(r#"data: {"choices":[],"usage":{"prompt_tokens":1}}"#),
            None
        );
        assert_eq!(delta_of("data: [DONE]"), None);
        assert_eq!(delta_of(": keep-alive"), None);
    }

    #[test]
    fn 断りの文は中継のものだけを使い_上流の文は出さない() {
        let relay = r#"{"error":{"message":"今月使ってよい額の上限に達したので、外部のモデルへの呼び出しを止めました","type":"altair_cap"}}"#;
        assert!(refusal_text(402, relay.as_bytes()).contains("上限"));
        let upstream =
            br#"{"error":{"message":"account 12345 bad","type":"invalid_request_error"}}"#;
        assert_eq!(refusal_text(400, upstream), "モデルが断りました（400）");
        assert!(refusal_text(429, upstream).contains("混んで"));
    }

    #[test]
    fn 題名は最初の行の頭_30_文字() {
        assert_eq!(title_of("\n  おはよう\n二行目"), "おはよう");
        assert_eq!(title_of(&"あ".repeat(40)), format!("{}…", "あ".repeat(30)));
        assert_eq!(title_of(""), "会話");
    }
}
