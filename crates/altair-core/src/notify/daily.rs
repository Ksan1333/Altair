//! 毎日の声かけ（2026-12-07 ユーザーの希望「朝のまとめとかの時にリマインドしてくれたり、昼とかにリマインドしてくれると嬉しい。
//! 夜に日課の MediaShelf の DL をしますか？とか聞いたり、前回のバックアップから期間が開いたらしますか？とか聞いてほしい」）。
//!
//! - 昼（12 時から 18 時まで）：まだ済んでいない今日の期限・期限切れのタスクと、承認待ちがあれば 1 日 1 回知らせる
//! - 夜（21 時から夜の静かな時間まで）：MediaShelf が入っていれば、日課のダウンロードをするか 1 日 1 回聞く
//! - バックアップ：KsanHub のバックアップの記録（`backup-state.json`）の最後から 14 日たったら、取るかを聞く（3 日おき）。
//!   バックアップは自動で取らない決まりなので、聞くだけ
//!
//! どれも種類ごとに設定の「もう知らせない」で止められる（noon・routine・backup）。

use super::{DAY_MS, HOUR_MS, JST_MS, Notice, day_start_jst, hour_jst, is_night};
use crate::voice::ask::Ask;
use crate::db::Task;
use crate::server::Shared;
use serde_json::Value;
use std::path::{Path, PathBuf};

/// 昼の声かけを出し終える時（日本時間）。始めと夜の日課の時刻・バックアップの日数は設定（notify の noon_hour・evening_hour・backup_days）
pub const NOON_TO: u8 = 18;

/// 昼の声かけ。今日の期限・期限切れのまだ済んでいない自分のタスクと、承認待ちの数。何もなければ出さない
pub fn noon_notice(tasks: &[Task], waiting: usize, now: i64, from: u8) -> Option<Notice> {
    let h = hour_jst(now);
    if !(from..NOON_TO).contains(&h) {
        return None;
    }
    let tomorrow = day_start_jst(now) + DAY_MS;
    let open: Vec<&Task> = tasks
        .iter()
        .filter(|t| t.assignee == "me" && !matches!(t.status.as_str(), "done" | "canceled"))
        .filter(|t| t.due_ms.is_some_and(|d| d < tomorrow))
        .collect();
    if open.is_empty() && waiting == 0 {
        return None;
    }
    let mut parts = Vec::new();
    match open.as_slice() {
        [] => {}
        [one] => parts.push(format!("まだ済んでいないタスク「{}」", one.title)),
        many => parts.push(format!("まだ済んでいない今日までのタスク {} 件", many.len())),
    }
    if waiting > 0 {
        parts.push(format!("承認待ち {waiting} 件"));
    }
    let link = if open.is_empty() { "#/approvals" } else { "#/tasks" };
    Some(
        Notice::new(
            "noon",
            "昼のリマインド",
            format!("{}があります", parts.join("と")),
            format!("noon:{}", crate::clock::ymd(now, JST_MS)),
        )
        .link(link),
    )
}

/// 夜の日課（MediaShelf のダウンロード）を聞く。夜の静かな時間に入っていたら出さない
pub fn routine_notice(now: i64, from: u8, night_from: u8, night_to: u8) -> Option<Notice> {
    let h = hour_jst(now);
    if h < from || is_night(h, night_from, night_to) {
        return None;
    }
    Some(
        Notice::new(
            "routine",
            "日課の MediaShelf のダウンロードをしますか",
            "MediaShelf を開いてダウンロードしてください（Altair からは始めません）",
            format!("routine:mediashelf:{}", crate::clock::ymd(now, JST_MS)),
        )
        .link("#/notices"),
    )
}

/// バックアップを聞く。最後のバックアップから limit 日以上たっていれば出す（記録がなければ出さない）
pub fn backup_notice(last_ms: Option<i64>, now: i64, limit: u32) -> Option<Notice> {
    let days = (now - last_ms?) / DAY_MS;
    if days < i64::from(limit) {
        return None;
    }
    let mut n = Notice::new(
        "backup",
        "バックアップを取りますか",
        format!("前回のバックアップから {days} 日たちました。KsanHub で取れます"),
        "backup:stale",
    )
    .link("#/notices");
    n.window_ms = 3 * DAY_MS;
    Some(n)
}

/// KsanHub のバックアップの記録の場所（KsanHub の設定の backupDir、なければ `<ksanhub>\KsanHub\backups`）
pub fn backup_state_path(ksan_home: &Path) -> PathBuf {
    let hub = ksan_home.join("KsanHub");
    let dir = std::fs::read_to_string(hub.join("settings.json"))
        .ok()
        .and_then(|s| serde_json::from_str::<Value>(s.trim_start_matches('\u{feff}')).ok())
        .and_then(|v| v["backupDir"].as_str().map(PathBuf::from))
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| hub.join("backups"));
    dir.join("backup-state.json")
}

/// バックアップの記録から、いちばん新しく取れた時刻（アプリごとの at と lastFinished のうち最新）
pub fn last_backup_ms(state: &str) -> Option<i64> {
    let v: Value = serde_json::from_str(state.trim_start_matches('\u{feff}')).ok()?;
    let mut times: Vec<i64> = v["apps"]
        .as_object()
        .map(|apps| {
            apps.values()
                .filter(|a| a["status"].as_str() != Some("error"))
                .filter_map(|a| a["at"].as_str().and_then(iso_ms))
                .collect()
        })
        .unwrap_or_default();
    if let Some(t) = v["lastFinished"].as_str().and_then(iso_ms) {
        times.push(t);
    }
    times.into_iter().max()
}

/// `2026-11-29T12:33:06.1637591+09:00` の形をエポックのミリ秒にする（秒より下は捨てる）
pub fn iso_ms(s: &str) -> Option<i64> {
    let b = s.as_bytes();
    if b.len() < 19 || b[4] != b'-' || b[10] != b'T' {
        return None;
    }
    let num = |r: std::ops::Range<usize>| s.get(r)?.parse::<i64>().ok();
    let (y, mo, d) = (num(0..4)?, num(5..7)?, num(8..10)?);
    let (h, mi, se) = (num(11..13)?, num(14..16)?, num(17..19)?);
    let mut rest = &s[19..];
    if let Some(r) = rest.strip_prefix('.') {
        rest = r.trim_start_matches(|c: char| c.is_ascii_digit());
    }
    let offset_min = match rest.as_bytes().first() {
        None | Some(b'Z') => 0,
        Some(&c @ (b'+' | b'-')) => {
            let oh = rest.get(1..3)?.parse::<i64>().ok()?;
            let om = rest.get(4..6)?.parse::<i64>().ok()?;
            let m = oh * 60 + om;
            if c == b'+' { m } else { -m }
        }
        _ => return None,
    };
    let days = crate::clock::days_from_civil(y, mo as u32, d as u32);
    Some(((days * 24 + h) * 60 + mi - offset_min) * 60_000 + se * 1000)
}

/// MediaShelf が入っているか（KsanHub の一覧で入っていないと分かれば false）
fn has_mediashelf(home: &Path) -> bool {
    let (apps, _) = crate::ksanhub::list(home, &crate::ksanhub::env_vars());
    apps.iter()
        .any(|a| a.id.eq_ignore_ascii_case("mediashelf") && a.installed != Some(false))
}

/// 見張り（30 秒ごと）から呼ぶ。同じ日に同じ知らせは出さない（知らせのキーで重ねない）
pub async fn tick(app: &Shared, now: i64, waiting: usize) {
    let s = app.settings().notify;
    if is_night(hour_jst(now), s.night_from, s.night_to) {
        return;
    }
    let muted = |k: &str| s.muted.iter().any(|m| m == k);
    if !muted("noon") {
        let tasks = app.store.tasks(Some("me"), None).unwrap_or_default();
        if let Some(n) = noon_notice(&tasks, waiting, now, s.noon_hour) {
            let speech = format!("お昼です。{}。", n.body);
            send_calling(app, n, now, speech, None).await;
        }
    }
    let Some(home) = app.home() else { return };
    // 夜の日課とバックアップは 1 時間に 1 回だけ調べる（ファイルを読むので）
    if now % HOUR_MS >= 60_000 {
        return;
    }
    if !muted("routine")
        && let Some(n) = routine_notice(now, s.evening_hour, s.night_from, s.night_to)
        && has_mediashelf(&home)
        // 今日もう取り込んでいれば聞かない（MediaShelf の collect.db を読み取り専用で見る）
        && crate::links::pcapps::mediashelf(
            &crate::home::ksan_home(&home).join("MediaShelf").join("collect.db"),
            now,
        )["doneToday"]
            != serde_json::Value::Bool(true)
    {
        let ask = Ask::Open { app_id: "mediashelf".into(), label: "MediaShelf".into() };
        send_calling(app, n, now, "今日の MediaShelf のダウンロードはまだです。MediaShelf を開きますか？".into(), Some(ask)).await;
    }
    if !muted("backup") {
        let path = backup_state_path(&crate::home::ksan_home(&home));
        let last = std::fs::read_to_string(path)
            .ok()
            .and_then(|t| last_backup_ms(&t));
        if let Some(n) = backup_notice(last, now, s.backup_days) {
            let speech = format!("{}。KsanHub を開きますか？", n.body.split('。').next().unwrap_or_default());
            let ask = Ask::Open { app_id: "ksanhub".into(), label: "KsanHub".into() };
            send_calling(app, n, now, speech, Some(ask)).await;
        }
    }
    // 自作アプリ（ReviewInsight・Kurashi・Basho）の声かけ
    super::apps::tick(app, now).await;
}

/// 声で呼びかける長さ（これを過ぎても PC にいなければ読まない）
const CALL_OUT_MS: i64 = 3 * HOUR_MS;

/// 知らせ、出したら（夜にまとめず・上限で止めず）PC にいるときに声で呼びかける
pub(crate) async fn send_calling(app: &Shared, n: Notice, now: i64, speech: String, ask: Option<Ask>) {
    let sent = matches!(super::send_with_fate(app, n, now).await, Some((_, super::Fate::Sent)));
    let s = app.settings();
    if sent && s.voice.enabled && s.notify.call_out {
        app.notifier()
            .watch
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .call_outs
            .push((now + CALL_OUT_MS, speech, ask));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 日本時間のその日・時刻のミリ秒
    fn jst(y: i64, m: u32, d: u32, h: i64) -> i64 {
        crate::clock::days_from_civil(y, m, d) * DAY_MS + h * HOUR_MS - JST_MS
    }

    fn task(title: &str, due: Option<i64>, status: &str) -> Task {
        Task {
            title: title.into(),
            assignee: "me".into(),
            due_ms: due,
            status: status.into(),
            ..Default::default()
        }
    }

    #[test]
    fn 昼は今日までのまだのタスクと承認待ちを知らせる() {
        let now = jst(2026, 12, 7, 12);
        let tasks = vec![
            task("請求書を出す", Some(jst(2026, 12, 7, 9)), "todo"),
            task("済んだ", Some(jst(2026, 12, 7, 9)), "done"),
            task("あした", Some(jst(2026, 12, 8, 9)), "todo"),
        ];
        let n = noon_notice(&tasks, 2, now, 12).unwrap();
        assert_eq!(n.body, "まだ済んでいないタスク「請求書を出す」と承認待ち 2 件があります");
        assert_eq!(n.key, "noon:2026-12-07");
        assert!(noon_notice(&tasks, 0, jst(2026, 12, 7, 11), 12).is_none());
        assert!(noon_notice(&tasks, 0, jst(2026, 12, 7, 18), 12).is_none());
        assert!(noon_notice(&[], 0, now, 12).is_none());
    }

    #[test]
    fn 夜の日課は21時から静かな時間の前まで() {
        assert!(routine_notice(jst(2026, 12, 7, 20), 21, 23, 7).is_none());
        let n = routine_notice(jst(2026, 12, 7, 21), 21, 23, 7).unwrap();
        assert_eq!(n.key, "routine:mediashelf:2026-12-07");
        assert!(routine_notice(jst(2026, 12, 7, 23), 21, 23, 7).is_none());
        // 静かな時間が 21 時からなら出さない
        assert!(routine_notice(jst(2026, 12, 7, 21), 21, 21, 7).is_none());
    }

    #[test]
    fn バックアップは14日たったら聞く() {
        let now = jst(2026, 12, 7, 10);
        assert!(backup_notice(None, now, 14).is_none());
        assert!(backup_notice(Some(now - 13 * DAY_MS), now, 14).is_none());
        let n = backup_notice(Some(now - 24 * DAY_MS), now, 14).unwrap();
        assert!(n.body.contains("24 日"));
        assert_eq!(n.window_ms, 3 * DAY_MS);
    }

    #[test]
    fn バックアップの記録からいちばん新しい時刻を読む() {
        let state = r#"{"lastFinished":"2026-11-13T13:56:19.1684823+09:00","apps":{
            "a":{"at":"2026-11-29T12:33:06.1637591+09:00","status":"ok"},
            "b":{"at":"2026-12-01T00:00:00+09:00","status":"error"}}}"#;
        assert_eq!(last_backup_ms(state), Some(jst(2026, 11, 29, 12) + (33 * 60 + 6) * 1000));
        assert_eq!(last_backup_ms("{}"), None);
        assert_eq!(iso_ms("2026-01-01T00:00:00Z"), Some(crate::clock::days_from_civil(2026, 1, 1) * DAY_MS));
        assert_eq!(iso_ms("だめ"), None);
    }

    #[test]
    fn バックアップの記録の場所はksanhubの設定に従う() {
        let dir = tempfile::tempdir().unwrap();
        let hub = dir.path().join("KsanHub");
        std::fs::create_dir_all(&hub).unwrap();
        assert_eq!(backup_state_path(dir.path()), hub.join("backups").join("backup-state.json"));
        let other = dir.path().join("elsewhere");
        std::fs::write(
            hub.join("settings.json"),
            serde_json::json!({ "backupDir": other.to_string_lossy() }).to_string(),
        )
        .unwrap();
        assert_eq!(backup_state_path(dir.path()), other.join("backup-state.json"));
    }
}
