//! KsanHub のアプリの一覧と、アプリを開く（`catalog.json` を読むだけ。書き換えない。2026-12-03）。

use super::auth::{Caller, Owner};
use super::{ApiError, ApiResult, Shared};
use axum::Json;
use axum::extract::{Path, State};
use serde_json::{Value, json};

/// この PC の KsanHub のアプリの一覧。読むだけで、入れる・消すはしない。
/// 「入っているか」は launch のパスを環境変数で展開し、そのファイルがあるかで決める。
/// 本物の環境変数を読むのはここだけ（展開そのものは `crate::ksanhub::expand` の純粋な関数）。
pub async fn list(_caller: Caller, State(st): State<Shared>) -> ApiResult<Json<Value>> {
    let Some(home) = st.home() else {
        return Ok(Json(
            json!({ "apps": [], "reason": "ホームのフォルダーが分かりません" }),
        ));
    };
    let vars = crate::ksanhub::env_vars();
    let (apps, reason) = crate::ksanhub::list(&home, &vars);
    Ok(Json(json!({ "apps": apps, "reason": reason })))
}

/// アプリを開く（持ち主だけ）。要求の id で catalog を引き、catalog にある exe か URL だけを開く。
/// 画面から送られたパスや URL は使わない。Altair 自身・見つからない・開けないものは断る。
pub async fn open(
    _owner: Owner,
    State(st): State<Shared>,
    Path(id): Path<String>,
) -> ApiResult<Json<Value>> {
    if id == "altair" {
        return Err(ApiError::forbidden("Altair 自身は Altair からは開けません"));
    }
    let Some(home) = st.home() else {
        return Err(ApiError::not_found("ホームのフォルダーが分かりません"));
    };
    let Some(target) = crate::ksanhub::launch_target(&home, &crate::ksanhub::env_vars(), &id)
    else {
        return Err(ApiError::not_found(
            "そのアプリは見つからないか、入っていません",
        ));
    };
    // URL の安全確認は HTTP の口でも先に済ませ、断り方を変える（内部エラーにしない）
    if let crate::ksanhub::LaunchTarget::Url(url) = &target
        && !crate::ksanhub::url_is_safe(url)
    {
        return Err(ApiError::bad_request("この URL は開けません"));
    }
    crate::ksanhub::open_target(&target).map_err(ApiError::internal)?;
    Ok(Json(json!({ "ok": true })))
}

/// アプリの画面用の一覧（KsanHub と同じ見せ方。組・説明・特徴・技術・必要なもの・終了したもの）
pub async fn view(_caller: Caller, State(st): State<Shared>) -> ApiResult<Json<Value>> {
    let Some(home) = st.home() else {
        return Ok(Json(json!({ "groups": [], "apps": [], "ended": [], "reason": "ホームのフォルダーが分かりません" })));
    };
    Ok(Json(crate::ksanhub::view(&home, &crate::ksanhub::env_vars())))
}

/// アプリのアイコン（catalog の icons/ の中だけ）
pub async fn icon(_caller: Caller, State(st): State<Shared>, Path(id): Path<String>) -> ApiResult<axum::response::Response> {
    use axum::response::IntoResponse;
    let home = st.home().ok_or_else(|| ApiError::not_found("ホームのフォルダーが分かりません"))?;
    let (bytes, ty) = crate::ksanhub::icon(&home, &id).ok_or_else(|| ApiError::not_found("アイコンがありません"))?;
    Ok(([(axum::http::header::CONTENT_TYPE, ty), (axum::http::header::CACHE_CONTROL, "private, max-age=3600")], bytes).into_response())
}
