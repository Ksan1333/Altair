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
    let t = st.settings().tools;
    let browser_write = crate::browser::MODES.into_iter().find(|m| *m == t.browser_write).unwrap_or("deny");
    let disabled = t.disabled.clone();
    let tools: Vec<Value> = crate::tools::catalog()
        .into_iter()
        .map(|d| {
            json!({
                "name": d.name,
                "summary": d.summary,
                "outbound": d.outbound,
                "confirm": d.confirm,
                "enabled": !disabled.iter().any(|n| n == d.name),
                "kit": crate::toolkit::kit_of(d.name),
            })
        })
        .collect();
    // 道具の画面でキットごとのフォルダーにまとめる（基本が先頭）
    let kits: Vec<Value> = std::iter::once(json!({ "id": crate::toolkit::CORE, "label": "基本（いつも使う）" }))
        .chain(crate::toolkit::KITS.iter().map(|(id, label, _)| json!({ "id": id, "label": label })))
        .collect();
    json!({ "tools": tools, "kits": kits, "config": {
        "folders": t.folders,
        "weatherPlace": t.weather_place,
        "weatherLat": t.weather_lat,
        "weatherLon": t.weather_lon,
        "browserWrite": browser_write,
    } })
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Config {
    folders: Vec<String>,
    weather_place: String,
    weather_lat: Option<f64>,
    weather_lon: Option<f64>,
}

/// 探すフォルダーは 10 個まで
pub const FOLDERS_MAX: usize = 10;

/// 道具の設定（探すフォルダー・天気の場所）を変える（持ち主だけ。T5）。選べないフォルダーはフォルダーを選ぶ作業と同じ決まりで断る
pub async fn put_config(
    _owner: Owner,
    State(st): State<Shared>,
    Json(c): Json<Config>,
) -> ApiResult<Json<Value>> {
    let ctx = crate::work::folder::ctx(&st);
    let mut folders: Vec<String> = Vec::new();
    for raw in c.folders.iter().map(|f| f.trim()).filter(|f| !f.is_empty()) {
        let p = crate::work::folder::clean_path(raw);
        if !p.is_dir() {
            return Err(ApiError::bad_request(format!(
                "フォルダーがありません：{raw}"
            )));
        }
        if let Some(why) = crate::folder::refuse_reason(&p, &ctx) {
            return Err(ApiError::bad_request(format!("{raw}：{why}")));
        }
        let s = p.to_string_lossy().to_string();
        if !folders.contains(&s) {
            folders.push(s);
        }
    }
    if folders.len() > FOLDERS_MAX {
        return Err(ApiError::bad_request(format!(
            "探すフォルダーは {FOLDERS_MAX} 個までです"
        )));
    }
    let lat = c.weather_lat.filter(|v| (-90.0..=90.0).contains(v));
    let lon = c.weather_lon.filter(|v| (-180.0..=180.0).contains(v));
    if c.weather_lat.is_some() != lat.is_some() || c.weather_lon.is_some() != lon.is_some() {
        return Err(ApiError::bad_request(
            "緯度は -90〜90、経度は -180〜180 で入れてください",
        ));
    }
    st.update_settings(|s| {
        s.tools.folders = folders.clone();
        s.tools.weather_place = c.weather_place.trim().chars().take(40).collect();
        s.tools.weather_lat = lat;
        s.tools.weather_lon = lon;
    })?;
    Ok(Json(view(&st)))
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

#[derive(Deserialize)]
pub struct BrowserOpen {
    url: String,
}

/// ログイン用に Altair 専用のブラウザの窓を開く（持ち主だけ。2026-12-08）
pub async fn browser_open(_owner: Owner, State(st): State<Shared>, Json(b): Json<BrowserOpen>) -> ApiResult<Json<Value>> {
    crate::browser::open_login(&st, b.url.trim()).map_err(ApiError::bad_request)?;
    Ok(Json(json!({ "ok": true })))
}

#[derive(Deserialize)]
pub struct BrowserMode {
    write: String,
}

/// ブラウザの操作の許可を変える（させない・毎回確認・いつでも許す）
pub async fn browser_mode(_owner: Owner, State(st): State<Shared>, Json(b): Json<BrowserMode>) -> ApiResult<Json<Value>> {
    if !crate::browser::MODES.contains(&b.write.as_str()) {
        return Err(ApiError::bad_request("許可の値が正しくありません"));
    }
    st.update_settings(|s| s.tools.browser_write = b.write.clone())?;
    Ok(Json(view(&st)))
}
