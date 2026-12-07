//! Kurashi（2026-12-07 に Altair へ統合）の画面と API。どれも PC の窓からだけ（`Owner`）。
//!
//! - `GET /kurashi/`：Kurashi の画面（`assets/kurashi/app.html`）。Altair の画面の iframe で開く
//! - `/api/kurashi/…`：前の Kurashi の `/api/…` と同じ形（state・sync・days・settings・guide・review・weekly・chat・photo・backup）
//! - `GET /api/kurashi/status`・`POST /api/kurashi/import`：AWS の Kurashi から一度だけ写す（Altair の画面の帯から）

use super::auth::Owner;
use super::{ApiError, ApiResult, Shared};
use crate::kurashi::{self as k, ai};
use axum::Json;
use axum::body::Body;
use axum::extract::{Path, Query, State};
use axum::http::{HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use base64::Engine as _;
use serde::Deserialize;
use serde_json::{Value, json};
use std::path::PathBuf;

const PAGE: &str = include_str!("../../assets/kurashi/app.html");
const ICON: &str = include_str!("../../assets/kurashi/icon.svg");
/// Kurashi の画面は 1 つの HTML の中にスクリプトがあるので、この画面だけ inline を許す（外へは通信しない）
const CSP: &str = "default-src 'self'; img-src 'self' data: blob:; style-src 'self' 'unsafe-inline'; script-src 'self' 'unsafe-inline'; connect-src 'self'; base-uri 'none'; form-action 'self'; frame-ancestors 'self'";
/// 写真の大きさの上限（前の Kurashi と同じ）
const PHOTO_MAX: usize = 3 * 1024 * 1024;

fn dir(st: &Shared) -> ApiResult<PathBuf> {
    st.data_dir().map(|d| k::dir(&d)).ok_or_else(|| ApiError::internal("Altair のデータの場所が分かりません"))
}

fn now_iso() -> String {
    crate::links::notoha::rfc3339(crate::now_ms())
}

fn bad(code: &'static str) -> ApiError {
    ApiError::new(StatusCode::BAD_REQUEST, code, code)
}

pub async fn page(_: Owner) -> Response {
    let mut res = Response::new(Body::from(PAGE));
    let h = res.headers_mut();
    h.insert(header::CONTENT_TYPE, HeaderValue::from_static("text/html; charset=utf-8"));
    h.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-cache"));
    h.insert(header::CONTENT_SECURITY_POLICY, HeaderValue::from_static(CSP));
    h.insert("x-frame-options", HeaderValue::from_static("SAMEORIGIN"));
    res
}

pub async fn icon(_: Owner) -> Response {
    ([(header::CONTENT_TYPE, "image/svg+xml")], ICON).into_response()
}

/// AI の様子（鍵は Altair の鍵の置き場の Claude。画面には「サーバーで設定済み」と見せる）
fn ai_info(st: &Shared) -> Value {
    let has = st.keys().has(&crate::keys::target(crate::relay::ANTHROPIC));
    json!({ "ai": has, "aiKeyHint": null, "aiKeySource": if has { Value::from("env") } else { Value::Null } })
}

pub async fn state(_: Owner, State(st): State<Shared>) -> ApiResult<Json<Value>> {
    let v = k::load(&dir(&st)?);
    let mut out = json!({
        "days": v["days"], "settings": v["settings"], "weeks": v["weeks"], "guide": v["guide"], "chat": v["chat"],
        "backup": v["meta"]["backup"], "photos": true, "pushDevices": 0, "pushList": [], "tick": null,
        "cursor": crate::now_ms(),
    });
    if let (Some(o), Some(a)) = (out.as_object_mut(), ai_info(&st).as_object()) {
        o.extend(a.clone());
    }
    Ok(Json(out))
}

#[derive(Deserialize)]
pub struct SyncQuery {
    since: Option<f64>,
}

/// 差分：前回から変わっていなければ空、変わっていれば全部を読み直させる（この PC の中なので軽い）
pub async fn sync(_: Owner, State(st): State<Shared>, Query(q): Query<SyncQuery>) -> ApiResult<Json<Value>> {
    let rev = k::load(&dir(&st)?)["rev"].as_i64().unwrap_or(0);
    let since = q.since.unwrap_or(0.0) as i64;
    if since < rev {
        return Ok(Json(json!({ "full": true })));
    }
    Ok(Json(json!({ "cursor": crate::now_ms(), "keys": [], "days": {}, "weeks": {}, "tick": null })))
}

pub async fn ping(_: Owner) -> Json<Value> {
    Json(json!({ "ok": true }))
}

pub async fn put_day(_: Owner, State(st): State<Shared>, Path(date): Path<String>, Json(body): Json<Value>) -> ApiResult<Json<Value>> {
    k::put_day(&dir(&st)?, &date, &body, crate::now_ms()).map_err(|_| bad("invalid_body"))?;
    Ok(Json(json!({ "ok": true })))
}

pub async fn put_settings(_: Owner, State(st): State<Shared>, Json(body): Json<Value>) -> ApiResult<Json<Value>> {
    if !k::valid_settings(&body) {
        return Err(bad("invalid_body"));
    }
    k::update(&dir(&st)?, crate::now_ms(), |v| {
        v["settings"] = body;
        Ok(())
    })
    .map_err(ApiError::internal)?;
    Ok(Json(json!({ "ok": true })))
}

pub async fn put_guide(_: Owner, State(st): State<Shared>, Json(body): Json<Value>) -> ApiResult<Json<Value>> {
    if !k::valid_guide(&body) {
        return Err(bad("invalid_body"));
    }
    let sections: Vec<Value> = body["sections"].as_array().into_iter().flatten().map(k::clean_section).collect();
    let data = json!({ "sections": sections, "updatedAt": now_iso() });
    k::update(&dir(&st)?, crate::now_ms(), |v| {
        v["guide"] = data;
        Ok(())
    })
    .map_err(ApiError::internal)?;
    Ok(Json(json!({ "ok": true })))
}

/// Altair の鍵の置き場の Claude を使うので、Kurashi の画面からは鍵を入れない
pub async fn apikey(_: Owner) -> ApiError {
    ApiError::new(StatusCode::BAD_REQUEST, "managed_by_altair", "Claude の鍵は Altair の設定の鍵の置き場で入れます")
}

fn ai_fail(e: &ai::AiError) -> Response {
    (StatusCode::BAD_GATEWAY, Json(e.to_json())).into_response()
}

pub async fn review(_: Owner, State(st): State<Shared>, Path(date): Path<String>, Json(body): Json<Value>) -> ApiResult<Response> {
    if !k::is_ymd(&date) {
        return Err(bad("invalid_body"));
    }
    let summary: String = body["summary"].as_str().unwrap_or_default().chars().take(8000).collect();
    if summary.is_empty() {
        return Err(bad("invalid_body"));
    }
    let d = dir(&st)?;
    let photos = k::load(&d)["days"][date.as_str()]["photos"].clone();
    let mut content = Vec::new();
    for (meal, key) in photos.as_object().into_iter().flatten().take(4) {
        let Some(bytes) = key.as_str().and_then(|key| k::photo_path(&d, key)).and_then(|p| std::fs::read(p).ok()) else { continue };
        let label = match meal.as_str() {
            "breakfast" => "朝ごはん",
            "lunch" => "昼ごはん",
            "supper" => "夜ごはん",
            _ => "間食",
        };
        content.push(json!({ "type": "text", "text": format!("{label}の写真:") }));
        content.push(json!({ "type": "image", "source": { "type": "base64", "media_type": "image/jpeg", "data": base64::engine::general_purpose::STANDARD.encode(bytes) } }));
    }
    let n_photos = content.len() / 2;
    content.push(json!({ "type": "text", "text": summary }));
    let (text, model) = match ai::ask(&st, ai::REVIEW_SYSTEM, Value::Array(content), Some(ai::REVIEW_HEADS)).await {
        Ok(x) => x,
        Err(e) => return Ok(ai_fail(&e)),
    };
    let review = json!({ "text": text, "at": now_iso(), "model": model, "photos": n_photos });
    let r = review.clone();
    k::update(&d, crate::now_ms(), |v| {
        if v["days"][date.as_str()].is_null() {
            v["days"][date.as_str()] = k::clean_day(&json!({}));
        }
        v["days"][date.as_str()]["review"] = r;
        Ok(())
    })
    .map_err(ApiError::internal)?;
    Ok(Json(json!({ "review": review })).into_response())
}

pub async fn weekly(_: Owner, State(st): State<Shared>, Path(week): Path<String>, Json(body): Json<Value>) -> ApiResult<Response> {
    if !k::is_ymd(&week) {
        return Err(bad("invalid_body"));
    }
    let summary: String = body["summary"].as_str().unwrap_or_default().chars().take(16000).collect();
    if summary.is_empty() {
        return Err(bad("invalid_body"));
    }
    let (text, model) = match ai::ask(&st, ai::WEEKLY_SYSTEM, json!(summary), None).await {
        Ok(x) => x,
        Err(e) => return Ok(ai_fail(&e)),
    };
    let data = json!({ "text": text, "at": now_iso(), "model": model });
    let w = data.clone();
    k::update(&dir(&st)?, crate::now_ms(), |v| {
        v["weeks"][week.as_str()] = w;
        Ok(())
    })
    .map_err(ApiError::internal)?;
    Ok(Json(json!({ "week": data })).into_response())
}

pub async fn chat(_: Owner, State(st): State<Shared>, Json(body): Json<Value>) -> ApiResult<Response> {
    let message: String = body["message"].as_str().unwrap_or_default().trim().chars().take(2000).collect();
    if message.is_empty() {
        return Err(bad("invalid_body"));
    }
    let guide: Vec<Value> = body["guide"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|x| x["id"].is_string() && x["title"].is_string() && x["body"].is_string())
        .take(40)
        .cloned()
        .collect();
    let d = dir(&st)?;
    let history = k::load(&d)["chat"].as_array().cloned().unwrap_or_default();
    let (reply, changes, new_guide) = match ai::chat(&st, &history, &message, body["context"].as_str().unwrap_or_default(), guide).await {
        Ok(x) => x,
        Err(e) => return Ok(ai_fail(&e)),
    };
    let now = now_iso();
    let saved_guide = new_guide.map(|s| json!({ "sections": s, "updatedAt": now })).filter(k::valid_guide);
    let mut stored = history;
    stored.push(json!({ "role": "user", "text": message, "at": now }));
    let mut a = json!({ "role": "assistant", "text": reply, "at": now });
    if !changes.is_empty() {
        a["changes"] = json!(changes);
    }
    stored.push(a);
    let skip = stored.len().saturating_sub(30);
    let stored: Vec<Value> = stored.into_iter().skip(skip).collect();
    let (s2, g2) = (stored.clone(), saved_guide.clone());
    k::update(&d, crate::now_ms(), |v| {
        v["chat"] = json!(s2);
        if let Some(g) = g2 {
            v["guide"] = g;
        }
        Ok(())
    })
    .map_err(ApiError::internal)?;
    Ok(Json(json!({ "reply": reply, "changes": changes, "guide": saved_guide, "messages": stored })).into_response())
}

pub async fn clear_chat(_: Owner, State(st): State<Shared>) -> ApiResult<Json<Value>> {
    k::update(&dir(&st)?, crate::now_ms(), |v| {
        v["chat"] = json!([]);
        Ok(())
    })
    .map_err(ApiError::internal)?;
    Ok(Json(json!({ "ok": true })))
}

fn meal_ok(meal: &str) -> bool {
    k::MEALS.contains(&meal)
}

pub async fn put_photo(_: Owner, State(st): State<Shared>, Path((date, meal)): Path<(String, String)>, Json(body): Json<Value>) -> ApiResult<Json<Value>> {
    if !k::is_ymd(&date) || !meal_ok(&meal) {
        return Err(bad("bad_image"));
    }
    let b64 = body["data"].as_str().unwrap_or_default().trim_start_matches("data:image/jpeg;base64,");
    let buf = base64::engine::general_purpose::STANDARD.decode(b64).map_err(|_| bad("bad_image"))?;
    if buf.len() < 100 || buf.len() > PHOTO_MAX || buf[0] != 0xff || buf[1] != 0xd8 {
        return Err(bad("bad_image"));
    }
    let d = dir(&st)?;
    let key = format!("photos/{date}/{meal}-{}.jpg", crate::now_ms());
    let path = k::photo_path(&d, &key).ok_or_else(|| bad("bad_image"))?;
    if let Some(p) = path.parent() {
        std::fs::create_dir_all(p).map_err(ApiError::internal)?;
    }
    std::fs::write(&path, &buf).map_err(ApiError::internal)?;
    let k2 = key.clone();
    let old = k::update(&d, crate::now_ms(), |v| {
        if v["days"][date.as_str()].is_null() {
            v["days"][date.as_str()] = k::clean_day(&json!({}));
        }
        let old = v["days"][date.as_str()]["photos"][meal.as_str()].as_str().map(String::from);
        v["days"][date.as_str()]["photos"][meal.as_str()] = json!(k2);
        Ok(old)
    })
    .map_err(ApiError::internal)?;
    if let Some(p) = old.filter(|o| *o != key).and_then(|o| k::photo_path(&d, &o)) {
        let _ = std::fs::remove_file(p);
    }
    Ok(Json(json!({ "key": key })))
}

pub async fn get_photo(_: Owner, State(st): State<Shared>, Path((date, meal)): Path<(String, String)>) -> ApiResult<Response> {
    let d = dir(&st)?;
    let key = k::load(&d)["days"][date.as_str()]["photos"][meal.as_str()].as_str().map(String::from);
    let bytes = key
        .and_then(|key| k::photo_path(&d, &key))
        .and_then(|p| std::fs::read(p).ok())
        .ok_or_else(|| ApiError::not_found("写真がありません"))?;
    Ok(([(header::CONTENT_TYPE, "image/jpeg"), (header::CACHE_CONTROL, "private, max-age=86400")], bytes).into_response())
}

pub async fn delete_photo(_: Owner, State(st): State<Shared>, Path((date, meal)): Path<(String, String)>) -> ApiResult<Json<Value>> {
    let d = dir(&st)?;
    let old = k::update(&d, crate::now_ms(), |v| {
        let photos = &mut v["days"][date.as_str()]["photos"];
        Ok(photos.as_object_mut().and_then(|m| m.remove(meal.as_str())).and_then(|x| x.as_str().map(String::from)))
    })
    .map_err(ApiError::internal)?;
    if let Some(p) = old.and_then(|o| k::photo_path(&d, &o)) {
        let _ = std::fs::remove_file(p);
    }
    Ok(Json(json!({ "ok": true })))
}

/// スマホの通知は Altair の声かけに置き換えたので、画面には「使えない」と返す
pub async fn push_gone(_: Owner) -> ApiError {
    ApiError::not_found("通知は Altair のお知らせで出します")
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

/// AWS の Kurashi から一度だけ写す（記録・設定・週まとめ・ガイド・相談と、食事の写真）。URL と合言葉は鍵の置き場のものを使う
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
    // 写真を先に写す（写せなかった写真は記録から外す）
    let mut days = remote["days"].as_object().cloned().unwrap_or_default();
    let (mut photos, mut lost) = (0, 0);
    for (date, day) in days.iter_mut() {
        let list: Vec<(String, String)> = day["photos"].as_object().into_iter().flatten().filter_map(|(m, key)| Some((m.clone(), key.as_str()?.to_string()))).collect();
        for (meal, key) in list {
            let got = match k::photo_path(&d, &key) {
                Some(path) if meal_ok(&meal) => match client.get(format!("{base}/api/photo/{date}/{meal}")).header("authorization", &auth).send().await {
                    Ok(r) if r.status().is_success() => match r.bytes().await {
                        Ok(b) => path.parent().is_some_and(|p| std::fs::create_dir_all(p).is_ok()) && std::fs::write(&path, &b).is_ok(),
                        Err(_) => false,
                    },
                    _ => false,
                },
                _ => false,
            };
            if got {
                photos += 1;
            } else {
                lost += 1;
                if let Some(m) = day["photos"].as_object_mut() {
                    m.remove(&meal);
                }
            }
        }
    }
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
        if let Some(w) = remote["weeks"].as_object() {
            for (wk, x) in w {
                v["weeks"][wk.as_str()] = x.clone();
            }
        }
        if remote["chat"].as_array().is_some_and(|a| !a.is_empty()) {
            v["chat"] = remote["chat"].clone();
        }
        v["meta"]["imported"] = json!({ "at": now, "days": n_days, "photos": photos, "lost": lost });
        Ok(())
    })
    .map_err(ApiError::internal)?;
    Ok(Json(json!({ "ok": true, "days": n_days, "photos": photos, "lost": lost })))
}
