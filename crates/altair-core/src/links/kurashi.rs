//! Kurashi（持ち主の食事と運動の記録の Web アプリ。AWS）を読む・書く。
//! 口は Kurashi の `GET /api/state`（全部の記録と設定）と `PUT /api/days/{日付}`（その日をまるごと置き換える）。
//! URL と合言葉は、体重の道具（`pctools::kurashi_weight`）と同じ鍵を使う。

use crate::pctools::{KURASHI_TOKEN_KEY, KURASHI_URL_KEY};
use crate::server::Shared;
use serde_json::{Map, Value, json};
use std::time::Duration;

pub const READ: &str = "kurashi_read";
pub const UPDATE: &str = "kurashi_update";
/// 読める日数の上限
const READ_DAYS_MAX: i64 = 31;
/// 書ける日の古さ（日）
const WRITE_BACK_DAYS: i64 = 7;
const MEALS: [&str; 4] = ["breakfast", "lunch", "supper", "snack"];

pub fn specs() -> Vec<(&'static str, &'static str, bool, Value)> {
    vec![
        (
            READ,
            "Kurashi の記録（体重・習慣・食事・運動・メモ）を読む",
            false,
            json!({ "type": "function", "function": {
                "name": READ,
                "description": "持ち主の Kurashi（食事と運動の記録の Web アプリ）の記録を読む。日ごとの体重・できた習慣・数値（歩数など）・食事・運動・メモ・TODO と、習慣の一覧・目標体重が返る。声では「暮らし」「クラシ」と聞き取られることがある。",
                "parameters": { "type": "object", "properties": {
                    "from": { "type": "string", "description": "最初の日 YYYY-MM-DD（省くと 6 日前）" },
                    "to": { "type": "string", "description": "最後の日 YYYY-MM-DD（省くと今日。最初の日から 31 日まで）" }
                } }
            } }),
        ),
        (
            UPDATE,
            "Kurashi のその日の記録（食事・習慣・数値・運動・メモ・TODO）を書く（確認つき）",
            true,
            json!({ "type": "function", "function": {
                "name": UPDATE,
                "description": "持ち主の Kurashi のその日の記録に書き足す。渡した項目だけを変え、ほかはそのまま残す。朝食・昼食・夕食の文を書くと、その食事のチェック（習慣の breakfast・lunch・supper）も Altair が付ける（「なし」「抜き」は付けない）。食べなかった食事は meals に書かなくてよい。習慣のキーは kurashi_read の habits の k を使う。体重だけなら kurashi_weight を使う。頼まれたら文で聞き返さずにすぐ呼ぶ（書く前の確認は Altair が出す）。",
                "parameters": { "type": "object", "properties": {
                    "date": { "type": "string", "description": "日付 YYYY-MM-DD（日本時間。省くと今日。7 日前まで）" },
                    "weight": { "type": "number", "description": "体重（kg。30〜200）" },
                    "meals": { "type": "object", "description": "食事の中身（breakfast・lunch・supper・snack に文。300 字まで）", "properties": {
                        "breakfast": { "type": "string" }, "lunch": { "type": "string" }, "supper": { "type": "string" }, "snack": { "type": "string" }
                    } },
                    "done": { "type": "array", "items": { "type": "string" }, "description": "できた習慣のキー（kurashi_read の habits の k）" },
                    "undone": { "type": "array", "items": { "type": "string" }, "description": "できていないに戻す習慣のキー" },
                    "nums": { "type": "object", "description": "数値の習慣（例 steps: 8000）。キーは habits の k", "additionalProperties": { "type": "number" } },
                    "exercise": { "type": "array", "description": "足す運動", "items": { "type": "object", "properties": {
                        "name": { "type": "string" }, "min": { "type": "integer" }, "reps": { "type": "integer" }, "sets": { "type": "integer" }
                    }, "required": ["name"] } },
                    "memo": { "type": "string", "description": "メモに書き足す文（今のメモの後ろに足す）" },
                    "todos": { "type": "array", "items": { "type": "string" }, "description": "足す TODO" }
                } }
            } }),
        ),
    ]
}

pub fn confirm_summary(name: &str, v: &Value) -> Option<String> {
    if name != UPDATE {
        return None;
    }
    let date = super::recent_date(&v["date"], crate::now_ms(), WRITE_BACK_DAYS)
        .unwrap_or_else(|e| format!("（{e}）"));
    Some(format!("Kurashi の {date} に書く：{}", describe(v)))
}

/// 書く中身を 1 行にする（確認に出す）
pub fn describe(v: &Value) -> String {
    let mut parts = Vec::new();
    if let Some(w) = v["weight"].as_f64() {
        parts.push(format!("体重 {w:.1} kg"));
    }
    for m in MEALS {
        if let Some(t) = v["meals"][m].as_str().filter(|t| !t.trim().is_empty()) {
            parts.push(format!("{}「{}」", meal_label(m), t.trim()));
        }
    }
    let list = |k: &str| -> Vec<String> {
        v[k].as_array()
            .map(|a| a.iter().filter_map(|x| x.as_str()).map(str::to_string).collect())
            .unwrap_or_default()
    };
    let done = list("done");
    if !done.is_empty() {
        parts.push(format!("できた：{}", done.join("・")));
    }
    let undone = list("undone");
    if !undone.is_empty() {
        parts.push(format!("できていない：{}", undone.join("・")));
    }
    if let Some(n) = v["nums"].as_object() {
        for (k, x) in n {
            parts.push(format!("{k} {x}"));
        }
    }
    if let Some(ex) = v["exercise"].as_array() {
        for e in ex {
            parts.push(format!("運動「{}」", e["name"].as_str().unwrap_or_default()));
        }
    }
    if let Some(m) = v["memo"].as_str().filter(|t| !t.trim().is_empty()) {
        parts.push(format!("メモ「{}」", m.trim()));
    }
    let todos = list("todos");
    if !todos.is_empty() {
        parts.push(format!("TODO：{}", todos.join("・")));
    }
    if parts.is_empty() {
        "（書く項目がありません）".into()
    } else {
        parts.join("、")
    }
}

fn meal_label(m: &str) -> &'static str {
    match m {
        "breakfast" => "朝食",
        "lunch" => "昼食",
        "supper" => "夕食",
        _ => "間食",
    }
}

pub async fn run(app: &Shared, name: &str, v: &Value) -> Option<Value> {
    Some(match name {
        READ => read(app, v).await,
        UPDATE => update(app, v).await,
        _ => return None,
    })
}

struct Conn {
    client: reqwest::Client,
    base: String,
    auth: String,
}

fn connect(app: &Shared) -> Result<Conn, Value> {
    let keys = app.keys();
    let (Some(base), Some(token)) = (
        keys.read(&crate::keys::target(KURASHI_URL_KEY)),
        keys.read(&crate::keys::target(KURASHI_TOKEN_KEY)),
    ) else {
        return Err(json!({ "error": "Kurashi の URL と合言葉が入っていません（設定の鍵の置き場に入れる）" }));
    };
    let base = base.trim().trim_end_matches('/').to_string();
    if !base.starts_with("https://") {
        return Err(json!({ "error": "Kurashi の URL は https で始まるものだけ使えます" }));
    }
    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(30))
        .build()
        .map_err(|e| json!({ "error": e.to_string() }))?;
    Ok(Conn { client, base, auth: format!("Bearer {}", token.trim()) })
}

async fn state(c: &Conn) -> Result<Value, Value> {
    match c.client.get(format!("{}/api/state", c.base)).header("authorization", &c.auth).send().await {
        Ok(r) if r.status().as_u16() == 401 => Err(json!({ "error": "Kurashi の合言葉が違います（鍵の置き場で入れ直す）" })),
        Ok(r) if r.status().is_success() => Ok(r.json().await.unwrap_or(Value::Null)),
        Ok(r) => Err(json!({ "error": format!("Kurashi の記録を読めません（{}）", r.status()) })),
        Err(_) => Err(json!({ "error": "Kurashi につながりません" })),
    }
}

/// 知らせ用：Kurashi の今の記録（URL と合言葉がなければ・読めなければ None）
pub async fn fetch_state(app: &Shared) -> Option<Value> {
    let c = connect(app).ok()?;
    state(&c).await.ok()
}

async fn read(app: &Shared, v: &Value) -> Value {
    let (from, to) = match read_range(v, crate::now_ms()) {
        Ok(x) => x,
        Err(e) => return json!({ "error": e }),
    };
    let c = match connect(app) {
        Ok(c) => c,
        Err(e) => return e,
    };
    match state(&c).await {
        Ok(s) => summarize(&s, &from, &to),
        Err(e) => e,
    }
}

/// 読む日の範囲（省くと 6 日前〜今日。31 日まで）
pub fn read_range(v: &Value, now_ms: i64) -> Result<(String, String), String> {
    let jst = crate::clock::JST_MS;
    let pick = |k: &str| v[k].as_str().map(str::trim).filter(|s| !s.is_empty()).map(str::to_string);
    let to = pick("to").unwrap_or_else(|| crate::clock::ymd(now_ms, jst));
    let from = pick("from").unwrap_or_else(|| crate::clock::ymd(now_ms - 6 * crate::clock::DAY_MS, jst));
    if !super::is_ymd(&from) || !super::is_ymd(&to) {
        return Err("日付は YYYY-MM-DD で入れてください".into());
    }
    if from > to {
        return Err("最初の日が最後の日より後です".into());
    }
    let days = |d: &str| -> i64 {
        let n = |a: usize, b: usize| d[a..b].parse::<i64>().unwrap_or(0);
        crate::clock::days_from_civil(n(0, 4), n(5, 7) as u32, n(8, 10) as u32)
    };
    if days(&to) - days(&from) >= READ_DAYS_MAX {
        return Err(format!("読めるのは {READ_DAYS_MAX} 日までです"));
    }
    Ok((from, to))
}

/// Kurashi の状態から、範囲の日だけをモデルに渡す形にする（写真・AI のレビューは渡さない）
pub fn summarize(state: &Value, from: &str, to: &str) -> Value {
    let habits: Vec<Value> = state["settings"]["habits"]
        .as_array()
        .map(|a| {
            a.iter()
                .map(|h| json!({ "k": h["k"], "name": h["t"], "type": h["type"], "unit": h["unit"], "target": h["target"] }))
                .collect()
        })
        .unwrap_or_default();
    let name_of = |k: &str| -> String {
        habits
            .iter()
            .find(|h| h["k"] == k)
            .and_then(|h| h["name"].as_str())
            .unwrap_or(k)
            .to_string()
    };
    let mut days = Vec::new();
    if let Some(all) = state["days"].as_object() {
        let mut keys: Vec<&String> = all.keys().filter(|d| d.as_str() >= from && d.as_str() <= to).collect();
        keys.sort();
        for d in keys {
            let x = &all[d];
            let done: Vec<String> = x["checks"]
                .as_object()
                .map(|c| c.iter().filter(|(_, b)| b.as_bool() == Some(true)).map(|(k, _)| name_of(k)).collect())
                .unwrap_or_default();
            let ex: Vec<Value> = x["ex"]
                .as_array()
                .map(|a| a.iter().map(|e| json!({ "name": e["name"], "min": e["min"], "reps": e["reps"], "sets": e["sets"] })).collect())
                .unwrap_or_default();
            let todos: Vec<Value> = x["todos"]
                .as_array()
                .map(|a| a.iter().map(|t| json!({ "text": t["text"], "done": t["done"] })).collect())
                .unwrap_or_default();
            days.push(json!({
                "date": d,
                "weight": x["weight"],
                "done": done,
                "nums": x["nums"],
                "meals": x["meals"],
                "exercise": ex,
                "memo": x["memo"],
                "todos": todos,
                "cheat": x["cheat"],
            }));
        }
    }
    json!({
        "from": from,
        "to": to,
        "days": days,
        "habits": habits,
        "goalWeight": state["settings"]["goalWeight"],
        "note": "記録のない日は days に入らない"
    })
}

async fn update(app: &Shared, v: &Value) -> Value {
    let date = match super::recent_date(&v["date"], crate::now_ms(), WRITE_BACK_DAYS) {
        Ok(d) => d,
        Err(e) => return json!({ "error": e }),
    };
    let c = match connect(app) {
        Ok(c) => c,
        Err(e) => return e,
    };
    let s = match state(&c).await {
        Ok(s) => s,
        Err(e) => return e,
    };
    let day = match merge_day(s["days"].get(&date), v, crate::now_ms()) {
        Ok(d) => d,
        Err(e) => return json!({ "error": e }),
    };
    match c
        .client
        .put(format!("{}/api/days/{date}", c.base))
        .header("authorization", &c.auth)
        .json(&day)
        .send()
        .await
    {
        Ok(r) if r.status().is_success() => json!({ "ok": true, "date": date, "wrote": describe(v) }),
        Ok(r) if r.status().as_u16() == 400 => json!({ "error": "Kurashi が記録の形を断りました（長すぎる・数が多すぎるなど）" }),
        Ok(r) => json!({ "error": format!("Kurashi に書けません（{}）", r.status()) }),
        Err(_) => json!({ "error": "Kurashi につながりません" }),
    }
}

/// 食事の文が「食べなかった」という意味か
fn skipped_meal(t: &str) -> bool {
    let t = t.trim_end_matches(['。', '.', '！', '!']);
    ["なし", "無し", "ナシ", "抜き", "ぬき", "食べてない", "食べていない", "食べなかった", "スキップ"].iter().any(|w| t == *w || t.ends_with(w))
}

/// 今のその日の記録に、渡した項目だけを足す（Kurashi の PUT はその日をまるごと置き換えるので、知っている項目をそろえて返す）
pub fn merge_day(existing: Option<&Value>, v: &Value, now_ms: i64) -> Result<Value, String> {
    let e = existing.cloned().unwrap_or_else(|| json!({}));
    let obj = |k: &str| -> Map<String, Value> { e[k].as_object().cloned().unwrap_or_default() };
    let arr = |k: &str| -> Vec<Value> { e[k].as_array().cloned().unwrap_or_default() };
    let key_ok = |k: &str| !k.is_empty() && k.len() <= 40 && k.chars().all(|c| c.is_ascii_alphanumeric() || c == '_');
    let mut changed = false;

    let mut weight = e["weight"].clone();
    if let Some(w) = v["weight"].as_f64() {
        if !(30.0..=200.0).contains(&w) {
            return Err("体重は 30〜200 kg で入れてください".into());
        }
        weight = json!((w * 10.0).round() / 10.0);
        changed = true;
    }
    let mut meals = obj("meals");
    // 朝食・昼食・夕食は Kurashi の既定の習慣（同じキー）でもあり、画面ではチェックで「食べた」を付ける。
    // 食事の文を書いたら、そのチェックも付ける（「なし」「抜き」などは付けない。undone に入れたら付けない）
    let mut ate: Vec<String> = Vec::new();
    if let Some(m) = v["meals"].as_object() {
        for (k, t) in m {
            let Some(t) = t.as_str().map(str::trim).filter(|t| !t.is_empty()) else { continue };
            if !MEALS.contains(&k.as_str()) {
                return Err(format!("食事は breakfast・lunch・supper・snack のどれかです（{k}）"));
            }
            if t.chars().count() > 300 {
                return Err("食事の文は 300 字までです".into());
            }
            if k != "snack" && !skipped_meal(t) {
                ate.push(k.clone());
            }
            meals.insert(k.clone(), json!(t));
            changed = true;
        }
    }
    let mut checks = obj("checks");
    for (k, on) in [("done", true), ("undone", false)] {
        for x in v[k].as_array().into_iter().flatten() {
            let Some(h) = x.as_str().map(str::trim) else { continue };
            if !key_ok(h) {
                return Err(format!("習慣のキーが正しくありません（{h}）。kurashi_read の habits の k を使う"));
            }
            if on {
                checks.insert(h.to_string(), json!(true));
            } else {
                checks.remove(h);
            }
            changed = true;
        }
    }
    let undone: Vec<&str> = v["undone"].as_array().into_iter().flatten().filter_map(|x| x.as_str().map(str::trim)).collect();
    for k in ate {
        if !undone.contains(&k.as_str()) {
            checks.insert(k, json!(true));
        }
    }
    let mut nums = obj("nums");
    if let Some(n) = v["nums"].as_object() {
        for (k, x) in n {
            let x = x.as_f64().ok_or_else(|| format!("{k} の値が数ではありません"))?;
            if !key_ok(k) || !(0.0..1_000_000.0).contains(&x) {
                return Err(format!("数値の習慣が正しくありません（{k}）"));
            }
            nums.insert(k.clone(), json!(x));
            changed = true;
        }
    }
    let mut ex = arr("ex");
    for (i, x) in v["exercise"].as_array().into_iter().flatten().enumerate() {
        let name = x["name"].as_str().map(str::trim).unwrap_or_default();
        if name.is_empty() || name.chars().count() > 40 {
            return Err("運動の名前は 1〜40 字です".into());
        }
        let mut item = json!({ "id": format!("a{}{i}", radix36(now_ms)), "name": name });
        for (k, max) in [("min", 600), ("reps", 1000), ("sets", 50)] {
            if let Some(n) = x[k].as_i64() {
                if n <= 0 || n > max {
                    return Err(format!("運動の {k} は 1〜{max} です"));
                }
                item[k] = json!(n);
            }
        }
        ex.push(item);
        changed = true;
    }
    if ex.len() > 30 {
        return Err("運動は 1 日 30 件までです".into());
    }
    let mut memo = e["memo"].as_str().unwrap_or_default().to_string();
    if let Some(m) = v["memo"].as_str().map(str::trim).filter(|m| !m.is_empty()) {
        if !memo.is_empty() {
            memo.push('\n');
        }
        memo.push_str(m);
        changed = true;
    }
    if memo.chars().count() > 1000 {
        return Err("メモは 1000 字までです".into());
    }
    let mut todos = arr("todos");
    for (i, t) in v["todos"].as_array().into_iter().flatten().enumerate() {
        let Some(t) = t.as_str().map(str::trim).filter(|t| !t.is_empty()) else { continue };
        todos.push(json!({ "id": format!("t{}{i}", radix36(now_ms)), "text": t, "done": false }));
        changed = true;
    }
    if todos.len() > 50 {
        return Err("TODO は 1 日 50 件までです".into());
    }
    if !changed {
        return Err("書く項目がありません".into());
    }
    let keep = |k: &str, d: Value| e.get(k).filter(|x| !x.is_null()).cloned().unwrap_or(d);
    Ok(json!({
        "checks": checks,
        "weight": weight,
        "todos": todos,
        "memo": memo,
        "meals": meals,
        "review": e.get("review").cloned().unwrap_or(Value::Null),
        "nums": nums,
        "cheat": e.get("cheat").cloned().unwrap_or(Value::Null),
        "photos": keep("photos", json!({})),
        "ex": ex,
    }))
}

fn radix36(mut n: i64) -> String {
    const D: &[u8] = b"0123456789abcdefghijklmnopqrstuvwxyz";
    if n <= 0 {
        return "0".into();
    }
    let mut s = Vec::new();
    while n > 0 {
        s.push(D[(n % 36) as usize]);
        n /= 36;
    }
    s.reverse();
    String::from_utf8(s).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn 渡した項目だけを足し_写真やレビューは残す() {
        let old = json!({
            "checks": { "walk": true }, "weight": 70.2, "todos": [{ "id": "x", "text": "前", "done": true }],
            "memo": "朝は晴れ", "meals": { "breakfast": "パン" }, "review": { "text": "よい" },
            "nums": { "steps": 3000 }, "cheat": false, "photos": { "lunch": "photos/2026-12-07/lunch-1.jpg" }, "ex": []
        });
        let v = json!({
            "meals": { "lunch": "定食" }, "done": ["gym"], "undone": ["walk"], "nums": { "steps": 8000 },
            "exercise": [{ "name": "スクワット", "reps": 20, "sets": 3 }], "memo": "夜は雨", "todos": ["買い物"]
        });
        let d = merge_day(Some(&old), &v, 1_000_000).unwrap();
        assert_eq!(d["weight"], 70.2);
        assert_eq!(d["meals"], json!({ "breakfast": "パン", "lunch": "定食" }));
        assert_eq!(d["checks"], json!({ "gym": true, "lunch": true }));
        assert_eq!(d["nums"]["steps"], 8000.0);
        assert_eq!(d["ex"][0]["name"], "スクワット");
        assert_eq!(d["ex"][0]["sets"], 3);
        assert_eq!(d["memo"], "朝は晴れ\n夜は雨");
        assert_eq!(d["todos"].as_array().unwrap().len(), 2);
        assert_eq!(d["review"]["text"], "よい");
        assert_eq!(d["photos"]["lunch"], "photos/2026-12-07/lunch-1.jpg");
        assert_eq!(d["cheat"], false);
    }

    #[test]
    fn 食事を書いたらその食事のチェックも付け_なしや間食は付けない() {
        let v = json!({ "meals": { "breakfast": "なし", "lunch": "マクドとおにぎり、サンドイッチ", "supper": "抜き。", "snack": "チョコ" } });
        let d = merge_day(None, &v, 0).unwrap();
        assert_eq!(d["checks"], json!({ "lunch": true }));
        assert_eq!(d["meals"]["breakfast"], "なし");
        // undone に入れた食事は付けない
        let v = json!({ "meals": { "lunch": "定食", "supper": "鍋" }, "undone": ["supper"] });
        assert_eq!(merge_day(None, &v, 0).unwrap()["checks"], json!({ "lunch": true }));
    }

    #[test]
    fn 正しくない項目と空の頼みは断る() {
        assert!(merge_day(None, &json!({}), 0).is_err());
        assert!(merge_day(None, &json!({ "weight": 10 }), 0).is_err());
        assert!(merge_day(None, &json!({ "meals": { "dinner": "x" } }), 0).is_err());
        assert!(merge_day(None, &json!({ "done": ["歩く"] }), 0).is_err());
        assert!(merge_day(None, &json!({ "exercise": [{ "name": "走る", "min": 9999 }] }), 0).is_err());
        let d = merge_day(None, &json!({ "weight": 71.26 }), 0).unwrap();
        assert_eq!(d["weight"], 71.3);
        assert_eq!(d["photos"], json!({}));
    }

    #[test]
    fn 範囲の日だけを習慣の名前で返す() {
        let s = json!({
            "settings": { "habits": [{ "k": "walk", "t": "食後ウォーキング" }], "goalWeight": 68 },
            "days": {
                "2026-12-01": { "weight": 71, "checks": { "walk": true, "x": false }, "photos": { "lunch": "p" }, "review": { "text": "長い" } },
                "2026-11-20": { "weight": 72 }
            }
        });
        let r = summarize(&s, "2026-11-30", "2026-12-07");
        assert_eq!(r["days"].as_array().unwrap().len(), 1);
        assert_eq!(r["days"][0]["done"], json!(["食後ウォーキング"]));
        assert!(r["days"][0].get("photos").is_none());
        assert!(r["days"][0].get("review").is_none());
        assert_eq!(r["goalWeight"], 68);
    }

    #[test]
    fn 読む範囲は31日まで() {
        let now = crate::clock::days_from_civil(2026, 12, 7) * crate::clock::DAY_MS;
        assert_eq!(read_range(&json!({}), now).unwrap(), ("2026-12-01".into(), "2026-12-07".into()));
        assert!(read_range(&json!({ "from": "2026-10-01", "to": "2026-12-07" }), now).is_err());
        assert!(read_range(&json!({ "from": "2026-12-07", "to": "2026-12-01" }), now).is_err());
    }
}
