//! 会話の API（仕様書 10 章「会話」）。PC の窓と Vega の両方から使える。
//! `POST /api/chat` は返事を流す（`text/event-stream`。1 行ずつ `data: {"type": …}`）：
//! `start`（会話と、記録した自分のひとこと）→ `delta`（返事の続き）… → `done`（記録した返事。金額は円）。

use super::auth::Caller;
use super::{ApiError, ApiResult, AppState, Shared};
use crate::chat::{self, Event, TEXT_MAX};
use crate::db::Message;
use axum::Json;
use axum::body::{Body, Bytes};
use axum::extract::{Path, State};
use axum::http::{StatusCode, header};
use axum::response::{IntoResponse, Response};
use serde::Deserialize;
use serde_json::{Value, json};
use tokio::sync::mpsc;

pub(super) fn message_view(st: &AppState, m: &Message) -> Value {
    let rate = st.settings().yen_per_usd;
    let mut v = serde_json::to_value(m).unwrap_or(Value::Null);
    // 会話の 1 回は 1 円よりずっと小さいことが多いので、0.0001 円まで残す（画面は「1 円未満」と出す）
    v["yen"] = json!(m.usd.map(|u| (u * rate * 10_000.0).round() / 10_000.0));
    v
}

pub async fn list(_caller: Caller, State(st): State<Shared>) -> ApiResult<Json<Value>> {
    let mut out = Vec::new();
    for c in st.store.conversations(100)? {
        let last = st.store.last_message(&c.id)?;
        let mut v = serde_json::to_value(&c).unwrap_or(Value::Null);
        v["last"] = json!(last.map(|m| json!({ "role": m.role, "text": m.text.chars().take(80).collect::<String>(), "createdMs": m.created_ms })));
        out.push(v);
    }
    Ok(Json(json!({ "conversations": out })))
}

pub async fn detail(_caller: Caller, State(st): State<Shared>, Path(id): Path<String>) -> ApiResult<Json<Value>> {
    let c = st.store.conversation(&id)?.ok_or_else(|| ApiError::not_found("その会話はありません"))?;
    let messages: Vec<Value> = st.store.messages(&id)?.iter().map(|m| message_view(&st, m)).collect();
    // 声で頼まれて、答えを待っている作業の提案（M3-4）
    let proposal = st.voice().proposal(&id);
    // 返事ごとの、使った記憶と覚えたこと（MEM-01・MEM-03。画面は返事の下に出す）
    let mut used = std::collections::BTreeMap::<String, Vec<Value>>::new();
    for (mid, m) in st.store.used_memories_in(&id)? {
        used.entry(mid.to_string()).or_default().push(json!({ "id": m.id, "text": m.text }));
    }
    let mut learned = std::collections::BTreeMap::<String, Vec<Value>>::new();
    for m in st.store.learned_memories_in(&id)? {
        let Some(mid) = m.message_id else { continue };
        learned.entry(mid.to_string()).or_default().push(json!({ "id": m.id, "text": m.text, "source": m.source }));
    }
    // アーティファクト（返事の中の印 ⟦artifact:ID:版⟧ をカードにする。中身は別に読む）
    let mut artifacts = Vec::new();
    for a in st.store.artifacts_in(&id)? {
        let versions = st.store.artifact_versions(&a.id)?;
        let mut v = serde_json::to_value(&a).unwrap_or(Value::Null);
        v["versions"] = json!(versions);
        artifacts.push(v);
    }
    Ok(Json(json!({ "conversation": c, "messages": messages, "proposal": proposal, "memories": { "used": used, "learned": learned }, "artifacts": artifacts })))
}

#[derive(Deserialize)]
pub struct Pin {
    pinned: bool,
}

/// ピン止めする・外す（2026-12-02 ユーザーの希望）
pub async fn pin(_caller: Caller, State(st): State<Shared>, Path(id): Path<String>, Json(p): Json<Pin>) -> ApiResult<StatusCode> {
    if !st.store.pin_conversation(&id, p.pinned)? {
        return Err(ApiError::not_found("その会話はありません"));
    }
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize)]
pub struct Rename {
    title: String,
}

pub async fn rename(_caller: Caller, State(st): State<Shared>, Path(id): Path<String>, Json(r): Json<Rename>) -> ApiResult<StatusCode> {
    let title = r.title.trim();
    if title.is_empty() || title.chars().count() > 100 {
        return Err(ApiError::bad_request("題名は 1〜100 文字にしてください"));
    }
    if !st.store.rename_conversation(&id, title)? {
        return Err(ApiError::not_found("その会話はありません"));
    }
    Ok(StatusCode::NO_CONTENT)
}

pub async fn remove(_caller: Caller, State(st): State<Shared>, Path(id): Path<String>) -> ApiResult<StatusCode> {
    if !st.store.remove_conversation(&id)? {
        return Err(ApiError::not_found("その会話はありません"));
    }
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Say {
    /// 続ける会話。なければ新しく始める
    conversation_id: Option<String>,
    #[serde(default)]
    text: String,
    /// 「プロバイダー/モデル」。なければ既定（DeepSeek）
    model: Option<String>,
    /// 付けたファイル（文字のファイルだけ）
    #[serde(default)]
    files: Vec<chat::Attached>,
}

fn sse(v: &Value) -> Bytes {
    Bytes::from(format!("data: {v}\n\n"))
}

pub async fn say(caller: Caller, State(st): State<Shared>, Json(s): Json<Say>) -> ApiResult<Response> {
    let typed = s.text.trim().to_string();
    if typed.is_empty() && s.files.is_empty() {
        return Err(ApiError::bad_request("話すことを書いてください"));
    }
    // 書いた文の長さだけを見る（付けたファイルは 1 つずつ別に上限がある）
    if typed.chars().count() > TEXT_MAX {
        return Err(ApiError::bad_request(format!("1 回に送れるのは {TEXT_MAX} 文字までです")));
    }
    let text = chat::with_files(&typed, &s.files).map_err(ApiError::bad_request)?;
    // 題名は書いた文の頭（ファイルだけなら最初のファイルの名前。title_of が読み分ける）
    let conv = match s.conversation_id.as_deref() {
        Some(id) => st.store.conversation(id)?.ok_or_else(|| ApiError::not_found("その会話はありません"))?,
        None => st.store.add_conversation(&chat::title_of(&text), if caller.is_owner() { "pc" } else { "vega" })?,
    };
    let mine = st.store.add_message(&conv.id, "user", &text, None, None, "ok")?;
    tracing::info!("{} から会話（{}）", caller.name(), conv.id);

    let (out_tx, out_rx) = mpsc::channel::<Bytes>(64);
    let _ = out_tx.try_send(sse(&json!({ "type": "start", "conversation": conv, "message": message_view(&st, &mine) })));
    let (ev_tx, mut ev_rx) = mpsc::channel::<Event>(64);
    let id = conv.id.clone();
    let model = s.model.clone();
    let st2 = st.clone();
    // 返事を作る仕事は画面と切り離す（画面が切れても最後まで作って残す）
    let making = tokio::spawn(async move { chat::reply(&st2, &id, model.as_deref(), ev_tx).await });
    tokio::spawn(async move {
        let mut open = true;
        // 返事を作り終えると ev_tx が落ちて、ここが終わる。続きを全部送ってから done を送る
        while let Some(ev) = ev_rx.recv().await {
            let v = match ev {
                Event::Delta(t) => json!({ "type": "delta", "text": t }),
                Event::Searching(q) => json!({ "type": "searching", "query": q }),
                Event::Thinking => json!({ "type": "thinking" }),
            };
            if open && out_tx.send(sse(&v)).await.is_err() {
                open = false;
            }
        }
        let done = match making.await {
            Ok(Ok(m)) => {
                // 最初の返事のあと、題名を裏で付ける
                crate::title::spawn(st.clone(), m.conversation_id.clone());
                json!({ "type": "done", "message": message_view(&st, &m) })
            }
            Ok(Err(e)) => {
                tracing::error!("会話: 返事を記録できません: {e}");
                json!({ "type": "error", "message": "返事を記録できませんでした" })
            }
            Err(e) => {
                tracing::error!("会話: 返事を作る仕事が落ちました: {e}");
                json!({ "type": "error", "message": "返事を作れませんでした" })
            }
        };
        if open {
            let _ = out_tx.send(sse(&done)).await;
        }
    });
    let body = Body::from_stream(futures_util::stream::unfold(out_rx, |mut rx| async move {
        rx.recv().await.map(|b| (Ok::<_, std::convert::Infallible>(b), rx))
    }));
    Ok(([(header::CONTENT_TYPE, "text/event-stream"), (header::CACHE_CONTROL, "no-cache")], body).into_response())
}
