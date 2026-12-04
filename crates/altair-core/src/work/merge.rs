//! 取り込み（push）。仕様書 6 章「取り込み（push）の決まり」（M2-3）。git は Altair（持ち主）が動かす。エージェントには push させない。
//!
//! 1. 確認のコマンドは確認中（flow）で Altair が回した。通ったものだけがここに来る
//! 2. まだコミットしていない変更があれば、Altair がコミットする
//! 3. 既定のブランチの最新（origin）に rebase する。衝突したら rebase をやめて止めて聞く。元が進んでいたら確認のコマンドをもう一度回す
//! 4. `.github/workflows/` が変わっていたら push せずに止めて聞く（共通ルール：GitHub Actions は使わない）
//! 5. push のしかたが「見てから」なら、取り込みの承認待ち（review）で止まる。「自動」ならそのまま push する
//! 6. push のあと、手元の HEAD とリモートがそろったか確かめ、worktree とブランチを消す。元の clone が古くなったこと・Release が要るかを書く

use super::limits::{Why, to_stuck};
use super::{WorkError, fail};
use crate::db::{Repo, Task};
use crate::git;
use crate::server::{AppState, Shared};
use serde_json::json;
use std::path::{Path, PathBuf};

/// 取り込みの途中で止まったわけ
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Blocked {
    /// 衝突したファイル
    Conflict(Vec<String>),
    /// 変わったワークフローのファイル
    Workflow(Vec<String>),
    /// rebase のあと、確認のコマンドに落ちた
    CheckAfterRebase(String),
    /// push できない・リモートとそろわない
    Push(String),
}

/// 準備（コミット・rebase・ワークフローの確かめ）の結果
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Prepared {
    /// 取り込むものがない
    Nothing,
    /// push できる。rebase で元が進んだか
    Ready {
        rebased: bool,
    },
    Blocked(Blocked),
}

fn g(wt: &git::Wt, args: &[&str]) -> Result<String, String> {
    git::run_wt(wt, args).map_err(|e| e.to_string())
}

/// ワークフローのファイルか（`.github/workflows/` の下）
pub fn is_workflow(path: &str) -> bool {
    path.replace('\\', "/")
        .to_ascii_lowercase()
        .starts_with(".github/workflows/")
}

/// コミットし、origin の既定のブランチに rebase し、ワークフローを確かめる（push はしない）
pub fn prepare(
    wt: &git::Wt,
    default_branch: &str,
    base: &str,
    title: &str,
    task_id: &str,
    allow_workflow: bool,
) -> Result<Prepared, String> {
    // 2. まだコミットしていない変更
    if !g(wt, &["status", "--porcelain"])?.trim().is_empty() {
        g(wt, &["add", "-A"])?;
        let msg =
            format!("{title}\n\nAltair の作業 {task_id}（モデルがコミットしていなかった変更）");
        g(
            wt,
            &[
                "-c",
                "user.name=Altair",
                "-c",
                "user.email=altair@localhost.invalid",
                "commit",
                "--quiet",
                "-m",
                &msg,
            ],
        )
        .or_else(|_| g(wt, &["commit", "--quiet", "-m", &msg]))?;
    }
    if g(wt, &["rev-list", "--count", &format!("{base}..HEAD")])?.trim() == "0" {
        return Ok(Prepared::Nothing);
    }
    // 3. origin の最新に rebase
    let has_origin = g(wt, &["remote"])?.lines().any(|l| l.trim() == "origin");
    if !has_origin {
        return Ok(Prepared::Blocked(Blocked::Push(
            "origin がないので push できません".into(),
        )));
    }
    g(wt, &["fetch", "--quiet", "origin", default_branch])
        .map_err(|e| format!("origin の最新を取れません: {e}"))?;
    let remote = format!("origin/{default_branch}");
    let target = g(wt, &["rev-parse", "--verify", "FETCH_HEAD^{commit}"])?
        .trim()
        .to_string();
    // 写し（bare）の origin は refs/remotes を持たないことがあるので、取ってきた先頭（FETCH_HEAD）に rebase する
    let _ = g(
        wt,
        &["update-ref", &format!("refs/remotes/{remote}"), &target],
    );
    let rebased = g(wt, &["merge-base", "--is-ancestor", &target, "HEAD"]).is_err();
    if rebased
        && g(
            wt,
            &[
                "-c",
                "user.name=Altair",
                "-c",
                "user.email=altair@localhost.invalid",
                "rebase",
                "--quiet",
                &target,
            ],
        )
        .is_err()
    {
        let files: Vec<String> = g(wt, &["diff", "--name-only", "--diff-filter=U"])
            .unwrap_or_default()
            .lines()
            .map(str::to_string)
            .collect();
        let _ = g(wt, &["rebase", "--abort"]);
        return Ok(Prepared::Blocked(Blocked::Conflict(files)));
    }
    // 4. ワークフロー（足した・変えた・消したもの全部）
    let changed = g(
        wt,
        &[
            "diff",
            "--name-only",
            "--no-renames",
            &format!("{target}..HEAD"),
        ],
    )?;
    let wf: Vec<String> = changed
        .lines()
        .filter(|p| is_workflow(p))
        .map(str::to_string)
        .collect();
    if !wf.is_empty() && !allow_workflow {
        return Ok(Prepared::Blocked(Blocked::Workflow(wf)));
    }
    Ok(Prepared::Ready { rebased })
}

/// push して、リモートの先頭が手元の HEAD とそろったか確かめる。返すのは push したコミット
pub fn push(wt: &git::Wt, default_branch: &str) -> Result<String, Blocked> {
    let head = g(wt, &["rev-parse", "HEAD"])
        .map_err(Blocked::Push)?
        .trim()
        .to_string();
    g(
        wt,
        &[
            "push",
            "--quiet",
            "origin",
            &format!("HEAD:refs/heads/{default_branch}"),
        ],
    )
    .map_err(|e| Blocked::Push(format!("push できません: {e}")))?;
    let remote = g(
        wt,
        &[
            "ls-remote",
            "origin",
            &format!("refs/heads/{default_branch}"),
        ],
    )
    .map_err(Blocked::Push)?;
    let remote = remote
        .split_whitespace()
        .next()
        .unwrap_or_default()
        .to_string();
    if remote != head {
        return Err(Blocked::Push(format!(
            "push したのに、リモートの先頭（{remote}）が手元（{head}）とそろいません"
        )));
    }
    Ok(head)
}

/// 止めて聞くわけ（記録用）と、画面に出す文
fn blocked_text(b: &Blocked) -> (Why, String) {
    match b {
        Blocked::Conflict(files) => (
            Why::Conflict,
            format!(
                "既定のブランチの最新に rebase すると衝突します（{}）。直してからもう一度取り込むか、やめるかを選んでください",
                list(files)
            ),
        ),
        Blocked::Workflow(files) => (
            Why::Workflow,
            format!(
                "GitHub Actions のワークフロー（{}）が変わっているので push しません（共通ルール）。中身を見て決めてください",
                list(files)
            ),
        ),
        Blocked::CheckAfterRebase(m) => (
            Why::Check,
            format!("最新に rebase したあと、確認のコマンドに落ちました。{m}"),
        ),
        Blocked::Push(m) => (Why::Push, m.clone()),
    }
}

fn list(files: &[String]) -> String {
    if files.is_empty() {
        return "ファイルは分かりません".into();
    }
    let mut s = files.iter().take(5).cloned().collect::<Vec<_>>().join("・");
    if files.len() > 5 {
        s.push_str(&format!(" ほか {} 件", files.len() - 5));
    }
    s
}

fn stuck(app: &AppState, id: &str, b: &Blocked) {
    let (why, text) = blocked_text(b);
    if to_stuck(app, id, why, &["merging"]) {
        let _ = app
            .store
            .set_task_status(id, "stuck", &["stuck"], Some(&text));
        let _ = app.store.add_task_event(
            id,
            "merge.blocked",
            &json!({ "why": why.as_str(), "message": text }),
        );
    }
}

fn repo_of(app: &AppState, t: &Task) -> Option<Repo> {
    t.repo_id
        .as_deref()
        .and_then(|r| app.store.repo(r).ok().flatten())
}

/// 確認が通った作業を取り込む（確認中から呼ぶ）。「見てから」なら承認待ちで止まる
pub(crate) async fn start(app: &Shared, id: &str) {
    if !app
        .store
        .set_task_status(id, "merging", &["checking"], None)
        .unwrap_or(false)
    {
        return;
    }
    let _ = app.store.add_task_event(id, "merge.start", &json!({}));
    if let Err(e) = run(app, id, false, false).await {
        tracing::warn!("作業 {id} を取り込めません: {e}");
        stuck(app, id, &Blocked::Push(e));
    }
}

/// git diff --numstat の出力の、ファイルの数・足した行・消した行（バイナリは行に数えない）
pub fn numstat_sum(out: &str) -> (usize, u64, u64) {
    let mut sum = (0, 0, 0);
    for l in out.lines() {
        let mut it = l.splitn(3, '\t');
        if let (Some(a), Some(r), Some(_)) = (it.next(), it.next(), it.next()) {
            sum.0 += 1;
            sum.1 += a.parse::<u64>().unwrap_or(0);
            sum.2 += r.parse::<u64>().unwrap_or(0);
        }
    }
    sum
}

/// commit の件名の一覧（新しい順）から、何をしたかの短い文（いちばん古い件名。ほかにもあれば「ほか N 件」）
pub fn summary_of(log: &str) -> String {
    let subjects: Vec<&str> = log
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .collect();
    let Some(first) = subjects.last() else {
        return String::new();
    };
    let first: String = first.chars().take(60).collect();
    if subjects.len() > 1 {
        format!("{first}（ほか {} 件）", subjects.len() - 1)
    } else {
        first
    }
}

/// 変えたファイルが全部、テストか文書か（コードの動きを変えない。聞かずに取り込んでよい）
pub fn safe_change(paths: &[String]) -> bool {
    !paths.is_empty()
        && paths.iter().all(|p| {
            let l = p.to_lowercase().replace('\\', "/");
            let name = l.rsplit('/').next().unwrap_or(&l);
            let doc = [".md", ".markdown", ".txt", ".rst"]
                .iter()
                .any(|e| l.ends_with(e));
            let test = name.contains(".test.")
                || name.contains(".spec.")
                || name.ends_with("_test.rs")
                || name.ends_with("_test.go")
                || name.ends_with("_tests.rs")
                || name == "tests.rs"
                || l.starts_with("tests/")
                || l.contains("/tests/")
                || l.contains("/__tests__/");
            // ワークフローや設定は、名前に test を含んでも安全とみなさない
            (doc || test) && !l.starts_with(".github/")
        })
}

/// 準備して、「自動」か承認済みなら push まで進める
/// 取り込み（rebase・確かめ・push）は 1 件ずつ（同時に取り込むと、あとの push が先の push に追い越されて断られる）
static MERGE_LOCK: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

async fn run(app: &Shared, id: &str, approved: bool, allow_workflow: bool) -> Result<(), String> {
    let _guard = MERGE_LOCK.lock().await;
    let t = app
        .store
        .task(id)
        .map_err(|e| e.to_string())?
        .ok_or("作業がありません")?;
    let repo = repo_of(app, &t).ok_or("リポジトリが見つかりません")?;
    let (Some(wt), Some(base)) = (t.worktree.clone(), t.base_commit.clone()) else {
        return Err("worktree がありません".into());
    };
    // worktree の .git ファイルは読まず、Altair が決めた git のフォルダーで動かす（作業用ユーザーの写しは config も確かめる）
    let wt = super::worktree_of(app, &repo, &PathBuf::from(wt))?;
    let (branch, title, tid) = (repo.default_branch.clone(), t.title.clone(), t.id.clone());
    // 変えたのがテストと文書だけか（「見てから」でも聞かずに取り込める）
    let safe = app.settings().auto_merge_safe
        && git::changed_files(&wt, &base)
            .is_ok_and(|f| safe_change(&f.iter().map(|c| c.path.clone()).collect::<Vec<_>>()));
    let (wt2, branch2) = (wt.clone(), branch.clone());
    let allow_workflow = allow_workflow
        || app
            .store
            .task_events(id)
            .unwrap_or_default()
            .iter()
            .any(|(_, k, _)| k == "merge.workflow_ok");
    let prepared = tokio::task::spawn_blocking(move || {
        prepare(&wt2, &branch2, &base, &title, &tid, allow_workflow)
    })
    .await
    .map_err(|e| e.to_string())??;
    let rebased = match prepared {
        Prepared::Nothing => {
            let _ = app.store.set_task_status(
                id,
                "done",
                &["merging"],
                Some("変更がなかったので、取り込むものはありませんでした"),
            );
            let _ = app.store.add_task_event(id, "merge.nothing", &json!({}));
            return Ok(());
        }
        Prepared::Blocked(b) => {
            stuck(app, id, &b);
            return Ok(());
        }
        Prepared::Ready { rebased } => rebased,
    };
    // 何を変えたか（この作業の commit の件名。準備で commit・rebase したあと、取ってきた先頭（FETCH_HEAD）からの分を読む）。
    // 声で「何をしたか」を 1 文で伝える
    let summary = summary_of(
        &git::run_wt(&wt, &["log", "--format=%s", "FETCH_HEAD..HEAD"]).unwrap_or_default(),
    );
    // 変えた量を残す（取り込んだあと worktree を消しても、作業の一覧で規模が分かるように。2026-12-03）。
    // 取り込んだあと GitHub で差分を見るための元のコミット（取ってきた先頭。rebase した場合は元の base より新しい）も残す
    let (files, added, removed) = numstat_sum(
        &git::run_wt(&wt, &["diff", "--numstat", "FETCH_HEAD", "HEAD"]).unwrap_or_default(),
    );
    let from = git::run_wt(&wt, &["rev-parse", "FETCH_HEAD"])
        .map(|s| s.trim().to_string())
        .unwrap_or_default();
    let _ = app.store.add_task_event(
        id,
        "stat",
        &json!({ "files": files, "added": added, "removed": removed, "base": from }),
    );
    // 元が進んでいたら、rebase した中身でもう一度確かめる
    if rebased && !repo.check_command.trim().is_empty() {
        let oc = app.opencode().ok_or("OpenCode を使えません")?;
        let out = oc.run_check(&wt.dir, &repo.check_command).await?;
        let _ = app.store.add_task_event(id, "check", &json!({ "command": repo.check_command, "passed": out.passed, "code": out.code, "timedOut": out.timed_out, "secs": out.secs, "tail": crate::opencode::check::tail(&out.tail, 2000), "afterRebase": true }));
        if !out.passed {
            stuck(
                app,
                id,
                &Blocked::CheckAfterRebase(format!(
                    "終了コード {}",
                    out.code.map_or("不明".into(), |c| c.to_string())
                )),
            );
            return Ok(());
        }
    }
    if repo.push_mode == "review" && !approved && safe {
        let _ = app.store.add_task_event(
            id,
            "merge.auto",
            &json!({ "why": "tests_or_docs", "summary": summary }),
        );
        tracing::info!("作業 {id} はテストと文書だけの変更なので、聞かずに取り込みます");
    }
    if repo.push_mode == "review" && !approved && !safe {
        let _ = app.store.set_task_status(
            id,
            "review",
            &["merging"],
            Some("確認が通りました。差分を見て、取り込むか決めてください"),
        );
        let _ = app
            .store
            .add_task_event(id, "merge.review", &json!({ "summary": summary }));
        return Ok(());
    }
    if app
        .store
        .task(id)
        .ok()
        .flatten()
        .is_none_or(|t| t.status != "merging")
    {
        tracing::info!("作業 {id} は取り込みの途中で状態が変わったので push しません");
        return Ok(());
    }
    let (wt2, branch2) = (wt.clone(), branch.clone());
    let pushed = tokio::task::spawn_blocking(move || push(&wt2, &branch2))
        .await
        .map_err(|e| e.to_string())?;
    let head = match pushed {
        Ok(h) => h,
        Err(b) => {
            stuck(app, id, &b);
            return Ok(());
        }
    };
    finish(app, &t, &repo, &wt.dir, &head, &summary).await;
    Ok(())
}

/// push のあと：結果の文を先に確定し、安全確認を通った場合だけ worktree を整理する。ブランチは残す。
/// 先に終わりにする（2026-12-03）：後片付けで止まると、push は済んでいるのに取り込み中のまま残り、
/// 再起動で中断になって、再開すると消えた worktree で確認を回して失敗になっていた
async fn finish(app: &Shared, t: &Task, repo: &Repo, wt: &Path, head: &str, summary: &str) {
    let short: String = head.chars().take(7).collect();
    let mut text = format!(
        "{} の {} に push しました（{short}）。",
        repo.name, repo.default_branch
    );
    // 元の clone の既定のブランチが古くなったか
    let src = PathBuf::from(&repo.path);
    let local = git::run(
        &src,
        &["rev-parse", &format!("refs/heads/{}", repo.default_branch)],
    )
    .map(|s| s.trim().to_string())
    .unwrap_or_default();
    if local != head {
        text.push_str(&format!(
            "手元の clone（{}）は古くなっています（pull すると最新になります）。",
            repo.path
        ));
    }
    if repo.needs_release {
        text.push_str("Release はまだです。");
    }
    let _ = app
        .store
        .set_task_status(&t.id, "done", &["merging", "review"], Some(&text));
    let _ = app.store.add_task_event(
        &t.id,
        "merged",
        &json!({ "commit": head, "summary": summary }),
    );
    tracing::info!("作業 {} を取り込みました（{short}）", t.id);
    // 後片付けは待たずに裏で行う。push の成否と worktree 整理の成否は分けて扱う。
    let (app, t, repo) = (app.clone(), t.clone(), repo.clone());
    let wt = wt.to_path_buf();
    tokio::spawn(async move { clean_up(&app, &t, repo, wt).await });
}

/// push 済み worktree の自動整理。安全確認に失敗した場合は worktree と DB の参照を残す。
async fn clean_up(app: &Shared, t: &Task, repo: Repo, wt: PathBuf) {
    let id = t.id.clone();
    super::talk::snapshot(app, t).await;

    let result = match super::checked_source(app, &repo) {
        Ok(source) => {
            let branch = t.branch.clone().unwrap_or_default();
            tokio::task::spawn_blocking(move || {
                git::remove_worktree_if_clean(&source, &wt, &branch)
            })
            .await
            .map_err(|e| format!("整理処理を待てませんでした: {e}"))
            .and_then(|r| r.map_err(|e| e.to_string()))
        }
        Err(e) => Err(format!("Git の参照元を確認できません: {e}")),
    };
    let removed = result.is_ok();
    if removed {
        let _ = app.store.clear_task_worktree(&id);
    } else if let Err(e) = &result {
        tracing::warn!("作業 {id} の push 後 worktree を自動整理しませんでした: {e}");
    }
    let _ = app.store.add_task_event(
        &id,
        "cleaned",
        &json!({
            "worktreeRemoved": removed,
            "reason": result.err(),
            "why": "after_push"
        }),
    );
}

/// 「見てから」の作業を取り込む（承認）か、止めて聞いている取り込みをもう一度試す
pub async fn approve(app: &Shared, id: &str) -> Result<Task, WorkError> {
    let t = app
        .store
        .task(id)
        .map_err(fail)?
        .ok_or_else(|| WorkError::NotFound("その作業はありません".into()))?;
    let why = super::limits::last_why(app, id);
    let retry_merge =
        t.status == "stuck" && matches!(why.as_deref(), Some("conflict" | "push" | "workflow"));
    if t.status != "review" && !retry_merge {
        return Err(WorkError::Refused(
            "取り込めるのは、取り込みの承認待ちか、取り込みで止めて聞いている作業だけです".into(),
        ));
    }
    if !app
        .store
        .set_task_status(id, "merging", &["review", "stuck"], None)
        .map_err(fail)?
    {
        return Err(WorkError::Refused(
            "取り込める状態ではなくなりました".into(),
        ));
    }
    let _ = app.store.read_task_approval_notices(id, crate::now_ms());
    let _ = app.store.add_task_event(id, "merge.approved", &json!({}));
    // ワークフローは、持ち主に伝えて、持ち主が取り込むと決めたら push する（共通ルール）
    let workflow_ok = t.status == "stuck" && why.as_deref() == Some("workflow");
    if workflow_ok {
        let _ = app
            .store
            .add_task_event(id, "merge.workflow_ok", &json!({}));
    }
    // 承認待ち（review）から来たときだけ承認済み。止めて聞いたもののやり直しは、見てからのリポジトリなら承認待ちに戻る
    if let Err(e) = run(app, id, t.status == "review", workflow_ok).await {
        stuck(app, id, &Blocked::Push(e));
    }
    app.store
        .task(id)
        .map_err(fail)?
        .ok_or_else(|| WorkError::NotFound("その作業はありません".into()))
}

#[cfg(test)]
#[path = "merge_tests.rs"]
mod tests;
