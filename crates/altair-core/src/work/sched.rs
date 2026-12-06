//! 空き時間帯の予約（仕様書 7 章・AUTO-06。M2-5）。
//!
//! - 頼むときに「今すぐ／空き時間帯／日時」を選ぶ。今すぐでなければ「順番待ち」（queued）で置き、worktree はまだ作らない
//! - 空き時間帯：DeepSeek の混む時間帯（平日の 10〜13 時・15〜19 時。中国の祝日と土日は空き）でない時刻。いま空いていればすぐ始める
//! - 見張り（30 秒ごと）が、始める時刻を過ぎた順番待ちを始める。途中で混む時間帯に入っても止めない
//! - 順番待ちは「止める」でやめられ（canceled）、「今すぐ始める」で待たずに始められる

use super::{WorkError, fail};
use crate::db::Task;
use crate::server::Shared;
use serde_json::json;

const MIN_MS: i64 = 60_000;
/// 日時で予約できる先（7 日まで）
const MAX_AHEAD_MS: i64 = 7 * 24 * 60 * MIN_MS;

/// 始める時刻の選び方
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Start {
    Now,
    OffPeak,
    At(i64),
}

/// 次に混む時間帯でなくなる時刻（いま空いていれば now）。分の区切りで探す
pub fn next_offpeak(now: i64, holidays: &[String]) -> i64 {
    if !crate::pricing::is_deepseek_peak(now, holidays) {
        return now;
    }
    let mut t = now - now.rem_euclid(MIN_MS) + MIN_MS;
    for _ in 0..(2 * 24 * 60) {
        if !crate::pricing::is_deepseek_peak(t, holidays) {
            return t;
        }
        t += MIN_MS;
    }
    t
}

/// 始める時刻（None なら今すぐ）
pub fn start_time(start: Start, now: i64, holidays: &[String]) -> Result<Option<i64>, String> {
    match start {
        Start::Now => Ok(None),
        Start::OffPeak => {
            let t = next_offpeak(now, holidays);
            Ok((t > now).then_some(t))
        }
        Start::At(t) => {
            if t > now + MAX_AHEAD_MS {
                return Err("予約できるのは 7 日先までです".into());
            }
            Ok((t > now + MIN_MS / 2).then_some(t))
        }
    }
}

/// 予約の文（作業の結果の欄に出す）
pub fn queued_text(at: i64, offpeak: bool) -> String {
    let jst = at + 9 * 3_600_000;
    let (_, m, d) = crate::clock::civil_from_days(jst.div_euclid(86_400_000));
    let min = jst.rem_euclid(86_400_000) / MIN_MS;
    format!(
        "{}（{m}/{d} {:02}:{:02}）に始めます",
        if offpeak {
            "空き時間帯"
        } else {
            "予約した時刻"
        },
        min / 60,
        min % 60
    )
}

/// 始める時刻を過ぎた順番待ちを始める（見張りから）。始めた数を返す
pub async fn tick(app: &Shared, now: i64) -> usize {
    let mut due: Vec<Task> = app
        .store
        .tasks(Some("altair"), Some("queued"))
        .unwrap_or_default()
        .into_iter()
        .filter(|t| t.start_at_ms.is_none_or(|at| at <= now))
        // 分けた作業は、前の作業が終わってから
        .filter(|t| super::batch::ready(app, &t.id))
        .collect();
    // 頼んだ順に、同時に動かせる数が空いている分だけ始める
    due.sort_by_key(|t| (t.start_at_ms.unwrap_or(0), t.created_ms));
    let free =
        usize::from(app.settings().max_running.clamp(1, 4)).saturating_sub(super::busy_count(app));
    let mut n = 0;
    for t in due.into_iter().take(free) {
        if begin(app, &t.id).await {
            n += 1;
        }
    }
    n
}

/// 順番待ちを始める。始めたら true
async fn begin(app: &Shared, id: &str) -> bool {
    let Ok(Some(t)) = app.store.task(id) else {
        return false;
    };
    let temp = t
        .repo_id
        .as_deref()
        .is_some_and(|r| super::folder::temp(app, r).is_some());
    // 複数のリポジトリにまたがる作業：まとめた作業は計画を必ず書かせ、承認した計画から作った作業は書かせない（multi.rs）
    let role = super::multi::link_of(app, id).map(|l| l.role);
    let plan = match role.as_deref() {
        Some(super::multi::PARENT) => true,
        Some(_) => false,
        None => temp || super::needs_plan(app.settings().plan_first, &t.goal, &t.model),
    };
    let status = if plan {
        "planning"
    } else {
        "running"
    };
    if !app
        .store
        .set_task_status(id, status, &["queued"], Some(""))
        .unwrap_or(false)
    {
        return false;
    }
    let _ = app.store.add_task_event(id, "scheduled.start", &json!({}));
    tracing::info!("予約した作業 {id} を始めます");
    if let Err(message) = super::launch(app, id).await {
        tracing::warn!("予約した作業 {id} を始められません: {message}");
        let _ = app
            .store
            .set_task_status(id, "failed", &["planning", "running"], Some(&message));
        let _ = app
            .store
            .add_task_event(id, "failed", &json!({ "message": message }));
    }
    true
}

/// 待たずに今すぐ始める
pub async fn start_now(app: &Shared, id: &str) -> Result<Task, WorkError> {
    let t = app
        .store
        .task(id)
        .map_err(fail)?
        .ok_or_else(|| WorkError::NotFound("その作業はありません".into()))?;
    if t.status != "queued" {
        return Err(WorkError::Refused(
            "今すぐ始められるのは、順番待ちの作業だけです".into(),
        ));
    }
    if !begin(app, id).await {
        return Err(WorkError::Refused("順番待ちではなくなりました".into()));
    }
    app.store
        .task(id)
        .map_err(fail)?
        .ok_or_else(|| WorkError::NotFound("その作業はありません".into()))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 日本時間の 2026-12-y の h:m（12/1 は火曜）
    fn jst(d: u32, h: i64, m: i64) -> i64 {
        crate::clock::days_from_civil(2026, 12, d) * 86_400_000 - 9 * 3_600_000
            + h * 3_600_000
            + m * MIN_MS
    }

    #[test]
    fn 空き時間帯を探す() {
        let none: Vec<String> = Vec::new();
        // 火曜 9:30 は空き → いま
        assert_eq!(next_offpeak(jst(1, 9, 30), &none), jst(1, 9, 30));
        // 火曜 11:05:20 は混む → 13:00
        assert_eq!(next_offpeak(jst(1, 11, 5) + 20_000, &none), jst(1, 13, 0));
        // 火曜 16:00 → 19:00
        assert_eq!(next_offpeak(jst(1, 16, 0), &none), jst(1, 19, 0));
        // 中国の祝日なら一日中空き
        assert_eq!(
            next_offpeak(jst(1, 11, 0), &["2026-12-01".to_string()]),
            jst(1, 11, 0)
        );
        // 土曜は空き
        assert_eq!(next_offpeak(jst(5, 11, 0), &none), jst(5, 11, 0));
    }

    #[test]
    fn 始める時刻() {
        let none: Vec<String> = Vec::new();
        let now = jst(1, 11, 0);
        assert_eq!(start_time(Start::Now, now, &none), Ok(None));
        assert_eq!(
            start_time(Start::OffPeak, now, &none),
            Ok(Some(jst(1, 13, 0)))
        );
        assert_eq!(start_time(Start::OffPeak, jst(1, 9, 0), &none), Ok(None));
        assert_eq!(
            start_time(Start::At(jst(2, 3, 0)), now, &none),
            Ok(Some(jst(2, 3, 0)))
        );
        assert_eq!(
            start_time(Start::At(now - 5 * MIN_MS), now, &none),
            Ok(None),
            "過ぎた時刻はすぐ"
        );
        assert!(start_time(Start::At(jst(9, 0, 0)), now, &none).is_err());
        assert_eq!(
            queued_text(jst(1, 13, 0), true),
            "空き時間帯（12/1 13:00）に始めます"
        );
    }

    #[test]
    fn 今すぐは混む時間帯でも待たない() {
        let none: Vec<String> = Vec::new();
        // 火曜 11:00 は DeepSeek の混む時間帯（料金 2 倍）。「今すぐ」なら順番待ちにせず、すぐ始める
        let peak = jst(1, 11, 0);
        assert!(crate::pricing::is_deepseek_peak(peak, &none));
        assert_eq!(start_time(Start::Now, peak, &none), Ok(None));
        // 空き時間帯を選んだときだけ、空くまで待つ
        assert_eq!(
            start_time(Start::OffPeak, peak, &none),
            Ok(Some(jst(1, 13, 0)))
        );
    }
}
