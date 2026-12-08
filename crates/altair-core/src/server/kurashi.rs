//! Kurashi（2026-12-07 に Altair へ統合）の API。どれも PC の窓からだけ（`Owner`）。
//!
//! - `GET /api/kurashi/state`・`PUT /api/kurashi/days/{日付}`・`POST /api/kurashi/backup`：記録の読み書き（カレンダーと知識の画面から）。
//!   写真・AI レビュー・週まとめ・相談・設定とガイドの書き換えは 2026-12-08 にやめた（AI に聞くのは会話で）
//! - `GET /api/kurashi/status`・`POST /api/kurashi/import`：AWS の Kurashi から一度だけ写す（Altair の画面の帯から）

use super::auth::Owner;
use super::{ApiError, ApiResult, Shared};
use crate::kurashi as k;
use axum::Json;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use serde_json::{Value, json};
use std::path::PathBuf;

fn dir(st: &Shared) -> ApiResult<PathBuf> {
    st.data_dir().map(|d| k::dir(&d)).ok_or_else(|| ApiError::internal("Altair のデータの場所が分かりません"))
}

fn now_iso() -> String {
    crate::links::notoha::rfc3339(crate::now_ms())
}

fn bad(code: &'static str) -> ApiError {
    ApiError::new(StatusCode::BAD_REQUEST, code, code)
}

pub async fn state(_: Owner, State(st): State<Shared>) -> ApiResult<Json<Value>> {
    let v = k::load(&dir(&st)?);
    Ok(Json(json!({ "days": v["days"], "settings": v["settings"], "guide": v["guide"], "backup": v["meta"]["backup"] })))
}

pub async fn put_day(_: Owner, State(st): State<Shared>, Path(date): Path<String>, Json(body): Json<Value>) -> ApiResult<Json<Value>> {
    k::put_day(&dir(&st)?, &date, &body, crate::now_ms()).map_err(|_| bad("invalid_body"))?;
    Ok(Json(json!({ "ok": true })))
}

/// 「今すぐバックアップ」：KsanHub のバックアップの保存先の `altair\app-backups` に JSON を書く（写真は入れない）
pub async fn backup(_: Owner, State(st): State<Shared>) -> ApiResult<Json<Value>> {
    let home = st.home().ok_or_else(|| ApiError::internal("ホームが分かりません"))?;
    let base = crate::notify::daily::backup_state_path(&crate::home::ksan_home(&home));
    let out = base.parent().map(|p| p.join("altair").join("app-backups")).ok_or_else(|| ApiError::internal("置き場が分かりません"))?;
    let d = dir(&st)?;
    let v = k::load(&d);
    let now = now_iso();
    let body = serde_json::to_string_pretty(&k::backup_json(&v, &now)).unwrap_or_default();
    std::fs::create_dir_all(&out).map_err(ApiError::internal)?;
    let name = format!("kurashi-{}.json", crate::clock::ymd(crate::now_ms(), crate::clock::JST_MS));
    std::fs::write(out.join(&name), &body).map_err(ApiError::internal)?;
    let info = json!({ "at": now, "key": name, "bytes": body.len(), "days": v["days"].as_object().map_or(0, |m| m.len()) });
    let i2 = info.clone();
    k::update(&d, crate::now_ms(), |v| {
        v["meta"]["backup"] = i2;
        Ok(())
    })
    .map_err(ApiError::internal)?;
    let mut r = json!({ "ok": true });
    if let (Some(o), Some(i)) = (r.as_object_mut(), info.as_object()) {
        o.extend(i.clone());
    }
    Ok(Json(r))
}
