//! Ollama の自動起動。
//!
//! Deneb の起動時には立てず、画面が最初にエンジンを使うとき（会話の送信・モデル一覧が要る画面を開いたとき）と
//! 「再試行」のときだけ試す（起動直後のメモリと CPU を軽くするため）。定期の疎通確認では起動しないので、
//! ユーザーが Ollama を止めても、次に使うまでは勝手に立ち上がり直すことはない。
//! Deneb が起動した分は Deneb を閉じるときに止める。もともと動いていた Ollama には触らない。
//! llama.cpp server は読み込むモデルを起動時に指定するので、自動では起動しない。

use std::{
    ffi::{OsStr, OsString},
    future::Future,
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    time::{Duration, Instant},
};

use serde::Serialize;

use crate::{
    Result,
    net::ensure_local,
    settings::{EngineKind, Settings},
};

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "status", rename_all = "camelCase")]
pub enum AutostartResult {
    /// すでに動いていた
    Running,
    /// 起動して、応答を確認した
    Started,
    /// 自動起動の対象ではない（設定でオフ、または llama.cpp server）
    Disabled,
    /// ollama の実行ファイルが見つからない
    NotFound,
    /// モデルの保存先が見つからない（外付けドライブが外れているなど）
    ModelsDirMissing { path: String },
    /// 起動できなかった、または時間内に応答しなかった
    Failed { message: String },
}

/// `OLLAMA_HOST` に渡す値（例: 127.0.0.1:11434）。ループバックの URL のみ受け付ける
pub fn serve_host(url: &str) -> Result<String> {
    let parsed = ensure_local(url)?;
    let host = parsed.host_str().unwrap_or("127.0.0.1");
    Ok(format!("{host}:{}", parsed.port_or_known_default().unwrap_or(11434)))
}

/// 実行ファイルの候補。公式インストーラーの場所を先に見る
pub fn ollama_candidates(local_appdata: Option<&OsStr>, path: Option<&OsStr>) -> Vec<PathBuf> {
    let name = if cfg!(windows) { "ollama.exe" } else { "ollama" };
    let mut out = Vec::new();
    if let Some(dir) = local_appdata {
        out.push(Path::new(dir).join("Programs").join("Ollama").join(name));
    }
    if let Some(path) = path {
        out.extend(std::env::split_paths(path).map(|dir| dir.join(name)));
    }
    out
}

fn find_ollama(local_appdata: Option<OsString>, path: Option<OsString>) -> Option<PathBuf> {
    ollama_candidates(local_appdata.as_deref(), path.as_deref()).into_iter().find(|p| p.is_file())
}

/// `ollama serve` を画面なしで起動する。実行ファイルがなければ `None`。
/// 保存先は渡された値を使う（Deneb の起動後に変更した環境変数は、Deneb 自身には届いていないため）
pub fn start_ollama(host: &str, models_dir: Option<&str>) -> Option<std::io::Result<Child>> {
    let exe = find_ollama(std::env::var_os("LOCALAPPDATA"), std::env::var_os("PATH"))?;
    let mut cmd = Command::new(&exe);
    cmd.arg("serve").env("OLLAMA_HOST", host).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    match models_dir {
        Some(dir) => cmd.env("OLLAMA_MODELS", dir),
        None => cmd.env_remove("OLLAMA_MODELS"),
    };
    // Deneb のフォルダを掴んだままだと、Deneb の更新や削除に失敗する
    if let Some(dir) = exe.parent() {
        cmd.current_dir(dir);
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    Some(cmd.spawn())
}

/// Deneb が起動した Ollama を止める。モデルを読み込む子プロセスも一緒に止める（残ると GPU のメモリを掴んだままになる）
pub fn stop_ollama(child: &mut Child) {
    if !matches!(child.try_wait(), Ok(None)) {
        return; // すでに終わっている（ID が別のプロセスに再利用されているかもしれないので触らない）
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        let _ = Command::new("taskkill")
            .args(["/F", "/T", "/PID", &child.id().to_string()])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .creation_flags(CREATE_NO_WINDOW)
            .status();
    }
    let _ = child.kill();
    let _ = child.wait();
}

/// 動いていなければ起動し、応答するまで待つ
pub async fn ensure_running<H, F, S>(settings: &Settings, health: H, start: S, timeout: Duration) -> AutostartResult
where
    H: Fn() -> F,
    F: Future<Output = bool>,
    S: FnOnce(&str) -> Option<std::io::Result<()>>,
{
    if settings.engine_kind != EngineKind::Ollama || !settings.engine_autostart {
        return AutostartResult::Disabled;
    }
    if health().await {
        return AutostartResult::Running;
    }
    let host = match serve_host(&settings.engine_url) {
        Ok(h) => h,
        Err(e) => return AutostartResult::Failed { message: e.to_string() },
    };
    match start(&host) {
        None => return AutostartResult::NotFound,
        Some(Err(e)) => return AutostartResult::Failed { message: format!("Ollama を起動できませんでした（{e}）") },
        Some(Ok(())) => {}
    }
    let began = Instant::now();
    while began.elapsed() < timeout {
        tokio::time::sleep(Duration::from_millis(300)).await;
        if health().await {
            return AutostartResult::Started;
        }
    }
    AutostartResult::Failed { message: "Ollama を起動しましたが、応答がありません".into() }
}

#[cfg(test)]
mod tests {
    use std::{
        cell::Cell,
        sync::atomic::{AtomicUsize, Ordering},
    };

    use super::*;
    use crate::db::testutil::temp_dir;

    const WAIT: Duration = Duration::from_millis(900);

    #[tokio::test]
    async fn 動いていれば起動しない() {
        let r = ensure_running(&Settings::default(), || async { true }, |_| panic!("起動しないはず"), WAIT).await;
        assert_eq!(r, AutostartResult::Running);
    }

    #[tokio::test]
    async fn オフや_llamacpp_では何もしない() {
        let off = Settings { engine_autostart: false, ..Default::default() };
        let health = || async { panic!("確認もしないはず") };
        assert_eq!(ensure_running(&off, health, |_| panic!(), WAIT).await, AutostartResult::Disabled);
        let llama = Settings { engine_kind: EngineKind::Llamacpp, ..Default::default() };
        assert_eq!(ensure_running(&llama, health, |_| panic!(), WAIT).await, AutostartResult::Disabled);
    }

    #[tokio::test]
    async fn 起動して応答を待つ() {
        let checks = AtomicUsize::new(0);
        let host = Cell::new(String::new());
        let settings = Settings { engine_url: "http://localhost:18500".into(), ..Default::default() };
        let r = ensure_running(
            &settings,
            || {
                let n = checks.fetch_add(1, Ordering::SeqCst);
                async move { n >= 2 }
            },
            |h| {
                host.set(h.to_string());
                Some(Ok(()))
            },
            Duration::from_secs(5),
        )
        .await;
        assert_eq!(r, AutostartResult::Started);
        assert_eq!(host.take(), "localhost:18500", "設定のポートで起動する");
    }

    #[tokio::test]
    async fn 見つからない_起動できない_応答しないを区別する() {
        let s = Settings::default();
        let down = || async { false };
        assert_eq!(ensure_running(&s, down, |_| None, WAIT).await, AutostartResult::NotFound);
        let failed = ensure_running(&s, down, |_| Some(Err(std::io::Error::other("だめ"))), WAIT).await;
        assert!(matches!(failed, AutostartResult::Failed { message } if message.contains("だめ")));
        let silent = ensure_running(&s, down, |_| Some(Ok(())), WAIT).await;
        assert!(matches!(silent, AutostartResult::Failed { message } if message.contains("応答がありません")));
    }

    #[tokio::test]
    async fn 外部のurlでは起動しない() {
        let s = Settings { engine_url: "http://example.com:11434".into(), ..Default::default() };
        let r = ensure_running(&s, || async { false }, |_| panic!("起動しないはず"), WAIT).await;
        assert!(matches!(r, AutostartResult::Failed { .. }));
    }

    #[cfg(windows)]
    #[test]
    fn 動いているプロセスを止められ_終わったものには何もしない() {
        let mut child = Command::new("ping")
            .args(["-n", "60", "127.0.0.1"])
            .stdout(Stdio::null())
            .spawn()
            .unwrap();
        assert!(matches!(child.try_wait(), Ok(None)));
        stop_ollama(&mut child);
        assert!(child.try_wait().unwrap().is_some());
        stop_ollama(&mut child); // 2 回目は何も起きない
    }

    #[test]
    fn host_はポートを補う() {
        assert_eq!(serve_host("http://127.0.0.1:11434").unwrap(), "127.0.0.1:11434");
        assert_eq!(serve_host("http://localhost").unwrap(), "localhost:80");
        assert_eq!(serve_host("http://[::1]:9000/").unwrap(), "[::1]:9000");
        assert!(serve_host("http://192.168.0.2:11434").is_err());
    }

    #[test]
    fn 公式の場所をpathより先に探す() {
        let dir = temp_dir("autostart");
        let name = if cfg!(windows) { "ollama.exe" } else { "ollama" };
        let official = dir.join("appdata").join("Programs").join("Ollama");
        let on_path = dir.join("bin");
        std::fs::create_dir_all(&official).unwrap();
        std::fs::create_dir_all(&on_path).unwrap();
        std::fs::write(on_path.join(name), b"").unwrap();
        let appdata = Some(dir.join("appdata").into_os_string());
        let path = Some(on_path.clone().into_os_string());

        assert_eq!(find_ollama(appdata.clone(), path.clone()), Some(on_path.join(name)), "公式の場所になければ PATH");
        std::fs::write(official.join(name), b"").unwrap();
        assert_eq!(find_ollama(appdata, path), Some(official.join(name)));
        assert_eq!(find_ollama(None, None), None);
    }
}
