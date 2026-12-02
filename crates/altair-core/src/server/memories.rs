//! 記憶の API（仕様書 9 章・VEGA-08）。見る・探す・足す・直す・固定する・消す。PC の窓と Vega の両方から使える

use super::Shared;
use super::auth::Caller;
use super::error::{ApiError, ApiResult};
use crate::db::NewMemory;
use crate::memory::{self, KINDS};
use axum::Json;
use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use serde::Deserialize;
use serde_json::{Value, json};

#[derive(Deserialize)]
pub struct ListQuery {
    q: Option<String>,
}

/// 全部、または探した結果
pub async fn list(
    _caller: Caller,
    State(st): State<Shared>,
    Query(q): Query<ListQuery>,
) -> ApiResult<Json<Value>> {
    let word = q.q.as_deref().map(str::trim).unwrap_or_default();
    let items = if word.is_empty() {
        st.store.memories().map_err(ApiError::internal)?
    } else {
        // 3 文字より短い言葉は trigram で探せないので、文字の一部で探す
        match memory::fts_query(word).filter(|_| word.chars().count() >= 3) {
            Some(fts) => st
                .store
                .search_memories(&fts, 100)
                .map_err(ApiError::internal)?,
            None => st
                .store
                .find_memories_like(word, 100)
                .map_err(ApiError::internal)?,
        }
    };
    Ok(Json(json!({ "items": items })))
}

#[derive(Deserialize)]
pub struct Body {
    kind: Option<String>,
    text: Option<String>,
    pinned: Option<bool>,
}

fn check(kind: Option<&str>, text: Option<&str>) -> ApiResult<Option<String>> {
    if kind.is_some_and(|k| !KINDS.contains(&k)) {
        return Err(ApiError::bad_request("種類が正しくありません"));
    }
    let Some(t) = text else { return Ok(None) };
    let t = memory::tidy(t);
    if t.is_empty() {
        return Err(ApiError::bad_request("中身を入れてください"));
    }
    if memory::is_secret(&t) {
        return Err(ApiError::bad_request(
            "鍵やパスワードらしいものは覚えません",
        ));
    }
    Ok(Some(t))
}

pub async fn add(
    _caller: Caller,
    State(st): State<Shared>,
    Json(b): Json<Body>,
) -> ApiResult<Json<Value>> {
    let text = check(b.kind.as_deref(), b.text.as_deref())?
        .ok_or_else(|| ApiError::bad_request("中身を入れてください"))?;
    let kind = b
        .kind
        .as_deref()
        .unwrap_or_else(|| memory::guess_kind(&text));
    let m = st
        .store
        .add_memory(NewMemory {
            kind,
            text: &text,
            source: "manual",
            ..Default::default()
        })
        .map_err(ApiError::internal)?;
    if b.pinned == Some(true) {
        st.store
            .update_memory(m.id, None, None, Some(true))
            .map_err(ApiError::internal)?;
    }
    let m = st.store.memory(m.id).map_err(ApiError::internal)?;
    Ok(Json(json!({ "memory": m })))
}

pub async fn update(
    _caller: Caller,
    State(st): State<Shared>,
    Path(id): Path<i64>,
    Json(b): Json<Body>,
) -> ApiResult<StatusCode> {
    let text = check(b.kind.as_deref(), b.text.as_deref())?;
    if !st
        .store
        .update_memory(id, b.kind.as_deref(), text.as_deref(), b.pinned)
        .map_err(ApiError::internal)?
    {
        return Err(ApiError::not_found("その記憶はありません"));
    }
    Ok(StatusCode::NO_CONTENT)
}

/// 消す（返事の下の「取り消す」もこれ）
pub async fn remove(
    _caller: Caller,
    State(st): State<Shared>,
    Path(id): Path<i64>,
) -> ApiResult<StatusCode> {
    match st.store.delete_memory(id).map_err(ApiError::internal)? {
        Some(_) => Ok(StatusCode::NO_CONTENT),
        None => Err(ApiError::not_found("その記憶はありません")),
    }
}
