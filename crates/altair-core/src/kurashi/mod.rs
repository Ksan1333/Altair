//! Kurashi（食事・運動の習慣の記録）。2026-12-07 に AWS の Web アプリから Altair に統合した
//! （ユーザーの希望「Altair の最終目的は身の回りの世話をできる AI にすることだから統合でいい。AI レビューと食事の写真は使ってる」）。
//!
//! - データは Altair のデータの場所の `kurashi/data.json`（記録・設定・週まとめ・ガイド・相談の履歴）と `kurashi/photos/`（食事の写真）
//! - 画面は Kurashi の `app.html` をほぼそのまま使い（`assets/kurashi/`）、Altair の画面の中の iframe で `/kurashi/` を開く
//! - API は前の Kurashi と同じ形で `/api/kurashi/…`（`server/kurashi.rs`）。AI は Altair の中継の Claude（`/anthropic/messages`）を使い、Claude 財布で数える
//! - スマホへのリマインド（Web Push）は、Altair の声かけ（`notify/apps.rs`）に置き換えた
//! - AWS の Kurashi のデータは「AWS の Kurashi から写す」（`import`）で一度だけ取り込む

pub mod ai;
pub mod remind;

use serde_json::{Map, Value, json};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

/// 書き換えは 1 つずつ（読む→直す→書くの間に、ほかの書き換えを入れない）
static LOCK: Mutex<()> = Mutex::new(());

pub fn dir(data_dir: &Path) -> PathBuf {
    data_dir.join("kurashi")
}

fn data_path(dir: &Path) -> PathBuf {
    dir.join("data.json")
}

/// 空の Kurashi
pub fn empty() -> Value {
    json!({ "days": {}, "settings": null, "weeks": {}, "guide": null, "chat": [], "meta": {}, "rev": 0 })
}

/// 今の記録を読む（なければ空）
pub fn load(dir: &Path) -> Value {
    std::fs::read_to_string(data_path(dir))
        .ok()
        .and_then(|t| serde_json::from_str::<Value>(&t).ok())
        .filter(Value::is_object)
        .unwrap_or_else(empty)
}

/// 記録を直して書く（f が Err を返したら書かない）。書いたら rev（最後に変えた時刻）を進める
pub fn update<T>(dir: &Path, now_ms: i64, f: impl FnOnce(&mut Value) -> Result<T, String>) -> Result<T, String> {
    let _g = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut v = load(dir);
    let out = f(&mut v)?;
    v["rev"] = json!(now_ms);
    std::fs::create_dir_all(dir).map_err(|e| format!("Kurashi のフォルダーを作れません（{e}）"))?;
    let tmp = dir.join("data.json.tmp");
    std::fs::write(&tmp, serde_json::to_vec(&v).unwrap_or_default()).map_err(|e| format!("Kurashi の記録を書けません（{e}）"))?;
    std::fs::rename(&tmp, data_path(dir)).map_err(|e| format!("Kurashi の記録を書けません（{e}）"))?;
    Ok(out)
}

/// その日の記録を置き換える（形を確かめてから）
pub fn put_day(dir: &Path, date: &str, day: &Value, now_ms: i64) -> Result<(), String> {
    if !is_ymd(date) || !valid_day(day) {
        return Err("記録の形が正しくありません（長すぎる・数が多すぎるなど）".into());
    }
    let clean = clean_day(day);
    update(dir, now_ms, |v| {
        v["days"][date] = clean;
        Ok(())
    })
}

pub fn is_ymd(s: &str) -> bool {
    let b = s.as_bytes();
    b.len() == 10
        && b[4] == b'-'
        && b[7] == b'-'
        && b.iter().enumerate().all(|(i, c)| i == 4 || i == 7 || c.is_ascii_digit())
}

fn key_ok(k: &str, max: usize) -> bool {
    !k.is_empty() && k.len() <= max && k.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
}

pub const MEALS: &[&str] = &["breakfast", "lunch", "supper", "snack"];

/// 写真の置き場の名前（`photos/YYYY-MM-DD/<食事>-<数字>.jpg`）か
pub fn photo_key_ok(k: &str) -> bool {
    let Some(rest) = k.strip_prefix("photos/") else { return false };
    let Some((date, file)) = rest.split_once('/') else { return false };
    let Some(stem) = file.strip_suffix(".jpg") else { return false };
    let Some((meal, n)) = stem.split_once('-') else { return false };
    is_ymd(date) && !meal.is_empty() && meal.chars().all(|c| c.is_ascii_lowercase()) && !n.is_empty() && n.chars().all(|c| c.is_ascii_digit())
}

/// 前の Kurashi の validDay と同じ確かめ
pub fn valid_day(d: &Value) -> bool {
    let Some(o) = d.as_object() else { return false };
    let obj = |k: &str| o.get(k).is_none_or(|v| v.is_object());
    if !obj("checks") || !obj("nums") || !obj("meals") || !obj("photos") {
        return false;
    }
    if o.get("memo").is_some_and(|m| !m.is_string() || m.as_str().is_some_and(|s| s.chars().count() > 1000)) {
        return false;
    }
    for (k, v) in d["nums"].as_object().into_iter().flatten() {
        if !key_ok(k, 40) || !v.as_f64().is_some_and(|n| n.is_finite() && (0.0..1_000_000.0).contains(&n)) {
            return false;
        }
    }
    if o.get("cheat").is_some_and(|c| !c.is_null() && !c.is_boolean()) {
        return false;
    }
    for (k, v) in d["meals"].as_object().into_iter().flatten() {
        if k.is_empty() || k.len() > 20 || !k.chars().all(|c| c.is_ascii_lowercase()) || !v.as_str().is_some_and(|s| s.chars().count() <= 300) {
            return false;
        }
    }
    for (k, v) in d["photos"].as_object().into_iter().flatten() {
        if !MEALS.contains(&k.as_str()) || !v.as_str().is_some_and(photo_key_ok) {
            return false;
        }
    }
    if let Some(r) = o.get("review").filter(|r| !r.is_null())
        && !r["text"].as_str().is_some_and(|t| t.chars().count() <= 6000)
    {
        return false;
    }
    let ex = d["ex"].as_array().map(Vec::as_slice).unwrap_or(&[]);
    if o.get("ex").is_some_and(|e| !e.is_array()) || ex.len() > 30 {
        return false;
    }
    let num_ok = |v: &Value, max: i64| v.is_null() || v.as_i64().is_some_and(|n| n > 0 && n <= max);
    for e in ex {
        let name = e["name"].as_str().unwrap_or_default();
        if !e["id"].as_str().is_some_and(|s| s.len() <= 20) || name.is_empty() || name.chars().count() > 40 || !num_ok(&e["min"], 600) || !num_ok(&e["reps"], 1000) || !num_ok(&e["sets"], 50) {
            return false;
        }
    }
    if o.get("weight").is_some_and(|w| !w.is_null() && !w.as_f64().is_some_and(|w| (30.0..=200.0).contains(&w))) {
        return false;
    }
    if o.get("todos").is_some_and(|t| !t.as_array().is_some_and(|a| a.len() <= 50)) {
        return false;
    }
    serde_json::to_string(d).map(|s| s.len()).unwrap_or(usize::MAX) < 20000
}

/// 記録の項目をそろえる（知らない項目は捨てる）
pub fn clean_day(d: &Value) -> Value {
    let or = |k: &str, def: Value| if d[k].is_null() { def } else { d[k].clone() };
    json!({
        "checks": or("checks", json!({})), "weight": d["weight"].clone(), "todos": or("todos", json!([])),
        "memo": or("memo", json!("")), "meals": or("meals", json!({})), "review": d["review"].clone(),
        "nums": or("nums", json!({})), "cheat": d["cheat"].clone(), "photos": or("photos", json!({})), "ex": or("ex", json!([])),
    })
}

/// 前の Kurashi の validSettings と同じ確かめ
pub fn valid_settings(s: &Value) -> bool {
    let Some(o) = s.as_object() else { return false };
    if let Some(h) = o.get("habits") {
        let Some(a) = h.as_array().filter(|a| a.len() <= 60) else { return false };
        for h in a {
            if !h["k"].as_str().is_some_and(|k| key_ok(k, 40)) || !h["t"].as_str().is_some_and(|t| !t.is_empty() && t.chars().count() <= 80) {
                return false;
            }
            if !h["perWeek"].is_null() && !h["perWeek"].as_i64().is_some_and(|n| (1..=7).contains(&n)) {
                return false;
            }
        }
    }
    if !s["goalWeight"].is_null() && !s["goalWeight"].as_f64().is_some_and(|w| (30.0..=200.0).contains(&w)) {
        return false;
    }
    if let Some(l) = o.get("labs") {
        let Some(a) = l.as_array().filter(|a| a.len() <= 200) else { return false };
        if !a.iter().all(|x| x["date"].as_str().is_some_and(is_ymd)) {
            return false;
        }
    }
    serde_json::to_string(s).map(|t| t.len()).unwrap_or(usize::MAX) < 60000
}

/// ガイドの確かめ（セクション 40 まで・id は重ならない）
pub fn valid_guide(g: &Value) -> bool {
    let Some(a) = g["sections"].as_array().filter(|a| a.len() <= 40) else { return false };
    let mut ids = std::collections::HashSet::new();
    a.iter().all(|x| {
        let id = x["id"].as_str().unwrap_or_default();
        !id.is_empty()
            && id.len() <= 40
            && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
            && ids.insert(id.to_string())
            && x["title"].as_str().is_some_and(|t| !t.trim().is_empty() && t.chars().count() <= 60)
            && x["body"].as_str().is_some_and(|b| b.chars().count() <= 4000)
    })
}

pub fn clean_section(x: &Value) -> Value {
    let mut m = Map::new();
    for k in ["id", "title", "body"] {
        m.insert(k.into(), x[k].clone());
    }
    if x["open"].as_bool() == Some(true) {
        m.insert("open".into(), json!(true));
    }
    Value::Object(m)
}

/// 写真のファイルの場所（置き場の名前を確かめてから）
pub fn photo_path(dir: &Path, key: &str) -> Option<PathBuf> {
    photo_key_ok(key).then(|| dir.join(key))
}

/// バックアップに書く中身（前の Kurashi の runBackup と同じ形。写真は入れない）
pub fn backup_json(v: &Value, now_iso: &str) -> Value {
    json!({ "exportedAt": now_iso, "settings": v["settings"], "days": v["days"], "weeks": v["weeks"], "guide": v["guide"] })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp() -> PathBuf {
        std::env::temp_dir().join(format!("altair-kurashi-test-{}", crate::new_id()))
    }

    #[test]
    fn 記録を書いて読み直せる_形の正しくない記録は断る() {
        let d = tmp();
        assert_eq!(load(&d)["days"], json!({}));
        put_day(&d, "2026-12-07", &json!({ "weight": 70.5, "meals": { "lunch": "定食" }, "extra": 1 }), 1000).unwrap();
        let v = load(&d);
        assert_eq!(v["days"]["2026-12-07"]["weight"], 70.5);
        assert_eq!(v["days"]["2026-12-07"]["meals"]["lunch"], "定食");
        assert!(v["days"]["2026-12-07"].get("extra").is_none());
        assert_eq!(v["rev"], 1000);
        assert!(put_day(&d, "2026-12-07", &json!({ "weight": 500 }), 0).is_err());
        assert!(put_day(&d, "2026-12-07", &json!({ "photos": { "lunch": "../../x.jpg" } }), 0).is_err());
        assert!(put_day(&d, "12-07", &json!({}), 0).is_err());
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn 写真の置き場の名前はフォルダーの外を指せない() {
        assert!(photo_key_ok("photos/2026-12-07/lunch-1733550000000.jpg"));
        assert!(!photo_key_ok("photos/2026-12-07/../lunch-1.jpg"));
        assert!(!photo_key_ok("photos/2026-12-07/lunch-1.png"));
        assert!(!photo_key_ok("data.json"));
        assert!(photo_path(Path::new("x"), "../a.jpg").is_none());
    }

    #[test]
    fn 設定とガイドの形を確かめる() {
        assert!(valid_settings(&json!({ "habits": [{ "k": "walk", "t": "歩く" }], "goalWeight": 68 })));
        assert!(!valid_settings(&json!({ "habits": [{ "k": "歩く", "t": "x" }] })));
        assert!(valid_guide(&json!({ "sections": [{ "id": "a", "title": "見出し", "body": "本文" }] })));
        assert!(!valid_guide(&json!({ "sections": [{ "id": "a", "title": "x", "body": "" }, { "id": "a", "title": "y", "body": "" }] })));
    }
}
