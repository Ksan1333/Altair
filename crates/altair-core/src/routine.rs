//! 定期タスク（2026-12-08 持ち主の希望「オリジナルの定期タスクを作成して実行させたい。例えば中古品を探すために巡回する」）。
//!
//! - 持ち主が「何を頼むか」と「いつ」（毎日 HH:MM・N 時間ごと）を登録する。置き場はデータの場所の `routines.json`
//! - 見張り（30 秒ごと）が時刻の来たものを 1 つずつ動かす：タスクごとの会話に頼む文を足し、会話のモデルと道具で返事を作り、
//!   お知らせに出す。前回の返事を添えて「新しいもの・変わったことだけ」を報告させる
//! - 自動で動くので、選択肢で聞く・確認が要る道具は使わせない（調べて報告するだけ）
use crate::server::Shared;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;

/// 1 日に動かす回数の上限（全部のタスクで。使いすぎを防ぐ）
pub const DAILY_RUNS_MAX: usize = 48;
/// N 時間ごとの最小（1 時間）
pub const HOURS_MIN: u32 = 1;
const JST_MS: i64 = 9 * 3_600_000;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum Every {
    /// 毎日 決まった時刻（日本時間）
    Daily { hour: u32, minute: u32 },
    /// N 時間ごと
    Hours { n: u32 },
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Routine {
    pub id: String,
    pub title: String,
    pub prompt: String,
    pub every: Every,
    pub enabled: bool,
    #[serde(default)]
    pub conversation_id: Option<String>,
    #[serde(default)]
    pub last_run_ms: Option<i64>,
    /// 前回の返事（次の回に添える。600 文字まで）
    #[serde(default)]
    pub last_summary: Option<String>,
    pub created_ms: i64,
}

fn path(dir: &Path) -> PathBuf {
    dir.join("routines.json")
}

pub fn load(dir: &Path) -> Vec<Routine> {
    std::fs::read_to_string(path(dir))
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default()
}

pub fn save(dir: &Path, list: &[Routine]) -> std::io::Result<()> {
    std::fs::create_dir_all(dir)?;
    let tmp = dir.join("routines.json.tmp");
    std::fs::write(&tmp, serde_json::to_string_pretty(list).unwrap_or_default())?;
    std::fs::rename(tmp, path(dir))
}

/// 入力を確かめる（題名・頼む文・時刻）
pub fn check(title: &str, prompt: &str, every: &Every) -> Result<(), String> {
    if title.trim().is_empty() || title.chars().count() > 40 {
        return Err("題名は 1〜40 文字にしてください".into());
    }
    if prompt.trim().is_empty() || prompt.chars().count() > 2000 {
        return Err("頼む文は 1〜2000 文字にしてください".into());
    }
    match every {
        Every::Daily { hour, minute } if *hour < 24 && *minute < 60 => Ok(()),
        Every::Hours { n } if (HOURS_MIN..=168).contains(n) => Ok(()),
        _ => Err("いつ動かすかの指定が正しくありません".into()),
    }
}

/// 今動かすときか。毎日の時刻は、その時刻を過ぎていて今日まだ動かしていなければ（PC を開いたのが遅れても 1 回）
pub fn due(r: &Routine, now: i64) -> bool {
    if !r.enabled {
        return false;
    }
    match r.every {
        Every::Hours { n } => r.last_run_ms.is_none_or(|t| now - t >= i64::from(n) * 3_600_000),
        Every::Daily { hour, minute } => {
            let day = (now + JST_MS).div_euclid(86_400_000);
            let at = day * 86_400_000 - JST_MS + i64::from(hour * 60 + minute) * 60_000;
            now >= at && r.last_run_ms.is_none_or(|t| t < at)
        }
    }
}

/// 自動で動かすときに添える指示
pub const SYSTEM: &str = "- これは持ち主が登録した定期タスクの自動実行です。持ち主はその場にいません。ask の道具や、確認が要る道具（記録する・開く・送るなど）は使わず、調べて報告するだけにします。\n\
- 報告は短く、見出しと箇条書きで書きます。前回の結果が添えてあれば、前回から新しいもの・変わったことだけを書き、なければ「新しいものはありません」とだけ書きます。";

/// 会話に足す頼む文（前回の結果を添える）
pub fn turn_text(r: &Routine) -> String {
    match (&r.last_summary, r.last_run_ms) {
        (Some(s), Some(t)) if !s.trim().is_empty() => format!(
            "{}\n\n（定期タスクの自動実行。前回 {} の結果：\n{}\n）",
            r.prompt.trim(),
            crate::clock::ymd(t, JST_MS),
            s.trim()
        ),
        _ => format!("{}\n\n（定期タスクの自動実行。初回です）", r.prompt.trim()),
    }
}

/// 1 つ動かす（「今すぐ実行」と見張りから）。返事の文を返す
pub async fn run(app: &Shared, id: &str) -> Result<String, String> {
    let dir = app.data_dir().ok_or("データの場所が分かりません")?;
    let Some(mut r) = load(&dir).into_iter().find(|r| r.id == id) else {
        return Err("その定期タスクはありません".into());
    };
    let conv_id = match r.conversation_id.clone().filter(|c| app.store.conversation(c).ok().flatten().is_some()) {
        Some(c) => c,
        None => {
            let c = app.store.add_conversation(&format!("定期：{}", r.title), "routine").map_err(|e| e.to_string())?;
            c.id
        }
    };
    app.store
        .add_message(&conv_id, "user", &turn_text(&r), None, None, "ok")
        .map_err(|e| e.to_string())?;
    let (tx, mut rx) = tokio::sync::mpsc::channel(64);
    // 流れは捨てる（画面は会話を読み直して出す）
    tokio::spawn(async move { while rx.recv().await.is_some() {} });
    let m = crate::chat::reply_with(app, &conv_id, None, Some(SYSTEM), tx).await.map_err(|e| e.to_string())?;
    let now = crate::now_ms();
    r.conversation_id = Some(conv_id.clone());
    r.last_run_ms = Some(now);
    r.last_summary = (m.status == "ok").then(|| m.text.chars().take(600).collect());
    // 読み直してから書く（動かしている間に持ち主が直したものを消さない）
    let mut list = load(&dir);
    if let Some(x) = list.iter_mut().find(|x| x.id == r.id) {
        x.conversation_id = r.conversation_id.clone();
        x.last_run_ms = r.last_run_ms;
        x.last_summary = r.last_summary.clone();
    }
    save(&dir, &list).map_err(|e| e.to_string())?;
    let body: String = m.text.lines().map(str::trim).filter(|l| !l.is_empty()).collect::<Vec<_>>().join(" ").chars().take(120).collect();
    let n = crate::notify::Notice::new("schedule", format!("定期：{}", r.title), body, format!("schedule-{}-{now}", r.id))
        .link(format!("#/chat/{conv_id}"));
    crate::notify::send(app, n, now).await;
    if m.status == "ok" { Ok(m.text) } else { Err(m.text) }
}

/// 見張り：時刻の来た定期タスクを 1 つだけ裏で動かす（動いている間は次を始めない）
pub async fn tick(app: &Shared, now: i64) {
    let Some(dir) = app.data_dir() else { return };
    if app.routine_busy.load(Ordering::SeqCst) {
        return;
    }
    let list = load(&dir);
    let day_start = (now + JST_MS).div_euclid(86_400_000) * 86_400_000 - JST_MS;
    let today = list.iter().filter(|r| r.last_run_ms.is_some_and(|t| t >= day_start)).count();
    if today >= DAILY_RUNS_MAX {
        return;
    }
    let Some(r) = list.into_iter().find(|r| due(r, now)) else { return };
    app.routine_busy.store(true, Ordering::SeqCst);
    let app2 = app.clone();
    tokio::spawn(async move {
        if let Err(e) = run(&app2, &r.id).await {
            tracing::warn!("定期タスク「{}」を動かせません: {e}", r.title);
            // 失敗しても同じ回をすぐやり直さない（次の時刻まで待つ）
            if let Some(dir) = app2.data_dir() {
                let mut list = load(&dir);
                if let Some(x) = list.iter_mut().find(|x| x.id == r.id) {
                    x.last_run_ms = Some(crate::now_ms());
                }
                let _ = save(&dir, &list);
            }
        }
        app2.routine_busy.store(false, Ordering::SeqCst);
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn r(every: Every, last: Option<i64>) -> Routine {
        Routine { id: "a".into(), title: "中古".into(), prompt: "探して".into(), every, enabled: true, conversation_id: None, last_run_ms: last, last_summary: None, created_ms: 0 }
    }
    // 2026-12-08 09:00 JST = 2026-12-08 00:00 UTC
    const NINE: i64 = 1_796_688_000_000;

    #[test]
    fn 毎日の時刻を過ぎて今日まだなら動かす() {
        let x = r(Every::Daily { hour: 9, minute: 0 }, None);
        assert!(!due(&x, NINE - 60_000));
        assert!(due(&x, NINE));
        assert!(due(&x, NINE + 5 * 3_600_000));
        let done = r(Every::Daily { hour: 9, minute: 0 }, Some(NINE + 1));
        assert!(!due(&done, NINE + 3_600_000));
        // 次の日の 9 時にまた
        assert!(due(&done, NINE + 86_400_000));
        let mut off = x.clone();
        off.enabled = false;
        assert!(!due(&off, NINE));
    }

    #[test]
    fn n_時間ごと() {
        let x = r(Every::Hours { n: 6 }, Some(NINE));
        assert!(!due(&x, NINE + 5 * 3_600_000));
        assert!(due(&x, NINE + 6 * 3_600_000));
        assert!(due(&r(Every::Hours { n: 6 }, None), NINE));
    }

    #[test]
    fn 入力を確かめる() {
        assert!(check("中古", "探して", &Every::Daily { hour: 9, minute: 30 }).is_ok());
        assert!(check("", "探して", &Every::Hours { n: 6 }).is_err());
        assert!(check("中古", "探して", &Every::Hours { n: 0 }).is_err());
        assert!(check("中古", "探して", &Every::Daily { hour: 24, minute: 0 }).is_err());
    }

    #[test]
    fn 前回の結果を添える() {
        let mut x = r(Every::Hours { n: 6 }, None);
        assert!(turn_text(&x).contains("初回"));
        x.last_run_ms = Some(NINE);
        x.last_summary = Some("製品 A が 2 万円".into());
        let t = turn_text(&x);
        assert!(t.contains("2026-12-08") && t.contains("製品 A が 2 万円"));
    }
}
