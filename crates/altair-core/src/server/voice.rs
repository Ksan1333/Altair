//! 声の API（仕様書 5 章。M3）。PC の窓と Vega の両方から使える（入れる・ホットキー・GPU は PC の窓だけ）。
//!
//! - `GET /api/voice`：設定・部品が置いてあるか・動いているか・クレジット・測った時間
//! - `PUT /api/voice/settings`：声の設定（Vega からはキャラクターと速さだけ）
//! - `GET /api/voice/speakers`：VOICEVOX のキャラクター（VOICEVOX を起こす）
//! - `POST /api/voice/preview`：選んだ声で試しに読む（`audio/wav`）
//! - `POST /api/voice/turn?conversationId=&model=`：録った声（WAV）を送り、返事を流す（PC の持ち主だけ。測る道具が使う。`text/event-stream`。1 行ずつ `data: {"type": …}`）：
//!   `heard`（聞き取った文と記録したひとこと）→ `delta`（返事の続き）・`audio`（区切りの声。WAV を base64）… → `done`
//! - `POST /api/voice/listen`・`POST /api/voice/stop`：PC で話しかける・PC で流している声を止める（PC の窓だけ）
//! - `POST /api/voice/proposals/{会話}`：声で頼まれた作業の提案に答える（`accept` と、選び直したリポジトリ）

use super::auth::{Caller, Owner};
use super::{ApiError, ApiResult, Shared};
use crate::settings::Voice;
use crate::voice::flow::{self, Out, TurnRequest};
use crate::voice::median;
use axum::Json;
use axum::body::{Body, Bytes};
use axum::extract::{Path, Query, State};
use axum::http::{StatusCode, header};
use axum::response::{IntoResponse, Response};
use base64::Engine as _;
use serde::Deserialize;
use serde_json::{Value, json};
use tokio::sync::mpsc;

fn credit(st: &Shared, speaker: u32) -> Value {
    match st.voice().character(speaker) {
        Some((name, style)) => {
            json!({ "name": name, "style": style, "credit": format!("VOICEVOX:{name}") })
        }
        None => Value::Null,
    }
}

pub async fn status(caller: Caller, State(st): State<Shared>) -> ApiResult<Json<Value>> {
    let v = st.settings().voice;
    let installed = st.voice().engines.installed();
    let timings = st.voice().timings();
    let first: Vec<i64> = timings.iter().filter_map(|t| t.first_audio_ms).collect();
    let by = |o: &str| {
        median(
            timings
                .iter()
                .filter(|t| t.origin == o)
                .filter_map(|t| t.first_audio_ms)
                .collect(),
        )
    };
    Ok(Json(json!({
        "settings": v,
        "installed": installed,
        "ready": installed.ready(),
        "engines": st.voice().engines.status().await,
        "character": credit(&st, v.speaker),
        "owner": caller.is_owner(),
        "hotkeyError": st.voice().hotkey_error(),
        "wakeLearn": st.voice().wake_learned(),
        "timings": timings.iter().take(20).collect::<Vec<_>>(),
        "median": { "count": first.len(), "firstAudioMs": median(first), "pc": by("pc"), "vega": by("vega") },
    })))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VoicePatch {
    enabled: Option<bool>,
    speaker: Option<u32>,
    speed: Option<f32>,
    volume: Option<u32>,
    hotkey: Option<String>,
    gpu: Option<bool>,
    warm_on_open: Option<bool>,
    keep_warm: Option<bool>,
    wake_word: Option<bool>,
    end_silence_ms: Option<u32>,
    follow_up: Option<bool>,
    barge_in: Option<bool>,
    wake_words: Option<Vec<String>>,
    noise_suppress: Option<bool>,
    wake_name: Option<String>,
}

pub async fn put_settings(
    caller: Caller,
    State(st): State<Shared>,
    Json(p): Json<VoicePatch>,
) -> ApiResult<Json<Value>> {
    let owner = caller.is_owner();
    if !owner
        && (p.enabled.is_some()
            || p.hotkey.is_some()
            || p.gpu.is_some()
            || p.warm_on_open.is_some()
            || p.keep_warm.is_some()
            || p.wake_word.is_some()
            || p.end_silence_ms.is_some()
            || p.follow_up.is_some()
            || p.barge_in.is_some()
            || p.wake_words.is_some()
            || p.noise_suppress.is_some()
            || p.wake_name.is_some())
    {
        return Err(ApiError::forbidden(
            "声を入れる・ホットキー・GPU・部品の起こし方・呼びかけ・PC のマイクの聞き方は PC の Altair の窓からだけ変えられます",
        ));
    }
    // 空のホットキーは「使わない」
    if let Some(h) = &p.hotkey
        && h.chars().count() > 40
    {
        return Err(ApiError::bad_request(
            "ホットキーは「Ctrl+Alt+Space」のように書いてください",
        ));
    }
    if p.enabled == Some(true) && !st.voice().engines.installed().ready() {
        return Err(ApiError::bad_request(
            "声の部品が置かれていません。tools/m3/setup-voice.mjs で置いてから入れてください",
        ));
    }
    let next = st.update_settings(|s| {
        let mut v: Voice = s.voice.clone();
        if let Some(x) = p.enabled {
            v.enabled = x;
        }
        if let Some(x) = p.speaker {
            v.speaker = x;
        }
        if let Some(x) = p.speed {
            v.speed = x;
        }
        if let Some(x) = p.volume {
            v.volume = x;
        }
        if let Some(x) = p.hotkey {
            v.hotkey = x;
        }
        if let Some(x) = p.gpu {
            v.gpu = x;
        }
        if let Some(x) = p.warm_on_open {
            v.warm_on_open = x;
        }
        if let Some(x) = p.wake_word {
            v.wake_word = x;
        }
        if let Some(x) = p.end_silence_ms {
            v.end_silence_ms = x;
        }
        if let Some(x) = p.follow_up {
            v.follow_up = x;
        }
        if let Some(x) = p.barge_in {
            v.barge_in = x;
        }
        if let Some(x) = p.keep_warm {
            v.keep_warm = x;
        }
        if let Some(x) = p.wake_words {
            v.wake_words = x;
        }
        if let Some(x) = p.noise_suppress {
            v.noise_suppress = x;
        }
        if let Some(x) = p.wake_name {
            v.wake_name = x;
        }
        s.voice = v.clamped();
    })?;
    if !next.voice.enabled {
        st.voice().engines.stop_all().await;
    } else if p.keep_warm == Some(true) || p.wake_word == Some(true) {
        // 起こしたままにするなら、今から起こしておく
        let st2 = st.clone();
        let gpu = next.voice.gpu;
        tokio::spawn(async move { st2.voice().engines.warm(gpu).await });
    }
    st.voice().settings_changed(&next.voice);
    Ok(Json(json!({ "settings": next.voice })))
}

pub async fn speakers(_caller: Caller, State(st): State<Shared>) -> ApiResult<Json<Value>> {
    let list = st
        .voice()
        .engines
        .speakers()
        .await
        .map_err(|e| ApiError::new(StatusCode::BAD_GATEWAY, "voice", e))?;
    st.voice().remember_names(&list);
    // 画面に要るのは名前とスタイルだけ
    let out: Vec<Value> = list
        .as_array()
        .into_iter()
        .flatten()
        .map(|sp| {
            let styles: Vec<Value> = sp["styles"]
                .as_array()
                .into_iter()
                .flatten()
                .map(|s| json!({ "id": s["id"], "name": s["name"] }))
                .collect();
            json!({ "name": sp["name"], "styles": styles })
        })
        .collect();
    Ok(Json(json!({ "speakers": out })))
}

#[derive(Deserialize)]
pub struct Preview {
    speaker: Option<u32>,
    speed: Option<f32>,
    volume: Option<u32>,
    text: Option<String>,
}

/// 選んでいる声のキャラクターの絵（右下に出す）。選べる声のほかは断る
pub async fn portrait(
    _caller: Caller,
    State(st): State<Shared>,
    Path(speaker): Path<u32>,
) -> ApiResult<Response> {
    if !crate::settings::SPEAKERS
        .iter()
        .any(|(id, _)| *id == speaker)
    {
        return Err(ApiError::new(
            StatusCode::NOT_FOUND,
            "voice",
            "その声の絵はありません",
        ));
    }
    let path = st
        .voice()
        .engines
        .dir()
        .and_then(|d| crate::voice::portrait_path(&d, speaker))
        .ok_or_else(|| {
            ApiError::new(
                StatusCode::NOT_FOUND,
                "voice",
                "VOICEVOX の絵が見つかりません",
            )
        })?;
    let png = tokio::fs::read(&path)
        .await
        .map_err(|e| ApiError::new(StatusCode::NOT_FOUND, "voice", e.to_string()))?;
    Ok((
        [
            (header::CONTENT_TYPE, "image/png"),
            (header::CACHE_CONTROL, "private, max-age=86400"),
        ],
        png,
    )
        .into_response())
}

pub async fn preview(
    _caller: Caller,
    State(st): State<Shared>,
    Json(p): Json<Preview>,
) -> ApiResult<Response> {
    let v = st.settings().voice;
    let speaker = p.speaker.unwrap_or(v.speaker);
    let v = Voice {
        speed: p.speed.unwrap_or(v.speed),
        volume: p.volume.unwrap_or(v.volume),
        ..v
    }
    .clamped();
    let (speed, volume) = (v.speed, v.volume);
    let text: String = p
        .text
        .as_deref()
        .map(str::trim)
        .filter(|t| !t.is_empty())
        .unwrap_or("こんにちは。Altair です。この声で話します。")
        .chars()
        .take(100)
        .collect();
    let wav = st
        .voice()
        .engines
        .synthesize(&text, speaker, speed, volume)
        .await
        .map_err(|e| ApiError::new(StatusCode::BAD_GATEWAY, "voice", e))?;
    Ok((
        [
            (header::CONTENT_TYPE, "audio/wav"),
            (header::CACHE_CONTROL, "no-store"),
        ],
        wav,
    )
        .into_response())
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TurnQuery {
    conversation_id: Option<String>,
    model: Option<String>,
}

fn sse(v: &Value) -> Bytes {
    Bytes::from(format!("data: {v}\n\n"))
}

fn out_json(st: &Shared, o: Out) -> Value {
    let msg = |m: &crate::db::Message| super::chat::message_view(st, m);
    match o {
        Out::Heard {
            conversation,
            message,
            text,
        } => {
            json!({ "type": "heard", "conversation": conversation, "message": message.as_ref().map(msg), "text": text })
        }
        Out::Delta(t) => json!({ "type": "delta", "text": t }),
        Out::Audio { seq, text, wav } => {
            json!({ "type": "audio", "seq": seq, "text": text, "wav": base64::engine::general_purpose::STANDARD.encode(wav) })
        }
        Out::Done {
            message,
            proposal,
            task,
            timing,
        } => {
            json!({ "type": "done", "message": message.as_ref().map(msg), "proposal": proposal, "task": task, "timing": timing })
        }
        Out::Error(m) => json!({ "type": "error", "message": m }),
        Out::Searching(q) => json!({ "type": "searching", "query": q }),
    }
}

/// 録った声（WAV）を受けて、返事を流す。PC の持ち主だけ（最初の声までを測る道具 `tools/m3/probe-m3.mjs` が使う）。
/// Vega の「押して話す」は 2026-12-02 にやめた（ユーザーの希望「Vega に音声認識機能はなくていい」）。話し終わりの待ちはない
pub async fn turn(
    _o: Owner,
    State(st): State<Shared>,
    Query(q): Query<TurnQuery>,
    body: Bytes,
) -> ApiResult<Response> {
    if !st.settings().voice.enabled {
        return Err(ApiError::bad_request(
            "声は切ってあります。PC の Altair の設定の「声」で入れてください",
        ));
    }
    if body.is_empty() {
        return Err(ApiError::bad_request("声が届きませんでした"));
    }
    if let Some(id) = q.conversation_id.as_deref()
        && st.store.conversation(id)?.is_none()
    {
        return Err(ApiError::not_found("その会話はありません"));
    }
    tracing::info!("PC から声（{} バイト）", body.len());
    let req = TurnRequest {
        conversation_id: q.conversation_id,
        origin: "pc".into(),
        model: q.model,
        wav: body.to_vec(),
        end_wait_ms: 0,
        heard: None,
        follow: false,
        listen_started_ms: None,
    };
    let (tx, mut rx) = mpsc::channel::<Out>(64);
    let (out_tx, out_rx) = mpsc::channel::<Bytes>(64);
    let st2 = st.clone();
    // やりとりは画面と切り離す（画面が切れても最後まで作って会話に残す）
    tokio::spawn(async move { flow::turn(&st2, req, tx).await });
    tokio::spawn(async move {
        let mut open = true;
        while let Some(o) = rx.recv().await {
            if open && out_tx.send(sse(&out_json(&st, o))).await.is_err() {
                open = false;
            }
        }
    });
    let body = Body::from_stream(futures_util::stream::unfold(out_rx, |mut rx| async move {
        rx.recv()
            .await
            .map(|b| (Ok::<_, std::convert::Infallible>(b), rx))
    }));
    Ok((
        [
            (header::CONTENT_TYPE, "text/event-stream"),
            (header::CACHE_CONTROL, "no-cache"),
        ],
        body,
    )
        .into_response())
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct Listen {
    conversation_id: Option<String>,
}

/// PC で話しかける（ホットキーと同じ。もう録音中なら、そこで区切る）
pub async fn listen(
    _o: Owner,
    State(st): State<Shared>,
    body: Option<Json<Listen>>,
) -> ApiResult<StatusCode> {
    if !st.settings().voice.enabled {
        return Err(ApiError::bad_request(
            "声は切ってあります。設定の「声」で入れてください",
        ));
    }
    let l = body.map(|Json(l)| l).unwrap_or_default();
    if !st.voice().listen(l.conversation_id) {
        return Err(ApiError::new(
            StatusCode::SERVICE_UNAVAILABLE,
            "voice",
            "PC のマイクを使えません（窓なしで動いています）",
        ));
    }
    Ok(StatusCode::ACCEPTED)
}

/// PC の窓で開いている会話を知らせる（ホットキー・呼びかけ・続けて聞くは、その会話に続ける）。
/// 2026-12-01：会話の画面を開いていても、声は前に話した別の会話に入って画面が変わらなかった
pub async fn focus(
    _o: Owner,
    State(st): State<Shared>,
    Json(l): Json<Listen>,
) -> ApiResult<StatusCode> {
    let Some(id) = l.conversation_id else {
        return Ok(StatusCode::NO_CONTENT);
    };
    if st
        .store
        .conversation(&id)
        .map_err(ApiError::internal)?
        .is_none()
    {
        return Err(ApiError::not_found("その会話はありません"));
    }
    st.voice().set_pc_conversation(&id);
    Ok(StatusCode::NO_CONTENT)
}

/// 部品を先に起こす（画面を開いたとき・Vega でボタンに触れたとき）。設定で切っていれば何もしない
pub async fn warm(_caller: Caller, State(st): State<Shared>) -> StatusCode {
    let v = st.settings().voice;
    if v.enabled && (v.warm_on_open || v.keep_warm) && st.voice().engines.installed().ready() {
        let st2 = st.clone();
        tokio::spawn(async move { st2.voice().engines.warm(v.gpu).await });
        return StatusCode::ACCEPTED;
    }
    StatusCode::NO_CONTENT
}

pub async fn stop(_o: Owner, State(st): State<Shared>) -> StatusCode {
    st.voice().stop_speaking();
    StatusCode::NO_CONTENT
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProposalAnswer {
    accept: bool,
    repo_id: Option<String>,
}

pub async fn answer_proposal(
    caller: Caller,
    State(st): State<Shared>,
    Path(id): Path<String>,
    Json(a): Json<ProposalAnswer>,
) -> ApiResult<Json<Value>> {
    if st.store.conversation(&id)?.is_none() {
        return Err(ApiError::not_found("その会話はありません"));
    }
    if !a.accept {
        if !flow::decline(&st, &id) {
            return Err(ApiError::not_found(
                "答えを待っている作業の提案はありません",
            ));
        }
        st.store.add_message(
            &id,
            "assistant",
            "作業の提案をやめました。",
            None,
            None,
            "ok",
        )?;
        return Ok(Json(json!({ "task": null })));
    }
    tracing::info!("{} が声の作業の提案を受けました", caller.name());
    let task = flow::accept(&st, &id, a.repo_id)
        .await
        .map_err(ApiError::bad_request)?;
    st.store.add_message(
        &id,
        "assistant",
        &format!("作業「{}」を頼みました。", task.title),
        None,
        None,
        "ok",
    )?;
    Ok(Json(json!({ "task": task })))
}

#[derive(Deserialize)]
pub struct WakeLearn {
    on: bool,
}

/// 呼び方を録音して覚える：始めると、PC のマイクで聞こえた言葉（文字）をためる。画面が一覧を見て、覚えるものを設定に入れる。
/// 音は残さない。PC の窓からだけ
pub async fn wake_learn(
    caller: Caller,
    State(st): State<Shared>,
    Json(p): Json<WakeLearn>,
) -> ApiResult<Json<Value>> {
    if !caller.is_owner() {
        return Err(ApiError::forbidden(
            "呼び方の録音は PC の Altair の窓からだけできます",
        ));
    }
    let v = st.settings().voice;
    if p.on && !(v.enabled && v.wake_word) {
        return Err(ApiError::bad_request(
            "先に「呼びかけて話しかける」を入れてください（マイクを開いて聞きます）",
        ));
    }
    st.voice().wake_learn(p.on);
    Ok(Json(json!({ "wakeLearn": st.voice().wake_learned() })))
}
