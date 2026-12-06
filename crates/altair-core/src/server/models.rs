//! モデルの能力の表（`docs/AI_SYSTEM.md` 1・3 章）。見るのは PC の窓と Vega、Ollama を読み直す・準備するのは持ち主（PC の窓）だけ

use super::auth::{Caller, Owner};
use super::{ApiError, ApiResult, Shared};
use crate::ai::capability::{self, Location, ModelCaps};
use crate::ai::ollama::{self, Ollama};
use axum::Json;
use axum::extract::State;
use axum::http::StatusCode;
use serde::Deserialize;
use serde_json::{Value, json};

/// 1 つのモデルを画面の形にする：能力（出どころつき）と、作業・会話に使えるか（使えなければわけ）
pub fn view(m: &ModelCaps) -> Value {
    let task = capability::judge(m, &capability::task_needs(false));
    let local_only = capability::judge(m, &capability::task_needs(true));
    let chat = capability::judge(
        m,
        &capability::Needs {
            context_tokens: Some(capability::OLLAMA_DEFAULT_CTX),
            ..Default::default()
        },
    );
    let name = m.id.strip_prefix("local/").unwrap_or_default();
    let derived = name.starts_with(ollama::PREFIX);
    json!({
        "id": m.id,
        "caps": m,
        "derived": derived,
        // ローカルの元のモデル（派生モデルを作れる）
        "preparable": m.location == Location::Local && !derived,
        // 無料枠のクラウドのモデル（道具を試せる。T2）
        "probable": m.location == Location::Cloud && crate::pricing::free_by_rule(&m.id),
        "trainsOnInput": m.trains_on_input,
        "task": { "ok": task.is_empty(), "reasons": crate::ai::reasons(&task) },
        "localOnlyTask": { "ok": local_only.is_empty(), "reasons": crate::ai::reasons(&local_only) },
        "chat": { "ok": chat.is_empty(), "reasons": crate::ai::reasons(&chat) },
    })
}

pub async fn list(_caller: Caller, State(st): State<Shared>) -> Json<Value> {
    let mut table = crate::ai::models(&st);
    // 設定にある無料枠のクラウド・予備のモデルは、まだ記録がなくても出す（試せるように）
    let s = st.settings();
    for id in s.free_cloud.models.iter().chain(s.fallback.chain.iter()) {
        if !id.starts_with("local/") && !table.contains_key(id) {
            table.insert(id.clone(), ModelCaps::new(id));
        }
    }
    let models: Vec<Value> = table.values().map(view).collect();
    Json(json!({
        "models": models,
        "localContext": ollama::LOCAL_CTX,
        "freeOnly": st.settings().free_only,
    }))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FreeOnlyInput {
    free_only: bool,
}

/// 作業・会話を 0 円のモデルだけで行うかを変える（PC の窓からだけ）
pub async fn put_free_only(
    _owner: Owner,
    State(st): State<Shared>,
    Json(p): Json<FreeOnlyInput>,
) -> ApiResult<Json<Value>> {
    let s = st
        .update_settings(|s| s.free_only = p.free_only)
        .map_err(ApiError::internal)?;
    Ok(Json(json!({ "freeOnly": s.free_only })))
}

pub async fn refresh(_owner: Owner, State(st): State<Shared>) -> ApiResult<Json<Value>> {
    let n = ollama::refresh(&st, &Ollama::local(), crate::now_ms())
        .await
        .map_err(|e| ApiError::new(StatusCode::BAD_GATEWAY, "ollama", e))?;
    Ok(Json(json!({ "count": n })))
}

#[derive(Deserialize)]
pub struct ProbeInput {
    model: String,
}

/// 無料枠のクラウドのモデルの道具を試す（T2。PC の窓からだけ）
pub async fn probe(
    _owner: Owner,
    State(st): State<Shared>,
    Json(p): Json<ProbeInput>,
) -> ApiResult<Json<Value>> {
    let caps = crate::ai::probe_cloud(&st, p.model.trim())
        .await
        .map_err(|e| ApiError::new(StatusCode::BAD_GATEWAY, "probe", e))?;
    Ok(Json(json!({ "model": view(&caps) })))
}

#[derive(Deserialize)]
pub struct PrepareInput {
    /// Ollama に入っている元のモデル（例 qwen3:8b）
    model: String,
}

/// ローカルのモデルを作業に使えるよう準備する（派生モデルを作り、道具を呼べるか試す。初めて読み込むと 1〜2 分かかる）。
/// 動いている作業がなければ OpenCode を止め、次に頼むとき新しいモデルの一覧で起こし直す
pub async fn prepare(
    _owner: Owner,
    State(st): State<Shared>,
    Json(p): Json<PrepareInput>,
) -> ApiResult<Json<Value>> {
    let base = p.model.trim();
    if !ollama::valid_name(base) || base.starts_with(ollama::PREFIX) {
        return Err(ApiError::bad_request(
            "元にするモデルの名前が正しくありません",
        ));
    }
    tracing::info!("ローカルのモデル {base} を準備します");
    let caps = ollama::prepare(&st, &Ollama::local(), base, crate::now_ms())
        .await
        .map_err(|e| ApiError::new(StatusCode::BAD_GATEWAY, "ollama", e))?;
    let restarted = if crate::work::live_count(&st) == 0
        && let Some(oc) = st.opencode()
    {
        oc.stop().await;
        true
    } else {
        false
    };
    Ok(Json(
        json!({ "model": view(&caps), "openCodeRestarted": restarted }),
    ))
}
