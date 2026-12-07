//! 先回りの知らせ（仕様書 8 章。M4-2）：Release 忘れ・片づけ忘れ・期限・朝のまとめ。
//!
//! - git は 1 時間に 1 回、登録したリポジトリの clone を読むだけ（`--no-optional-locks`。書き換えない・fetch しない）
//! - Release 忘れ：Release が要るリポジトリで、最後のタグのあとの既定のブランチの commit が 3 日以上残っている
//! - 片づけ忘れ：commit していない変更が 3 日以上さわられていない、か push していない commit が 3 日以上そのまま
//! - 期限：自分のタスクの期限の前日と当日（当日は急ぎ）。朝の時刻を過ぎてから出す
//! - 朝のまとめ：毎朝（設定の時刻。既定 8 時）1 回。夜の知らせ・夜のあいだに終わった作業・承認待ち・今日の期限・
//!   昨日と今月の支出・Release がまだのもの。声を使っていれば、その日 PC を最初にさわったときに読み上げる

use super::{DAY_MS, HOUR_MS, JST_MS, Notice, day_start_jst, hour_jst, is_night, send};
use crate::db::{Repo, Task};
use crate::server::Shared;
use std::path::Path;

/// 「そのまま」とみなす長さ
pub const STALE_MS: i64 = 3 * DAY_MS;
/// git を読む間隔
pub const GIT_EVERY_MS: i64 = HOUR_MS;
/// 朝のまとめを読み上げる「PC をさわった」とみなす長さ
const ACTIVE_MS: u64 = 60_000;

/// clone の様子
#[derive(Debug, Default, Clone, PartialEq)]
pub struct CloneState {
    /// 最後のタグと、そのあとの既定のブランチの commit の数・いちばん古い commit の時刻
    pub release: Option<(String, usize, i64)>,
    /// commit していないファイルの数と、いちばん新しい変更の時刻
    pub dirty: Option<(usize, i64)>,
    /// push していない commit の数と、いちばん新しい commit の時刻
    pub unpushed: Option<(usize, i64)>,
}

/// `%ct`（秒）の行を、ミリ秒の一覧に
fn times(out: &str) -> Vec<i64> {
    out.lines()
        .filter_map(|l| l.trim().parse::<i64>().ok())
        .map(|s| s * 1000)
        .collect()
}

/// clone を読む（読めないところは None のまま）
pub fn inspect(path: &Path, default_branch: &str, needs_release: bool) -> CloneState {
    let git =
        |args: &[&str]| crate::git::run(path, &[&["--no-optional-locks"], args].concat()).ok();
    let mut st = CloneState::default();
    if needs_release
        && let Some(tag) = git(&["describe", "--tags", "--abbrev=0", default_branch])
            .map(|t| t.trim().to_string())
            .filter(|t| !t.is_empty())
        && let Some(out) = git(&["log", &format!("{tag}..{default_branch}"), "--format=%ct"])
    {
        let t = times(&out);
        if let Some(oldest) = t.iter().min() {
            st.release = Some((tag, t.len(), *oldest));
        }
    }
    if let Some(out) = git(&["status", "--porcelain"]) {
        let files: Vec<&str> = out
            .lines()
            .filter(|l| l.len() > 3)
            .map(|l| l[3..].rsplit(" -> ").next().unwrap_or("").trim_matches('"'))
            .collect();
        if !files.is_empty() {
            // 消したファイルは時刻がないので、ほかのファイルと index の時刻で見る
            let newest = files
                .iter()
                .filter_map(|f| std::fs::metadata(path.join(f)).ok())
                .chain(std::fs::metadata(path.join(".git").join("index")).ok())
                .filter_map(|m| m.modified().ok())
                .filter_map(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                .map(|d| d.as_millis() as i64)
                .max()
                .unwrap_or_else(crate::now_ms);
            st.dirty = Some((files.len(), newest));
        }
    }
    // リモートがなければ、push していないとは言わない
    if git(&["remote"]).is_some_and(|r| !r.trim().is_empty())
        && let Some(out) = git(&[
            "log",
            "--exclude=altair/*",
            "--branches",
            "--not",
            "--remotes",
            "--format=%ct",
        ])
    {
        let t = times(&out);
        if let Some(newest) = t.iter().max() {
            st.unpushed = Some((t.len(), *newest));
        }
    }
    st
}

fn days_ago(now: i64, at: i64) -> i64 {
    ((now - at) / DAY_MS).max(0)
}

/// Release 忘れ
pub fn release_notice(repo: &Repo, st: &CloneState, now: i64) -> Option<Notice> {
    let (tag, n, oldest) = st.release.as_ref()?;
    if now - oldest < STALE_MS {
        return None;
    }
    let body = format!(
        "{tag} のあとに commit が {n} 個あります（いちばん古いのは {} 日前）",
        days_ago(now, *oldest)
    );
    Some(
        Notice::new(
            "release",
            format!("Release がまだです：{}", repo.name),
            body,
            format!("release:{}", repo.id),
        )
        .link("#/work"),
    )
}

/// 片づけ忘れ
pub fn tidy_notice(repo: &Repo, st: &CloneState, now: i64) -> Option<Notice> {
    let dirty = st.dirty.filter(|(_, t)| now - t >= STALE_MS);
    let unpushed = st.unpushed.filter(|(_, t)| now - t >= STALE_MS);
    let mut parts = Vec::new();
    if let Some((n, _)) = dirty {
        parts.push(format!("commit していない変更 {n} ファイル"));
    }
    if let Some((n, _)) = unpushed {
        parts.push(format!("push していない commit {n} 個"));
    }
    if parts.is_empty() {
        return None;
    }
    let body = format!("{}が 3 日以上そのままです", parts.join("と"));
    Some(
        Notice::new(
            "tidy",
            format!("片づけ忘れ：{}", repo.name),
            body,
            format!("tidy:{}", repo.id),
        )
        .link("#/work"),
    )
}

/// まだ済んでいない自分のタスク
fn open_todo(t: &Task) -> bool {
    t.assignee == "me" && !matches!(t.status.as_str(), "done" | "canceled")
}

/// 期限の前日と当日（当日は急ぎ）。朝の時刻より前は出さない
pub fn due_notices(tasks: &[Task], now: i64, morning_hour: u8) -> Vec<Notice> {
    if hour_jst(now) < morning_hour {
        return Vec::new();
    }
    let today = day_start_jst(now);
    let ymd = crate::clock::ymd(now, JST_MS);
    tasks
        .iter()
        .filter(|t| open_todo(t))
        .filter_map(|t| {
            let day = day_start_jst(t.due_ms?);
            if day == today {
                Some(
                    Notice::new(
                        "due",
                        format!("今日が期限です：{}", t.title),
                        "今日中に済ませるタスクです",
                        format!("due:{}:{ymd}", t.id),
                    )
                    .urgent(),
                )
            } else if day == today + DAY_MS {
                Some(Notice::new(
                    "due",
                    format!("期限はあすです：{}", t.title),
                    "あすが期限のタスクです",
                    format!("due:{}:{ymd}", t.id),
                ))
            } else {
                None
            }
            .map(|n| n.link("#/tasks"))
        })
        .collect()
}

/// 朝のまとめの材料
#[derive(Debug, Default, Clone, PartialEq)]
pub struct Morning {
    pub night: i64,
    pub finished: i64,
    pub waiting: i64,
    pub due_today: Vec<String>,
    pub yesterday_yen: i64,
    pub month_yen: i64,
    pub releases: Vec<String>,
}

impl Morning {
    /// 知らせの 1 行（0 のものは書かない）
    pub fn line(&self) -> String {
        let mut p = Vec::new();
        if self.night > 0 {
            p.push(format!("夜の知らせ {} 件", self.night));
        }
        if self.finished > 0 {
            p.push(format!("終わった作業 {}", self.finished));
        }
        if self.waiting > 0 {
            p.push(format!("承認待ち {}", self.waiting));
        }
        if !self.due_today.is_empty() {
            p.push(format!("今日の期限 {}", self.due_today.len()));
        }
        p.push(format!(
            "昨日 {} 円（今月 {} 円）",
            self.yesterday_yen, self.month_yen
        ));
        if !self.releases.is_empty() {
            p.push(format!("Release まだ {}", self.releases.len()));
        }
        p.join("・")
    }

    /// 読み上げる文
    pub fn speech(&self) -> String {
        let mut s = String::from("おはようございます。");
        if self.finished > 0 {
            s.push_str(&format!(
                "夜のあいだに作業が {} 個終わりました。",
                self.finished
            ));
        }
        if self.waiting > 0 {
            s.push_str(&format!(
                "承認を待っている作業が {} 個あります。",
                self.waiting
            ));
        }
        match self.due_today.as_slice() {
            [] => {}
            [one] => s.push_str(&format!("今日が期限のタスクは「{one}」です。")),
            many => s.push_str(&format!("今日が期限のタスクが {} 個あります。", many.len())),
        }
        s.push_str(&format!(
            "昨日は {} 円、今月はここまで {} 円使いました。",
            self.yesterday_yen, self.month_yen
        ));
        match self.releases.as_slice() {
            [] => {}
            [one] => s.push_str(&format!("{one} の Release がまだです。")),
            many => s.push_str(&format!(
                "Release がまだのリポジトリが {} 個あります。",
                many.len()
            )),
        }
        if self.night > 0 {
            s.push_str("夜の知らせは画面で見てください。");
        }
        s
    }
}

/// 待っている作業（承認・計画・取り込み・止めて聞いている）
const WAITING: &[&str] = &["approval", "plan", "review", "stuck"];
/// 終わった記録
const FINISHED: &[&str] = &["merged", "merge.nothing", "done"];

fn gather(app: &Shared, now: i64, releases: Vec<String>) -> Morning {
    let s = app.settings();
    let rate = if s.yen_per_usd.is_finite() && s.yen_per_usd > 0.0 {
        s.yen_per_usd
    } else {
        0.0
    };
    let today = day_start_jst(now);
    // 夜のあいだ：きのうの夜の始まりから
    let since = today - DAY_MS + i64::from(s.notify.night_from) * HOUR_MS;
    let tasks = app.store.tasks(None, None).unwrap_or_default();
    let (y, m) = crate::clock::month_jst(now);
    let (from, _) = crate::clock::month_range_jst(y, m);
    let yen =
        |a: i64, b: i64| (app.store.api_usd_between(a, b).unwrap_or(0.0) * rate).round() as i64;
    Morning {
        night: app.store.night_notices().unwrap_or(0),
        finished: app.store.task_events_since(since, FINISHED).unwrap_or(0),
        waiting: tasks
            .iter()
            .filter(|t| t.assignee == "altair" && WAITING.contains(&t.status.as_str()))
            .count() as i64,
        due_today: tasks
            .iter()
            .filter(|t| open_todo(t) && t.due_ms.is_some_and(|d| day_start_jst(d) == today))
            .map(|t| t.title.clone())
            .collect(),
        yesterday_yen: yen(today - DAY_MS, today),
        month_yen: yen(from, now),
        releases,
    }
}

/// 見張り（30 秒ごと）から呼ぶ
pub async fn tick(app: &Shared, now: i64) {
    let due_git = {
        let mut w = app
            .notifier()
            .watch
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let due = now - w.last_git_ms >= GIT_EVERY_MS;
        if due {
            w.last_git_ms = now;
        }
        due
    };
    if due_git {
        scan_clones(app, now).await;
    }
    for n in due_notices(
        &app.store.tasks(Some("me"), None).unwrap_or_default(),
        now,
        app.settings().notify.morning_hour,
    ) {
        send(app, n, now).await;
    }
    morning(app, now).await;
    speak_morning(app, now);
    speak_call_outs(app, now);
    // 昼のリマインド・夜の日課・バックアップの声かけ（2026-12-07）
    let waiting = app
        .store
        .tasks(None, None)
        .unwrap_or_default()
        .iter()
        .filter(|t| t.assignee == "altair" && WAITING.contains(&t.status.as_str()))
        .count();
    super::daily::tick(app, now, waiting).await;
}

/// 登録した clone を読み、Release 忘れ・片づけ忘れを出す
async fn scan_clones(app: &Shared, now: i64) {
    let repos = app.store.repos().unwrap_or_default();
    let read = tokio::task::spawn_blocking(move || {
        repos
            .into_iter()
            .filter(|r| Path::new(&r.path).is_dir())
            .map(|r| {
                let st = inspect(Path::new(&r.path), &r.default_branch, r.needs_release);
                (r, st)
            })
            .collect::<Vec<_>>()
    })
    .await
    .unwrap_or_default();
    let mut releases = Vec::new();
    for (repo, st) in &read {
        if let Some(n) = release_notice(repo, st, now) {
            releases.push(repo.name.clone());
            send(app, n, now).await;
        }
        if let Some(n) = tidy_notice(repo, st, now) {
            send(app, n, now).await;
        }
    }
    app.notifier()
        .watch
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .releases = releases;
}

/// 朝のまとめ：朝の時刻を過ぎて夜でなければ、その日に 1 回
async fn morning(app: &Shared, now: i64) {
    let s = app.settings().notify;
    let today = day_start_jst(now);
    if hour_jst(now) < s.morning_hour || is_night(hour_jst(now), s.night_from, s.night_to) {
        return;
    }
    let releases = {
        let mut w = app
            .notifier()
            .watch
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        if w.morning_day == Some(today) {
            return;
        }
        w.morning_day = Some(today);
        w.releases.clone()
    };
    // Claude 財布（T4）：月が替わったら、前の月の効き目から配分の案を作り、変えるかを聞く
    if let Some(next) = crate::wallet::monthly(app, now) {
        let cur = app.settings().claude_wallet.plan_share;
        let month = crate::wallet::month_key(crate::clock::month_jst(now));
        let n = Notice::new(
            "wallet",
            "Claude 財布の配分を変えますか",
            format!(
                "前の月の「1 円あたりの効き目」から、計画の割合を {cur}% → {next}%（格上げ {}% → {}%）にする案です。変えるのは承認したときだけです",
                100 - u32::from(cur),
                100 - u32::from(next)
            ),
            format!("wallet:{month}"),
        )
        .link("#/spend");
        send(app, n, now).await;
    }
    let m = gather(app, now, releases);
    let _ = app.store.summarize_night();
    let key = format!("morning:{}", crate::clock::ymd(now, JST_MS));
    let n = Notice::new("summary", "朝のまとめ", m.line(), key).link("#/notices");
    let s = app.settings();
    if send(app, n, now).await.is_some() && s.voice.enabled && s.notify.call_out {
        app.notifier()
            .watch
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .morning_speech = Some((today, m.speech()));
    }
}

/// 朝のまとめを、その日 PC を最初にさわったときに読み上げる
fn speak_morning(app: &Shared, now: i64) {
    let mut w = app
        .notifier()
        .watch
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    let Some((day, _)) = &w.morning_speech else {
        return;
    };
    if *day != day_start_jst(now) {
        w.morning_speech = None;
        return;
    }
    if !crate::power::idle_ms().is_some_and(|ms| ms < ACTIVE_MS) || !app.settings().voice.enabled {
        return;
    }
    if let Some((_, text)) = w.morning_speech.take() {
        drop(w);
        app.voice().announce(text, None);
    }
}

/// 昼・夜・バックアップの声の呼びかけを、PC にいるときに 1 つずつ読む（期限を過ぎたものは捨てる。2026-12-07）
fn speak_call_outs(app: &Shared, now: i64) {
    let mut w = app
        .notifier()
        .watch
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    w.call_outs.retain(|(until, ..)| *until > now);
    if w.call_outs.is_empty()
        || app.voice().busy()
        || !crate::power::idle_ms().is_some_and(|ms| ms < ACTIVE_MS)
        || !app.settings().voice.enabled
    {
        return;
    }
    let (_, text, ask) = w.call_outs.remove(0);
    drop(w);
    app.voice().announce(text, ask);
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::process::Command;

    fn git(dir: &Path, args: &[&str], date: Option<&str>) {
        let mut c = Command::new("git");
        c.arg("-C")
            .arg(dir)
            .args([
                "-c",
                "user.name=t",
                "-c",
                "user.email=t@example.com",
                "-c",
                "commit.gpgsign=false",
                "-c",
                "tag.gpgsign=false",
            ])
            .args(args);
        if let Some(d) = date {
            c.env("GIT_COMMITTER_DATE", d).env("GIT_AUTHOR_DATE", d);
        }
        assert!(c.output().unwrap().status.success(), "git {args:?}");
    }

    fn repo(dir: &Path, needs_release: bool) -> Repo {
        Repo {
            name: "[リポジトリ]".into(),
            needs_release,
            ..crate::db::sample_repo(&dir.to_string_lossy())
        }
    }

    #[test]
    fn タグのあとの古い_commit_と_push_していない_commit_と変更を見つける() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path();
        git(p, &["init", "-q", "-b", "main"], None);
        std::fs::write(p.join("a.txt"), "1").unwrap();
        git(p, &["add", "."], None);
        git(
            p,
            &["commit", "-qm", "1"],
            Some("2026-11-01T00:00:00+09:00"),
        );
        git(p, &["tag", "v1.0.0"], None);
        std::fs::write(p.join("a.txt"), "2").unwrap();
        git(
            p,
            &["commit", "-qam", "2"],
            Some("2026-11-20T00:00:00+09:00"),
        );
        let now = crate::now_ms();
        let st = inspect(p, "main", true);
        let (tag, n, oldest) = st.release.clone().unwrap();
        assert_eq!((tag.as_str(), n), ("v1.0.0", 1));
        assert!(now - oldest > STALE_MS);
        assert!(st.dirty.is_none());
        assert!(st.unpushed.is_none(), "リモートがなければ見ない");
        let r = repo(p, true);
        assert!(
            release_notice(&r, &st, now)
                .unwrap()
                .body
                .starts_with("v1.0.0 のあとに commit が 1 個")
        );
        assert!(release_notice(&repo(p, false), &inspect(p, "main", false), now).is_none());

        // 変更したばかりなら、まだ片づけ忘れではない
        std::fs::write(p.join("b.txt"), "x").unwrap();
        let st = inspect(p, "main", false);
        assert_eq!(st.dirty.map(|d| d.0), Some(1));
        assert!(tidy_notice(&r, &st, now).is_none());
        let later = crate::now_ms() + STALE_MS + 1_000;
        assert_eq!(
            tidy_notice(&r, &st, later).unwrap().body,
            "commit していない変更 1 ファイルが 3 日以上そのままです"
        );

        // リモートがあって push していない commit
        let remote = tempfile::tempdir().unwrap();
        git(remote.path(), &["init", "-q", "--bare"], None);
        git(
            p,
            &["remote", "add", "origin", &remote.path().to_string_lossy()],
            None,
        );
        // Altair が作業に作るブランチ（altair/*）は数えない
        git(p, &["branch", "altair/0123abcd"], None);
        let st = inspect(p, "main", false);
        assert_eq!(st.unpushed.map(|u| u.0), Some(2));
        assert!(
            tidy_notice(&r, &st, later)
                .unwrap()
                .body
                .contains("push していない commit 2 個")
        );
    }

    fn todo(title: &str, due_ms: Option<i64>, status: &str) -> Task {
        Task {
            title: title.into(),
            assignee: "me".into(),
            status: status.into(),
            due_ms,
            ..Default::default()
        }
    }

    #[test]
    fn 期限は前日と当日だけ_当日は急ぎで_朝の時刻より前は出さない() {
        // 2026-12-02 09:00（日本時間）
        let now = 1_796_169_600_000;
        assert_eq!(hour_jst(now), 9);
        let today = day_start_jst(now);
        let tasks = vec![
            todo("[今日]", Some(today + 20 * HOUR_MS), "todo"),
            todo("[あす]", Some(today + DAY_MS + 3 * HOUR_MS), "todo"),
            todo("[あさって]", Some(today + 2 * DAY_MS), "todo"),
            todo("[済み]", Some(today + HOUR_MS), "done"),
            todo("[期限なし]", None, "todo"),
        ];
        let n = due_notices(&tasks, now, 8);
        assert_eq!(
            n.iter()
                .map(|x| (x.title.as_str(), x.urgent))
                .collect::<Vec<_>>(),
            [
                ("今日が期限です：[今日]", true),
                ("期限はあすです：[あす]", false)
            ]
        );
        assert!(due_notices(&tasks, now, 10).is_empty());
    }

    #[test]
    fn 朝のまとめの_1_行と読み上げ() {
        let m = Morning {
            night: 2,
            finished: 1,
            waiting: 0,
            due_today: vec!["[タスク]".into()],
            yesterday_yen: 12,
            month_yen: 340,
            releases: vec!["[リポジトリ]".into()],
        };
        assert_eq!(
            m.line(),
            "夜の知らせ 2 件・終わった作業 1・今日の期限 1・昨日 12 円（今月 340 円）・Release まだ 1"
        );
        let s = m.speech();
        assert!(s.starts_with("おはようございます。夜のあいだに作業が 1 個終わりました。今日が期限のタスクは「[タスク]」です。"), "{s}");
        assert!(s.contains("[リポジトリ] の Release がまだです。"));
        assert_eq!(Morning::default().line(), "昨日 0 円（今月 0 円）");
    }
}
