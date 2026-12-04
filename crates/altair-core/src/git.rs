//! Altair 自身が動かす git（リポジトリの確かめ・worktree・差分。仕様書 6 章）。
//!
//! Altair の git でもフックと fsmonitor を動かさない（`-c core.hooksPath=<空>`）。エージェントは、許したコマンドの出力の向け先（`>`）で
//! worktree の外にも書ける（M1 の最初に確かめた）ので、元のリポジトリの `.git/hooks` が書き換えられていても動かさないため。
//! 窓は出さず、資格情報を聞かれても答えない（`GIT_TERMINAL_PROMPT=0`）。
//!
//! worktree の中で動かすときは [`Wt`] を使い、worktree の `.git` ファイルを読まない。`.git` ファイルはエージェントがふつうの編集で
//! 書き換えられるので、自分で用意した git のフォルダー（コマンドを動かす設定入り）を指させられるため（M2 の見直しのあと）。
//! 作業用ユーザーの写し（bare）の config は [`check_mirror_config`] で、置いてよい設定だけかを確かめてから使う。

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
pub(crate) fn empty_hooks() -> PathBuf {
    let dir = std::env::temp_dir().join("altair-no-hooks");
    let _ = std::fs::create_dir_all(&dir);
    dir
}

/// git のコマンドを組む。`git_dir` があれば、worktree の `.git` ファイルを読まずにそこを使う
fn command(dir: &Path, git_dir: Option<&Path>) -> Command {
    let hooks = format!("core.hooksPath={}", empty_hooks().display());
    let mut c = Command::new("git");
    c.arg("-C").arg(dir);
    if let Some(gd) = git_dir {
        c.arg(format!("--git-dir={}", gd.display()))
            .arg(format!("--work-tree={}", dir.display()));
    }
    // safe.directory：作業用ユーザーが書いた worktree・写しも、持ち主の Altair から扱えるように
    c.args([
        "-c",
        &hooks,
        "-c",
        "core.fsmonitor=false",
        "-c",
        "core.quotepath=false",
        "-c",
        "safe.directory=*",
    ])
    .env("GIT_TERMINAL_PROMPT", "0")
    .stdin(std::process::Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        c.creation_flags(0x0800_0000);
    }
    c
}

/// git を動かし、標準出力を返す
pub fn run(dir: &Path, args: &[&str]) -> GitResult<String> {
    output(command(dir, None), args)
}

/// worktree の中で git を動かす（git のフォルダーは Altair が決めたもの）
pub fn run_wt(wt: &Wt, args: &[&str]) -> GitResult<String> {
    output(command(&wt.dir, Some(&wt.git_dir)), args)
}

fn output(mut c: Command, args: &[&str]) -> GitResult<String> {
    c.args(args);
    let out = c.output().map_err(|e| GitError::Spawn(e.to_string()))?;
    if !out.status.success() {
        let message: String = String::from_utf8_lossy(&out.stderr)
            .trim()
            .chars()
            .take(400)
            .collect();
        return Err(GitError::Failed {
            args: args.join(" "),
            message,
        });
    }
    Ok(String::from_utf8_lossy(&out.stdout).into_owned())
}

/// 作業の worktree と、その git のフォルダー（`<共通のフォルダー>/worktrees/<名前>`）
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Wt {
    pub dir: PathBuf,
    pub git_dir: PathBuf,
}

/// リポジトリの共通の git のフォルダー（ふつうの clone なら `.git`、bare ならそのもの）
pub fn common_dir(repo: &Path) -> GitResult<PathBuf> {
    if repo.join(".git").is_dir() {
        return Ok(repo.join(".git"));
    }
    if repo.join("HEAD").is_file() && repo.join("objects").is_dir() {
        return Ok(repo.to_path_buf());
    }
    Ok(PathBuf::from(
        run(
            repo,
            &["rev-parse", "--path-format=absolute", "--git-common-dir"],
        )?
        .trim(),
    ))
}

fn same_path(a: &str, b: &Path) -> bool {
    let norm = |s: &str| {
        let s = s.trim().replace('\\', "/");
        let s = s.trim_end_matches('/').to_string();
        if cfg!(windows) { s.to_lowercase() } else { s }
    };
    norm(a) == norm(&b.to_string_lossy())
}

/// worktree の git のフォルダーを、共通のフォルダーの側から探す（worktree の `.git` ファイルは読まない）。
/// `gitdir`（worktree を指し返す）と `commondir`（共通のフォルダーを指す）が合っているかも確かめる
pub fn worktree(common: &Path, dir: &Path) -> GitResult<Wt> {
    let bad = |m: &str| GitError::Failed {
        args: "worktree".into(),
        message: m.to_string(),
    };
    let name = dir
        .file_name()
        .ok_or_else(|| bad("worktree の場所が正しくありません"))?;
    let git_dir = common.join("worktrees").join(name);
    let back = std::fs::read_to_string(git_dir.join("gitdir"))
        .map_err(|_| bad("worktree の git のフォルダーが見つかりません"))?;
    if !same_path(&back, &dir.join(".git")) {
        return Err(bad(
            "worktree の git のフォルダーが、この worktree を指していません",
        ));
    }
    let cd = std::fs::read_to_string(git_dir.join("commondir"))
        .map_err(|_| bad("worktree の git のフォルダーが壊れています"))?;
    let cd = cd.trim();
    if cd != "../.." && !same_path(cd, common) {
        return Err(bad(
            "worktree の git のフォルダーが、元のリポジトリを指していません",
        ));
    }
    Ok(Wt {
        dir: dir.to_path_buf(),
        git_dir,
    })
}

/// 作業用ユーザーの写し（bare）の config に置いてよい設定。これ以外（`core.sshCommand`・`credential.helper`・
/// `include.path`・`filter.*`・`remote.origin.uploadpack` など、コマンドを動かせるもの）があれば写しを使わない
const MIRROR_KEYS: &[&str] = &[
    "core.repositoryformatversion",
    "core.filemode",
    "core.bare",
    "core.symlinks",
    "core.ignorecase",
    "core.logallrefupdates",
    "core.precomposeunicode",
    "remote.origin.url",
    "remote.origin.fetch",
    "extensions.objectformat",
];

/// 写しの origin にするもの：元のリポジトリの origin、なければ元のリポジトリ
pub fn mirror_origin(src: &Path) -> String {
    let url = run(src, &["remote", "get-url", "origin"])
        .map(|u| u.trim().to_string())
        .unwrap_or_default();
    if url.is_empty() {
        src.to_string_lossy().into_owned()
    } else {
        url
    }
}

/// 写しの config が、Altair が書いたとおり（置いてよい設定だけ・origin が元のもの）か確かめる。
/// config はファイルとして読むだけで、写しの中では git を動かさない
pub fn check_mirror_config(mirror: &Path, origin: &str) -> GitResult<()> {
    let bad = |m: String| GitError::Failed {
        args: "config".into(),
        message: m,
    };
    let file = mirror.join("config");
    let f = file.to_string_lossy().into_owned();
    // 写しの外（一時フォルダー）で、ファイルとしてだけ読む（--file は include をたどらない）
    // 一時フォルダーへ移れずに落ちることがときどきある（2026-12-02 に「cannot change to '…\Temp\': Permission denied」が 2 回。
    // 同じ時刻にまとめて起き、あとで同じコマンドは通った）ので、少し待って 2 回まで試し直す
    let args = ["config", "--file", f.as_str(), "--list"];
    let mut got = run(&std::env::temp_dir(), &args);
    for _ in 0..2 {
        match &got {
            Err(GitError::Failed { message, .. }) if message.contains("cannot change to") => {
                std::thread::sleep(std::time::Duration::from_millis(300));
                got = run(&std::env::temp_dir(), &args);
            }
            _ => break,
        }
    }
    let list = got.map_err(|e| bad(format!("写しの設定を読めません: {e}")))?;
    let mut url_ok = false;
    for line in list.lines().filter(|l| !l.trim().is_empty()) {
        let (k, v) = line.split_once('=').unwrap_or((line, ""));
        let k = k.to_ascii_lowercase();
        if !MIRROR_KEYS.contains(&k.as_str()) {
            return Err(bad(format!(
                "写しの設定に、Altair が書いていないもの（{k}）があります。写し（{}）を消してから頼み直してください",
                mirror.display()
            )));
        }
        if k == "remote.origin.url" {
            if v != origin {
                return Err(bad(
                    "写しの origin が、元のリポジトリのものと違います".into()
                ));
            }
            url_ok = true;
        }
    }
    if !url_ok {
        return Err(bad("写しに origin がありません".into()));
    }
    Ok(())
}

/// リポジトリのいちばん上のフォルダー（git のリポジトリでなければエラー）
pub fn toplevel(dir: &Path) -> GitResult<PathBuf> {
    Ok(PathBuf::from(
        run(dir, &["rev-parse", "--show-toplevel"])?.trim(),
    ))
}

/// 既定のブランチ：origin の HEAD が指すもの、なければ今のブランチ
pub fn default_branch(repo: &Path) -> GitResult<String> {
    if let Ok(r) = run(
        repo,
        &["symbolic-ref", "--short", "refs/remotes/origin/HEAD"],
    ) && let Some(b) = r.trim().strip_prefix("origin/")
    {
        return Ok(b.to_string());
    }
    let b = run(repo, &["rev-parse", "--abbrev-ref", "HEAD"])?
        .trim()
        .to_string();
    Ok(if b == "HEAD" { "main".into() } else { b })
}

/// ブランチの名前として使えるか（git の決まりで確かめる）
pub fn valid_branch(repo: &Path, name: &str) -> bool {
    !name.starts_with('-') && run(repo, &["check-ref-format", "--branch", name]).is_ok()
}

/// 作業の worktree を作る。origin があれば既定のブランチの最新を取りに行き（失敗しても手元のもので続ける）、
/// その先頭から新しいブランチで作る。返すのは元にしたコミット
pub fn add_worktree(
    repo: &Path,
    default_branch: &str,
    path: &Path,
    branch: &str,
) -> GitResult<String> {
    let has_origin = run(repo, &["remote"])
        .map(|r| r.lines().any(|l| l.trim() == "origin"))
        .unwrap_or(false);
    let mut base_ref = default_branch.to_string();
    if has_origin {
        if let Err(e) = run(repo, &["fetch", "--quiet", "origin", default_branch]) {
            tracing::warn!("最新を取りに行けませんでした（手元のもので作ります）: {e}");
        }
        let remote = format!("origin/{default_branch}");
        if run(
            repo,
            &[
                "rev-parse",
                "--verify",
                "--quiet",
                &format!("{remote}^{{commit}}"),
            ],
        )
        .is_ok()
        {
            base_ref = remote;
        }
    }
    let base = run(
        repo,
        &["rev-parse", "--verify", &format!("{base_ref}^{{commit}}")],
    )?
    .trim()
    .to_string();
    let p = path.to_string_lossy();
    run(
        repo,
        &["worktree", "add", "--quiet", "-b", branch, &p, &base],
    )?;
    Ok(base)
}

/// 作業用ユーザーのための、リポジトリの写し（bare）を作る・新しくする（仕様書 15 章）。
/// 持ち主のリポジトリは作業用ユーザーから読めないので、作業の場所の中に写し、worktree はこの写しから作る。
/// 写しの origin は元のリポジトリの origin（なければ元のリポジトリ）にし、`origin/<ブランチ>` を取れるようにする。
/// 元のリポジトリのブランチ（手元のコミット）も写しのブランチに取り込む
pub fn ensure_mirror(src: &Path, mirror: &Path) -> GitResult<()> {
    let src_s = src.to_string_lossy().into_owned();
    let origin = mirror_origin(src);
    if mirror.join("HEAD").is_file() {
        // 前からある写しは、作業用ユーザーが書き換えていないか確かめてから使う
        check_mirror_config(mirror, &origin)?;
    } else {
        if let Some(parent) = mirror.parent() {
            std::fs::create_dir_all(parent).map_err(|e| GitError::Spawn(e.to_string()))?;
        }
        let m = mirror.to_string_lossy();
        run(
            src,
            &["clone", "--quiet", "--bare", "--no-local", &src_s, &m],
        )?;
        run(mirror, &["remote", "set-url", "origin", &origin])?;
        run(
            mirror,
            &[
                "config",
                "remote.origin.fetch",
                "+refs/heads/*:refs/remotes/origin/*",
            ],
        )?;
    }
    // 元のリポジトリの手元のブランチを取り込む（worktree で使っているブランチは除く）
    let checked_out: Vec<String> = run(mirror, &["worktree", "list", "--porcelain"])
        .unwrap_or_default()
        .lines()
        .filter_map(|l| l.strip_prefix("branch refs/heads/").map(str::to_string))
        .collect();
    let branches = run(
        src,
        &["for-each-ref", "--format=%(refname:short)", "refs/heads"],
    )?;
    let specs: Vec<String> = branches
        .lines()
        .map(str::trim)
        .filter(|b| {
            !b.is_empty() && !b.starts_with("altair/") && !checked_out.iter().any(|c| c == b)
        })
        .map(|b| format!("+refs/heads/{b}:refs/heads/{b}"))
        .collect();
    if !specs.is_empty() {
        let mut args = vec!["fetch", "--quiet", "--no-tags", src_s.as_str()];
        args.extend(specs.iter().map(String::as_str));
        run(mirror, &args)?;
    }
    Ok(())
}

/// Altair 内で同じ worktree を同時に破棄・自動整理しないためのロック。
static WORKTREE_CLEANUP_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// worktree とそのブランチを明示的に捨てる（ユーザーが discard を選んだ場合だけ）。
/// 自動整理からは呼ばない。従来の明示的な破棄動作を維持する。
pub fn remove_worktree(repo: &Path, path: &Path, branch: &str) -> GitResult<()> {
    let _guard = WORKTREE_CLEANUP_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let p = path.to_string_lossy();
    if path.exists() && run(repo, &["worktree", "remove", "--force", &p]).is_err() {
        std::fs::remove_dir_all(path)
            .map_err(|e| GitError::Spawn(format!("{} を消せません: {e}", path.display())))?;
    }
    if path.exists()
        && let Err(e) = std::fs::remove_dir_all(path)
    {
        tracing::warn!("{} の残りを消せません: {e}", path.display());
    }
    if !path.exists() {
        let _ = run(repo, &["worktree", "prune"]);
    }
    let _ = run(repo, &["branch", "-D", branch]);
    Ok(())
}

/// 自動整理専用。少しでも利用者のファイル・変更・Git の特殊状態があれば削除せず、ブランチも消さない。
/// Git の status は ignored files も含めて確認し、削除は --force なしの worktree remove だけに限定する。
/// このロックは Altair プロセス内の discard / 自動整理を直列化するが、外部プロセスによる同時書き込みは防げない。
pub fn remove_worktree_if_clean(repo: &Path, path: &Path, expected_branch: &str) -> GitResult<()> {
    let _guard = WORKTREE_CLEANUP_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let refuse = |message: &str| GitError::Failed {
        args: "worktree remove (automatic)".into(),
        message: message.to_string(),
    };

    let metadata = std::fs::symlink_metadata(path)
        .map_err(|e| refuse(&format!("worktree の場所を確認できません: {e}")))?;
    if !metadata.is_dir() || metadata.file_type().is_symlink() {
        return Err(refuse("worktree の場所が通常のフォルダーではありません"));
    }
    let canonical = std::fs::canonicalize(path)
        .map_err(|e| refuse(&format!("worktree の場所を確かめられません: {e}")))?;
    let dot_git = path.join(".git");
    let dot_git_meta = std::fs::symlink_metadata(&dot_git)
        .map_err(|e| refuse(&format!(".git の参照を確認できません: {e}")))?;
    if !dot_git_meta.is_file() || dot_git_meta.file_type().is_symlink() {
        return Err(refuse(".git が通常の worktree 参照ファイルではありません"));
    }

    let common = common_dir(repo)
        .map_err(|e| refuse(&format!("共通の Git フォルダーを確認できません: {e}")))?;
    let wt = worktree(&common, &canonical)
        .map_err(|e| refuse(&format!("worktree の Git メタデータが一致しません: {e}")))?;
    if !valid_branch(repo, expected_branch) {
        return Err(refuse("ブランチ名が正しくありません"));
    }
    let actual_branch = run_wt(&wt, &["symbolic-ref", "--quiet", "--short", "HEAD"])
        .map_err(|e| refuse(&format!("worktree のブランチを確認できません: {e}")))?;
    if actual_branch.trim() != expected_branch {
        return Err(refuse("worktree のブランチが作業記録と一致しません"));
    }

    let listed = run(repo, &["worktree", "list", "--porcelain"])
        .map_err(|e| refuse(&format!("登録済み worktree を確認できません: {e}")))?;
    let registered = listed.split("\n\n").any(|block| {
        let listed_path = block.lines().find_map(|line| line.strip_prefix("worktree "));
        let listed_branch = block
            .lines()
            .find_map(|line| line.strip_prefix("branch refs/heads/"));
        listed_path.is_some_and(|p| same_path(p, &canonical))
            && listed_branch == Some(expected_branch)
    });
    if !registered {
        return Err(refuse("Git に登録された worktree と作業記録が一致しません"));
    }

    let status = run_wt(
        &wt,
        &[
            "status",
            "--porcelain=v1",
            "--ignored=matching",
            "--untracked-files=all",
        ],
    )
    .map_err(|e| refuse(&format!("変更・未追跡・無視ファイルを確認できません: {e}")))?;
    if !status.trim().is_empty() {
        return Err(refuse("変更済み・未追跡・無視対象のファイルが残っています"));
    }
    let index_flags = run_wt(&wt, &["ls-files", "-v"])
        .map_err(|e| refuse(&format!("index の特殊フラグを確認できません: {e}")))?;
    if index_flags.lines().any(|line| {
        line.as_bytes()
            .first()
            .is_some_and(|flag| flag.is_ascii_lowercase() || *flag == b'S')
    }) {
        return Err(refuse("assume-unchanged または skip-worktree のファイルがあります"));
    }
    match std::fs::symlink_metadata(wt.git_dir.join("index.lock")) {
        Ok(_) => return Err(refuse("Git の index.lock が残っています")),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => return Err(refuse(&format!("index.lock の有無を確認できません: {e}"))),
    }

    let p = canonical.to_string_lossy();
    run(repo, &["worktree", "remove", &p])
        .map_err(|e| refuse(&format!("安全な worktree remove に失敗しました: {e}")))?;
    if canonical.exists() {
        return Err(refuse("Git は成功を返しましたが worktree のフォルダーが残っています"));
    }
    let remaining = run(repo, &["worktree", "list", "--porcelain"])
        .map_err(|e| refuse(&format!("削除後の worktree 登録を確認できません: {e}")))?;
    if remaining.split("\n\n").any(|block| {
        block
            .lines()
            .find_map(|line| line.strip_prefix("worktree "))
            .is_some_and(|p| same_path(p, &canonical))
    }) {
        return Err(refuse("フォルダーは消えましたが Git の登録が残っています"));
    }
    // ブランチは意図的に残す。失敗・中止した作業のコミットを自動削除しない。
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

pub fn changed_files(wt: &Wt, base: &str) -> GitResult<Vec<Changed>> {
    let worktree = wt.dir.as_path();
    let mut files: Vec<Changed> = run_wt(wt, &["diff", "--numstat", base, "--"])?
        .lines()
        .filter_map(|l| {
            let mut it = l.splitn(3, '\t');
            let (a, r, p) = (it.next()?, it.next()?, it.next()?);
            Some(Changed {
                path: p.to_string(),
                added: a.parse().ok(),
                removed: r.parse().ok(),
                untracked: false,
            })
        })
        .collect();
    for p in run_wt(wt, &["ls-files", "--others", "--exclude-standard"])?
        .lines()
        .filter(|l| !l.is_empty())
    {
        let lines = std::fs::read(worktree.join(p))
            .ok()
            .filter(|b| !b.contains(&0))
            .map(|b| bytecount_lines(&b));
        files.push(Changed {
            path: p.to_string(),
            added: lines,
            removed: lines.map(|_| 0),
            untracked: true,
        });
    }
    Ok(files)
}

fn bytecount_lines(b: &[u8]) -> u64 {
    let n = b.iter().filter(|&&c| c == b'\n').count() as u64;
    if b.last().is_some_and(|&c| c != b'\n') {
        n + 1
    } else {
        n
    }
}

/// worktree の中の相対パスとして安全か（外へ出ない・オプションに見えない）
pub fn safe_rel_path(p: &str) -> bool {
    let path = Path::new(p);
    !p.is_empty()
        && !p.starts_with('-')
        && path.is_relative()
        && path
            .components()
            .all(|c| matches!(c, std::path::Component::Normal(_)))
}

/// 1 つのファイルの差分（unified diff）。git が知らないファイルは全体を足した形で出す
pub fn file_diff(wt: &Wt, base: &str, rel: &str) -> GitResult<String> {
    let tracked = run_wt(wt, &["ls-files", "--error-unmatch", "--", rel]).is_ok()
        || run_wt(wt, &["cat-file", "-e", &format!("{base}:{rel}")]).is_ok();
    if tracked {
        return run_wt(wt, &["diff", base, "--", rel]);
    }
    // --no-index は差があると終了コード 1 を返すので、出力だけ読む
    let mut c = command(&wt.dir, Some(&wt.git_dir));
    c.args(["diff", "--no-index", "--", "/dev/null", rel]);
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
        std::fs::write(
            repo.join("README.md"),
            "# 試し\n\n```sh\nnpm run check\n```\n",
        )
        .unwrap();
        std::fs::write(
            repo.join("package.json"),
            r#"{"scripts":{"check":"echo ok","test":"echo t"}}"#,
        )
        .unwrap();
        run(&repo, &["add", "."]).unwrap();
        run(
            &repo,
            &[
                "-c",
                "user.name=altair-test",
                "-c",
                "user.email=altair-test@example.invalid",
                "commit",
                "--quiet",
                "-m",
                "最初",
            ],
        )
        .unwrap();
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
        let w = worktree(&common_dir(&repo).unwrap(), &wt).unwrap();
        let files = changed_files(&w, &base).unwrap();
        assert_eq!(
            files[0],
            Changed {
                path: "README.md".into(),
                added: Some(1),
                removed: Some(4),
                untracked: false
            }
        );
        assert_eq!(
            files[1],
            Changed {
                path: "新しい.txt".into(),
                added: Some(2),
                removed: Some(0),
                untracked: true
            }
        );
        assert!(
            file_diff(&w, &base, "README.md")
                .unwrap()
                .contains("+変えた")
        );
        assert!(file_diff(&w, &base, "新しい.txt").unwrap().contains("+a"));
        // worktree の .git ファイルを書き換えて別の git のフォルダーを指させても、Altair は元のフォルダーを使う
        let evil = dir.path().join("evil");
        run(
            dir.path(),
            &["init", "--quiet", "--bare", &evil.to_string_lossy()],
        )
        .unwrap();
        std::fs::write(wt.join(".git"), format!("gitdir: {}\n", evil.display())).unwrap();
        assert_eq!(
            run_wt(&w, &["rev-parse", "--abbrev-ref", "HEAD"])
                .unwrap()
                .trim(),
            "altair/t1"
        );
        assert!(
            run(&wt, &["rev-parse", "--abbrev-ref", "HEAD"])
                .map(|h| h.trim() != "altair/t1")
                .unwrap_or(true),
            ".git ファイルを読む git は別のフォルダーを見る"
        );
        // 指し返しが合わない worktree は扱わない
        assert!(
            worktree(
                &common_dir(&repo).unwrap(),
                &dir.path().join("work").join("ほか")
            )
            .is_err()
        );
        remove_worktree(&repo, &wt, "altair/t1").unwrap();
        assert!(!wt.exists());
        assert!(run(&repo, &["rev-parse", "--verify", "--quiet", "altair/t1"]).is_err());
    }

    #[test]
    fn 自動整理は空のworktreeだけを消しブランチを残す() {
        let dir = tempfile::tempdir().unwrap();
        let repo = sample_repo(dir.path());
        let wt = dir.path().join("work").join("clean");
        add_worktree(&repo, "main", &wt, "altair/auto-clean").unwrap();
        remove_worktree_if_clean(&repo, &wt, "altair/auto-clean").unwrap();
        assert!(!wt.exists());
        assert!(run(&repo, &["rev-parse", "--verify", "altair/auto-clean"]).is_ok());
    }

    #[test]
    fn 自動整理は変更済み_未追跡_無視ファイルを残す() {
        let dir = tempfile::tempdir().unwrap();
        let repo = sample_repo(dir.path());
        let wt = dir.path().join("work").join("dirty");
        add_worktree(&repo, "main", &wt, "altair/auto-dirty").unwrap();
        std::fs::write(wt.join("README.md"), "変更\n").unwrap();
        assert!(remove_worktree_if_clean(&repo, &wt, "altair/auto-dirty").is_err());
        assert!(wt.join("README.md").exists());

        std::fs::write(wt.join("README.md"), "# 試し\n\n```sh\nnpm run check\n```\n").unwrap();
        std::fs::write(wt.join("new.txt"), "未追跡").unwrap();
        assert!(remove_worktree_if_clean(&repo, &wt, "altair/auto-dirty").is_err());
        assert!(wt.join("new.txt").exists());

        std::fs::remove_file(wt.join("new.txt")).unwrap();
        std::fs::write(repo.join(".git").join("info").join("exclude"), "*.cache\n").unwrap();
        std::fs::write(wt.join("ignored.cache"), "ignored").unwrap();
        assert!(remove_worktree_if_clean(&repo, &wt, "altair/auto-dirty").is_err());
        assert!(wt.join("ignored.cache").exists());
    }

    #[test]
    fn 自動整理はindexの特殊状態やlockがあれば削除しない() {
        let dir = tempfile::tempdir().unwrap();
        let repo = sample_repo(dir.path());
        let wt = dir.path().join("work").join("special-index");
        add_worktree(&repo, "main", &wt, "altair/special-index").unwrap();
        let w = worktree(&common_dir(&repo).unwrap(), &wt).unwrap();

        run_wt(&w, &["update-index", "--assume-unchanged", "README.md"]).unwrap();
        assert!(remove_worktree_if_clean(&repo, &wt, "altair/special-index").is_err());
        run_wt(&w, &["update-index", "--no-assume-unchanged", "README.md"]).unwrap();

        run_wt(&w, &["update-index", "--skip-worktree", "README.md"]).unwrap();
        assert!(remove_worktree_if_clean(&repo, &wt, "altair/special-index").is_err());
        run_wt(&w, &["update-index", "--no-skip-worktree", "README.md"]).unwrap();

        std::fs::write(w.git_dir.join("index.lock"), "in progress").unwrap();
        assert!(remove_worktree_if_clean(&repo, &wt, "altair/special-index").is_err());
        std::fs::remove_file(w.git_dir.join("index.lock")).unwrap();

        remove_worktree_if_clean(&repo, &wt, "altair/special-index").unwrap();
        assert!(!wt.exists());
    }

    #[test]
    fn 自動整理はブランチ不一致なら削除しない() {
        let dir = tempfile::tempdir().unwrap();
        let repo = sample_repo(dir.path());
        let wt = dir.path().join("work").join("wrong-branch");
        add_worktree(&repo, "main", &wt, "altair/actual").unwrap();
        assert!(remove_worktree_if_clean(&repo, &wt, "altair/expected").is_err());
        assert!(wt.exists());
    }

    #[test]
    fn 写しを作ってworktreeを作り_元の新しいコミットも取り込む() {
        let dir = tempfile::tempdir().unwrap();
        let repo = sample_repo(dir.path());
        let mirror = dir.path().join("work").join("repos").join("r1");
        ensure_mirror(&repo, &mirror).unwrap();
        assert!(mirror.join("HEAD").is_file());
        // origin がない元は、元のリポジトリを origin にする
        let origin = run(&mirror, &["remote", "get-url", "origin"]).unwrap();
        assert_eq!(Path::new(origin.trim()), repo.as_path());
        let wt = dir.path().join("work").join("wt").join("r-1");
        let base = add_worktree(&mirror, "main", &wt, "altair/m1").unwrap();
        assert!(wt.join("README.md").is_file());
        // 元に新しいコミットができたら、もう一度呼ぶと写しにも入る（worktree で使っているブランチはそのまま）
        std::fs::write(repo.join("b.txt"), "b").unwrap();
        run(&repo, &["add", "."]).unwrap();
        run(
            &repo,
            &[
                "-c",
                "user.name=altair-test",
                "-c",
                "user.email=altair-test@example.invalid",
                "commit",
                "--quiet",
                "-m",
                "次",
            ],
        )
        .unwrap();
        ensure_mirror(&repo, &mirror).unwrap();
        let head = run(&repo, &["rev-parse", "main"]).unwrap();
        assert_eq!(run(&mirror, &["rev-parse", "main"]).unwrap(), head);
        let base2 = add_worktree(
            &mirror,
            "main",
            &dir.path().join("work").join("wt").join("r-2"),
            "altair/m2",
        )
        .unwrap();
        assert_ne!(base, base2);
        assert_eq!(base2, head.trim());
        // 写しの worktree も、共通のフォルダー（写し）の側から探せる
        assert_eq!(
            worktree(&common_dir(&mirror).unwrap(), &wt)
                .unwrap()
                .git_dir,
            mirror.join("worktrees").join("r-1")
        );
        // 作業用ユーザーが写しの config にコマンドを動かせる設定を足したら、写しを使わない
        let cfg = mirror.join("config");
        let good = std::fs::read_to_string(&cfg).unwrap();
        for evil in [
            "[core]\n\tsshCommand = calc\n",
            "[include]\n\tpath = C:/x\n",
            "[credential]\n\thelper = !calc\n",
            "[remote \"origin\"]\n\tuploadpack = calc\n",
        ] {
            std::fs::write(&cfg, format!("{good}{evil}")).unwrap();
            assert!(ensure_mirror(&repo, &mirror).is_err(), "{evil}");
        }
        run(
            dir.path(),
            &[
                "config",
                "--file",
                &cfg.to_string_lossy(),
                "remote.origin.url",
                "C:/ほか",
            ],
        )
        .unwrap();
        assert!(
            ensure_mirror(&repo, &mirror).is_err(),
            "origin を変えたもの"
        );
        std::fs::write(&cfg, &good).unwrap();
        ensure_mirror(&repo, &mirror).unwrap();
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
