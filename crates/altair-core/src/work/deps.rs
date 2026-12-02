//! 作業の前に、worktree に依存を入れる（仕様書 16 章「依存の取得は Altair が作業の前に行う」。2026-12-01 に作った。
//! それまでは worktree に node_modules がなく、確認のコマンドが動かなかった）。
//!
//! - 持ち主の権限で動かす（エージェントのコマンドはネットに出さないので、作業用ユーザーには取らせない）
//! - 依存の中のスクリプトは動かさない（`--ignore-scripts`。作業用ユーザーの外で、知らないコードを動かさないため）
//! - pnpm は置き場からハードリンクせずに写す（置き場は持ち主だけが読めるので、作業用ユーザーから読めなくなる）
//! - Node のリポジトリだけ（pnpm-lock.yaml・package-lock.json）。ほかは何もしない

use std::path::Path;
use std::time::Duration;

/// 入れるのにかける時間の上限
const DEPS_TIMEOUT: Duration = Duration::from_secs(600);

/// worktree に合う入れ方（プログラムと引数）。なければ None
pub fn plan(dir: &Path) -> Option<(&'static str, Vec<&'static str>)> {
    if dir.join("pnpm-lock.yaml").is_file() {
        Some((
            "pnpm",
            vec![
                "install",
                "--frozen-lockfile",
                "--prefer-offline",
                "--ignore-scripts",
                "--package-import-method=copy",
                "--reporter=append-only",
            ],
        ))
    } else if dir.join("package-lock.json").is_file() {
        Some((
            "npm",
            vec![
                "ci",
                "--prefer-offline",
                "--ignore-scripts",
                "--no-audit",
                "--no-fund",
            ],
        ))
    } else {
        None
    }
}

/// リポジトリが指定する pnpm の版（package.json の packageManager の「pnpm@10.28.0」）
pub fn pnpm_version(dir: &Path) -> Option<String> {
    let text = std::fs::read_to_string(dir.join("package.json")).ok()?;
    let v: serde_json::Value = serde_json::from_str(&text).ok()?;
    let pm = v.get("packageManager")?.as_str()?;
    let ver = pm.strip_prefix("pnpm@")?.split('+').next()?.trim();
    (!ver.is_empty()
        && ver
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '.' || c == '-'))
    .then(|| ver.to_string())
}

/// 持ち主の pnpm が取ってきた版の exe（%LOCALAPPDATA%/pnpm/package-manager-store/<v>/links/@pnpm/win-x64/<版>/<hash>/node_modules/@pnpm/win-x64/pnpm.exe）
fn owner_pnpm_exe(local_app_data: &Path, version: &str) -> Option<std::path::PathBuf> {
    let store = local_app_data.join("pnpm").join("package-manager-store");
    for v in std::fs::read_dir(&store).ok()?.flatten() {
        let ver_dir = v
            .path()
            .join("links")
            .join("@pnpm")
            .join("win-x64")
            .join(version);
        for h in std::fs::read_dir(&ver_dir).into_iter().flatten().flatten() {
            let exe = h
                .path()
                .join("node_modules")
                .join("@pnpm")
                .join("win-x64")
                .join("pnpm.exe");
            if exe.is_file() {
                return Some(exe);
            }
        }
    }
    None
}

/// 作業用ユーザーの pnpm を、リポジトリが指定する版にする（作業用ユーザーはネットに出られないので、pnpm が自分で版を取れない。
/// 2026-12-01 に確認のコマンドが「resolve pnpm@10.28.0 … 接続できませんでした」で落ちた）。入れ替えたら true
pub fn match_pnpm(dir: &Path, bin: &Path) -> Result<bool, String> {
    let Some(version) = pnpm_version(dir) else {
        return Ok(false);
    };
    let Some(lad) = std::env::var_os("LOCALAPPDATA") else {
        return Ok(false);
    };
    let src = owner_pnpm_exe(Path::new(&lad), &version)
        .ok_or_else(|| format!("pnpm {version} がこの PC にありません"))?;
    let dst = bin.join("pnpm.exe");
    let same = match (std::fs::metadata(&src), std::fs::metadata(&dst)) {
        (Ok(a), Ok(b)) => {
            a.len() == b.len() && std::fs::read(&src).ok() == std::fs::read(&dst).ok()
        }
        _ => false,
    };
    if same {
        return Ok(false);
    }
    std::fs::create_dir_all(bin).map_err(|e| e.to_string())?;
    std::fs::copy(&src, &dst).map_err(|e| {
        format!(
            "pnpm {version} を作業の場所に写せません（ほかの作業で使っているかもしれません）: {e}"
        )
    })?;
    Ok(true)
}

/// 依存を入れる。入れるものがなければ Ok(None)、入れたら Ok(Some(かかった秒))
pub async fn install(dir: &Path) -> Result<Option<u64>, String> {
    let Some((prog, args)) = plan(dir) else {
        return Ok(None);
    };
    let started = std::time::Instant::now();
    // pnpm・npm は Windows では .cmd なので cmd から動かす
    let mut c = if cfg!(windows) {
        let mut c = tokio::process::Command::new("cmd");
        c.arg("/d").arg("/c").arg(prog).args(&args);
        c
    } else {
        let mut c = tokio::process::Command::new(prog);
        c.args(&args);
        c
    };
    c.current_dir(dir)
        .stdin(std::process::Stdio::null())
        .kill_on_drop(true);
    // 入れるのは依存だけなので CI として動かす（聞き返さない）
    c.env("CI", "1");
    #[cfg(windows)]
    c.creation_flags(0x0800_0000);
    let out = tokio::time::timeout(DEPS_TIMEOUT, c.output())
        .await
        .map_err(|_| format!("{prog} での依存の取得が 10 分で終わりませんでした"))?
        .map_err(|e| {
            format!("{prog} を動かせません（この PC に入っているか確かめてください）: {e}")
        })?;
    if !out.status.success() {
        let mut text = crate::opencode::check::decode_output(&out.stderr);
        if text.trim().is_empty() {
            text = crate::opencode::check::decode_output(&out.stdout);
        }
        return Err(format!(
            "{prog} で依存を入れられませんでした: {}",
            crate::opencode::check::tail(text.trim(), 600)
        ));
    }
    Ok(Some(started.elapsed().as_secs()))
}

/// 作業用ユーザーの Rust の置き場に、worktree の crate を取っておく（2026-12-02）。作業用ユーザーのコマンドはネットに出ないので、
/// 持ち主の権限で `cargo fetch --locked` を回す（取るだけで、ビルドスクリプトは動かさない）。
/// Cargo.lock がない・置き場に Rust がないときは何もしない（Ok(None)）。取ったら Ok(Some(かかった秒))
pub async fn fetch_crates(dir: &Path, rust: &Path) -> Result<Option<u64>, String> {
    let Some(vars) = crate::opencode::env::rust_vars(rust) else {
        return Ok(None);
    };
    if !dir.join("Cargo.lock").is_file() {
        return Ok(None);
    }
    let cargo =
        rust.join("cargo")
            .join("bin")
            .join(if cfg!(windows) { "cargo.exe" } else { "cargo" });
    let started = std::time::Instant::now();
    let mut c = tokio::process::Command::new(&cargo);
    c.args(["fetch", "--locked"])
        .current_dir(dir)
        .stdin(std::process::Stdio::null())
        .kill_on_drop(true);
    for (k, v) in vars
        .iter()
        .filter(|(k, _)| matches!(*k, "RUSTUP_HOME" | "CARGO_HOME"))
    {
        c.env(k, v);
    }
    #[cfg(windows)]
    c.creation_flags(0x0800_0000);
    let out = tokio::time::timeout(DEPS_TIMEOUT, c.output())
        .await
        .map_err(|_| "cargo での crate の取得が 10 分で終わりませんでした".to_string())?
        .map_err(|e| format!("作業の場所の cargo を動かせません: {e}"))?;
    if !out.status.success() {
        let text = crate::opencode::check::decode_output(&out.stderr);
        return Err(format!(
            "cargo で crate を取れませんでした: {}",
            crate::opencode::check::tail(text.trim(), 600)
        ));
    }
    Ok(Some(started.elapsed().as_secs()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn rust_の置き場か_cargo_lock_がなければ_crate_を取らない() {
        let tmp = tempfile::tempdir().unwrap();
        let rust = tmp.path().join("rust");
        std::fs::write(tmp.path().join("Cargo.lock"), "").unwrap();
        assert_eq!(fetch_crates(tmp.path(), &rust).await, Ok(None));
        std::fs::create_dir_all(rust.join("cargo").join("bin")).unwrap();
        let empty = tmp.path().join("empty");
        std::fs::create_dir_all(&empty).unwrap();
        assert_eq!(fetch_crates(&empty, &rust).await, Ok(None));
    }

    #[test]
    fn packagemanager_から_pnpm_の版を読み_持ち主の置き場から探す() {
        let d = tempfile::tempdir().unwrap();
        assert_eq!(pnpm_version(d.path()), None);
        std::fs::write(
            d.path().join("package.json"),
            r#"{"packageManager":"pnpm@10.28.0+sha512.abc"}"#,
        )
        .unwrap();
        assert_eq!(pnpm_version(d.path()).as_deref(), Some("10.28.0"));
        std::fs::write(
            d.path().join("package.json"),
            r#"{"packageManager":"yarn@4.0.0"}"#,
        )
        .unwrap();
        assert_eq!(pnpm_version(d.path()), None);

        let lad = tempfile::tempdir().unwrap();
        assert_eq!(owner_pnpm_exe(lad.path(), "10.28.0"), None);
        let exe_dir = lad.path().join("pnpm/package-manager-store/v11/links/@pnpm/win-x64/10.28.0/h1/node_modules/@pnpm/win-x64");
        std::fs::create_dir_all(&exe_dir).unwrap();
        std::fs::write(exe_dir.join("pnpm.exe"), "x").unwrap();
        assert_eq!(
            owner_pnpm_exe(lad.path(), "10.28.0"),
            Some(exe_dir.join("pnpm.exe"))
        );
        assert_eq!(owner_pnpm_exe(lad.path(), "9.0.0"), None);
    }

    #[test]
    fn ロックファイルで入れ方を決める() {
        let d = tempfile::tempdir().unwrap();
        assert!(plan(d.path()).is_none());
        std::fs::write(d.path().join("package-lock.json"), "{}").unwrap();
        assert_eq!(plan(d.path()).unwrap().0, "npm");
        std::fs::write(d.path().join("pnpm-lock.yaml"), "").unwrap();
        let (prog, args) = plan(d.path()).unwrap();
        assert_eq!(prog, "pnpm");
        assert!(
            args.contains(&"--ignore-scripts") && args.contains(&"--package-import-method=copy")
        );
    }
}
