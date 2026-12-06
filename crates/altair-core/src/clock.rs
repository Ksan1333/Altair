//! 時刻と暦の計算（UNIX ミリ秒から）。外の crate を使わない小さな計算だけ。
//! 支出の月と日は日本時間（UTC+9。夏時間はない）で区切る。

/// 日本時間（UTC+9）
pub const JST_MS: i64 = 9 * 3600 * 1000;
/// 北京時間（UTC+8。DeepSeek の祝日の日付）
pub const BEIJING_MS: i64 = 8 * 3600 * 1000;
pub const DAY_MS: i64 = 24 * 3600 * 1000;

/// 1970-01-01 からの日数を年・月・日にする（Howard Hinnant の方法）
pub fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (if m <= 2 { y + 1 } else { y }, m, d)
}

/// 年・月・日を 1970-01-01 からの日数にする
pub fn days_from_civil(y: i64, m: u32, d: u32) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y.rem_euclid(400);
    let mp = (m as i64 + 9) % 12;
    let doy = (153 * mp + 2) / 5 + d as i64 - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

/// その時刻の、時差 offset の地域での日付（"2026-11-30"）
pub fn ymd(ms: i64, offset_ms: i64) -> String {
    let (y, m, d) = civil_from_days((ms + offset_ms).div_euclid(DAY_MS));
    format!("{y:04}-{m:02}-{d:02}")
}

/// UTC での曜日（0 = 日曜）
pub fn weekday_utc(ms: i64) -> u32 {
    // 1970-01-01 は木曜
    ((ms.div_euclid(DAY_MS) + 4).rem_euclid(7)) as u32
}

/// UTC の 0 時からの分
pub fn minutes_of_day_utc(ms: i64) -> i64 {
    ms.rem_euclid(DAY_MS) / 60_000
}

/// 日本時間の年と月
pub fn month_jst(ms: i64) -> (i64, u32) {
    let (y, m, _) = civil_from_days((ms + JST_MS).div_euclid(DAY_MS));
    (y, m)
}

/// 日本時間のその月の始まりと、次の月の始まり（UNIX ミリ秒）
pub fn month_range_jst(year: i64, month: u32) -> (i64, i64) {
    let start = days_from_civil(year, month, 1) * DAY_MS - JST_MS;
    let (ny, nm) = if month == 12 {
        (year + 1, 1)
    } else {
        (year, month + 1)
    };
    (start, days_from_civil(ny, nm, 1) * DAY_MS - JST_MS)
}

/// "2026-11" を年と月にする
pub fn parse_month(s: &str) -> Option<(i64, u32)> {
    let (y, m) = s.split_once('-')?;
    let (y, m) = (y.parse::<i64>().ok()?, m.parse::<u32>().ok()?);
    ((1970..=9999).contains(&y) && (1..=12).contains(&m) && s.len() == 7).then_some((y, m))
}

/// 日本時間で書いた時刻を UNIX ミリ秒に（テスト用）
#[cfg(test)]
pub(crate) fn jst(y: i64, m: u32, d: u32, h: i64, min: i64) -> i64 {
    days_from_civil(y, m, d) * DAY_MS + (h * 60 + min) * 60_000 - JST_MS
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn 暦の行き来() {
        for (y, m, d) in [
            (1970, 1, 1),
            (2000, 2, 29),
            (2026, 11, 30),
            (2027, 1, 1),
            (2028, 12, 31),
        ] {
            assert_eq!(civil_from_days(days_from_civil(y, m, d)), (y, m, d));
        }
        assert_eq!(days_from_civil(1970, 1, 1), 0);
        // 2026-11-29 は日曜、2026-12-01 は火曜（日本時間の昼は UTC でも同じ日）
        assert_eq!(weekday_utc(jst(2026, 11, 29, 12, 0)), 0);
        assert_eq!(weekday_utc(jst(2026, 12, 1, 12, 0)), 2);
    }

    #[test]
    fn 日本時間の月と日の区切り() {
        // 日本時間の 12 月 1 日 0 時は、UTC ではまだ 11 月 30 日
        let t = jst(2026, 12, 1, 0, 0);
        assert_eq!(month_jst(t), (2026, 12));
        assert_eq!(month_jst(t - 1), (2026, 11));
        assert_eq!(ymd(t, JST_MS), "2026-12-01");
        assert_eq!(ymd(t, 0), "2026-11-30");
        assert_eq!(
            month_range_jst(2026, 11),
            (jst(2026, 11, 1, 0, 0), jst(2026, 12, 1, 0, 0))
        );
        assert_eq!(month_range_jst(2026, 12).1, jst(2027, 1, 1, 0, 0));
        assert_eq!(parse_month("2026-11"), Some((2026, 11)));
        for bad in ["2026-13", "2026-1", "26-11", "2026/11", ""] {
            assert_eq!(parse_month(bad), None, "{bad}");
        }
    }
}
