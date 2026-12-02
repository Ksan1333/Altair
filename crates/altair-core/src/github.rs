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
