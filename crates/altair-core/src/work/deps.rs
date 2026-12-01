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
        Some(("pnpm", vec!["install", "--frozen-lockfile", "--prefer-offline", "--ignore-scripts", "--package-import-method=copy", "--reporter=append-only"]))
    } else if dir.join("package-lock.json").is_file() {
        Some(("npm", vec!["ci", "--prefer-offline", "--ignore-scripts", "--no-audit", "--no-fund"]))
    } else {
        None
    }
}

/// 依存を入れる。入れるものがなければ Ok(None)、入れたら Ok(Some(かかった秒))
pub async fn install(dir: &Path) -> Result<Option<u64>, String> {
    let Some((prog, args)) = plan(dir) else { return Ok(None) };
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
    c.current_dir(dir).stdin(std::process::Stdio::null()).kill_on_drop(true);
    // 入れるのは依存だけなので CI として動かす（聞き返さない）
    c.env("CI", "1");
    #[cfg(windows)]
    c.creation_flags(0x0800_0000);
    let out = tokio::time::timeout(DEPS_TIMEOUT, c.output())
        .await
        .map_err(|_| format!("{prog} での依存の取得が 10 分で終わりませんでした"))?
        .map_err(|e| format!("{prog} を動かせません（この PC に入っているか確かめてください）: {e}"))?;
    if !out.status.success() {
        let mut text = crate::opencode::check::decode_output(&out.stderr);
        if text.trim().is_empty() {
            text = crate::opencode::check::decode_output(&out.stdout);
        }
        return Err(format!("{prog} で依存を入れられませんでした: {}", crate::opencode::check::tail(text.trim(), 600)));
    }
    Ok(Some(started.elapsed().as_secs()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ロックファイルで入れ方を決める() {
        let d = tempfile::tempdir().unwrap();
        assert!(plan(d.path()).is_none());
        std::fs::write(d.path().join("package-lock.json"), "{}").unwrap();
        assert_eq!(plan(d.path()).unwrap().0, "npm");
        std::fs::write(d.path().join("pnpm-lock.yaml"), "").unwrap();
        let (prog, args) = plan(d.path()).unwrap();
        assert_eq!(prog, "pnpm");
        assert!(args.contains(&"--ignore-scripts") && args.contains(&"--package-import-method=copy"));
    }
}
