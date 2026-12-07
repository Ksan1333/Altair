//! 自作アプリの声かけ（2026-12-07 ユーザーの希望「ReviewInsight だけでなく他のすべてのアプリで考えられる通知を出してくれ」）。
//!
//! - ReviewInsight：平日の 18 時から、今日の実績が 1 件もなければ 1 日 1 回知らせる（PC 版の DB を読み取り専用で見る）
//! - Kurashi：夜の日課と同じ時刻（既定 21 時）から、今日の体重とまだの習慣があれば 1 日 1 回知らせる（URL と合言葉があるときだけ）
//! - Basho：昼の時刻（既定 12 時）から、明日から始まる旅行があれば知らせる（Altair を端末として登録したときだけ）
//!
//! MediaShelf の夜の日課とバックアップの声かけは daily.rs。どれも夜の静かな時間には出さず、種類ごとに「もう知らせない」で止められる。

use super::{DAY_MS, JST_MS, Notice, hour_jst, is_night};
use crate::server::Shared;
use crate::voice::ask::Ask;
use serde_json::Value;

/// ReviewInsight の入れ忘れを知らせ始める時（日本時間）
pub const REVIEWINSIGHT_FROM: u8 = 18;

/// 日本時間の曜日（0 = 日曜）
fn weekday_jst(now: i64) -> i64 {
    ((now + JST_MS).div_euclid(DAY_MS) + 4).rem_euclid(7)
}

/// ReviewInsight：平日の from 時から、今日の実績の件数が 0 なら出す（DB がなければ出さない）
pub fn reviewinsight_notice(count_today: Option<i64>, now: i64, from: u8) -> Option<Notice> {
    if count_today? > 0 || hour_jst(now) < from || matches!(weekday_jst(now), 0 | 6) {
        return None;
    }
    Some(
        Notice::new(
            "reviewinsight",
            "今日の ReviewInsight の実績がまだです",
            "ReviewInsight を開いて入れるか、会話で「今日の実績を〇時間入れて」と頼めます",
            format!("reviewinsight:{}", crate::clock::ymd(now, JST_MS)),
        )
        .link("#/kurashi"),
    )
}

/// Kurashi：from 時から、今日の体重とまだの習慣（数値の習慣は除く）があれば出す
pub fn kurashi_notice(state: &Value, now: i64, from: u8) -> Option<Notice> {
    if hour_jst(now) < from {
        return None;
    }
    let today = crate::clock::ymd(now, JST_MS);
    let day = &state["days"][today.as_str()];
    let mut parts = Vec::new();
    if day["weight"].as_f64().is_none() {
        parts.push("体重".to_string());
    }
    let left: Vec<String> = state["settings"]["habits"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|h| h["type"].as_str() != Some("num"))
        .filter(|h| h["k"].as_str().is_some_and(|k| day["checks"][k].as_bool() != Some(true)))
        .filter_map(|h| h["t"].as_str().or(h["k"].as_str()).map(String::from))
        .collect();
    match left.len() {
        0 => {}
        1..=3 => parts.push(format!("{}（まだ）", left.join("・"))),
        n => parts.push(format!("まだの習慣 {n} 件")),
    }
    if parts.is_empty() {
        return None;
    }
    Some(
        Notice::new(
            "kurashi",
            "Kurashi の今日の記録",
            format!("{}があります。会話で「体重 〇kg、昼は〇〇と記録して」と頼めます", parts.join("と")),
            format!("kurashi:{today}"),
        )
        .link("#/notices"),
    )
}

/// Basho：from 時から、明日から始まる旅行を知らせる（旅行ごと・日ごとに 1 回）
pub fn basho_notices(trips: &[Value], now: i64, from: u8) -> Vec<Notice> {
    if hour_jst(now) < from {
        return Vec::new();
    }
    let tomorrow = crate::clock::ymd(now + DAY_MS, JST_MS);
    trips
        .iter()
        .filter(|t| t["startDate"].as_str() == Some(tomorrow.as_str()))
        .map(|t| {
            let title = t["title"].as_str().unwrap_or("旅行");
            Notice::new(
                "basho",
                format!("明日から「{title}」です"),
                "予定と持ち物を確かめておきましょう。会話で「明日からの旅行の予定を見せて」と頼めます",
                format!("basho:{}:{tomorrow}", t["id"].as_str().unwrap_or(title)),
            )
            .link("#/notices")
        })
        .collect()
}

/// Kurashi のリマインドを、時刻を過ぎてからこの長さのうちは出す（見張りは 30 秒ごと。スリープなどで飛んだ分も少し拾う）
const KURASHI_LOOKBACK_MS: i64 = 15 * 60_000;
/// Basho を最後に読んだ日（YYYY-MM-DD）
static BASHO_READ: std::sync::Mutex<String> = std::sync::Mutex::new(String::new());

/// 今日はじめてなら true（日付を覚える）
fn first_today(last: &std::sync::Mutex<String>, now: i64) -> bool {
    let today = crate::clock::ymd(now, JST_MS);
    let mut l = last.lock().unwrap_or_else(|e| e.into_inner());
    if *l == today {
        return false;
    }
    *l = today;
    true
}

/// 見張り（30 秒ごと）から呼ぶ（daily::tick の続き）。夜の静かな時間は呼ばれない
pub async fn tick(app: &Shared, now: i64) {
    let s = app.settings().notify;
    if is_night(hour_jst(now), s.night_from, s.night_to) {
        return;
    }
    let muted = |k: &str| s.muted.iter().any(|m| m == k);
    let Some(home) = app.home() else { return };
    let ksan = crate::home::ksan_home(&home);
    if !muted("reviewinsight") {
        let today = crate::clock::ymd(now, JST_MS);
        let count = crate::links::reviewinsight::count_on(&crate::links::reviewinsight::db_path(&ksan), &today);
        if let Some(n) = reviewinsight_notice(count, now, REVIEWINSIGHT_FROM) {
            let ask = Ask::Open { app_id: "reviewinsight".into(), label: "ReviewInsight".into() };
            super::daily::send_calling(app, n, now, "今日の ReviewInsight の実績がまだです。ReviewInsight を開きますか？".into(), Some(ask)).await;
        }
    }
    // Kurashi は Altair の中（2026-12-07 に統合）。Kurashi の設定のリマインド（体重・習慣・振り返り・チートデイ・週まとめ）と、夜のまとめ
    if !muted("kurashi")
        && let Some(state) = crate::links::kurashi::fetch_state(app).await
    {
        let st = state["settings"].clone();
        for r in crate::kurashi::remind::due(&st, &state["days"], now - KURASHI_LOOKBACK_MS, now) {
            let speech = format!("{}。", r.title);
            let n = Notice::new("kurashi", r.title, r.body, format!("kurashi-r:{}", r.tag)).link("#/kurashi");
            super::daily::send_calling(app, n, now, speech, None).await;
        }
        if let Some(n) = kurashi_notice(&state, now, s.evening_hour) {
            let speech = format!("Kurashi の今日の記録で、{}。", n.body.split('。').next().unwrap_or_default());
            super::daily::send_calling(app, n, now, speech, None).await;
        }
    }
    // Basho は AWS にあるので、昼の時刻を過ぎてから 1 日 1 回だけ読む
    if !muted("basho")
        && hour_jst(now) >= s.noon_hour
        && first_today(&BASHO_READ, now)
        && let Some(trips) = crate::links::basho::trip_list(app).await
    {
        for n in basho_notices(&trips, now, s.noon_hour) {
            let speech = format!("{}。", n.title);
            super::daily::send_calling(app, n, now, speech, None).await;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn jst(y: i64, m: u32, d: u32, h: i64) -> i64 {
        crate::clock::days_from_civil(y, m, d) * DAY_MS + h * 3_600_000 - JST_MS
    }

    #[test]
    fn reviewinsightは平日の18時から実績がなければ知らせる() {
        // 2026-12-07 は月曜、12-05 は土曜
        let mon = jst(2026, 12, 7, 19);
        assert_eq!(weekday_jst(mon), 1);
        let n = reviewinsight_notice(Some(0), mon, 18).unwrap();
        assert_eq!(n.key, "reviewinsight:2026-12-07");
        assert!(reviewinsight_notice(Some(2), mon, 18).is_none());
        assert!(reviewinsight_notice(None, mon, 18).is_none());
        assert!(reviewinsight_notice(Some(0), jst(2026, 12, 7, 17), 18).is_none());
        assert!(reviewinsight_notice(Some(0), jst(2026, 12, 5, 19), 18).is_none());
    }

    #[test]
    fn kurashiは体重とまだの習慣を知らせ_数値の習慣は数えない() {
        let state = json!({
            "settings": { "habits": [
                { "k": "steps", "t": "歩数", "type": "num" },
                { "k": "lunch", "t": "昼食" },
                { "k": "walk", "t": "食後ウォーキング" }
            ] },
            "days": { "2026-12-07": { "checks": { "lunch": true } } }
        });
        let n = kurashi_notice(&state, jst(2026, 12, 7, 21), 21).unwrap();
        assert!(n.body.starts_with("体重と食後ウォーキング（まだ）があります"), "{}", n.body);
        assert!(kurashi_notice(&state, jst(2026, 12, 7, 20), 21).is_none());
        let done = json!({
            "settings": state["settings"],
            "days": { "2026-12-07": { "weight": 70.5, "checks": { "lunch": true, "walk": true } } }
        });
        assert!(kurashi_notice(&done, jst(2026, 12, 7, 21), 21).is_none());
    }

    #[test]
    fn bashoは明日から始まる旅行を知らせる() {
        let trips = vec![
            json!({ "id": "a", "title": "海の旅", "startDate": "2026-12-08" }),
            json!({ "id": "b", "title": "山の旅", "startDate": "2026-12-20" }),
        ];
        let ns = basho_notices(&trips, jst(2026, 12, 7, 12), 12);
        assert_eq!(ns.len(), 1);
        assert_eq!(ns[0].title, "明日から「海の旅」です");
        assert_eq!(ns[0].key, "basho:a:2026-12-08");
        assert!(basho_notices(&trips, jst(2026, 12, 7, 11), 12).is_empty());
    }
}
