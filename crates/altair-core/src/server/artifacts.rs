//! アーティファクトの API（仕様書 5 章「アーティファクト」）。PC の窓と Vega の両方から使える。
//! - `GET /api/artifacts/{id}`：題名・種類・版の一覧
//! - `GET /api/artifacts/{id}/{版}`：版の中身（コードを見る・写す・保存する）
//! - `GET /api/artifacts/{id}/{版}/view`：見せる文書（画面の iframe が開く）。CSP の sandbox で、Altair とは別の場所として動かす

use super::auth::Caller;
use super::{ApiError, ApiResult, Shared};
use crate::artifact::{Kind, VIEW_CSP, view_document};
use axum::Json;
use axum::extract::{Path, State};
use axum::http::{HeaderValue, header};
use axum::response::{IntoResponse, Response};
use serde_json::{Value, json};

pub async fn detail(_caller: Caller, State(st): State<Shared>, Path(id): Path<String>) -> ApiResult<Json<Value>> {
    let a = st.store.artifact(&id)?.ok_or_else(|| ApiError::not_found("そのアーティファクトはありません"))?;
    let versions = st.store.artifact_versions(&id)?;
    Ok(Json(json!({ "artifact": a, "versions": versions })))
}

fn body_of(st: &Shared, id: &str, version: i64) -> ApiResult<(crate::db::Artifact, String)> {
    let a = st.store.artifact(id)?.ok_or_else(|| ApiError::not_found("そのアーティファクトはありません"))?;
    let body = st.store.artifact_body(id, version)?.ok_or_else(|| ApiError::not_found("その版はありません"))?;
    Ok((a, body))
}

pub async fn version(_caller: Caller, State(st): State<Shared>, Path((id, version)): Path<(String, i64)>) -> ApiResult<Json<Value>> {
    let (a, body) = body_of(&st, &id, version)?;
    Ok(Json(json!({ "artifact": a, "version": version, "body": body })))
}

pub async fn view(_caller: Caller, State(st): State<Shared>, Path((id, version)): Path<(String, i64)>) -> ApiResult<Response> {
    let (a, body) = body_of(&st, &id, version)?;
    let doc = view_document(Kind::parse(&a.kind), &body);
    let mut res = doc.into_response();
    let h = res.headers_mut();
    h.insert(header::CONTENT_TYPE, HeaderValue::from_static("text/html; charset=utf-8"));
    h.insert(header::CONTENT_SECURITY_POLICY, HeaderValue::from_static(VIEW_CSP));
    // Altair の画面の中でだけ開ける（ほかは x-frame-options: DENY のまま）
    h.insert("x-frame-options", HeaderValue::from_static("SAMEORIGIN"));
    // 版の中身は変わらない
    h.insert(header::CACHE_CONTROL, HeaderValue::from_static("private, max-age=86400"));
    Ok(res)
}
