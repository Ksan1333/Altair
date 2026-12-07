//! Kurashi のリマインド。前の Kurashi の runReminders（5 分ごとの定期実行）を写した。
//! 前はスマホに Web Push で送っていたが、今は Altair のお知らせと声かけで出す（`notify/apps.rs`）。

use crate::clock::{DAY_MS, JST_MS};
use serde_json::{Value, json};

/// 出すリマインド
#[derive(Debug, Clone, PartialEq)]
pub struct Remind {
    pub title: String,
    pub body: String,
    pub tag: String,
}

const FOOD_KEYS: &[&str] = &["breakfast", "lunch", "supper", "nosugar", "dinner"];

fn default_remind() -> Vec<Value> {
    vec![
        json!({ "k": "walk", "slot": "noon", "at": "12:30", "t": "食後ウォーキング 15分以上", "remind": true }),
        json!({ "k": "nosugar", "slot": "bed", "at": "22:00", "t": "今日は甘い飲み物ゼロだった" }),
    ]
}

/// YYYY-MM-DD の日の通し番号（1970-01-01 が 0）
fn day_no(d: &str) -> Option<i64> {
    if !super::is_ymd(d) {
        return None;
    }
    let n = |a: usize, b: usize| d[a..b].parse::<i64>().ok();
    Some(crate::clock::days_from_civil(n(0, 4)?, n(5, 7)? as u32, n(8, 10)? as u32))
}

fn ymd_of(day: i64) -> String {
    crate::clock::ymd(day * DAY_MS, 0)
}

/// 曜日（0 = 日曜）
fn weekday(day: i64) -> i64 {
    (day + 4).rem_euclid(7)
}

pub fn is_cheat(date: &str, st: &Value, dd: &Value) -> bool {
    if let Some(b) = dd["cheat"].as_bool() {
        return b;
    }
    let c = &st["cheat"];
    let Some(day) = day_no(date) else { return false };
    match c["mode"].as_str() {
        Some("weekly") => weekday(day) == c["weekday"].as_i64().unwrap_or(6),
        Some("interval") => {
            let every = c["every"].as_i64().unwrap_or(7).clamp(3, 60);
            let from = c["from"].as_str().or(st["startDate"].as_str()).and_then(day_no).unwrap_or(day);
            let n = day - from;
            n >= 0 && n % every == 0
        }
        _ => false,
    }
}

fn relaxed(h: &Value, date: &str, st: &Value, dd: &Value) -> bool {
    let k = h["k"].as_str().unwrap_or_default();
    let food = h["food"].as_bool().unwrap_or(FOOD_KEYS.contains(&k));
    if !food || !is_cheat(date, st, dd) {
        return false;
    }
    st["cheat"]["scope"] == "day" || h["slot"] == "night" || k == "dinner"
}

pub fn is_done(h: &Value, dd: &Value) -> bool {
    let k = h["k"].as_str().unwrap_or_default();
    if h["type"] == "num" {
        let target = h["target"].as_f64().filter(|t| *t > 0.0).unwrap_or(1.0);
        return dd["nums"][k].as_f64().unwrap_or(0.0) >= target;
    }
    dd["checks"][k].as_bool() == Some(true)
        || (h["perWeek"].as_i64().is_some()
            && dd["ex"].as_array().into_iter().flatten().any(|e| {
                let n = e["name"].as_str().unwrap_or_default();
                !(n.contains("ウォーキング") || n.contains("散歩") || n.contains('歩'))
            }))
}

/// 週 N 回の習慣の自動配置（画面の exPlan と同じ規則）
pub fn ex_plan(n: i64, done_at: impl Fn(usize) -> bool, today: usize) -> Vec<bool> {
    let n = n.clamp(1, 7);
    let sp = ((7.0 / n as f64).round() as i64).max(1);
    let (mut cnt, mut last, mut prev) = (0, None::<i64>, false);
    let mut plan = Vec::with_capacity(7);
    for i in 0..7usize {
        let left = 7 - i as i64;
        let rem = n - cnt;
        let mut sch = rem > 0 && (rem >= left || (!prev && last.is_none_or(|l| i as i64 >= l + sp)));
        let did = if i < today { done_at(i) } else if i == today { done_at(i) || sch } else { sch };
        if did {
            sch = true;
        }
        plan.push(sch);
        if did {
            cnt += 1;
        }
        if sch {
            last = Some(i as i64);
        }
        prev = did;
    }
    plan
}

fn scheduled_today(h: &Value, day: i64, days: &Value) -> bool {
    let wd = weekday(day);
    let Some(per) = h["perWeek"].as_i64() else {
        let list = h["days"].as_array();
        return !list.is_some_and(|l| !l.is_empty() && !l.iter().any(|d| d.as_i64() == Some(wd)));
    };
    let ti = ((wd + 6) % 7) as usize;
    let mon = day - ti as i64;
    ex_plan(per, |i| is_done(h, &days[ymd_of(mon + i as i64).as_str()]), ti)[ti]
}

/// その日の HH:MM の時刻（ミリ秒）
fn at(day: i64, hm: &str) -> Option<i64> {
    let b = hm.as_bytes();
    if b.len() != 5 || b[2] != b':' {
        return None;
    }
    let h: i64 = hm[0..2].parse().ok()?;
    let m: i64 = hm[3..5].parse().ok()?;
    Some(day * DAY_MS + (h * 60 + m) * 60_000 - JST_MS)
}

/// from（含まない）から now（含む）までに時刻が来たリマインド
pub fn due(st: &Value, days: &Value, from: i64, now: i64) -> Vec<Remind> {
    let notify = &st["notify"];
    let habits = st["habits"].as_array().cloned().unwrap_or_else(default_remind);
    let mut out = Vec::new();
    let to_day = |ms: i64| (ms + JST_MS).div_euclid(DAY_MS);
    let mut dates = vec![to_day(from)];
    if to_day(now) != dates[0] {
        dates.push(to_day(now));
    }
    for day in dates {
        let date = ymd_of(day);
        let dd = &days[date.as_str()];
        let is_due = |hm: &Value| hm.as_str().and_then(|s| at(day, s)).is_some_and(|t| t > from && t <= now);
        let mut push = |title: String, body: String, tag: String| out.push(Remind { title, body, tag: format!("{tag}:{date}") });
        if is_due(&notify["weight"]) && dd["weight"].as_f64().is_none() {
            push("体重を記録しましょう".into(), "起床後・トイレの後・朝食の前に".into(), "weight".into());
        }
        for h in &habits {
            if h["remind"].as_bool() != Some(true) || h["off"].as_bool() == Some(true) || !is_due(&h["at"]) {
                continue;
            }
            if !scheduled_today(h, day, days) || relaxed(h, &date, st, dd) || is_done(h, dd) {
                continue;
            }
            let body = h["h"].as_str().filter(|s| !s.is_empty()).unwrap_or("Kurashi で記録しましょう");
            push(h["t"].as_str().unwrap_or_default().into(), body.into(), format!("h-{}", h["k"].as_str().unwrap_or_default()));
        }
        if is_due(&notify["review"]) && dd["review"].is_null() {
            push("今日の振り返り".into(), "食べたものを書いて、AIレビューをもらいましょう".into(), "review".into());
        }
        if notify["cheatEve"].as_bool() == Some(true) && is_due(&json!("20:00")) {
            let tomorrow = ymd_of(day + 1);
            if is_cheat(&tomorrow, st, &days[tomorrow.as_str()]) && !is_cheat(&date, st, dd) {
                push("明日はチートデイ".into(), "あと1日。今日のルールを守ればごほうびです".into(), "cheat".into());
            }
        }
        if notify["weekly"].as_bool() == Some(true) && weekday(day) == 0 && is_due(&json!("21:00")) {
            push("今週のまとめ".into(), "Kurashi の記録タブで1週間をAIにまとめてもらいましょう".into(), "weekly".into());
        }
    }
    out.truncate(5);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn jst(y: i64, m: u32, d: u32, h: i64, mi: i64) -> i64 {
        crate::clock::days_from_civil(y, m, d) * DAY_MS + (h * 60 + mi) * 60_000 - JST_MS
    }

    #[test]
    fn 時刻が来たリマインドだけを出し_済んだものは出さない() {
        let st = json!({
            "notify": { "weight": "07:00", "review": "21:30" },
            "habits": [{ "k": "walk", "t": "食後ウォーキング", "at": "12:30", "remind": true }]
        });
        let days = json!({});
        let now = jst(2026, 12, 7, 12, 31);
        let r = due(&st, &days, now - 5 * 60_000, now);
        assert_eq!(r.len(), 1);
        assert_eq!(r[0].title, "食後ウォーキング");
        assert_eq!(r[0].tag, "h-walk:2026-12-07");
        let done = json!({ "2026-12-07": { "checks": { "walk": true } } });
        assert!(due(&st, &done, now - 5 * 60_000, now).is_empty());
        let w = due(&st, &days, jst(2026, 12, 7, 6, 58), jst(2026, 12, 7, 7, 0));
        assert_eq!(w[0].title, "体重を記録しましょう");
    }

    #[test]
    fn チートデイと週n回の配置() {
        let st = json!({ "cheat": { "mode": "weekly", "weekday": 6 } });
        assert!(is_cheat("2026-12-05", &st, &json!({})));
        assert!(!is_cheat("2026-12-06", &st, &json!({})));
        assert!(!is_cheat("2026-12-05", &st, &json!({ "cheat": false })));
        // 週 3 回、月曜（0）に何もしていなければ月曜に置く
        let p = ex_plan(3, |_| false, 0);
        assert_eq!(p.iter().filter(|b| **b).count(), 3);
        assert!(p[0]);
    }
}
