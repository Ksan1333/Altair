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
        .map(|s| json!({ "name": s.name, "label": s.label, "hint": s.hint, "url": s.url, "set": store.has(&target(s.name)) }))
        .collect();
    Ok(Json(json!({ "keys": keys })))
}

#[derive(Deserialize)]
pub struct KeyInput {
    value: String,
}

pub async fn put(
    _owner: Owner,
    State(st): State<Shared>,
    Path(name): Path<String>,
    Json(k): Json<KeyInput>,
) -> ApiResult<StatusCode> {
    let s = slot(&name).ok_or_else(|| ApiError::not_found("その鍵はありません"))?;
    let v = validate(&k.value).map_err(ApiError::bad_request)?;
    let store = st.keys();
    let t = target(s.name);
    let v = v.to_string();
    tokio::task::spawn_blocking(move || store.write(&t, &v))
        .await
        .map_err(|e| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, "internal", e.to_string()))?
        .map_err(|e| {
            ApiError::new(
                StatusCode::INTERNAL_SERVER_ERROR,
                "credential",
                format!("資格情報マネージャーに書けませんでした（{e}）"),
            )
        })?;
    tracing::info!(key = s.name, "鍵を入れた");
    Ok(StatusCode::NO_CONTENT)
}

/// 作業用ユーザーを用意する（PC の窓だけ）。合言葉は Altair が作って鍵の置き場に入れ、持ち主は UAC の確認を押すだけ。
/// 終わったら設定の workUser・workRoot を書く。使い始めるのは Altair を起動し直してから
pub async fn setup_work_user(_owner: Owner, State(st): State<Shared>) -> ApiResult<Json<Value>> {
    let s = st.settings();
    let user = if s.work_user.trim().is_empty() {
        crate::workuser::DEFAULT_USER.to_string()
    } else {
        s.work_user.trim().to_string()
    };
    let root = s.work_root.trim().to_string();
    let keys = st.keys();
    let (u2, r2) = (user.clone(), root.clone());
    let made = tokio::task::spawn_blocking(move || {
        crate::workuser::setup(&u2, &r2, &keys, crate::workuser::run_elevated)
    })
    .await
    .map_err(|e| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, "internal", e.to_string()))?
    .map_err(ApiError::bad_request)?;
    let changed = s.work_user.trim() != user || s.work_root.trim() != root;
    st.update_settings(|x| {
        x.work_user = user.clone();
        x.work_root = root.clone();
    })
    .map_err(|e| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, "settings", e.to_string()))?;
    tracing::info!(user = %user, "作業用ユーザーを用意した（{made:?}）");
    Ok(Json(
        json!({ "user": user, "root": root, "made": if made == crate::workuser::Made::Created { "created" } else { "reset" }, "restart": true, "settingsChanged": changed }),
    ))
}

pub async fn remove(
    _owner: Owner,
    State(st): State<Shared>,
    Path(name): Path<String>,
) -> ApiResult<StatusCode> {
    let s = slot(&name).ok_or_else(|| ApiError::not_found("その鍵はありません"))?;
    let store = st.keys();
    let t = target(s.name);
    tokio::task::spawn_blocking(move || store.delete(&t))
        .await
        .map_err(|e| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, "internal", e.to_string()))?
        .map_err(|e| {
            ApiError::new(
                StatusCode::INTERNAL_SERVER_ERROR,
                "credential",
                format!("資格情報マネージャーから消せませんでした（{e}）"),
            )
        })?;
    tracing::info!(key = s.name, "鍵を消した");
    Ok(StatusCode::NO_CONTENT)
}
