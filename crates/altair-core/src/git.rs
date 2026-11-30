//! Altair 自身が動かす git（リポジトリの確かめ・worktree・差分。仕様書 6 章）。
//!
//! Altair の git でもフックと fsmonitor を動かさない（`-c core.hooksPath=<空>`）。エージェントは、許したコマンドの出力の向け先（`>`）で
//! worktree の外にも書ける（M1 の最初に確かめた）ので、元のリポジトリの `.git/hooks` が書き換えられていても動かさないため。
//! 窓は出さず、資格情報を聞かれても答えない（`GIT_TERMINAL_PROMPT=0`）。

use std::path::{Path, PathBuf};
use std::process::Command;

#[derive(Debug, thiserror::Error)]
pub enum GitError {
    #[error("git を動かせません: {0}")]
    Spawn(String),
    #[error("git {args} が失敗しました: {message}")]
    Failed { args: String, message: String },
}

pub type GitResult<T> = std::result::Result<T, GitError>;

/// フックを止めるための空のフォルダー（Altair の一時フォルダーの中に作る）
fn empty_hooks() -> PathBuf {
    let dir = std::env::temp_dir().join("altair-no-hooks");
    let _ = std::fs::create_dir_all(&dir);
    dir
}

/// git を動かし、標準出力を返す
pub fn run(dir: &Path, args: &[&str]) -> GitResult<String> {
    let hooks = format!("core.hooksPath={}", empty_hooks().display());
    let mut c = Command::new("git");
    c.arg("-C")
        .arg(dir)
        .args(["-c", &hooks, "-c", "core.fsmonitor=false", "-c", "core.quotepath=false"])
        .args(args)
        .env("GIT_TERMINAL_PROMPT", "0")
        .stdin(std::process::Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        c.creation_flags(0x0800_0000);
    }
    let out = c.output().map_err(|e| GitError::Spawn(e.to_string()))?;
    if !out.status.success() {
        let message: String = String::from_utf8_lossy(&out.stderr).trim().chars().take(400).collect();
        return Err(GitError::Failed { args: args.join(" "), message });
    }
    Ok(String::from_utf8_lossy(&out.stdout).into_owned())
}

/// リポジトリのいちばん上のフォルダー（git のリポジトリでなければエラー）
pub fn toplevel(dir: &Path) -> GitResult<PathBuf> {
    Ok(PathBuf::from(run(dir, &["rev-parse", "--show-toplevel"])?.trim()))
}

/// 既定のブランチ：origin の HEAD が指すもの、なければ今のブランチ
pub fn default_branch(repo: &Path) -> GitResult<String> {
    if let Ok(r) = run(repo, &["symbolic-ref", "--short", "refs/remotes/origin/HEAD"])
        && let Some(b) = r.trim().strip_prefix("origin/")
    {
        return Ok(b.to_string());
    }
    let b = run(repo, &["rev-parse", "--abbrev-ref", "HEAD"])?.trim().to_string();
    Ok(if b == "HEAD" { "main".into() } else { b })
}

/// ブランチの名前として使えるか（git の決まりで確かめる）
pub fn valid_branch(repo: &Path, name: &str) -> bool {
    !name.starts_with('-') && run(repo, &["check-ref-format", "--branch", name]).is_ok()
}

/// 作業の worktree を作る。origin があれば既定のブランチの最新を取りに行き（失敗しても手元のもので続ける）、
/// その先頭から新しいブランチで作る。返すのは元にしたコミット
pub fn add_worktree(repo: &Path, default_branch: &str, path: &Path, branch: &str) -> GitResult<String> {
    let has_origin = run(repo, &["remote"]).map(|r| r.lines().any(|l| l.trim() == "origin")).unwrap_or(false);
    let mut base_ref = default_branch.to_string();
    if has_origin {
        if let Err(e) = run(repo, &["fetch", "--quiet", "origin", default_branch]) {
            tracing::warn!("最新を取りに行けませんでした（手元のもので作ります）: {e}");
        }
        let remote = format!("origin/{default_branch}");
        if run(repo, &["rev-parse", "--verify", "--quiet", &format!("{remote}^{{commit}}")]).is_ok() {
            base_ref = remote;
        }
    }
    let base = run(repo, &["rev-parse", "--verify", &format!("{base_ref}^{{commit}}")])?.trim().to_string();
    let p = path.to_string_lossy();
    run(repo, &["worktree", "add", "--quiet", "-b", branch, &p, &base])?;
    Ok(base)
}

/// worktree とそのブランチを消す（作業を捨てる）
pub fn remove_worktree(repo: &Path, path: &Path, branch: &str) -> GitResult<()> {
    let p = path.to_string_lossy();
    if path.exists() {
        run(repo, &["worktree", "remove", "--force", &p])?;
    } else {
        let _ = run(repo, &["worktree", "prune"]);
    }
    let _ = run(repo, &["branch", "-D", branch]);
    Ok(())
}

/// 変えたファイル（元にしたコミットからの差。まだコミットしていない変更と、git が知らない新しいファイルも入れる）
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Changed {
    pub path: String,
    /// 足した行・消した行（バイナリは None）
    pub added: Option<u64>,
    pub removed: Option<u64>,
    /// git がまだ知らないファイル
    pub untracked: bool,
}

pub fn changed_files(worktree: &Path, base: &str) -> GitResult<Vec<Changed>> {
    let mut files: Vec<Changed> = run(worktree, &["diff", "--numstat", base, "--"])?
        .lines()
        .filter_map(|l| {
            let mut it = l.splitn(3, '\t');
            let (a, r, p) = (it.next()?, it.next()?, it.next()?);
            Some(Changed { path: p.to_string(), added: a.parse().ok(), removed: r.parse().ok(), untracked: false })
        })
        .collect();
    for p in run(worktree, &["ls-files", "--others", "--exclude-standard"])?.lines().filter(|l| !l.is_empty()) {
        let lines = std::fs::read(worktree.join(p)).ok().filter(|b| !b.contains(&0)).map(|b| bytecount_lines(&b));
        files.push(Changed { path: p.to_string(), added: lines, removed: lines.map(|_| 0), untracked: true });
    }
    Ok(files)
}

fn bytecount_lines(b: &[u8]) -> u64 {
    let n = b.iter().filter(|&&c| c == b'\n').count() as u64;
    if b.last().is_some_and(|&c| c != b'\n') { n + 1 } else { n }
}

/// worktree の中の相対パスとして安全か（外へ出ない・オプションに見えない）
pub fn safe_rel_path(p: &str) -> bool {
    let path = Path::new(p);
    !p.is_empty() && !p.starts_with('-') && path.is_relative() && path.components().all(|c| matches!(c, std::path::Component::Normal(_)))
}

/// 1 つのファイルの差分（unified diff）。git が知らないファイルは全体を足した形で出す
pub fn file_diff(worktree: &Path, base: &str, rel: &str) -> GitResult<String> {
    let tracked = run(worktree, &["ls-files", "--error-unmatch", "--", rel]).is_ok() || run(worktree, &["cat-file", "-e", &format!("{base}:{rel}")]).is_ok();
    if tracked {
        return run(worktree, &["diff", base, "--", rel]);
    }
    // --no-index は差があると終了コード 1 を返すので、出力だけ読む
    let hooks = format!("core.hooksPath={}", empty_hooks().display());
    let mut c = Command::new("git");
    c.arg("-C").arg(worktree).args(["-c", &hooks, "diff", "--no-index", "--", "/dev/null", rel]).stdin(std::process::Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        c.creation_flags(0x0800_0000);
    }
    let out = c.output().map_err(|e| GitError::Spawn(e.to_string()))?;
    Ok(String::from_utf8_lossy(&out.stdout).into_owned())
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// main ブランチに 1 つコミットしたリポジトリを作る
    pub(crate) fn sample_repo(dir: &Path) -> PathBuf {
        let repo = dir.join("repo");
        std::fs::create_dir_all(&repo).unwrap();
        run(&repo, &["init", "--quiet", "-b", "main"]).unwrap();
        std::fs::write(repo.join("README.md"), "# 試し\n\n```sh\nnpm run check\n```\n").unwrap();
        std::fs::write(repo.join("package.json"), r#"{"scripts":{"check":"echo ok","test":"echo t"}}"#).unwrap();
        run(&repo, &["add", "."]).unwrap();
        run(&repo, &["-c", "user.name=altair-test", "-c", "user.email=altair-test@example.invalid", "commit", "--quiet", "-m", "最初"]).unwrap();
        repo
    }

    #[test]
    fn worktreeを作って変えたファイルと差分を出し_捨てられる() {
        let dir = tempfile::tempdir().unwrap();
        let repo = sample_repo(dir.path());
        assert_eq!(default_branch(&repo).unwrap(), "main");
        assert!(toplevel(&repo.join("..")).is_err() || toplevel(&repo.join("..")).unwrap() != repo);
        let wt = dir.path().join("work").join("repo-1");
        let base = add_worktree(&repo, "main", &wt, "altair/t1").unwrap();
        assert_eq!(base.len(), 40);
        std::fs::write(wt.join("README.md"), "# 試し\n変えた\n").unwrap();
        std::fs::write(wt.join("新しい.txt"), "a\nb").unwrap();
        let files = changed_files(&wt, &base).unwrap();
        assert_eq!(files[0], Changed { path: "README.md".into(), added: Some(1), removed: Some(4), untracked: false });
        assert_eq!(files[1], Changed { path: "新しい.txt".into(), added: Some(2), removed: Some(0), untracked: true });
        assert!(file_diff(&wt, &base, "README.md").unwrap().contains("+変えた"));
        assert!(file_diff(&wt, &base, "新しい.txt").unwrap().contains("+a"));
        remove_worktree(&repo, &wt, "altair/t1").unwrap();
        assert!(!wt.exists());
        assert!(run(&repo, &["rev-parse", "--verify", "--quiet", "altair/t1"]).is_err());
    }

    #[test]
    fn パスとブランチ名を確かめる() {
        assert!(safe_rel_path("src/main.rs"));
        for bad in ["", "../x", "/etc/passwd", "C:/x", "-p", "a/../../b", "./x"] {
            assert!(!safe_rel_path(bad), "{bad}");
        }
        let dir = tempfile::tempdir().unwrap();
        let repo = sample_repo(dir.path());
        assert!(valid_branch(&repo, "altair/0123abcd"));
        assert!(!valid_branch(&repo, "a..b"));
        assert!(!valid_branch(&repo, "-x"));
    }
}
