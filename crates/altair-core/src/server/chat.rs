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

pub async fn detail(
    _caller: Caller,
    State(st): State<Shared>,
    Path(id): Path<String>,
) -> ApiResult<Json<Value>> {
    let c = st
        .store
        .conversation(&id)?
        .ok_or_else(|| ApiError::not_found("その会話はありません"))?;
    let messages: Vec<Value> = st
        .store
        .messages(&id)?
        .iter()
        .map(|m| message_view(&st, m))
        .collect();
    // 声で頼まれて、答えを待っている作業の提案（M3-4）
    let proposal = st.voice().proposal(&id);
    // 返事ごとの、使った記憶と覚えたこと（MEM-01・MEM-03。画面は返事の下に出す）
    let mut used = std::collections::BTreeMap::<String, Vec<Value>>::new();
    for (mid, m) in st.store.used_memories_in(&id)? {
        used.entry(mid.to_string())
            .or_default()
            .push(json!({ "id": m.id, "text": m.text }));
    }
    let mut learned = std::collections::BTreeMap::<String, Vec<Value>>::new();
    for m in st.store.learned_memories_in(&id)? {
        let Some(mid) = m.message_id else { continue };
        learned
            .entry(mid.to_string())
            .or_default()
            .push(json!({ "id": m.id, "text": m.text, "source": m.source }));
    }
    // アーティファクト（返事の中の印 ⟦artifact:ID:版⟧ をカードにする。中身は別に読む）
    let mut artifacts = Vec::new();
    for a in st.store.artifacts_in(&id)? {
        let versions = st.store.artifact_versions(&a.id)?;
        let mut v = serde_json::to_value(&a).unwrap_or(Value::Null);
        v["versions"] = json!(versions);
        artifacts.push(v);
    }
    // この会話から頼んだ作業（会話の流れにカードとして出す。2026-12-04）
    let tasks: Vec<Value> = st
        .store
        .tasks_for_conversation(&id, 20)?
        .iter()
        .map(|t| super::tasks::view(&st, t))
        .collect();
    Ok(Json(
        json!({ "conversation": c, "messages": messages, "proposal": proposal, "memories": { "used": used, "learned": learned }, "artifacts": artifacts, "tasks": tasks }),
    ))
}

#[derive(Deserialize)]
pub struct Pin {
    pinned: bool,
}

/// ピン止めする・外す（2026-12-02 ユーザーの希望）
pub async fn pin(
    _caller: Caller,
    State(st): State<Shared>,
    Path(id): Path<String>,
    Json(p): Json<Pin>,
) -> ApiResult<StatusCode> {
    if !st.store.pin_conversation(&id, p.pinned)? {
        return Err(ApiError::not_found("その会話はありません"));
    }
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize)]
pub struct Rename {
    title: String,
}

pub async fn rename(
    _caller: Caller,
    State(st): State<Shared>,
    Path(id): Path<String>,
    Json(r): Json<Rename>,
) -> ApiResult<StatusCode> {
    let title = r.title.trim();
    if title.is_empty() || title.chars().count() > 100 {
        return Err(ApiError::bad_request("題名は 1〜100 文字にしてください"));
    }
    if !st.store.rename_conversation(&id, title)? {
        return Err(ApiError::not_found("その会話はありません"));
    }
    Ok(StatusCode::NO_CONTENT)
}

pub async fn remove(
    _caller: Caller,
    State(st): State<Shared>,
    Path(id): Path<String>,
) -> ApiResult<StatusCode> {
    if !st.store.remove_conversation(&id)? {
        return Err(ApiError::not_found("その会話はありません"));
    }
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Note {
    /// 書き足す会話。なければ新しく始める（題名は文の頭）
    conversation_id: Option<String>,
    /// "user"（持ち主の頼み）か "assistant"（Altair の知らせ）
    role: String,
    text: String,
}

/// モデルを呼ばずに、会話にひとことを書き足す（2026-12-07。会話から作業を頼んだとき、頼んだ文と「頼みました」を会話に残す。
/// ユーザーの希望「新しい作業を押したら会話が出るように（会話で作業を振りたい）」）
pub async fn note(
    caller: Caller,
    State(st): State<Shared>,
    Json(n): Json<Note>,
) -> ApiResult<Json<Value>> {
    let text = n.text.trim();
    if text.is_empty() {
        return Err(ApiError::bad_request("書くことがありません"));
    }
    if text.chars().count() > TEXT_MAX {
        return Err(ApiError::bad_request(format!(
            "1 回に書けるのは {TEXT_MAX} 文字までです"
        )));
    }
    if n.role != "user" && n.role != "assistant" {
        return Err(ApiError::bad_request("role は user か assistant です"));
    }
    let conv = match n.conversation_id.as_deref() {
        Some(id) => st
            .store
            .conversation(id)?
            .ok_or_else(|| ApiError::not_found("その会話はありません"))?,
        None => st.store.add_conversation(
            &chat::title_of(text),
            if caller.is_owner() { "pc" } else { "vega" },
        )?,
    };
    let m = st
        .store
        .add_message(&conv.id, &n.role, text, None, None, "ok")?;
    let conv = st.store.conversation(&conv.id)?.unwrap_or(conv);
    Ok(Json(
        json!({ "conversation": conv, "message": message_view(&st, &m) }),
    ))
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
    /// 直して送り直すひとこと（その後ろの会話は消える）
    edit_message_id: Option<i64>,
    /// リサーチ（何度も調べて報告書にする）
    #[serde(default)]
    research: bool,
}

fn sse(v: &Value) -> Bytes {
    Bytes::from(format!("data: {v}\n\n"))
}

pub async fn say(
    caller: Caller,
    State(st): State<Shared>,
    Json(s): Json<Say>,
) -> ApiResult<Response> {
    let typed = s.text.trim().to_string();
    if typed.is_empty() && s.files.is_empty() {
        return Err(ApiError::bad_request("話すことを書いてください"));
    }
    // 書いた文の長さだけを見る（付けたファイルは 1 つずつ別に上限がある）
    if typed.chars().count() > TEXT_MAX {
        return Err(ApiError::bad_request(format!(
            "1 回に送れるのは {TEXT_MAX} 文字までです"
        )));
    }
    if s.files.len() > chat::FILES_MAX {
        return Err(ApiError::bad_request(format!(
            "ファイルは 1 回に {} つまでです",
            chat::FILES_MAX
        )));
    }
    // 画像は DB に置いて印だけを文に残し、PDF は文字を取り出して文字のファイルにする（2026-12-03）
    let mut texts: Vec<chat::Attached> = Vec::new();
    let mut images: Vec<(String, &'static str, Vec<u8>)> = Vec::new();
    for f in s.files {
        let Some(b64) = f.data.as_deref() else {
            texts.push(f);
            continue;
        };
        use base64::Engine as _;
        let bytes = base64::engine::general_purpose::STANDARD
            .decode(b64.trim())
            .map_err(|_| ApiError::bad_request(format!("「{}」を読めませんでした", f.name)))?;
        match crate::upload::sniff(&bytes) {
            Some(crate::upload::Kind::Image(mime)) => {
                if bytes.len() > crate::upload::IMAGE_MAX {
                    return Err(ApiError::bad_request(format!(
                        "「{}」が大きすぎます（画像は 1 枚 5MB まで）",
                        f.name
                    )));
                }
                images.push((f.name, mime, bytes));
            }
            Some(crate::upload::Kind::Pdf) => {
                if bytes.len() > crate::upload::PDF_MAX {
                    return Err(ApiError::bad_request(format!(
                        "「{}」が大きすぎます（PDF は 20MB まで）",
                        f.name
                    )));
                }
                let name = f.name.clone();
                let got = tokio::task::spawn_blocking(move || crate::upload::pdf_text(&bytes))
                    .await
                    .map_err(ApiError::internal)?;
                let mut text =
                    got.map_err(|e| ApiError::bad_request(format!("「{name}」：{e}")))?;
                // 長い PDF は頭だけ（1 つのファイルの上限に合わせる）
                if text.chars().count() > chat::FILE_MAX {
                    let note = "\n（長いので、ここから先は省きました）";
                    text = text
                        .chars()
                        .take(chat::FILE_MAX - note.chars().count())
                        .collect::<String>()
                        + note;
                }
                texts.push(chat::Attached {
                    name: f.name,
                    text,
                    data: None,
                });
            }
            None => {
                return Err(ApiError::bad_request(format!(
                    "「{}」は送れません（送れるのは文字のファイル・画像（PNG・JPEG・WebP・GIF）・PDF です）",
                    f.name
                )));
            }
        }
    }
    let mut text = chat::with_files(&typed, &texts).map_err(ApiError::bad_request)?;
    // 題名は書いた文の頭（ファイルだけなら最初のファイルの名前。title_of が読み分ける）
    let conv = match s.conversation_id.as_deref() {
        Some(id) => st
            .store
            .conversation(id)?
            .ok_or_else(|| ApiError::not_found("その会話はありません"))?,
        None => {
            let title = if text.is_empty() {
                images
                    .first()
                    .map(|i| crate::upload::clean_name(&i.0))
                    .unwrap_or_default()
            } else {
                chat::title_of(&text)
            };
            st.store
                .add_conversation(&title, if caller.is_owner() { "pc" } else { "vega" })?
        }
    };
    for (name, mime, bytes) in &images {
        let id = st.store.add_upload(&conv.id, name, mime, bytes)?;
        if !text.is_empty() {
            text.push_str("\n\n");
        }
        text.push_str(&crate::upload::marker(&id, name));
    }
    let mine = match s.edit_message_id {
        // 前のひとことを直して送り直す：そのひとことを書き換え、後ろの会話を消す（2026-12-02）
        Some(mid) => {
            let old = st
                .store
                .messages(&conv.id)?
                .into_iter()
                .find(|m| m.id == mid && m.role == "user")
                .ok_or_else(|| ApiError::not_found("直すひとことがありません"))?;
            st.store.set_message_text(old.id, &text)?;
            st.store.remove_messages_after(&conv.id, old.id)?;
            Message {
                text: text.clone(),
                ..old
            }
        }
        None => st
            .store
            .add_message(&conv.id, "user", &text, None, None, "ok")?,
    };
    tracing::info!("{} から会話（{}）", caller.name(), conv.id);
    Ok(stream_reply(st, conv, mine, s.model, s.research))
}

/// 会話に付けた画像を返す（鍵のある人だけ。画像の種類は置くときに中身で確かめてある）
pub async fn upload(
    _caller: Caller,
    State(st): State<Shared>,
    Path(id): Path<String>,
) -> ApiResult<Response> {
    let u = st
        .store
        .upload(&id)?
        .ok_or_else(|| ApiError::not_found("その画像はありません"))?;
    Ok((
        [
            (header::CONTENT_TYPE, u.mime),
            (
                header::CACHE_CONTROL,
                "private, max-age=31536000, immutable".to_string(),
            ),
            (
                header::CONTENT_SECURITY_POLICY,
                "default-src 'none'; sandbox".to_string(),
            ),
            (header::X_CONTENT_TYPE_OPTIONS, "nosniff".to_string()),
        ],
        u.data,
    )
        .into_response())
}

/// 返事を作り直す（最後の自分のひとことの後ろを消して、もう一度作る。2026-12-02）
pub async fn regenerate(
    caller: Caller,
    State(st): State<Shared>,
    Path(id): Path<String>,
    Json(r): Json<Regenerate>,
) -> ApiResult<Response> {
    let conv = st
        .store
        .conversation(&id)?
        .ok_or_else(|| ApiError::not_found("その会話はありません"))?;
    let mine = st
        .store
        .messages(&id)?
        .into_iter()
        .rev()
        .find(|m| m.role == "user")
        .ok_or_else(|| ApiError::bad_request("作り直す返事がありません"))?;
    st.store.remove_messages_after(&id, mine.id)?;
    tracing::info!("{} が会話の返事を作り直す（{id}）", caller.name());
    Ok(stream_reply(st, conv, mine, r.model, false))
}

#[derive(Deserialize)]
pub struct Regenerate {
    model: Option<String>,
}

/// 返事を作っている途中なら止める（次の切れ目で止まり、そこまでを残す）
pub async fn stop(
    _caller: Caller,
    State(st): State<Shared>,
    Path(id): Path<String>,
) -> ApiResult<StatusCode> {
    st.store
        .conversation(&id)?
        .ok_or_else(|| ApiError::not_found("その会話はありません"))?;
    st.request_chat_stop(&id);
    Ok(StatusCode::NO_CONTENT)
}

/// 道具の確認への答え（2026-12-04）
#[derive(Deserialize)]
pub struct ConfirmAnswer {
    #[serde(default)]
    yes: bool,
}

/// 待っている道具の確認に答える。会話の id は経路の形をそろえるためだけに見る
pub async fn confirm(
    _caller: Caller,
    State(st): State<Shared>,
    Path((id, confirm)): Path<(String, String)>,
    Json(a): Json<ConfirmAnswer>,
) -> ApiResult<Json<Value>> {
    st.store
        .conversation(&id)?
        .ok_or_else(|| ApiError::not_found("その会話はありません"))?;
    if !st.answer_confirm(&confirm, a.yes) {
        return Err(ApiError::not_found("その確認は、もう終わっています"));
    }
    Ok(Json(json!({ "ok": true, "yes": a.yes })))
}

/// 道具 ask への答え（T1。選択肢のどれか、または「ほかの答え」の文）
#[derive(Deserialize)]
pub struct AskAnswer {
    #[serde(default)]
    answer: String,
}

/// 待っている ask に答える
pub async fn answer_ask(
    _caller: Caller,
    State(st): State<Shared>,
    Path((id, ask)): Path<(String, String)>,
    Json(a): Json<AskAnswer>,
) -> ApiResult<Json<Value>> {
    st.store
        .conversation(&id)?
        .ok_or_else(|| ApiError::not_found("その会話はありません"))?;
    let answer: String = a.answer.trim().chars().take(200).collect();
    if answer.is_empty() {
        return Err(ApiError::bad_request("答えを選ぶか書いてください"));
    }
    if !st.answer_choice(&ask, &answer) {
        return Err(ApiError::not_found("その問いは、もう終わっています"));
    }
    Ok(Json(json!({ "ok": true })))
}

#[derive(Deserialize)]
pub struct SearchQuery {
    #[serde(default)]
    q: String,
}

/// 会話を探す（題名とひとことの文字）。当たったひとことは前後を短く切って返す
pub async fn search(
    _caller: Caller,
    State(st): State<Shared>,
    axum::extract::Query(q): axum::extract::Query<SearchQuery>,
) -> ApiResult<Json<Value>> {
    let found = st.store.search_conversations(&q.q, 30)?;
    let results: Vec<Value> = found
        .into_iter()
        .map(|(c, m)| {
            let hit = m.map(|m| json!({ "id": m.id, "role": m.role, "snippet": snippet(&m.text, q.q.trim()), "createdMs": m.created_ms }));
            json!({ "conversation": c, "message": hit })
        })
        .collect();
    Ok(Json(json!({ "results": results })))
}

#[derive(Deserialize)]
pub struct ImageQuery {
    url: String,
}

/// 検索で見つけた画像の写し（2026-12-03 ユーザーの希望「写真も載せて」）。画面は外の画像を直接読めない（CSP）ので本体が取ってくる。
/// 取ってくるのは、Altair の返事の出典に「画像: <URL>」と書いた https の URL だけ（ほかの場所へ取りに行く道にしない）。
/// 5MB まで、画像の形（SVG を除く）だけ。返すときは中で何も動かないようにする
pub async fn search_image(
    _caller: Caller,
    State(st): State<Shared>,
    axum::extract::Query(q): axum::extract::Query<ImageQuery>,
) -> ApiResult<Response> {
    const MAX: usize = 5 * 1024 * 1024;
    let url = q.url.trim();
    if !url.starts_with("https://") || url.contains(char::is_whitespace) {
        return Err(ApiError::bad_request("https の画像だけを取ってきます"));
    }
    if !st
        .store
        .assistant_mentions(&format!("{}{url}", crate::search::IMAGE_MARK))?
    {
        return Err(ApiError::not_found("その画像は返事にありません"));
    }
    let client = reqwest::Client::builder()
        .connect_timeout(std::time::Duration::from_secs(5))
        .timeout(std::time::Duration::from_secs(15))
        .redirect(reqwest::redirect::Policy::limited(3))
        .build()
        .map_err(|_| ApiError::bad_request("画像を取りに行けませんでした"))?;
    let resp = client
        .get(url)
        .header(
            header::USER_AGENT,
            "Mozilla/5.0 (Windows NT 10.0; Win64; x64)",
        )
        .send()
        .await
        .map_err(|_| ApiError::not_found("画像を取りに行けませんでした"))?;
    if !resp.status().is_success() {
        return Err(ApiError::not_found("画像がありませんでした"));
    }
    let kind = resp
        .headers()
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("")
        .split(';')
        .next()
        .unwrap_or("")
        .trim()
        .to_ascii_lowercase();
    if !matches!(
        kind.as_str(),
        "image/jpeg" | "image/png" | "image/webp" | "image/gif" | "image/avif"
    ) {
        return Err(ApiError::not_found("画像ではありませんでした"));
    }
    if resp.content_length().is_some_and(|n| n as usize > MAX) {
        return Err(ApiError::not_found("画像が大きすぎます"));
    }
    let bytes = resp
        .bytes()
        .await
        .map_err(|_| ApiError::not_found("画像を読めませんでした"))?;
    if bytes.len() > MAX {
        return Err(ApiError::not_found("画像が大きすぎます"));
    }
    Ok((
        [
            (header::CONTENT_TYPE, kind),
            (header::CACHE_CONTROL, "private, max-age=86400".to_string()),
            (
                header::CONTENT_SECURITY_POLICY,
                "default-src 'none'; sandbox".to_string(),
            ),
            (header::X_CONTENT_TYPE_OPTIONS, "nosniff".to_string()),
        ],
        bytes,
    )
        .into_response())
}

/// 当たった所の前後 30 文字ほど（改行は空白にする）
pub fn snippet(text: &str, query: &str) -> String {
    let chars: Vec<char> = text.chars().collect();
    let lower: String = text.to_lowercase();
    let at = lower
        .find(&query.to_lowercase())
        .map(|b| lower[..b].chars().count())
        .unwrap_or(0);
    let from = at.saturating_sub(30);
    let to = (at + query.chars().count() + 30).min(chars.len());
    let mut s: String = chars[from..to]
        .iter()
        .map(|c| if c.is_whitespace() { ' ' } else { *c })
        .collect();
    if from > 0 {
        s.insert(0, '…');
    }
    if to < chars.len() {
        s.push('…');
    }
    s
}

/// 自分のひとこと（記録したもの）に続けて返事を作り、流す
fn stream_reply(
    st: Shared,
    conv: crate::db::Conversation,
    mine: Message,
    model: Option<String>,
    research: bool,
) -> Response {
    let (out_tx, out_rx) = mpsc::channel::<Bytes>(64);
    let _ = out_tx.try_send(sse(
        &json!({ "type": "start", "conversation": conv, "message": message_view(&st, &mine) }),
    ));
    let (ev_tx, mut ev_rx) = mpsc::channel::<Event>(64);
    let id = conv.id.clone();
    let st2 = st.clone();
    // 返事を作る仕事は画面と切り離す（画面が切れても最後まで作って残す）
    let making = tokio::spawn(async move {
        if research {
            chat::reply_research(&st2, &id, model.as_deref(), ev_tx).await
        } else {
            chat::reply(&st2, &id, model.as_deref(), ev_tx).await
        }
    });
    tokio::spawn(async move {
        let mut open = true;
        // 返事を作り終えると ev_tx が落ちて、ここが終わる。続きを全部送ってから done を送る
        while let Some(ev) = ev_rx.recv().await {
            let v = match ev {
                Event::Delta(t) => json!({ "type": "delta", "text": t }),
                Event::Searching(q) => json!({ "type": "searching", "query": q }),
                Event::Thinking => json!({ "type": "thinking" }),
                Event::Confirm { id, tool, summary } => {
                    json!({ "type": "confirm", "id": id, "tool": tool, "summary": summary })
                }
                Event::Ask {
                    id,
                    question,
                    options,
                } => {
                    json!({ "type": "ask", "id": id, "question": question, "options": options })
                }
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
        rx.recv()
            .await
            .map(|b| (Ok::<_, std::convert::Infallible>(b), rx))
    }));
    (
        [
            (header::CONTENT_TYPE, "text/event-stream"),
            (header::CACHE_CONTROL, "no-cache"),
        ],
        body,
    )
        .into_response()
}
