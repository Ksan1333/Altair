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
            let msg = String::from_utf8_lossy(&out.stdout)
                .trim()
                .chars()
                .take(300)
                .collect::<String>();
            return Err(format!(
                "{} の権限を変えられません（{msg}）",
                path.display()
            ));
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
    icacls(
        root,
        &[
            "/inheritance:r",
            "/grant:r",
            &me,
            "*S-1-5-18:(OI)(CI)F",
            "*S-1-5-32-544:(OI)(CI)F",
            &inner,
        ],
    )?;
    icacls(root, &["/grant", &format!("{user}:(RX)")])
}

// 拒む権限（Windows の値）
const WRITE_DATA: u32 = 0x2; // WD（フォルダーではファイルを足す）
const APPEND_DATA: u32 = 0x4; // AD（フォルダーではフォルダーを足す）
const WRITE_EA: u32 = 0x10;
const WRITE_ATTRIBUTES: u32 = 0x100;
const DELETE: u32 = 0x1_0000;
const WRITE_DAC: u32 = 0x4_0000;
const WRITE_OWNER: u32 = 0x8_0000;

/// ファイルの書き換え・削除・権限の変更を拒む。読むのに要る権限（SYNCHRONIZE・READ_CONTROL）は拒まない。
/// icacls の /deny は、指定した権限に SYNCHRONIZE を足してしまい、作業用ユーザーがファイルを開けなくなる
/// （2026-12-01 に作業用ユーザーの git が「commondir: Permission denied」で動かず、commit できなかった）ので、拒否は API で書く
const DENY_FILE: u32 =
    WRITE_DATA | APPEND_DATA | WRITE_EA | WRITE_ATTRIBUTES | DELETE | WRITE_DAC | WRITE_OWNER;

/// 前に付けた拒否を外してから付け直す（作業のたびに同じ拒否が重ならないように。前の版の SYNCHRONIZE を含む拒否も消える）
fn deny(path: &Path, user: &str, rights: u32) -> Result<(), String> {
    icacls(path, &["/remove:d", user])?;
    add_deny(path, user, rights)
}

#[cfg(windows)]
fn add_deny(path: &Path, user: &str, rights: u32) -> Result<(), String> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Foundation::{ERROR_SUCCESS, LocalFree};
    use windows_sys::Win32::Security::Authorization::{
        ConvertStringSidToSidW, DENY_ACCESS, EXPLICIT_ACCESS_W, GetNamedSecurityInfoW,
        NO_MULTIPLE_TRUSTEE, SE_FILE_OBJECT, SetEntriesInAclW, SetNamedSecurityInfoW,
        TRUSTEE_IS_NAME, TRUSTEE_IS_SID, TRUSTEE_IS_UNKNOWN, TRUSTEE_W,
    };
    use windows_sys::Win32::Security::{
        ACL, DACL_SECURITY_INFORMATION, NO_INHERITANCE, PSECURITY_DESCRIPTOR, PSID,
    };
    let wide = |s: &std::ffi::OsStr| {
        s.encode_wide()
            .chain(std::iter::once(0))
            .collect::<Vec<u16>>()
    };
    let wpath = wide(path.as_os_str());
    // 「*S-1-5-…」は SID、そのほかは名前
    let (form, mut name, mut sid): (_, Vec<u16>, PSID) =
        (TRUSTEE_IS_NAME, wide(user.as_ref()), std::ptr::null_mut());
    let form = if let Some(s) = user.strip_prefix('*') {
        let ws = wide(s.as_ref());
        // SAFETY: ws は 0 で終わる文字列。sid は LocalFree で返す
        if unsafe { ConvertStringSidToSidW(ws.as_ptr(), &mut sid) } == 0 {
            return Err(format!("{user} を SID にできません"));
        }
        TRUSTEE_IS_SID
    } else {
        form
    };
    let trustee = TRUSTEE_W {
        pMultipleTrustee: std::ptr::null_mut(),
        MultipleTrusteeOperation: NO_MULTIPLE_TRUSTEE,
        TrusteeForm: form,
        TrusteeType: TRUSTEE_IS_UNKNOWN,
        ptstrName: if form == TRUSTEE_IS_SID {
            sid.cast()
        } else {
            name.as_mut_ptr()
        },
    };
    let ea = EXPLICIT_ACCESS_W {
        grfAccessPermissions: rights,
        grfAccessMode: DENY_ACCESS,
        grfInheritance: NO_INHERITANCE,
        Trustee: trustee,
    };
    let (mut old, mut sd, mut new): (*mut ACL, PSECURITY_DESCRIPTOR, *mut ACL) = (
        std::ptr::null_mut(),
        std::ptr::null_mut(),
        std::ptr::null_mut(),
    );
    // SAFETY: 出力は Windows が確保し、最後に LocalFree で返す。old は sd の中を指す
    let result = unsafe {
        let mut r = GetNamedSecurityInfoW(
            wpath.as_ptr(),
            SE_FILE_OBJECT,
            DACL_SECURITY_INFORMATION,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            &mut old,
            std::ptr::null_mut(),
            &mut sd,
        );
        if r == ERROR_SUCCESS {
            r = SetEntriesInAclW(1, &ea, old, &mut new);
        }
        if r == ERROR_SUCCESS {
            r = SetNamedSecurityInfoW(
                wpath.as_ptr(),
                SE_FILE_OBJECT,
                DACL_SECURITY_INFORMATION,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                new,
                std::ptr::null(),
            );
        }
        for p in [new.cast(), sd, sid] {
            if !p.is_null() {
                LocalFree(p);
            }
        }
        r
    };
    if result != ERROR_SUCCESS {
        return Err(format!(
            "{} の権限を変えられません（Windows のエラー {result}）",
            path.display()
        ));
    }
    Ok(())
}

#[cfg(not(windows))]
fn add_deny(_path: &Path, _user: &str, _rights: u32) -> Result<(), String> {
    Ok(())
}

/// 写しの config：作業用ユーザーは読めるが、書き換え・削除・権限の変更はできない
pub fn seal_mirror(mirror: &Path, user: &str) -> Result<(), String> {
    deny(&mirror.join("config"), user, DENY_FILE)
}

/// worktree の git のフォルダー：`commondir`・`gitdir` を書き換えられず、フォルダーを動かせず、`worktrees` に足せない
pub fn seal_worktree(mirror: &Path, name: &str, user: &str) -> Result<(), String> {
    let wts = mirror.join("worktrees");
    deny(
        &wts,
        user,
        WRITE_DATA | APPEND_DATA | DELETE | WRITE_DAC | WRITE_OWNER,
    )?;
    let gd = wts.join(name);
    deny(&gd, user, DELETE | WRITE_DAC | WRITE_OWNER)?;
    for f in ["commondir", "gitdir"] {
        deny(&gd.join(f), user, DENY_FILE)?;
    }
    Ok(())
}

/// 前の版で閉じた worktree を直す（読めなくなっていた `(W)` の拒否を付け直す）。worktree ごとに 1 回でよい
pub fn reseal_worktrees(mirror: &Path, user: &str) -> Result<(), String> {
    let wts = mirror.join("worktrees");
    let Ok(rd) = std::fs::read_dir(&wts) else {
        return Ok(());
    };
    for e in rd.flatten() {
        if e.path().is_dir() {
            seal_worktree(mirror, &e.file_name().to_string_lossy(), user)?;
        }
    }
    Ok(())
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;

    /// 拒否に SYNCHRONIZE（0x100000）が入っているか（PowerShell は遅いので、icacls の出力の「S」で見る代わりに SDDL で見る）
    fn synchronize_denied(p: &Path) -> bool {
        // icacls /save は SDDL を書く。D;; の後ろの権限の値に 0x1… が入れば SYNCHRONIZE
        let out = tempfile::NamedTempFile::new().unwrap();
        let ok = std::process::Command::new("icacls")
            .arg(p)
            .arg("/save")
            .arg(out.path())
            .output()
            .unwrap()
            .status
            .success();
        assert!(ok);
        let bytes = std::fs::read(out.path()).unwrap();
        let text = String::from_utf16_lossy(
            &bytes
                .chunks(2)
                .map(|c| u16::from_le_bytes([c[0], *c.get(1).unwrap_or(&0)]))
                .collect::<Vec<_>>(),
        );
        text.split('(')
            .filter(|ace| ace.starts_with("D;"))
            .any(|ace| {
                let rights = ace.split(';').nth(2).unwrap_or("");
                u32::from_str_radix(rights.trim_start_matches("0x"), 16)
                    .is_ok_and(|v| v & 0x10_0000 != 0)
                    || rights.contains("SY")
                    || rights.contains("FW")
                    || rights.contains("GW")
            })
    }

    fn acl(p: &Path) -> String {
        let out = std::process::Command::new("icacls")
            .arg(p)
            .output()
            .unwrap();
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
        for f in [
            mirror.join("config"),
            gd.join("commondir"),
            gd.join("gitdir"),
        ] {
            std::fs::write(f, "x").unwrap();
        }
        seal_mirror(&mirror, guest).unwrap();
        seal_worktree(&mirror, "w1", guest).unwrap();
        // 2 回閉じても拒否は重ならず、読むのに要る権限（SYNCHRONIZE を含む W）は拒まない
        seal_mirror(&mirror, guest).unwrap();
        let a = acl(&mirror.join("config"));
        assert_eq!(
            a.matches("Guests:(DENY)").count() + a.matches("Guests:(拒否)").count(),
            1,
            "{a}"
        );
        assert!(!a.contains("(W,") && !a.contains("(W)"), "{a}");
        assert!(
            !synchronize_denied(&mirror.join("config")),
            "読むのに要る SYNCHRONIZE を拒まない"
        );
        for p in [
            mirror.join("config"),
            gd.join("commondir"),
            mirror.join("worktrees"),
            gd.clone(),
        ] {
            let a = acl(&p);
            assert!(
                a.contains("Guests:(DENY)") || a.contains("Guests:(拒否)"),
                "{}: {a}",
                p.display()
            );
        }
        // 持ち主はそのまま書ける・消せる
        std::fs::write(mirror.join("config"), "y").unwrap();
        assert_eq!(std::fs::read_to_string(mirror.join("config")).unwrap(), "y");
        std::fs::remove_dir_all(&root).unwrap();
    }
}
