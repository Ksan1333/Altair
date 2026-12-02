//! Altair を最新にする（`crate::selfupdate`。2026-12-02）。PC の窓と Vega から押せる（Vega からも、出先で直したものを入れたいので）。

use super::auth::Caller;
use super::{ApiError, ApiResult, Shared};
use axum::Json;
use axum::extract::State;
use serde::Deserialize;
use serde_json::{Value, json};

/// 今の様子・版・clone があるか
pub async fn status(_caller: Caller, State(st): State<Shared>) -> ApiResult<Json<Value>> {
    let clone = st.home().and_then(|h| crate::selfupdate::clone_dir(&h));
    Ok(Json(json!({
        "version": crate::VERSION,
        "available": clone.is_some(),
        "clone": clone.map(|c| c.to_string_lossy().into_owned()),
        "status": st.update_status(),
    })))
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct StartBody {
    #[serde(default)]
    force: bool,
}

pub async fn start(
    _caller: Caller,
    State(st): State<Shared>,
    body: Option<Json<StartBody>>,
) -> ApiResult<Json<Value>> {
    let force = body.map(|b| b.0.force).unwrap_or(false);
    let s = crate::selfupdate::start(&st, force).map_err(ApiError::bad_request)?;
    Ok(Json(json!({ "status": s })))
}
