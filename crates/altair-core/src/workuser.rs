//! 作業用ユーザーを Altair が用意する（2026-12-01。`docs/work-user.md` の 1〜3 を、持ち主は UAC の確認を 1 回押すだけにした）。
//!
//! 1. Altair が長い合言葉を作る（持ち主は覚えなくてよい。画面にも出さない）
//! 2. 合言葉を一時ファイル（持ち主の %TEMP%。ほかのユーザーは読めない）に置き、管理者の PowerShell で台本を動かす。
//!    台本は合言葉を読んだらすぐファイルを消し、ユーザーを作る（あれば合言葉を入れ直す）・Users に入れる・作業の場所と権限・
//!    サインインの画面から隠す、を行う
//! 3. うまくいったら、合言葉を資格情報マネージャー（`altair.work-user`）に入れ、設定の `workUser`・`workRoot` を書く
//!
//! 管理者の操作は、持ち主が UAC の確認で「はい」を押したときだけ動く（押さなければ何も変わらない）。

use crate::keys::SharedKeys;
use rand::Rng;
use rand::seq::SliceRandom;
use std::path::{Path, PathBuf};

pub const DEFAULT_USER: &str = "altair-work";

/// ユーザー名として使えるか（台本に埋めるので、英数字と - _ だけ）
pub fn valid_name(u: &str) -> bool {
    !u.is_empty()
        && u.len() <= 20
        && u.chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

/// 作業の場所として使えるか（絶対パスで、台本を壊す文字がない）
pub fn valid_root(p: &str) -> bool {
    Path::new(p).is_absolute()
        && !p
            .chars()
            .any(|c| matches!(c, '\'' | '"' | '`' | '$' | '\n' | '\r' | ';'))
}

/// 合言葉：32 文字。大文字・小文字・数字・記号を 1 つ以上（Windows の複雑さの決まりに合うように）。紛らわしい字は使わない
pub fn new_password() -> String {
    const UP: &[u8] = b"ABCDEFGHJKLMNPQRSTUVWXYZ";
    const LOW: &[u8] = b"abcdefghijkmnopqrstuvwxyz";
    const DIG: &[u8] = b"23456789";
    const SYM: &[u8] = b"-_.!#%+=";
    let mut rng = rand::rng();
    let all: Vec<u8> = [UP, LOW, DIG, SYM].concat();
    let mut v: Vec<u8> = [UP, LOW, DIG, SYM]
        .iter()
        .map(|set| set[rng.random_range(0..set.len())])
        .collect();
    while v.len() < 32 {
        v.push(all[rng.random_range(0..all.len())]);
    }
    v.shuffle(&mut rng);
    String::from_utf8(v).unwrap_or_default()
}

/// PowerShell の 1 重引用符の文字列
fn q(s: &str) -> String {
    format!("'{}'", s.replace('\'', "''"))
}

/// 管理者の PowerShell で動かす台本（ASCII だけ。Windows PowerShell 5.1 が BOM なしの日本語を読み違えないように）
pub fn script(user: &str, root: &str, owner: &str, pw_file: &Path, result_file: &Path) -> String {
    format!(
        r#"$ErrorActionPreference = 'Stop'
$user = {user}
$root = {root}
$owner = {owner}
$pwFile = {pw}
$result = {res}
try {{
  $plain = (Get-Content -Raw -LiteralPath $pwFile).Trim()
  Remove-Item -LiteralPath $pwFile -Force
  $pw = ConvertTo-SecureString $plain -AsPlainText -Force
  $plain = $null
  if (Get-LocalUser -Name $user -ErrorAction SilentlyContinue) {{
    Set-LocalUser -Name $user -Password $pw -PasswordNeverExpires $true
    $made = 'reset'
  }} else {{
    New-LocalUser -Name $user -Password $pw -PasswordNeverExpires -UserMayNotChangePassword -Description 'Altair work user' | Out-Null
    $made = 'created'
  }}
  try {{ Add-LocalGroupMember -SID 'S-1-5-32-545' -Member $user }} catch {{ }}
  New-Item -ItemType Directory -Force -Path $root | Out-Null
  & icacls $root /inheritance:r /grant:r ($owner + ':(OI)(CI)F') ($user + ':(OI)(CI)M') '*S-1-5-18:(OI)(CI)F' '*S-1-5-32-544:(OI)(CI)F' | Out-Null
  if ($LASTEXITCODE -ne 0) {{ throw 'icacls failed' }}
  $key = 'HKLM:\SOFTWARE\Microsoft\Windows NT\CurrentVersion\Winlogon\SpecialAccounts\UserList'
  if (-not (Test-Path -LiteralPath $key)) {{ New-Item -Path $key -Force | Out-Null }}
  New-ItemProperty -LiteralPath $key -Name $user -Value 0 -PropertyType DWord -Force | Out-Null
  Set-Content -LiteralPath $result -Value ('ok ' + $made) -Encoding UTF8
}} catch {{
  Set-Content -LiteralPath $result -Value ('error ' + $_.Exception.Message) -Encoding UTF8
  exit 1
}} finally {{
  if (Test-Path -LiteralPath $pwFile) {{ Remove-Item -LiteralPath $pwFile -Force }}
}}
"#,
        user = q(user),
        root = q(root),
        owner = q(owner),
        pw = q(&pw_file.to_string_lossy()),
        res = q(&result_file.to_string_lossy()),
    )
}

/// 管理者の PowerShell で台本を動かし、終わるまで待つ（UAC の確認が出る）
pub fn run_elevated(script_path: &Path) -> Result<(), String> {
    if cfg!(test) {
        return Err("試験では管理者の操作を動かしません".into());
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        let inner = format!(
            "'\"{}\"'",
            script_path.display().to_string().replace('\'', "''")
        );
        let cmd = format!(
            "Start-Process -FilePath powershell.exe -Verb RunAs -Wait -WindowStyle Hidden -ArgumentList @('-NoProfile','-ExecutionPolicy','Bypass','-File',{inner})"
        );
        let st = std::process::Command::new("powershell.exe")
            .args(["-NoProfile", "-NonInteractive", "-Command", &cmd])
            .stdin(std::process::Stdio::null())
            .creation_flags(0x0800_0000)
            .status()
            .map_err(|e| format!("PowerShell を動かせません: {e}"))?;
        if !st.success() {
            return Err(
                "管理者の確認で「いいえ」が押されたか、管理者として動かせませんでした".into(),
            );
        }
        Ok(())
    }
    #[cfg(not(windows))]
    {
        let _ = script_path;
        Err("作業用ユーザーは Windows だけです".into())
    }
}

/// 作ったか、合言葉を入れ直したか
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Made {
    Created,
    Reset,
}

/// 作業用ユーザーを用意する。`run` は台本を管理者で動かすもの（試験では偽物を渡す）
pub fn setup(
    user: &str,
    root: &str,
    keys: &SharedKeys,
    run: impl Fn(&Path) -> Result<(), String>,
) -> Result<Made, String> {
    if !valid_name(user) {
        return Err(
            "作業用ユーザーの名前は、英数字と - _ だけ（20 文字まで）にしてください".into(),
        );
    }
    if !valid_root(root) {
        return Err("作業の場所（workRoot）が正しくありません".into());
    }
    let dir: PathBuf =
        std::env::temp_dir().join(format!("altair-wu-{:08x}", rand::rng().random::<u32>()));
    std::fs::create_dir_all(&dir).map_err(|e| format!("一時フォルダーを作れません: {e}"))?;
    let out = (|| {
        let pw = new_password();
        let (pw_file, result, ps1) = (
            dir.join("p.txt"),
            dir.join("result.txt"),
            dir.join("setup.ps1"),
        );
        std::fs::write(&pw_file, &pw).map_err(|e| format!("一時ファイルを書けません: {e}"))?;
        std::fs::write(
            &ps1,
            script(user, root, &crate::acl::owner(), &pw_file, &result),
        )
        .map_err(|e| format!("台本を書けません: {e}"))?;
        let ran = run(&ps1);
        let _ = std::fs::remove_file(&pw_file);
        let said = std::fs::read_to_string(&result).unwrap_or_default();
        let said = said.trim_start_matches('\u{feff}').trim();
        let made = match said {
            "ok created" => Made::Created,
            "ok reset" => Made::Reset,
            _ => {
                let why = said
                    .strip_prefix("error ")
                    .map(str::to_string)
                    .or(ran.err())
                    .unwrap_or_else(|| "理由は分かりません".into());
                return Err(format!("作業用ユーザーを用意できませんでした（{why}）"));
            }
        };
        keys.write(&crate::keys::target("work-user"), &pw).map_err(|e| format!("ユーザーはできましたが、合言葉を資格情報マネージャーに入れられませんでした（{e}）。もう一度押すと入れ直します"))?;
        Ok(made)
    })();
    let _ = std::fs::remove_dir_all(&dir);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn 合言葉は長く_複雑さの決まりに合い_毎回違う() {
        let a = new_password();
        assert_eq!(a.len(), 32);
        assert!(
            a.chars().any(|c| c.is_ascii_uppercase())
                && a.chars().any(|c| c.is_ascii_lowercase())
                && a.chars().any(|c| c.is_ascii_digit())
        );
        assert!(a.chars().any(|c| "-_.!#%+=".contains(c)));
        assert!(crate::keys::validate(&a).is_ok());
        assert_ne!(a, new_password());
    }

    #[test]
    fn 名前と場所を確かめる() {
        assert!(valid_name("altair-work"));
        for bad in ["", "a b", "x'y", "a;b", "123456789012345678901"] {
            assert!(!valid_name(bad), "{bad}");
        }
        assert!(valid_root(r"C:\AltairWork"));
        for bad in ["AltairWork", r"C:\a'b", r"C:\$x", r"C:\a;b"] {
            assert!(!valid_root(bad), "{bad}");
        }
    }

    #[test]
    fn 台本は_asciiだけで_合言葉を書かず_読んだらすぐ消す() {
        let s = script(
            "altair-work",
            r"C:\AltairWork",
            r"PC\[持ち主]",
            Path::new(r"C:\t\p.txt"),
            Path::new(r"C:\t\r.txt"),
        );
        assert!(
            s.lines()
                .filter(|l| !l.contains("[持ち主]"))
                .all(|l| l.is_ascii())
        );
        assert!(s.contains("Remove-Item -LiteralPath $pwFile -Force"));
        assert!(
            s.contains("Set-LocalUser")
                && s.contains("New-LocalUser")
                && s.contains("S-1-5-32-545")
        );
        // 既にあるレジストリのキーを New-Item -Force で作り直さない（中の値が消えるため）
        assert!(s.contains("if (-not (Test-Path -LiteralPath $key))"));
        assert!(s.contains("$owner = 'PC\\[持ち主]'"));
        // 引用符は 2 重にして埋める
        assert!(
            script("u", r"C:\x", "o'o", Path::new("p"), Path::new("r")).contains("$owner = 'o''o'")
        );
        // PowerShell の構文として読める（動かさずに読むだけ）
        #[cfg(windows)]
        {
            let dir = tempfile::tempdir().unwrap();
            let f = dir.path().join("s.ps1");
            std::fs::write(
                &f,
                script(
                    "altair-work",
                    r"C:\AltairWork",
                    r"PC\owner",
                    Path::new(r"C:\t\p.txt"),
                    Path::new(r"C:\t\r.txt"),
                ),
            )
            .unwrap();
            let check = format!(
                "$e=$null;[void][System.Management.Automation.Language.Parser]::ParseFile('{}',[ref]$null,[ref]$e);$e.Count",
                f.display()
            );
            let out = std::process::Command::new("powershell.exe")
                .args(["-NoProfile", "-NonInteractive", "-Command", &check])
                .output()
                .unwrap();
            assert_eq!(
                String::from_utf8_lossy(&out.stdout).trim(),
                "0",
                "{}",
                String::from_utf8_lossy(&out.stderr)
            );
        }
    }

    #[test]
    fn 管理者で動いたら合言葉を鍵の置き場に入れ_断られたら何も入れない() {
        let keys: SharedKeys = std::sync::Arc::new(crate::keys::MemoryStore::default());
        let seen = std::sync::Mutex::new(String::new());
        // 偽の管理者：台本から合言葉のファイルと結果のファイルを読み取り、合言葉を覚えてから結果を書く
        let made = setup("altair-work", r"C:\AltairWork", &keys, |ps1| {
            let s = std::fs::read_to_string(ps1).unwrap();
            let pick = |name: &str| {
                s.lines()
                    .find(|l| l.starts_with(name))
                    .unwrap()
                    .split('\'')
                    .nth(1)
                    .unwrap()
                    .to_string()
            };
            let pw = std::fs::read_to_string(pick("$pwFile")).unwrap();
            *seen.lock().unwrap() = pw;
            std::fs::write(pick("$result"), "\u{feff}ok created\r\n").unwrap();
            Ok(())
        })
        .unwrap();
        assert_eq!(made, Made::Created);
        let stored = keys.read(&crate::keys::target("work-user")).unwrap();
        assert_eq!(stored, *seen.lock().unwrap());
        assert_eq!(stored.len(), 32);
        // UAC で「いいえ」：何も入れない
        let keys2: SharedKeys = std::sync::Arc::new(crate::keys::MemoryStore::default());
        let e = setup("altair-work", r"C:\AltairWork", &keys2, |_| {
            Err("いいえ".into())
        })
        .unwrap_err();
        assert!(e.contains("いいえ"), "{e}");
        assert!(!keys2.has(&crate::keys::target("work-user")));
        // 台本の中で失敗した理由はそのまま伝える
        let e = setup("altair-work", r"C:\AltairWork", &keys2, |ps1| {
            let s = std::fs::read_to_string(ps1).unwrap();
            let r = s
                .lines()
                .find(|l| l.starts_with("$result"))
                .unwrap()
                .split('\'')
                .nth(1)
                .unwrap()
                .to_string();
            std::fs::write(r, "error icacls failed").unwrap();
            Err("x".into())
        })
        .unwrap_err();
        assert!(e.contains("icacls failed"), "{e}");
    }
}
