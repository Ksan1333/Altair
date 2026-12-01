//! 作業用ユーザーが、持ち主の Altair が動かす git のフォルダーを書き換えられないようにする（Windows の権限。icacls）。
//!
//! 作業用ユーザーは写し（bare）の中に書ける（コミットするため）。そのままだと写しの `config` や worktree の
//! `commondir`・`gitdir` を書き換え、Altair が持ち主として動かす fetch・push でコマンドを動かせてしまう。そこで：
//!
//! - 写しを置くフォルダー（`repos`）：作業用ユーザーは中を見られるが、直下に足す・名前を変えることはできない
//!   （先回りして偽の写しを置けない）。写しの中には書ける
//! - 写しの `config`、worktree の `commondir`・`gitdir`：書き換え・削除・権限の変更を拒む
//! - `worktrees` と `worktrees/<名前>`：足す・動かすことを拒む
//!
//! これらのファイルは Altair（持ち主）が作るので、持ち主は作業用ユーザーではない。拒む設定を作業用ユーザーが外すことはできない。
//! 中身は git の側でも確かめる（[`crate::git::check_mirror_config`]・[`crate::git::worktree`]）。

use std::path::Path;

fn icacls(path: &Path, args: &[&str]) -> Result<(), String> {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        let out = std::process::Command::new("icacls")
            .arg(path)
            .args(args)
            .stdin(std::process::Stdio::null())
            .creation_flags(0x0800_0000)
            .output()
            .map_err(|e| format!("icacls を動かせません: {e}"))?;
        if !out.status.success() {
            let msg = String::from_utf8_lossy(&out.stdout).trim().chars().take(300).collect::<String>();
            return Err(format!("{} の権限を変えられません（{msg}）", path.display()));
        }
        Ok(())
    }
    #[cfg(not(windows))]
    {
        let _ = (path, args);
        Ok(())
    }
}

/// 持ち主（Altair を動かしている人）
pub fn owner() -> String {
    let user = std::env::var("USERNAME").unwrap_or_default();
    match std::env::var("USERDOMAIN") {
        Ok(d) if !d.is_empty() => format!("{d}\\{user}"),
        _ => user,
    }
}

/// 写しを置くフォルダー：作業用ユーザーは見られるが、直下に足す・名前を変える・消すことはできない。写しの中には書ける
pub fn seal_mirrors_root(root: &Path, user: &str) -> Result<(), String> {
    std::fs::create_dir_all(root).map_err(|e| format!("{} を作れません: {e}", root.display()))?;
    let me = format!("{}:(OI)(CI)F", owner());
    let inner = format!("{user}:(OI)(CI)(IO)M");
    icacls(root, &["/inheritance:r", "/grant:r", &me, "*S-1-5-18:(OI)(CI)F", "*S-1-5-32-544:(OI)(CI)F", &inner])?;
    icacls(root, &["/grant", &format!("{user}:(RX)")])
}

const DENY_FILE: &str = "(W,D,WDAC,WO)";

/// 写しの config：作業用ユーザーは読めるが、書き換え・削除・権限の変更はできない
pub fn seal_mirror(mirror: &Path, user: &str) -> Result<(), String> {
    icacls(&mirror.join("config"), &["/deny", &format!("{user}:{DENY_FILE}")])
}

/// worktree の git のフォルダー：`commondir`・`gitdir` を書き換えられず、フォルダーを動かせず、`worktrees` に足せない
pub fn seal_worktree(mirror: &Path, name: &str, user: &str) -> Result<(), String> {
    let wts = mirror.join("worktrees");
    icacls(&wts, &["/deny", &format!("{user}:(WD,AD,D,WDAC,WO)")])?;
    let gd = wts.join(name);
    icacls(&gd, &["/deny", &format!("{user}:(D,WDAC,WO)")])?;
    for f in ["commondir", "gitdir"] {
        icacls(&gd.join(f), &["/deny", &format!("{user}:{DENY_FILE}")])?;
    }
    Ok(())
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;

    fn acl(p: &Path) -> String {
        let out = std::process::Command::new("icacls").arg(p).output().unwrap();
        String::from_utf8_lossy(&out.stdout).into_owned()
    }

    #[test]
    fn 写しのフォルダーを閉じても_持ち主は読み書きできる() {
        // 本物の作業用ユーザーの代わりに Guests（S-1-5-32-546）で試す
        let guest = "*S-1-5-32-546";
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("repos");
        seal_mirrors_root(&root, guest).unwrap();
        let a = acl(&root);
        assert!(a.contains("Guests:(RX)"), "{a}");
        assert!(a.contains("Guests:(OI)(CI)(IO)(M)"), "{a}");
        assert!(!a.contains("(I)"), "上から受け継がない：{a}");
        let mirror = root.join("r1");
        let gd = mirror.join("worktrees").join("w1");
        std::fs::create_dir_all(&gd).unwrap();
        for f in [mirror.join("config"), gd.join("commondir"), gd.join("gitdir")] {
            std::fs::write(f, "x").unwrap();
        }
        seal_mirror(&mirror, guest).unwrap();
        seal_worktree(&mirror, "w1", guest).unwrap();
        for p in [mirror.join("config"), gd.join("commondir"), mirror.join("worktrees"), gd.clone()] {
            let a = acl(&p);
            assert!(a.contains("Guests:(DENY)") || a.contains("Guests:(拒否)"), "{}: {a}", p.display());
        }
        // 持ち主はそのまま書ける・消せる
        std::fs::write(mirror.join("config"), "y").unwrap();
        assert_eq!(std::fs::read_to_string(mirror.join("config")).unwrap(), "y");
        std::fs::remove_dir_all(&root).unwrap();
    }
}
