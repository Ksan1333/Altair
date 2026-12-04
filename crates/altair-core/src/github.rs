//! GitHub のリポジトリを選んで clone する（2026-12-01 ユーザーの希望「clone も Altair にやらせたい」）。
//! この PC の `gh`（持ち主がログイン済み）を使う。Altair は GitHub の鍵を持たず、DB にも入れない。
//! clone 先は `%USERPROFILE%\Documents\Claude\<リポジトリ名>`（持ち主の決まり。scoop-bucket だけは KsanHub）。

use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::time::Duration;

/// clone にかける時間の上限
const CLONE_TIMEOUT: Duration = Duration::from_secs(600);

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GhRepo {
    pub name: String,
    pub name_with_owner: String,
    #[serde(default)]
    pub is_private: bool,
    #[serde(default)]
    pub description: Option<String>,
}

/// 「持ち主/名前」の形か（`gh` に渡す前に確かめる。オプションや場所の文字を入れさせない）
pub fn valid_full_name(s: &str) -> bool {
    let ok = |p: &str| {
        !p.is_empty()
            && p.len() <= 100
            && !p.starts_with(['-', '.'])
            && p.chars()
                .all(|c| c.is_ascii_alphanumeric() || "-_.".contains(c))
    };
    match s.split_once('/') {
        Some((owner, name)) => ok(owner) && ok(name) && !name.contains('/'),
        None => false,
    }
}

/// `gh repo list --json ...` の答えを読む
pub fn parse_list(json: &str) -> Result<Vec<GhRepo>, String> {
    let mut v: Vec<GhRepo> =
        serde_json::from_str(json).map_err(|e| format!("gh の答えを読めません: {e}"))?;
    v.retain(|r| valid_full_name(&r.name_with_owner));
    v.sort_by_key(|r| r.name.to_lowercase());
    Ok(v)
}

/// GitHub の比較（base...head）のファイル 1 つ。patch はバイナリや大きすぎるものでは無い
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GhFile {
    pub filename: String,
    #[serde(default)]
    pub additions: u64,
    #[serde(default)]
    pub deletions: u64,
    #[serde(default)]
    pub patch: Option<String>,
}

#[derive(Deserialize)]
struct Compare {
    #[serde(default)]
    files: Vec<GhFile>,
}

/// コミットの番号として安全か（7〜40 桁の 16 進だけ。gh に渡す前に確かめる）
pub fn valid_sha(s: &str) -> bool {
    (7..=40).contains(&s.len()) && s.bytes().all(|b| b.is_ascii_hexdigit())
}

/// origin の URL から「持ち主/名前」を読む（GitHub のものだけ。`https://github.com/o/r(.git)`・`git@github.com:o/r(.git)`・`ssh://git@github.com/o/r`）
pub fn full_name_from_remote(url: &str) -> Option<String> {
    let u = url.trim();
    let rest = u
        .strip_prefix("https://github.com/")
        .or_else(|| u.strip_prefix("http://github.com/"))
        .or_else(|| u.strip_prefix("git@github.com:"))
        .or_else(|| u.strip_prefix("ssh://git@github.com/"))?;
    let name = rest.trim_end_matches('/');
    let name = name.strip_suffix(".git").unwrap_or(name);
    valid_full_name(name).then(|| name.to_string())
}

/// GitHub の比較のページ（push 済みの作業の差分を見るリンク。2026-12-04）。GitHub でない origin なら None
pub fn compare_page(repo: &Path, base: &str, head: &str) -> Option<String> {
    if !valid_sha(base) || !valid_sha(head) {
        return None;
    }
    let url = crate::git::run(repo, &["remote", "get-url", "origin"]).ok()?;
    let full = full_name_from_remote(&url)?;
    Some(format!("https://github.com/{full}/compare/{base}...{head}"))
}

/// `gh api .../compare/base...head` の答えを読む
pub fn parse_compare(json: &str) -> Result<Vec<GhFile>, String> {
    let c: Compare =
        serde_json::from_str(json).map_err(|e| format!("GitHub の答えを読めません: {e}"))?;
    Ok(c.files)
}

/// 元の clone の場所から、GitHub の base...head の差分を取る（worktree を消したあとの作業を見るため。2026-12-03）。
/// この PC の `gh`（持ち主がログイン済み）を使う。`{owner}`・`{repo}` は gh が今のリポジトリから埋める
pub async fn compare(repo: &Path, base: &str, head: &str) -> Result<Vec<GhFile>, String> {
    if !valid_sha(base) || !valid_sha(head) {
        return Err("コミットの番号が正しくありません".into());
    }
    let out = gh()
        .current_dir(repo)
        .args([
            "api",
            &format!("repos/{{owner}}/{{repo}}/compare/{base}...{head}"),
        ])
        .output()
        .await
        .map_err(|e| format!("gh（GitHub CLI）を動かせません: {e}"))?;
    if !out.status.success() {
        return Err(format!(
            "GitHub から差分を取れませんでした: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        ));
    }
    parse_compare(&String::from_utf8_lossy(&out.stdout))
}

/// clone する場所（ホームの下の Documents\Claude\<名前>。scoop-bucket だけは KsanHub）
pub fn clone_dest(home: &Path, name: &str) -> PathBuf {
    let folder = if name == "scoop-bucket" {
        "KsanHub"
    } else {
        name
    };
    home.join("Documents").join("Claude").join(folder)
}

fn gh() -> tokio::process::Command {
    let mut c = tokio::process::Command::new("gh");
    c.stdin(std::process::Stdio::null()).kill_on_drop(true);
    #[cfg(windows)]
    c.creation_flags(0x0800_0000);
    c
}

/// 持ち主の GitHub のリポジトリの一覧（200 まで）
pub async fn list() -> Result<Vec<GhRepo>, String> {
    let out = gh()
        .args(["repo", "list", "--limit", "200", "--json", "name,nameWithOwner,isPrivate,description"])
        .output()
        .await
        .map_err(|e| format!("gh（GitHub CLI）を動かせません。入っていて、ログインしているか確かめてください: {e}"))?;
    if !out.status.success() {
        return Err(format!(
            "gh repo list が失敗しました: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        ));
    }
    parse_list(&String::from_utf8_lossy(&out.stdout))
}

/// clone する。もう場所があればしない
pub async fn clone(full_name: &str, dest: &Path) -> Result<(), String> {
    if !valid_full_name(full_name) {
        return Err("リポジトリの名前は「持ち主/名前」の形で書いてください".into());
    }
    if dest.exists() {
        return Err(format!(
            "{} はもうあります（そのまま登録できます）",
            dest.display()
        ));
    }
    if let Some(parent) = dest.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|e| format!("{} を作れません: {e}", parent.display()))?;
    }
    let run = gh()
        .arg("repo")
        .arg("clone")
        .arg(full_name)
        .arg(dest)
        .output();
    let out = tokio::time::timeout(CLONE_TIMEOUT, run)
        .await
        .map_err(|_| "clone が 10 分で終わりませんでした".to_string())?
        .map_err(|e| format!("gh（GitHub CLI）を動かせません: {e}"))?;
    if !out.status.success() {
        return Err(format!(
            "clone できませんでした: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn originのurlからgithubの持ち主と名前を読む() {
        for u in [
            "https://github.com/someone/app.git",
            "https://github.com/someone/app",
            "https://github.com/someone/app/",
            "git@github.com:someone/app.git",
            "ssh://git@github.com/someone/app.git\n",
        ] {
            assert_eq!(
                full_name_from_remote(u).as_deref(),
                Some("someone/app"),
                "{u}"
            );
        }
        for u in [
            "https://gitlab.com/someone/app.git",
            "C:/work/origin.git",
            "https://github.com/someone",
            "https://github.com/someone/app/extra",
            "https://github.com/-x/app",
        ] {
            assert_eq!(full_name_from_remote(u), None, "{u}");
        }
    }

    #[test]
    fn 持ち主と名前の形だけを受け付ける() {
        assert!(valid_full_name("owner/sample-app"));
        assert!(valid_full_name("owner/my.repo_2"));
        assert!(!valid_full_name("sample-app"));
        assert!(!valid_full_name("owner/--upload-pack=evil"));
        assert!(!valid_full_name("owner/../x"));
        assert!(!valid_full_name("owner/a/b"));
        assert!(!valid_full_name("owner/a b"));
        assert!(!valid_full_name("/x"));
    }

    #[test]
    fn 一覧を名前の順に読み_clone_先を決める() {
        let json = r#"[{"name":"zeta","nameWithOwner":"owner/zeta","isPrivate":true,"description":""},
                       {"name":"Alpha","nameWithOwner":"owner/Alpha","isPrivate":false,"description":null},
                       {"name":"bad","nameWithOwner":"owner/-bad"}]"#;
        let v = parse_list(json).unwrap();
        assert_eq!(
            v.iter().map(|r| r.name.as_str()).collect::<Vec<_>>(),
            ["Alpha", "zeta"]
        );
        let home = Path::new("C:/Users/someone");
        assert_eq!(
            clone_dest(home, "sample-app"),
            home.join("Documents").join("Claude").join("sample-app")
        );
        assert_eq!(
            clone_dest(home, "scoop-bucket"),
            home.join("Documents").join("Claude").join("KsanHub")
        );
    }

    #[test]
    fn 比較の答えからファイルと差分を読む() {
        let json = r#"{"files":[
          {"filename":"src/a.rs","status":"modified","additions":3,"deletions":1,"patch":"@@ -1 +1,3 @@\n-a\n+b\n+c"},
          {"filename":"img.png","status":"added","additions":0,"deletions":0}
        ]}"#;
        let f = parse_compare(json).unwrap();
        assert_eq!(f.len(), 2);
        assert_eq!(
            (f[0].filename.as_str(), f[0].additions, f[0].deletions),
            ("src/a.rs", 3, 1)
        );
        assert!(f[0].patch.as_deref().unwrap().starts_with("@@"));
        assert_eq!(f[1].patch, None);
    }

    #[test]
    fn コミットの番号は16進だけを受け付ける() {
        assert!(valid_sha("0ccc80b"));
        assert!(valid_sha(&"a".repeat(40)));
        assert!(!valid_sha("HEAD"));
        assert!(!valid_sha("main"));
        assert!(!valid_sha(&"a".repeat(41)));
        assert!(!valid_sha("abc;rm"));
    }

    #[tokio::test]
    async fn もうある場所や変な名前には_clone_しない() {
        let d = tempfile::tempdir().unwrap();
        assert!(
            clone("owner/x", d.path())
                .await
                .unwrap_err()
                .contains("もうあります")
        );
        assert!(
            clone("x", &d.path().join("y"))
                .await
                .unwrap_err()
                .contains("持ち主/名前")
        );
    }
}
