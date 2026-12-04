//! Altair を最新にする（`crate::selfupdate`。2026-12-02）。PC の窓と Vega から押せる（Vega からも、出先で直したものを入れたいので）。

use super::auth::Caller;
use super::{ApiError, ApiResult, Shared};
use axum::Json;
use axum::extract::State;
use serde::Deserialize;
use serde_json::{Value, json};

/// 今の様子・版・clone があるか
pub async fn status(_caller: Caller, State(st): State<Shared>) -> ApiResult<Json<Value>> {
    let home = st.home();
    let clone = home.as_deref().and_then(crate::selfupdate::clone_dir);
    let stash_note = home.as_deref().and_then(crate::selfupdate::load_stash_note);
    Ok(Json(json!({
        "version": crate::VERSION,
        "available": clone.is_some(),
        "clone": clone.map(|c| c.to_string_lossy().into_owned()),
        "status": st.update_status(),
        "stashNote": stash_note,
    })))
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct StartBody {
    #[serde(default)]
    force: bool,
    #[serde(default)]
    stash: bool,
}

pub async fn start(
    _caller: Caller,
    State(st): State<Shared>,
    body: Option<Json<StartBody>>,
) -> ApiResult<Json<Value>> {
    let (force, stash) = body
        .map(|b| (b.0.force, b.0.stash))
        .unwrap_or((false, false));
    let s = crate::selfupdate::start(&st, force, stash).map_err(ApiError::bad_request)?;
    Ok(Json(json!({ "status": s })))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn たのみの_stash_は既定で切() {
        let b: StartBody = serde_json::from_str("{}").unwrap();
        assert!(!b.force);
        assert!(!b.stash);
        let b: StartBody = serde_json::from_str(r#"{"force":true,"stash":true}"#).unwrap();
        assert!(b.force);
        assert!(b.stash);
    }
}
