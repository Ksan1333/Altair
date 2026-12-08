//! 自分で作る小さなアプリの API（2026-12-08）。PC の窓からだけ（`Owner`）
use super::auth::Owner;
use super::{ApiError, ApiResult, Shared};
use crate::miniapp::{self as m, MiniApp};
use axum::Json;
use axum::extract::{Path, State};
use serde::Deserialize;
use serde_json::{Value, json};

fn dir(st: &Shared) -> ApiResult<std::path::PathBuf> {
    st.data_dir().ok_or_else(|| ApiError::internal("データの場所が分かりません"))
}

/// 一覧（それぞれのいちばん新しい版を添える。元のアーティファクトが消えたものは出さない）
pub async fn list(_: Owner, State(st): State<Shared>) -> ApiResult<Json<Value>> {
    let apps: Vec<Value> = m::load(&dir(&st)?)
        .into_iter()
        .filter_map(|a| {
            let art = st.store.artifact(&a.artifact_id).ok().flatten()?;
            let version = st.store.artifact_versions(&a.artifact_id).ok()?.last()?.version;
            Some(json!({ "id": a.id, "title": a.title, "artifactId": a.artifact_id, "conversationId": art.conversation_id, "version": version, "createdMs": a.created_ms }))
        })
        .collect();
    Ok(Json(json!({ "apps": apps })))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Add {
    artifact_id: String,
    #[serde(default)]
    title: String,
}

pub async fn add(_: Owner, State(st): State<Shared>, Json(b): Json<Add>) -> ApiResult<Json<Value>> {
    let art = st
        .store
        .artifact(&b.artifact_id)?
        .ok_or_else(|| ApiError::not_found("そのアーティファクトはありません"))?;
    let d = dir(&st)?;
    let mut list = m::load(&d);
    if let Some(a) = list.iter().find(|a| a.artifact_id == art.id) {
        return Ok(Json(json!({ "app": a, "already": true })));
    }
    if list.len() >= m::APPS_MAX {
        return Err(ApiError::bad_request("アプリは 50 個までです"));
    }
    let now = crate::now_ms();
    let title: String = if b.title.trim().is_empty() { art.title.clone() } else { b.title.trim().chars().take(40).collect() };
    let app = MiniApp { id: format!("m{now:x}"), title, artifact_id: art.id.clone(), conversation_id: art.conversation_id.clone(), created_ms: now };
    list.push(app.clone());
    m::save(&d, &list).map_err(ApiError::internal)?;
    Ok(Json(json!({ "app": app })))
}

pub async fn remove(_: Owner, State(st): State<Shared>, Path(id): Path<String>) -> ApiResult<Json<Value>> {
    let d = dir(&st)?;
    let mut list = m::load(&d);
    list.retain(|a| a.id != id);
    m::save(&d, &list).map_err(ApiError::internal)?;
    m::remove_data(&d, &id);
    Ok(Json(json!({ "ok": true })))
}

fn known(d: &std::path::Path, id: &str) -> ApiResult<()> {
    if m::load(d).iter().any(|a| a.id == id) { Ok(()) } else { Err(ApiError::not_found("そのアプリはありません")) }
}

pub async fn get_data(_: Owner, State(st): State<Shared>, Path(id): Path<String>) -> ApiResult<Json<Value>> {
    let d = dir(&st)?;
    known(&d, &id)?;
    Ok(Json(json!({ "data": m::read_data(&d, &id) })))
}

#[derive(Deserialize)]
pub struct Data {
    data: Value,
}

pub async fn put_data(_: Owner, State(st): State<Shared>, Path(id): Path<String>, Json(b): Json<Data>) -> ApiResult<Json<Value>> {
    let d = dir(&st)?;
    known(&d, &id)?;
    m::write_data(&d, &id, &b.data).map_err(ApiError::bad_request)?;
    Ok(Json(json!({ "ok": true })))
}
