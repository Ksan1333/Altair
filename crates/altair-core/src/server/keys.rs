//! 鍵（M2-0）。PC の窓からだけ、入れる・消す・入っているかを見る。中身は返さない（仕様書 11 章）。

use super::auth::Owner;
use super::{ApiError, ApiResult, Shared};
use crate::keys::{KEY_SLOTS, slot, target, validate};
use axum::Json;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use serde::Deserialize;
use serde_json::{Value, json};

pub async fn list(_owner: Owner, State(st): State<Shared>) -> ApiResult<Json<Value>> {
    let store = st.keys();
    let keys: Vec<Value> = KEY_SLOTS
        .iter()
        .map(|s| json!({ "name": s.name, "label": s.label, "hint": s.hint, "set": store.has(&target(s.name)) }))
        .collect();
    Ok(Json(json!({ "keys": keys })))
}

#[derive(Deserialize)]
pub struct KeyInput {
    value: String,
}

pub async fn put(_owner: Owner, State(st): State<Shared>, Path(name): Path<String>, Json(k): Json<KeyInput>) -> ApiResult<StatusCode> {
    let s = slot(&name).ok_or_else(|| ApiError::not_found("その鍵はありません"))?;
    let v = validate(&k.value).map_err(ApiError::bad_request)?;
    let store = st.keys();
    let t = target(s.name);
    let v = v.to_string();
    tokio::task::spawn_blocking(move || store.write(&t, &v))
        .await
        .map_err(|e| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, "internal", e.to_string()))?
        .map_err(|e| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, "credential", format!("資格情報マネージャーに書けませんでした（{e}）")))?;
    tracing::info!(key = s.name, "鍵を入れた");
    Ok(StatusCode::NO_CONTENT)
}

pub async fn remove(_owner: Owner, State(st): State<Shared>, Path(name): Path<String>) -> ApiResult<StatusCode> {
    let s = slot(&name).ok_or_else(|| ApiError::not_found("その鍵はありません"))?;
    let store = st.keys();
    let t = target(s.name);
    tokio::task::spawn_blocking(move || store.delete(&t))
        .await
        .map_err(|e| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, "internal", e.to_string()))?
        .map_err(|e| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, "credential", format!("資格情報マネージャーから消せませんでした（{e}）")))?;
    tracing::info!(key = s.name, "鍵を消した");
    Ok(StatusCode::NO_CONTENT)
}
