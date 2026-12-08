//! 定期タスクの API（2026-12-08）。PC の窓からだけ（`Owner`）
use super::auth::Owner;
use super::{ApiError, ApiResult, Shared};
use crate::routine::{self as r, Every, Routine};
use axum::Json;
use axum::extract::{Path, State};
use serde::Deserialize;
use serde_json::{Value, json};

fn dir(st: &Shared) -> ApiResult<std::path::PathBuf> {
    st.data_dir().ok_or_else(|| ApiError::internal("データの場所が分かりません"))
}

pub async fn list(_: Owner, State(st): State<Shared>) -> ApiResult<Json<Value>> {
    Ok(Json(json!({ "routines": r::load(&dir(&st)?), "busy": st.routine_busy.load(std::sync::atomic::Ordering::SeqCst) })))
}

#[derive(Deserialize)]
pub struct Body {
    title: String,
    prompt: String,
    every: Every,
    #[serde(default = "yes")]
    enabled: bool,
}
fn yes() -> bool {
    true
}

pub async fn add(_: Owner, State(st): State<Shared>, Json(b): Json<Body>) -> ApiResult<Json<Value>> {
    r::check(&b.title, &b.prompt, &b.every).map_err(ApiError::bad_request)?;
    let d = dir(&st)?;
    let mut list = r::load(&d);
    if list.len() >= 30 {
        return Err(ApiError::bad_request("定期タスクは 30 個までです"));
    }
    let now = crate::now_ms();
    let item = Routine { id: format!("r{now:x}"), title: b.title.trim().into(), prompt: b.prompt.trim().into(), every: b.every, enabled: b.enabled, conversation_id: None, last_run_ms: None, last_summary: None, created_ms: now };
    list.push(item.clone());
    r::save(&d, &list).map_err(ApiError::internal)?;
    Ok(Json(json!({ "routine": item })))
}

pub async fn update(_: Owner, State(st): State<Shared>, Path(id): Path<String>, Json(b): Json<Body>) -> ApiResult<Json<Value>> {
    r::check(&b.title, &b.prompt, &b.every).map_err(ApiError::bad_request)?;
    let d = dir(&st)?;
    let mut list = r::load(&d);
    let x = list.iter_mut().find(|x| x.id == id).ok_or_else(|| ApiError::not_found("その定期タスクはありません"))?;
    x.title = b.title.trim().into();
    x.prompt = b.prompt.trim().into();
    x.every = b.every;
    x.enabled = b.enabled;
    let out = x.clone();
    r::save(&d, &list).map_err(ApiError::internal)?;
    Ok(Json(json!({ "routine": out })))
}

pub async fn remove(_: Owner, State(st): State<Shared>, Path(id): Path<String>) -> ApiResult<Json<Value>> {
    let d = dir(&st)?;
    let mut list = r::load(&d);
    list.retain(|x| x.id != id);
    r::save(&d, &list).map_err(ApiError::internal)?;
    Ok(Json(json!({ "ok": true })))
}

/// 今すぐ実行（裏で動かし、すぐ返す。結果はお知らせと会話に出る）
pub async fn run_now(_: Owner, State(st): State<Shared>, Path(id): Path<String>) -> ApiResult<Json<Value>> {
    use std::sync::atomic::Ordering;
    if st.routine_busy.swap(true, Ordering::SeqCst) {
        return Err(ApiError::bad_request("ほかの定期タスクが動いています。終わってからもう一度押してください"));
    }
    let st2 = st.clone();
    tokio::spawn(async move {
        if let Err(e) = r::run(&st2, &id).await {
            tracing::warn!("定期タスクを動かせません: {e}");
        }
        st2.routine_busy.store(false, Ordering::SeqCst);
    });
    Ok(Json(json!({ "ok": true })))
}
