//! 会話の題名を自動で付ける（2026-12-02 ユーザーの希望「会話のタイトルは自動で要約してほしい」）。
//!
//! 最初の返事ができたら、最初のひとことと返事から、一覧で見分けやすい短い題名をモデル（ふだんの安いモデル）に作らせる。
//! 持ち主が名前を変えた会話（題名が最初のひとことの頭でない）・送り先がローカルだけのリポジトリの会話は触らない。

use crate::chat;
use crate::server::AppState;
use serde_json::{Value, json};
use std::time::Duration;

/// 題名の長さの上限（文字）
pub const MAX: usize = 24;

const SYSTEM: &str = "会話の一覧で見分けやすい、短い題名を付けます。\n\
- 日本語で 20 文字以内。何の話かが分かる名詞止めにします（例：健康アプリのアイコン案、ログの日付の書式）。\n\
- 「」・記号・絵文字・句点を付けません。挨拶や「〜について」は入れません。\n\
- 題名だけを 1 行で返します。";

/// 題名を付けてよい会話なら、モデルに渡す文を返す（付けないなら None）
pub fn prompt_for(app: &AppState, conversation_id: &str) -> Option<String> {
    let conv = app.store.conversation(conversation_id).ok()??;
    let messages = app.store.messages(conversation_id).ok()?;
    let first = messages
        .iter()
        .find(|m| m.role == "user" && m.status == "ok")?;
    // 持ち主が名前を変えた・もう付けた会話は触らない
    if conv.title != chat::title_of(&first.text) {
        return None;
    }
    let replies: Vec<_> = messages
        .iter()
        .filter(|m| m.role == "assistant" && m.status == "ok")
        .collect();
    // 最初の返事のあと（付けられなかったら次の返事でもう 1 回だけ）
    if replies.is_empty() || replies.len() > 2 {
        return None;
    }
    if crate::memory::local_only(app, conversation_id) {
        return None;
    }
    // アーティファクトの印は「（アーティファクト）」に替える（後ろから替えて、位置をずらさない）
    let mut reply = replies[0].text.clone();
    for (range, _, _) in crate::artifact::markers(&reply).into_iter().rev() {
        reply.replace_range(range, "（アーティファクト）");
    }
    let cut = |s: &str| s.chars().take(600).collect::<String>();
    Some(format!(
        "持ち主：{}\nAltair：{}",
        cut(&first.text),
        cut(&reply)
    ))
}

/// モデルの答えを題名にする（1 行目だけ・囲みや句点を外す・長ければ切る）。使えなければ None
pub fn clean(answer: &str) -> Option<String> {
    let line = answer.lines().map(str::trim).find(|l| !l.is_empty())?;
    let line = line
        .trim_start_matches(['#', '*', ' '])
        .trim_start_matches("題名")
        .trim_start_matches(['：', ':', ' ']);
    let t: String = line
        .trim_matches(|c: char| "「」『』\"'`*。．.、".contains(c) || c.is_whitespace())
        .to_string();
    if t.is_empty() {
        return None;
    }
    let mut out: String = t.chars().take(MAX).collect();
    if t.chars().count() > MAX {
        out.push('…');
    }
    Some(out)
}

/// 題名を作って付ける。付けたら true
pub async fn auto(app: &AppState, conversation_id: &str) -> Result<bool, String> {
    let Some(user) = prompt_for(app, conversation_id) else {
        return Ok(false);
    };
    let Some(link) = app.chat_link() else {
        return Err("モデルへの中継が動いていません".into());
    };
    // ローカルのモデルで話した会話は、題名もローカルのモデルで作る（外へ出さない）
    let side = crate::ai::side_model(app, conversation_id, false);
    // 外へ出さない会話で使えるローカルのモデルがなければ、題名は付けない（外のモデルには送らない）
    let Some((provider, model)) = side.split_once('/') else {
        return Ok(false);
    };
    let body = json!({ "model": model, "stream": false, "messages": [{ "role": "system", "content": SYSTEM }, { "role": "user", "content": user }] });
    let client = reqwest::Client::builder()
        .no_proxy()
        .timeout(Duration::from_secs(60))
        .build()
        .map_err(|e| e.to_string())?;
    let resp = client
        .post(format!("{}/{provider}/chat/completions", link.base))
        .bearer_auth(&link.token)
        .header(crate::relay::CONVERSATION_HEADER, conversation_id)
        .header(reqwest::header::CONTENT_TYPE, "application/json")
        .body(body.to_string())
        .send()
        .await
        .map_err(|e| e.to_string())?;
    if !resp.status().is_success() {
        return Err(format!("{} が返りました", resp.status()));
    }
    let v: Value = resp.json().await.map_err(|e| e.to_string())?;
    let Some(title) = clean(
        v["choices"][0]["message"]["content"]
            .as_str()
            .unwrap_or_default(),
    ) else {
        return Ok(false);
    };
    // 作っている間に持ち主が名前を変えていたら上書きしない
    if prompt_for(app, conversation_id).is_none() {
        return Ok(false);
    }
    app.store
        .rename_conversation(conversation_id, &title)
        .map_err(|e| e.to_string())
}

/// 返事のあとに裏で付ける（返事を待たせない）
pub fn spawn(app: crate::server::Shared, conversation_id: String) {
    if prompt_for(&app, &conversation_id).is_none() {
        return;
    }
    tokio::spawn(async move {
        match auto(&app, &conversation_id).await {
            Ok(true) => tracing::info!("会話: 題名を付けました"),
            Ok(false) => {}
            Err(e) => tracing::warn!("会話: 題名を付けられませんでした: {e}"),
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn 答えを題名にする() {
        assert_eq!(
            clean("健康アプリのアイコン案").as_deref(),
            Some("健康アプリのアイコン案")
        );
        assert_eq!(
            clean("「ログの日付の書式」。\n説明").as_deref(),
            Some("ログの日付の書式")
        );
        assert_eq!(clean("題名：設定画面の案").as_deref(), Some("設定画面の案"));
        assert_eq!(clean("**設定画面の案**").as_deref(), Some("設定画面の案"));
        assert_eq!(clean("  \n").as_deref(), None);
        let long = "あ".repeat(40);
        assert_eq!(clean(&long).unwrap().chars().count(), MAX + 1);
    }
}
