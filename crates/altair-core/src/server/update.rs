//! Altair を最新にする（`crate::selfupdate`。2026-12-02）。PC の窓と Vega から押せる（Vega からも、出先で直したものを入れたいので）。

use super::auth::{Caller, Owner};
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

#[derive(Deserialize, Default)]
pub struct ReleaseQuery {
    /// patch（既定）・minor・major
    #[serde(default)]
    bump: String,
}

/// Release の中身を見る（2026-12-06。PC の窓だけ）：今の版・次の版・CHANGELOG の [Unreleased]・インストーラー名と、今の様子
pub async fn release_preview(
    _owner: Owner,
    State(st): State<Shared>,
    axum::extract::Query(q): axum::extract::Query<ReleaseQuery>,
) -> ApiResult<Json<Value>> {
    let bump = crate::release::Bump::parse(&q.bump)
        .ok_or_else(|| ApiError::bad_request("版の上げ方は patch・minor・major のどれかです"))?;
    let clone = st.home().as_deref().and_then(crate::selfupdate::clone_dir);
    let preview = clone
        .as_deref()
        .map(|c| crate::release::preview(c, bump))
        .transpose()
        .map_err(ApiError::bad_request)?;
    Ok(Json(json!({
        "available": clone.is_some(),
        "preview": preview,
        "status": st.release_status(),
    })))
}

#[derive(Deserialize)]
pub struct ReleaseBody {
    #[serde(default)]
    bump: String,
    /// 画面で確かめた次の版（違えば断る）
    version: String,
}

/// Release する（2026-12-06。PC の窓だけ）。裏で 1〜5 を進め、様子は release_preview で見る
pub async fn release_start(
    _owner: Owner,
    State(st): State<Shared>,
    Json(b): Json<ReleaseBody>,
) -> ApiResult<Json<Value>> {
    let bump = crate::release::Bump::parse(&b.bump)
        .ok_or_else(|| ApiError::bad_request("版の上げ方は patch・minor・major のどれかです"))?;
    tracing::info!("持ち主が Altair {} の Release を始めました", b.version);
    let s = crate::release::start(&st, bump, &b.version).map_err(ApiError::bad_request)?;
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
