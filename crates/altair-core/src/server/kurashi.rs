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

/// 取り込みの様子（Altair の画面の帯が見る）
pub async fn status(_: Owner, State(st): State<Shared>) -> ApiResult<Json<Value>> {
    let v = k::load(&dir(&st)?);
    let keys = st.keys();
    let remote = keys.has(&crate::keys::target(crate::pctools::KURASHI_URL_KEY)) && keys.has(&crate::keys::target(crate::pctools::KURASHI_TOKEN_KEY));
    Ok(Json(json!({
        "days": v["days"].as_object().map_or(0, |m| m.len()),
        "imported": v["meta"]["imported"],
        "remote": remote,
    })))
}

/// AWS の Kurashi から一度だけ写す（記録・設定・ガイド。写真・週まとめ・相談は 2026-12-08 にやめた）。URL と合言葉は鍵の置き場のものを使う
pub async fn import(_: Owner, State(st): State<Shared>) -> ApiResult<Json<Value>> {
    let keys = st.keys();
    let (Some(base), Some(token)) = (
        keys.read(&crate::keys::target(crate::pctools::KURASHI_URL_KEY)),
        keys.read(&crate::keys::target(crate::pctools::KURASHI_TOKEN_KEY)),
    ) else {
        return Err(ApiError::bad_request("鍵の置き場に Kurashi の URL と合言葉がありません"));
    };
    let base = base.trim().trim_end_matches('/').to_string();
    if !base.starts_with("https://") {
        return Err(ApiError::bad_request("Kurashi の URL は https で始まるものだけ使えます"));
    }
    let auth = format!("Bearer {}", token.trim());
    let client = reqwest::Client::builder().timeout(std::time::Duration::from_secs(60)).build().map_err(ApiError::internal)?;
    let r = client.get(format!("{base}/api/state")).header("authorization", &auth).send().await.map_err(|_| ApiError::bad_request("AWS の Kurashi につながりません"))?;
    if !r.status().is_success() {
        return Err(ApiError::bad_request(format!("AWS の Kurashi を読めません（{}）", r.status())));
    }
    let remote: Value = r.json().await.map_err(ApiError::internal)?;
    let d = dir(&st)?;
    let days = remote["days"].as_object().cloned().unwrap_or_default();
    let n_days = days.len();
    let now = now_iso();
    k::update(&d, crate::now_ms(), |v| {
        for (date, day) in days {
            if k::is_ymd(&date) {
                v["days"][date.as_str()] = k::clean_day(&day);
            }
        }
        for key in ["settings", "guide"] {
            if !remote[key].is_null() {
                v[key] = remote[key].clone();
            }
        }
        v["meta"]["imported"] = json!({ "at": now, "days": n_days });
        Ok(())
    })
    .map_err(ApiError::internal)?;
    Ok(Json(json!({ "ok": true, "days": n_days })))
}
