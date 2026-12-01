//! 文字の会話（仕様書 5・10 章）。OpenCode を通さず、モデルへの中継に直接頼む（速さのため）。
//! 中継を通すので、鍵の付け替え・月の上限・支出の記録（会話の ID 付き）は作業と同じに効く。
//! 送るのは会話の文字だけ。リポジトリの中身は送らない（仕事のコードを外部の AI に送らない決まりのため）。

use crate::db::Message;
use crate::opencode::config::DEFAULT_MODEL;
use crate::relay::CONVERSATION_HEADER;
use crate::server::AppState;
use futures_util::StreamExt;
use serde_json::{Value, json};
use std::time::Duration;
use tokio::sync::mpsc;

/// 返事を作るときに前の会話をいくつまで送るか（多いほど高くなる）
const HISTORY: usize = 20;
/// 1 回に送れる文字の長さ
pub const TEXT_MAX: usize = 8_000;

const SYSTEM: &str = "あなたは Altair です。持ち主の自宅の PC で動く、開発を手伝うアシスタントです。\n\
- 日本語で、短く答えます（ふつうは 2〜4 文。手順やコードを求められたときだけ長くします）。\n\
- 分からないことは分からないと言い、確かめていないことを確かめたように言いません。\n\
- リポジトリのファイルは見えません。コードを直す頼みだと思ったら、作業として頼むよう勧めます（画面の「作業にする」）。";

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
}

/// 会話にひとこと足して返事を作り、両方を記録する。返事の途中は `tx` に流す（画面が切れても最後まで作って残す）。
/// 戻り値は記録した返事（失敗したときは status が error で、text が理由）。
pub async fn reply(app: &AppState, conversation_id: &str, model: Option<&str>, tx: mpsc::Sender<Event>) -> crate::Result<Message> {
    reply_with(app, conversation_id, model, None, tx).await
}

/// [`reply`] に、決まりの指示のあとに足す指示（声の会話の決まりなど）を付けて頼む
pub async fn reply_with(app: &AppState, conversation_id: &str, model: Option<&str>, extra_system: Option<&str>, tx: mpsc::Sender<Event>) -> crate::Result<Message> {
    let model = model.map(str::trim).filter(|m| !m.is_empty()).unwrap_or(DEFAULT_MODEL).to_string();
    let fail = |text: &str| app.store.add_message(conversation_id, "assistant", text, Some(&model), None, "error");
    let Some((provider, model_id)) = model.split_once('/') else {
        return fail("モデルの名前は「プロバイダー/モデル」の形で選んでください");
    };
    let Some(link) = app.chat_link() else {
        return fail("モデルへの中継が動いていないので返事を作れません");
    };
    let system = match extra_system {
        Some(x) => format!("{SYSTEM}
{x}"),
        None => SYSTEM.to_string(),
    };
    let mut messages = vec![json!({ "role": "system", "content": system })];
    let history = app.store.messages(conversation_id)?;
    let start = history.len().saturating_sub(HISTORY);
    for m in &history[start..] {
        if m.status == "error" {
            continue;
        }
        messages.push(json!({ "role": m.role, "content": m.text }));
    }
    let body = json!({ "model": model_id, "stream": true, "stream_options": { "include_usage": true }, "messages": messages });
    let started = crate::now_ms();
    let client = reqwest::Client::builder().no_proxy().connect_timeout(Duration::from_secs(5)).read_timeout(Duration::from_secs(300)).build();
    let Ok(client) = client else {
        return fail("中継につなぐ準備ができませんでした");
    };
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
        let text = resp.bytes().await.unwrap_or_default();
        return fail(&refusal_text(status, &text));
    }

    let mut text = String::new();
    let mut pending = Vec::<u8>::new();
    let mut stream = resp.bytes_stream();
    let mut broken = false;
    while let Some(chunk) = stream.next().await {
        let Ok(chunk) = chunk else {
            broken = true;
            break;
        };
        pending.extend_from_slice(&chunk);
        while let Some(pos) = pending.iter().position(|&b| b == b'\n') {
            let line: Vec<u8> = pending.drain(..=pos).collect();
            if let Some(delta) = delta_of(&String::from_utf8_lossy(&line)) {
                text.push_str(&delta);
                // 画面が切れていても、返事は最後まで作って残す
                let _ = tx.send(Event::Delta(delta)).await;
            }
        }
    }
    let (usd, calls) = app.store.conversation_usd_since(conversation_id, started)?;
    let usd = (calls > 0).then_some(usd);
    if broken {
        let note = if text.is_empty() { "返事の途中でつながりが切れました".to_string() } else { text };
        return app.store.add_message(conversation_id, "assistant", &note, Some(&model), usd, "stopped");
    }
    if text.trim().is_empty() {
        return app.store.add_message(conversation_id, "assistant", "モデルが空の返事を返しました", Some(&model), usd, "error");
    }
    app.store.add_message(conversation_id, "assistant", &text, Some(&model), usd, "ok")
}

/// 流す答えの 1 行から、返事の文字を取り出す
pub fn delta_of(line: &str) -> Option<String> {
    let data = line.trim().strip_prefix("data:")?.trim();
    let v: Value = serde_json::from_str(data).ok()?;
    let s = v["choices"][0]["delta"]["content"].as_str()?;
    (!s.is_empty()).then(|| s.to_string())
}

/// 中継・上流が断ったときに会話に残す文（上流の文はアカウントの番号が入ることがあるので、中継の文だけを使う）
fn refusal_text(status: u16, body: &[u8]) -> String {
    let v: Value = serde_json::from_slice(body).unwrap_or(Value::Null);
    let from_relay = v["error"]["type"].as_str().is_some_and(|t| t.starts_with("altair_"));
    match (from_relay, v["error"]["message"].as_str()) {
        (true, Some(m)) => m.to_string(),
        _ if status == 429 => "モデルが混んでいて断られました。少し待ってからもう一度送ってください".into(),
        _ => format!("モデルが断りました（{status}）"),
    }
}

/// 会話の題名（最初のひとことの頭）
pub fn title_of(text: &str) -> String {
    let line = text.lines().map(str::trim).find(|l| !l.is_empty()).unwrap_or("会話");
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
    fn 流す答えの行から文字だけを取り出す() {
        assert_eq!(delta_of(r#"data: {"choices":[{"delta":{"content":"こんにちは"}}]}"#).as_deref(), Some("こんにちは"));
        assert_eq!(delta_of(r#"data: {"choices":[],"usage":{"prompt_tokens":1}}"#), None);
        assert_eq!(delta_of("data: [DONE]"), None);
        assert_eq!(delta_of(": keep-alive"), None);
    }

    #[test]
    fn 断りの文は中継のものだけを使い_上流の文は出さない() {
        let relay = r#"{"error":{"message":"今月使ってよい額の上限に達したので、外部のモデルへの呼び出しを止めました","type":"altair_cap"}}"#;
        assert!(refusal_text(402, relay.as_bytes()).contains("上限"));
        let upstream = br#"{"error":{"message":"account 12345 bad","type":"invalid_request_error"}}"#;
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
