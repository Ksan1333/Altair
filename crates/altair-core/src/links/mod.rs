//! 持ち主のほかのアプリとやりとりする会話の道具（2026-12-07 ユーザーの希望「ReviewInsight、MediaShelf、InstaVault、Kiln、Kurashi、Basho との通信をできるようにして」）。
//!
//! どの道具も持ち主の記録に触れ、結果がモデルに渡るので「外へ出る」扱い（`tools::catalog` が付ける）。
//! 書く・動かす道具は確認つき（`confirm_summary` の 1 行を画面と声で出してから動く）。
//! 鍵（URL・合言葉）は資格情報マネージャーから読み、モデルには渡さない。
//! Deneb のデータには触らない（AGENTS.md）。

use crate::server::Shared;
use serde_json::Value;

pub mod basho;
pub mod chart;
pub mod extra;
pub mod kurashi;
pub mod notoha;
pub mod pcapps;
pub mod reviewinsight;

/// (名前, 設定の 1 行, 確認が要るか, 仕様)
pub fn specs() -> Vec<(&'static str, &'static str, bool, Value)> {
    let mut out = Vec::new();
    out.extend(kurashi::specs());
    out.extend(reviewinsight::specs());
    out.extend(pcapps::specs());
    out.extend(basho::specs());
    out.extend(notoha::specs());
    out.extend(extra::specs());
    out
}

/// 確認に出す 1 行。この組の道具でなければ None
pub fn confirm_summary(name: &str, v: &Value) -> Option<String> {
    kurashi::confirm_summary(name, v).or_else(|| reviewinsight::confirm_summary(name, v))
        .or_else(|| pcapps::confirm_summary(name, v))
        .or_else(|| basho::confirm_summary(name, v))
        .or_else(|| notoha::confirm_summary(name, v))
        .or_else(|| extra::confirm_summary(name, v))
}

/// 道具を動かす（確認は呼ぶ側で済ませる）。この組の道具でなければ None
pub async fn run(app: &Shared, name: &str, v: &Value) -> Option<Value> {
    if let Some(r) = kurashi::run(app, name, v).await {
        return Some(r);
    }
    if let Some(r) = reviewinsight::run(app, name, v).await {
        return Some(r);
    }
    if let Some(r) = pcapps::run(app, name, v).await {
        return Some(r);
    }
    if let Some(r) = basho::run(app, name, v).await {
        return Some(r);
    }
    if let Some(r) = notoha::run(app, name, v).await {
        return Some(r);
    }
    extra::run(app, name, v).await
}

/// 日本時間の今日から `back` 日前までの日付か確かめる（省くと今日）
pub fn recent_date(v: &Value, now_ms: i64, back: i64) -> Result<String, String> {
    let today = crate::clock::ymd(now_ms, crate::clock::JST_MS);
    let date = match v.as_str().map(str::trim).filter(|d| !d.is_empty()) {
        None => return Ok(today),
        Some(d) => d.to_string(),
    };
    if !is_ymd(&date) {
        return Err("日付は YYYY-MM-DD で入れてください".into());
    }
    if date > today {
        return Err("先の日には記録できません".into());
    }
    let oldest = crate::clock::ymd(now_ms - back * crate::clock::DAY_MS, crate::clock::JST_MS);
    if date < oldest {
        return Err(format!("記録できるのは {back} 日前までです"));
    }
    Ok(date)
}

/// その名前の exe が起動しているか（Windows の tasklist で見る。分からなければ起動中とみなす）
pub fn exe_running(exe: &str) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        let exe = exe.to_ascii_lowercase();
        std::process::Command::new("tasklist")
            .args(["/FI", &format!("IMAGENAME eq {exe}"), "/NH"])
            .creation_flags(0x0800_0000)
            .output()
            .map(|o| String::from_utf8_lossy(&o.stdout).to_ascii_lowercase().contains(&exe))
            .unwrap_or(true)
    }
    #[cfg(not(windows))]
    {
        let _ = exe;
        false
    }
}

/// YYYY-MM-DD の形か
pub fn is_ymd(s: &str) -> bool {
    s.len() == 10
        && s.chars()
            .enumerate()
            .all(|(i, c)| if i == 4 || i == 7 { c == '-' } else { c.is_ascii_digit() })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn 日付は今日から決めた日数前までだけ() {
        let now = crate::clock::days_from_civil(2026, 12, 7) * crate::clock::DAY_MS;
        assert_eq!(recent_date(&Value::Null, now, 7).unwrap(), "2026-12-07");
        assert_eq!(recent_date(&json!("2026-12-01"), now, 7).unwrap(), "2026-12-01");
        assert!(recent_date(&json!("2026-11-29"), now, 7).is_err());
        assert!(recent_date(&json!("2026-12-08"), now, 7).is_err());
        assert!(recent_date(&json!("12/07"), now, 7).is_err());
    }
}
