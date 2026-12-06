//! 取り込み（push）。仕様書 6 章「取り込み（push）の決まり」（M2-3）。git は Altair（持ち主）が動かす。エージェントには push させない。
//!
//! 1. 確認のコマンドは確認中（flow）で Altair が回した。通ったものだけがここに来る
//! 2. まだコミットしていない変更があれば、Altair がコミットする
//! 3. 既定のブランチの最新（origin）に rebase する。衝突したら rebase をやめて止めて聞く。元が進んでいたら確認のコマンドをもう一度回す
//! 4. `.github/workflows/` が変わっていたら push せずに止めて聞く（共通ルール：GitHub Actions は使わない）
//! 5. push のしかたが「見てから」なら、取り込みの承認待ち（review）で止まる。「自動」ならそのまま push する
//! 6. push のあと、手元の HEAD とリモートがそろったか確かめ、終わりにしてから裏で worktree とブランチを消す
//!    （HEAD が push したコミットのままで変更がないときだけ。2026-12-04）。元の clone が古くなったこと・Release が要るかを書く

use super::limits::{Why, to_stuck};
use super::{WorkError, fail};
use crate::db::{Repo, Task};
use crate::git;
use crate::server::{AppState, Shared};
use serde_json::json;
use std::path::PathBuf;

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
    /// 最新と衝突したので、衝突の印つきの merge の途中で残した（エージェントに直させる）。衝突したファイル
    Resolve(Vec<String>),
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

/// Altair の名前でコミットする（作業用ユーザーの git に名前がなくても通るように）
fn commit_as_altair(wt: &git::Wt, msg: &str) -> Result<String, String> {
    g(
        wt,
        &[
            "-c",
            "user.name=Altair",
            "-c",
            "user.email=altair@localhost.invalid",
            "commit",
            "--quiet",
            "--no-verify",
            "-m",
            msg,
        ],
    )
    .or_else(|_| g(wt, &["commit", "--quiet", "--no-verify", "-m", msg]))
}

/// 衝突の印の行の数（`<<<<<<<`・`>>>>>>>` で始まる行）
fn marker_lines(text: &str) -> usize {
    text.lines()
        .filter(|l| {
            l.strip_prefix("<<<<<<<")
                .or_else(|| l.strip_prefix(">>>>>>>"))
                .is_some_and(|rest| rest.is_empty() || rest.starts_with(' '))
        })
        .count()
}

/// コミットのファイルの、衝突の印の行の数（なければ 0）
fn marker_lines_at(wt: &git::Wt, rev: &str, file: &str) -> usize {
    g(wt, &["show", &format!("{rev}:{file}")]).map_or(0, |t| marker_lines(&t))
}

/// merge の途中で、衝突の印が残っているファイル。今の変更と、まだ解いていないファイルのうち、
/// 印の行が両方の側（HEAD・MERGE_HEAD）より増えているものだけ（もとから印のような行を持つテストのデータなどは数えない）
pub fn conflict_markers(wt: &git::Wt) -> Vec<String> {
    let mut files: Vec<String> = Vec::new();
    for args in [
        &["diff", "--name-only", "--diff-filter=U"][..],
        &["diff", "--name-only", "HEAD"][..],
    ] {
        for f in g(wt, args).unwrap_or_default().lines().map(str::trim) {
            if !f.is_empty() && !files.iter().any(|x| x == f) {
                files.push(f.to_string());
            }
        }
    }
    files
        .into_iter()
        .filter(|f| {
            let Ok(b) = std::fs::read(wt.dir.join(f)) else {
                return false;
            };
            let now = marker_lines(&String::from_utf8_lossy(&b));
            now > 0
                && now > marker_lines_at(wt, "HEAD", f).max(marker_lines_at(wt, "MERGE_HEAD", f))
        })
        .collect()
}

/// `from..HEAD` で足した行に、衝突の印が残っているファイル（エージェントが印ごとコミットした・merge をやめたときの守り）
fn committed_markers(wt: &git::Wt, from: &str) -> Vec<String> {
    let out = g(
        wt,
        &["diff", "-U0", "--no-color", "--no-ext-diff", from, "HEAD"],
    )
    .unwrap_or_default();
    let mut files: Vec<String> = Vec::new();
    let mut file = String::new();
    for l in out.lines() {
        if let Some(f) = l.strip_prefix("+++ ") {
            file = f.strip_prefix("b/").unwrap_or(f).to_string();
        } else if let Some(added) = l.strip_prefix('+')
            && marker_lines(added) == 1
            && !files.contains(&file)
        {
            files.push(file.clone());
        }
    }
    files
}

/// merge の途中の、印の出ない衝突（消した・名前を変えた・バイナリ）のファイル。エージェントには直させられない
fn conflicts_without_markers(wt: &git::Wt) -> Vec<String> {
    g(wt, &["diff", "--name-only", "--diff-filter=U"])
        .unwrap_or_default()
        .lines()
        .map(str::trim)
        .filter(|f| !f.is_empty())
        .filter(|f| {
            std::fs::read(wt.dir.join(f)).map_or(true, |b| {
                b.contains(&0) || marker_lines(&String::from_utf8_lossy(&b)) == 0
            })
        })
        .map(str::to_string)
        .collect()
}

/// 取り込みの途中（merge の途中）か
fn merging(wt: &git::Wt) -> bool {
    g(wt, &["rev-parse", "-q", "--verify", "MERGE_HEAD"]).is_ok()
}

/// `onto` からの作業の変更を、1 つのコミットにまとめる（merge のコミットを含む履歴を、rebase で衝突させずに積み直すため）。
/// 件名は作業の commit の件名から（いちばん古い件名。ほかにもあれば「ほか N 件」）
/// まとめた結果に変更が残ったか（最新に同じ変更が入っていた・最新の側を全部とったなら false。そのときはコミットしない）
fn squash_onto(wt: &git::Wt, onto: &str, title: &str, task_id: &str) -> Result<bool, String> {
    let subjects = g(
        wt,
        &[
            "log",
            "--no-merges",
            "--format=%s",
            &format!("{onto}..HEAD"),
        ],
    )?;
    let head = summary_of(&subjects);
    let head = if head.is_empty() {
        title.to_string()
    } else {
        head
    };
    let list: Vec<String> = subjects
        .lines()
        .rev()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .map(|l| format!("- {l}"))
        .collect();
    let msg = format!(
        "{head}\n\nAltair の作業 {task_id}（最新の既定のブランチとの衝突を直し、1 つにまとめた）\n\n{}",
        list.join("\n")
    );
    g(wt, &["reset", "--soft", onto])?;
    if g(wt, &["diff", "--cached", "--quiet", onto]).is_ok() {
        return Ok(false);
    }
    commit_as_altair(wt, &msg)?;
    Ok(true)
}

/// コミットし、origin の既定のブランチに rebase し、ワークフローを確かめる（push はしない）。
/// `keep_conflict` なら、衝突したとき最新を merge した途中の形（衝突の印つき）で残し、[`Prepared::Resolve`] を返す
/// （エージェントに直させる。2026-12-04「コンフリクトしたときに頼み直さないといけないので自動でできるように」）
pub fn prepare(
    wt: &git::Wt,
    default_branch: &str,
    base: &str,
    title: &str,
    task_id: &str,
    allow_workflow: bool,
    keep_conflict: bool,
) -> Result<Prepared, String> {
    // 前の衝突を直している途中なら、印が残っていないかを先に見る（印ごとコミットしない）
    let mid_merge = merging(wt);
    if mid_merge {
        // 印の出ない衝突（消した・名前を変えた・バイナリ）は、直させる前に止めている（下の rebase のところ）
        let left = conflict_markers(wt);
        if !left.is_empty() {
            return Ok(if keep_conflict {
                Prepared::Resolve(left)
            } else {
                Prepared::Blocked(Blocked::Conflict(left))
            });
        }
    }
    // 2. まだコミットしていない変更（merge の途中なら、直した中身で merge を終える）
    if !g(wt, &["status", "--porcelain"])?.trim().is_empty() || mid_merge {
        g(wt, &["add", "-A"])?;
        let msg = if mid_merge {
            format!("最新の {default_branch} を取り込み、衝突を直した\n\nAltair の作業 {task_id}")
        } else {
            format!("{title}\n\nAltair の作業 {task_id}（モデルがコミットしていなかった変更）")
        };
        commit_as_altair(wt, &msg)?;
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
    // 作業の履歴に merge のコミット（前に衝突を直したときのもの・エージェントが取り込んだもの）があれば、
    // 分かれた所から 1 つにまとめる。rebase は merge を捨てて元のコミットを積み直すので、同じ衝突をくり返すため
    let mb = g(wt, &["merge-base", "HEAD", &target])?.trim().to_string();
    if !g(wt, &["rev-list", "--merges", &format!("{mb}..HEAD")])?
        .trim()
        .is_empty()
        && !squash_onto(wt, &mb, title, task_id)?
    {
        return Ok(Prepared::Nothing);
    }
    let unmerged = |wt: &git::Wt| -> Vec<String> {
        g(wt, &["diff", "--name-only", "--diff-filter=U"])
            .unwrap_or_default()
            .lines()
            .map(str::to_string)
            .collect()
    };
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
        let files = unmerged(wt);
        let _ = g(wt, &["rebase", "--abort"]);
        // コミットを 1 つずつ積むと衝突しても、まとめて merge すれば衝突しないことがある（途中の形だけがぶつかる）。
        // merge で通れば、1 つにまとめて最新の上に置く（履歴はまっすぐのまま）
        let merged = g(
            wt,
            &[
                "-c",
                "user.name=Altair",
                "-c",
                "user.email=altair@localhost.invalid",
                "merge",
                "--no-ff",
                "--no-edit",
                "--quiet",
                &target,
            ],
        )
        .is_ok();
        if merged {
            if !squash_onto(wt, &target, title, task_id)? {
                return Ok(Prepared::Nothing);
            }
        } else {
            let files = {
                let f = unmerged(wt);
                if f.is_empty() { files } else { f }
            };
            // 印の出ない衝突は直させられない（作業フォルダーの形で片方が黙って勝つ）
            let silent = conflicts_without_markers(wt);
            if keep_conflict && silent.is_empty() {
                // 衝突の印つきの merge の途中で残し、エージェントに直させる
                return Ok(Prepared::Resolve(files));
            }
            let _ = g(wt, &["merge", "--abort"]);
            return Ok(Prepared::Blocked(Blocked::Conflict(files)));
        }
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
    // 最後の守り：足した行に衝突の印が残っていれば push しない（エージェントが印ごとコミットした・merge をやめたなど）
    let left = committed_markers(wt, &target);
    if !left.is_empty() {
        return Ok(if keep_conflict {
            Prepared::Resolve(left)
        } else {
            Prepared::Blocked(Blocked::Conflict(left))
        });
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
                "既定のブランチの最新と衝突します（{}）。エージェントに直させる回数（{MAX_CONFLICT_FIXES} 回）を使い切ったか、直させられませんでした。直してからもう一度取り込むか、やめるかを選んでください",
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
    // フォルダーの写しの作業は push しない。差分を見せて「反映する」を待つ（2026-12-06。folder.rs）
    if let Ok(Some(t)) = app.store.task(id)
        && super::folder::is_copy(app, t.repo_id.as_deref())
    {
        return super::folder::ready(app, id);
    }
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
/// 最新との衝突を、エージェントに直させる回数（作業ごと。超えたら今までどおり止めて聞く）
pub const MAX_CONFLICT_FIXES: usize = 3;

/// これまでに衝突を直させた回数
pub fn autofix_count(app: &AppState, id: &str) -> usize {
    app.store
        .task_events(id)
        .unwrap_or_default()
        .iter()
        .filter(|(_, k, _)| k == "merge.autofix")
        .count()
}

/// 衝突を直させる頼み（git は使わせない。仕上げ・取り込みは Altair が行う）
pub fn resolve_request(default_branch: &str, files: &[String]) -> String {
    format!(
        "既定のブランチ（{default_branch}）が進んでいたので、Altair が最新の {default_branch} をこの作業に取り込みましたが、次のファイルが衝突しました：\n{}\n\n\
         それぞれのファイルの `<<<<<<<`・`=======`・`>>>>>>>` の印の所を、両方の変更の意図が生きるように直し、印を全部消してください。\
         最新の {default_branch} の変更を消したり、この作業で変えたことを捨てたりしないでください。\n\
         git のコマンド（pull・fetch・merge・rebase・commit・checkout・reset・stash など）は使わないでください。最新の取り込みと仕上げは Altair が行います。\
         直し終わったら、手短に何をどう合わせたかを書いて終えてください。そのあと Altair が確認のコマンドを回して取り込みます。",
        files
            .iter()
            .map(|f| format!("- {f}"))
            .collect::<Vec<_>>()
            .join("\n")
    )
}

/// 衝突の印つきで残した worktree を、作業のセッションのエージェントに直させる（終わると確認→取り込みに戻る）
async fn resolve_conflict(app: &Shared, t: &Task, default_branch: &str, files: &[String]) {
    let id = &t.id;
    if !app
        .store
        .set_task_status(id, "running", &["merging"], None)
        .unwrap_or(false)
    {
        return;
    }
    let attempt = autofix_count(app, id) + 1;
    tracing::info!("作業 {id} が最新と衝突したので、エージェントに直させます（{attempt} 回目）");
    let _ = app.store.add_task_event(
        id,
        "merge.autofix",
        &json!({ "attempt": attempt, "files": files }),
    );
    if let Err(e) = super::flow::prompt(
        app,
        t,
        crate::opencode::AGENT,
        &resolve_request(default_branch, files),
    )
    .await
    {
        tracing::warn!("作業 {id} の衝突を直させられません: {e}");
        if app
            .store
            .set_task_status(id, "merging", &["running"], None)
            .unwrap_or(false)
        {
            stuck(app, id, &Blocked::Conflict(files.to_vec()));
        }
    }
}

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
    // 衝突したら、エージェントに直させる（決まった回数まで。セッションがある作業だけ）
    let keep_conflict = t.oc_session.is_some()
        && app.opencode().is_some()
        && autofix_count(app, id) < MAX_CONFLICT_FIXES;
    let prepared = tokio::task::spawn_blocking(move || {
        prepare(
            &wt2,
            &branch2,
            &base,
            &title,
            &tid,
            allow_workflow,
            keep_conflict,
        )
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
        Prepared::Resolve(files) => {
            resolve_conflict(app, &t, &branch, &files).await;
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
    finish(app, &t, &repo, &wt, &head, &summary).await;
    Ok(())
}

/// 後片付けにかける時間の上限（過ぎたら記録だけ残し、worktree は残す）
const CLEAN_UP_WAIT: std::time::Duration = std::time::Duration::from_secs(10 * 60);

/// push 済みの worktree を消してはいけないわけ（なければ None）。HEAD が push したコミットのままで、
/// 追跡しているファイル・git が知らないファイルに変更がないときだけ消す（無視しているファイル＝依存やビルドの結果は消してよい）
pub(crate) fn cleanup_blocker(wt: &git::Wt, head: &str) -> Option<String> {
    match git::run_wt(wt, &["rev-parse", "HEAD"]) {
        Ok(h) if h.trim() == head => {}
        Ok(h) => {
            let short: String = h.trim().chars().take(7).collect();
            return Some(format!(
                "worktree の HEAD（{short}）が push したコミットと違う"
            ));
        }
        Err(e) => return Some(format!("worktree の HEAD を読めない（{e}）")),
    }
    match git::run_wt(wt, &["status", "--porcelain", "--untracked-files=all"]) {
        Ok(s) if s.trim().is_empty() => None,
        Ok(s) => Some(format!(
            "push のあとに変わったファイルがある（{} 個）",
            s.lines().count()
        )),
        Err(e) => Some(format!("worktree の状態を読めない（{e}）")),
    }
}

/// push 済みの作業の worktree とブランチを消す（2026-12-04 持ち主の決定）。消す前にやりとりを写し、
/// まだ「終わり」で同じ worktree を指していて、[`cleanup_blocker`] が何も言わないときだけ消す。
/// 消せなければ残し、出来事 `cleaned` にわけを書く（失敗・中止の作業は消さない。消すのは「捨てる」だけ）
async fn clean_up(app: &Shared, t: &Task, source: PathBuf, wt: git::Wt, head: String) {
    super::talk::snapshot(app, t).await;
    let id = t.id.clone();
    let same = app
        .store
        .task(&id)
        .ok()
        .flatten()
        .is_some_and(|n| n.status == "done" && n.worktree == t.worktree);
    let branch = t.branch.clone().unwrap_or_default();
    let result: Result<(), String> = if !same {
        Err("作業の状態か worktree の記録が変わった".into())
    } else {
        let work = tokio::task::spawn_blocking(move || {
            if let Some(why) = cleanup_blocker(&wt, &head) {
                return Err(why);
            }
            git::remove_worktree(&source, &wt.dir, &branch).map_err(|e| e.to_string())
        });
        match tokio::time::timeout(CLEAN_UP_WAIT, work).await {
            Ok(Ok(r)) => r,
            Ok(Err(e)) => Err(e.to_string()),
            Err(_) => Err(format!(
                "{} 分で消し終えられなかった",
                CLEAN_UP_WAIT.as_secs() / 60
            )),
        }
    };
    match result {
        Ok(()) => {
            let _ = app.store.clear_task_worktree(&id);
            let _ = app
                .store
                .add_task_event(&id, "cleaned", &json!({ "worktreeRemoved": true }));
        }
        Err(why) => {
            tracing::warn!("作業 {id} の worktree を残しました（取り込みは済んでいます）: {why}");
            let _ = app.store.add_task_event(
                &id,
                "cleaned",
                &json!({ "worktreeRemoved": false, "reason": why }),
            );
        }
    }
}

/// push のあと：結果の文を書いて終わりにし、それから裏で worktree とブランチを消す（[`clean_up`]）。
/// 先に終わりにする（2026-12-03）：後片付けで止まると、push は済んでいるのに取り込み中のまま残っていた
async fn finish(app: &Shared, t: &Task, repo: &Repo, wt: &git::Wt, head: &str, summary: &str) {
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
    // 後片付けは待たずに裏で行う（次の取り込みや分けた作業の続きを止めない）
    let (app, t, wt, head) = (app.clone(), t.clone(), wt.clone(), head.to_string());
    let source = super::source_repo(&app, repo);
    tokio::spawn(async move { clean_up(&app, &t, source, wt, head).await });
}

/// 「見てから」の作業を取り込む（承認）か、止めて聞いている取り込みをもう一度試す
pub async fn approve(app: &Shared, id: &str) -> Result<Task, WorkError> {
    let t = app
        .store
        .task(id)
        .map_err(fail)?
        .ok_or_else(|| WorkError::NotFound("その作業はありません".into()))?;
    // フォルダーの写しの作業は、取り込みの代わりに元のフォルダーへ書き戻す（2026-12-06）
    if super::folder::is_copy(app, t.repo_id.as_deref()) {
        super::folder::reflect(app, id)?;
        return app
            .store
            .task(id)
            .map_err(fail)?
            .ok_or_else(|| WorkError::NotFound("その作業はありません".into()));
    }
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

/// 決まった手順「既定のブランチの最新を取り込む」の結果（2026-12-06。steps.rs）
#[derive(Debug, Clone, PartialEq)]
pub enum Refreshed {
    /// もう最新だった
    UpToDate,
    /// 最新に積み直した。新しい元のコミット
    Moved(String),
    /// origin がない（取り込みの元がない。止めずに先へ進む）
    NoOrigin,
    /// 衝突したので積み直しをやめた（取り込みの準備のときに、衝突の自動の直しで扱う）。衝突したファイル
    Conflict(Vec<String>),
}

/// 既定のブランチの最新を取り込む（取り込みの準備と同じ fetch → rebase。直していない変更はよけてから戻す）
pub fn refresh(wt: &git::Wt, default_branch: &str) -> Result<Refreshed, String> {
    if !g(wt, &["remote"])?.lines().any(|l| l.trim() == "origin") {
        return Ok(Refreshed::NoOrigin);
    }
    g(wt, &["fetch", "--quiet", "origin", default_branch])
        .map_err(|e| format!("origin の最新を取れません: {e}"))?;
    let target = g(wt, &["rev-parse", "--verify", "FETCH_HEAD^{commit}"])?
        .trim()
        .to_string();
    let _ = g(
        wt,
        &[
            "update-ref",
            &format!("refs/remotes/origin/{default_branch}"),
            &target,
        ],
    );
    let mb = g(wt, &["merge-base", "HEAD", &target])?.trim().to_string();
    if mb == target {
        return Ok(Refreshed::UpToDate);
    }
    match g(
        wt,
        &["-c", "core.editor=true", "rebase", "--autostash", &target],
    ) {
        Ok(_) => Ok(Refreshed::Moved(target)),
        Err(e) => {
            let files: Vec<String> = g(wt, &["diff", "--name-only", "--diff-filter=U"])
                .unwrap_or_default()
                .lines()
                .map(str::to_string)
                .filter(|l| !l.is_empty())
                .collect();
            let _ = g(wt, &["rebase", "--abort"]);
            if files.is_empty() {
                Err(format!("最新に積み直せません: {e}"))
            } else {
                Ok(Refreshed::Conflict(files))
            }
        }
    }
}

/// worktree の今の中身の印（HEAD・直していない変更・増えたファイル）。手順の前とあとで比べ、変えたかを見る
pub fn snapshot(wt: &git::Wt) -> String {
    use sha2::Digest;
    let mut h = sha2::Sha256::new();
    for args in [
        &["rev-parse", "HEAD"][..],
        &["diff", "HEAD"][..],
        &["ls-files", "--others", "--exclude-standard"][..],
    ] {
        h.update(g(wt, args).unwrap_or_default().as_bytes());
        h.update([0]);
    }
    // 増えたファイルは中身も見る（名前だけでは、手順が中身を直したのが分からない）
    for f in g(wt, &["ls-files", "--others", "--exclude-standard"])
        .unwrap_or_default()
        .lines()
        .filter(|l| !l.is_empty())
    {
        h.update(std::fs::read(wt.dir.join(f)).unwrap_or_default());
        h.update([0]);
    }
    format!("{:x}", h.finalize())
}
