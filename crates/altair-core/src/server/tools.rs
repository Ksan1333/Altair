//! 会話の道具の一覧と「使う／使わない」（2026-12-04）。仕様書 10 章「会話」の設定。

use super::auth::{Caller, Owner};
use super::{ApiError, ApiResult, Shared};
use axum::Json;
use axum::extract::{Path, State};
use serde::Deserialize;
use serde_json::{Value, json};

/// 一覧（どの道具があり、いま使うか）
pub async fn list(_caller: Caller, State(st): State<Shared>) -> ApiResult<Json<Value>> {
    Ok(Json(view(&st)))
}

fn view(st: &Shared) -> Value {
    let disabled = st.settings().tools.disabled;
    let tools: Vec<Value> = crate::tools::catalog()
        .into_iter()
        .map(|d| {
            json!({
                "name": d.name,
                "summary": d.summary,
                "outbound": d.outbound,
                "confirm": d.confirm,
                "enabled": !disabled.iter().any(|n| n == d.name),
            })
        })
        .collect();
    json!({ "tools": tools })
}

#[derive(Deserialize)]
pub struct Toggle {
    enabled: bool,
}

/// 使う／使わないを変える（持ち主だけ）
pub async fn put(
    _owner: Owner,
    State(st): State<Shared>,
    Path(name): Path<String>,
    Json(t): Json<Toggle>,
) -> ApiResult<Json<Value>> {
    if !crate::tools::catalog().iter().any(|d| d.name == name) {
        return Err(ApiError::not_found("その道具はありません"));
    }
    st.update_settings(|s| {
        let disabled = &mut s.tools.disabled;
        if t.enabled {
            disabled.retain(|n| *n != name);
        } else if !disabled.contains(&name) {
            disabled.push(name.clone());
        }
        s.tools = s.tools.clone().clamped();
    })?;
    Ok(Json(view(&st)))
}
