//! アーティファクトの API（仕様書 5 章「アーティファクト」）。PC の窓と Vega の両方から使える。
//! - `GET /api/artifacts/{id}`：題名・種類・版の一覧
//! - `GET /api/artifacts/{id}/{版}`：版の中身（コードを見る・写す・保存する）
//! - `GET /api/artifacts/{id}/{版}/view`：見せる文書（画面の iframe が開く）。CSP の sandbox で、Altair とは別の場所として動かす

use super::auth::Caller;
use super::{ApiError, ApiResult, Shared};
use crate::artifact::{Kind, view_csp, view_document};
use axum::Json;
use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, HeaderValue, header};
use axum::response::{IntoResponse, Response};
use serde_json::{Value, json};

pub async fn detail(
    _caller: Caller,
    State(st): State<Shared>,
    Path(id): Path<String>,
) -> ApiResult<Json<Value>> {
    let a = st
        .store
        .artifact(&id)?
        .ok_or_else(|| ApiError::not_found("そのアーティファクトはありません"))?;
    let versions = st.store.artifact_versions(&id)?;
    Ok(Json(json!({ "artifact": a, "versions": versions })))
}

fn body_of(st: &Shared, id: &str, version: i64) -> ApiResult<(crate::db::Artifact, String)> {
    let a = st
        .store
        .artifact(id)?
        .ok_or_else(|| ApiError::not_found("そのアーティファクトはありません"))?;
    let body = st
        .store
        .artifact_body(id, version)?
        .ok_or_else(|| ApiError::not_found("その版はありません"))?;
    Ok((a, body))
}

pub async fn version(
    _caller: Caller,
    State(st): State<Shared>,
    Path((id, version)): Path<(String, i64)>,
) -> ApiResult<Json<Value>> {
    let (a, body) = body_of(&st, &id, version)?;
    Ok(Json(
        json!({ "artifact": a, "version": version, "body": body }),
    ))
}

pub async fn view(
    _caller: Caller,
    State(st): State<Shared>,
    headers: HeaderMap,
    Path((id, version)): Path<(String, i64)>,
    Query(q): Query<std::collections::HashMap<String, String>>,
) -> ApiResult<Response> {
    let (a, body) = body_of(&st, &id, version)?;
    let kind = Kind::parse(&a.kind);
    let mut doc = view_document(kind, &body);
    // HTML には Altair の見た目を下敷きに入れる（アプリが書いた CSS が勝つ。2026-12-08）
    if matches!(kind, Kind::Html) {
        doc = crate::miniapp::in_head(&doc, crate::miniapp::BASE_STYLE);
    }
    // アプリとして開くときは、データを読み書きする取り次ぎ（window.altair）を入れる（2026-12-08）
    if q.get("app").is_some_and(|v| v == "1") {
        doc = crate::miniapp::with_bridge(&doc);
    } else {
        doc = crate::miniapp::in_head(&doc, crate::miniapp::PREVIEW);
    }
    doc = crate::miniapp::in_head(&doc, crate::miniapp::HEIGHT);
    let mut res = doc.into_response();
    let h = res.headers_mut();
    h.insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("text/html; charset=utf-8"),
    );
    // ライブラリ（/artifact-libs/）だけは、開いている所（PC は 127.0.0.1、Vega は tailscale の名前）から読ませる
    let host = headers
        .get(header::HOST)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("");
    if let Ok(v) = HeaderValue::from_str(&view_csp(host)) {
        h.insert(header::CONTENT_SECURITY_POLICY, v);
    }
    // Altair の画面の中でだけ開ける（ほかは x-frame-options: DENY のまま）
    h.insert("x-frame-options", HeaderValue::from_static("SAMEORIGIN"));
    // 版の中身は変わらない
    h.insert(
        header::CACHE_CONTROL,
        HeaderValue::from_static("private, max-age=86400"),
    );
    Ok(res)
}
