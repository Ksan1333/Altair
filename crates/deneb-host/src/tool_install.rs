//! 前提のソフト（Ollama など）を、公式の配布元（GitHub Releases）から取って入れる共通の部品。
//! Utsushi・Iori・Notoha・Kiln に同じファイルを置いている（直すときは 4 つをそろえる。違うのは `APP` だけ）。
//! - 取るのは、公式のリポジトリの Releases の URL だけ。GitHub が示す SHA-256 と大きさが合ったものだけを使う
//! - 途中で止めても、次は続きから取る（取りかけのファイルは一時フォルダに残す）
//! - Ollama は公式のインストーラーを画面なしで動かす（ユーザー単位で %LOCALAPPDATA%\Programs\Ollama に入る。管理者権限は要らない）

use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, ExitStatus, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use crate::tauri::{self, AppHandle};
use serde::Serialize;
use serde_json::Value;
use sha2::{Digest, Sha256};

/// 通信で名乗る名前と、一時フォルダの名前に使う
const APP: &str = "Deneb";

pub const CANCELLED: &str = "やめました。もう一度押すと続きから取ります";

#[derive(Debug, Clone, PartialEq)]
pub struct Asset {
    pub name: String,
    pub url: String,
    pub bytes: u64,
    pub sha256: String,
}

#[derive(Serialize, Clone)]
pub struct Progress {
    /// download（取る）・verify（確かめる）・extract（展開する）・install（入れる）
    pub stage: &'static str,
    pub done: u64,
    pub total: u64,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Latest {
    pub version: String,
    pub bytes: u64,
}

pub fn web_agent() -> ureq::Agent {
    ureq::AgentBuilder::new()
        .https_only(true)
        .timeout_connect(Duration::from_secs(15))
        .timeout_read(Duration::from_secs(60))
        .user_agent(APP)
        .build()
}

/// 取りかけのファイルを置く場所（次に押したとき続きから取れるよう、終わるまで残す）
pub fn work_dir(name: &str) -> PathBuf {
    std::env::temp_dir().join(format!("{APP}-setup")).join(name)
}

pub fn disk_error(e: io::Error) -> String {
    format!("ファイルを保存できませんでした。空き容量を確かめてください（{e}）")
}

/// GitHub の Releases の API（`.../releases/latest` など）を読む
pub fn fetch_release(agent: &ureq::Agent, api: &str, label: &str) -> Result<Value, String> {
    agent
        .get(api)
        .set("Accept", "application/vnd.github+json")
        .call()
        .map_err(|e| format!("{label} の配布元につながりませんでした: {e}"))?
        .into_json()
        .map_err(|e| e.to_string())
}

/// リリースから、名前が `pick` に合う配布物を 1 つ選ぶ。公式の URL で、SHA-256 が示されているものだけ
pub fn pick_asset(
    v: &Value,
    official_prefix: &str,
    label: &str,
    pick: &dyn Fn(&str) -> bool,
) -> Result<(String, Asset), String> {
    let version = v["tag_name"]
        .as_str()
        .unwrap_or_default()
        .trim_start_matches('v')
        .to_string();
    if version.is_empty() || version.contains(['/', '\\']) || version.contains("..") {
        return Err(format!("{label} の版を読み取れませんでした"));
    }
    let mut found: Vec<Asset> = v["assets"]
        .as_array()
        .map(|a| {
            a.iter()
                .filter_map(|x| {
                    let name = x["name"].as_str()?;
                    if !pick(name) || name.contains(['/', '\\']) {
                        return None;
                    }
                    let url = x["browser_download_url"].as_str()?;
                    if !url.starts_with(official_prefix) || !url.ends_with(name) {
                        return None;
                    }
                    let sha256 = x["digest"]
                        .as_str()?
                        .strip_prefix("sha256:")?
                        .to_ascii_lowercase();
                    if sha256.len() != 64 || !sha256.chars().all(|c| c.is_ascii_hexdigit()) {
                        return None;
                    }
                    Some(Asset {
                        name: name.to_string(),
                        url: url.to_string(),
                        bytes: x["size"].as_u64().filter(|n| *n > 0)?,
                        sha256,
                    })
                })
                .collect()
        })
        .unwrap_or_default();
    found.sort_by(|a, b| a.name.cmp(&b.name));
    let asset = found.pop().ok_or_else(|| format!("{label} の Windows 版が配布元に見つかりませんでした（確かめられる形で配られていません）"))?;
    Ok((version, asset))
}

/// 1 つのファイルを取る。途中のファイルがあれば続きから（サーバーが対応しないときは最初から）
pub fn download(
    agent: &ureq::Agent,
    asset: &Asset,
    dest: &Path,
    cancel: &AtomicBool,
    progress: &mut dyn FnMut(u64),
) -> Result<(), String> {
    let mut have = fs::metadata(dest).map(|m| m.len()).unwrap_or(0);
    if have > asset.bytes {
        fs::remove_file(dest).map_err(disk_error)?;
        have = 0;
    }
    progress(have);
    if have == asset.bytes {
        return Ok(());
    }
    let mut req = agent.get(&asset.url);
    if have > 0 {
        req = req.set("Range", &format!("bytes={have}-"));
    }
    let res = req.call().map_err(|e| {
        format!(
            "{} を取れませんでした。もう一度押すと続きから取ります（{e}）",
            asset.name
        )
    })?;
    let resumed = res.status() == 206;
    let mut file = fs::OpenOptions::new()
        .create(true)
        .append(resumed)
        .write(true)
        .truncate(!resumed)
        .open(dest)
        .map_err(disk_error)?;
    if !resumed {
        have = 0;
        progress(0);
    }
    let mut reader = res.into_reader();
    let mut buf = vec![0u8; 256 * 1024];
    loop {
        if cancel.load(Ordering::Relaxed) {
            return Err(CANCELLED.into());
        }
        let n = reader
            .read(&mut buf)
            .map_err(|e| format!("通信が切れました。もう一度押すと続きから取ります（{e}）"))?;
        if n == 0 {
            break;
        }
        file.write_all(&buf[..n]).map_err(disk_error)?;
        have += n as u64;
        progress(have);
    }
    file.flush().map_err(disk_error)?;
    if have != asset.bytes {
        return Err("通信が途中で切れました。もう一度押すと続きから取ります".into());
    }
    Ok(())
}

/// 配布元が示す SHA-256 と比べる（合わないファイルは消す）
pub fn verify(asset: &Asset, path: &Path, cancel: &AtomicBool) -> Result<(), String> {
    let mut file = File::open(path).map_err(disk_error)?;
    let mut hash = Sha256::new();
    let mut buf = vec![0u8; 1024 * 1024];
    loop {
        if cancel.load(Ordering::Relaxed) {
            return Err(CANCELLED.into());
        }
        let n = file.read(&mut buf).map_err(disk_error)?;
        if n == 0 {
            break;
        }
        hash.update(&buf[..n]);
    }
    let got: String = hash.finalize().iter().map(|b| format!("{b:02x}")).collect();
    if got != asset.sha256 {
        drop(file);
        let _ = fs::remove_file(path);
        return Err(format!(
            "取った {} が配布元の情報と一致しませんでした。消したので、もう一度取り直してください",
            asset.name
        ));
    }
    Ok(())
}

/// 取って確かめる。進み具合は 0.2 秒ごとに知らせる。確かめたファイルのパスを返す
pub fn fetch_verified(
    agent: &ureq::Agent,
    asset: &Asset,
    dir: &Path,
    cancel: &AtomicBool,
    emit: &mut dyn FnMut(&'static str, u64, u64),
) -> Result<PathBuf, String> {
    fs::create_dir_all(dir).map_err(disk_error)?;
    let path = dir.join(&asset.name);
    let mut last = Instant::now() - Duration::from_secs(1);
    download(agent, asset, &path, cancel, &mut |n| {
        if last.elapsed() >= Duration::from_millis(200) || n == asset.bytes {
            last = Instant::now();
            emit("download", n, asset.bytes);
        }
    })?;
    emit("verify", 0, 0);
    verify(asset, &path, cancel)?;
    Ok(path)
}

/// ZIP から、`map` が置き場所を返したものだけを展開する（フォルダの外を指す名前は入れない）
#[allow(dead_code)] // 単独の Deneb の試験で使う形のまま残す
pub fn extract_zip(
    src: &Path,
    dest: &Path,
    map: &dyn Fn(&Path) -> Option<PathBuf>,
    cancel: &AtomicBool,
    progress: &mut dyn FnMut(u64, u64),
) -> Result<usize, String> {
    let mut zip = zip::ZipArchive::new(File::open(src).map_err(disk_error)?)
        .map_err(|e| format!("ZIP を開けませんでした: {e}"))?;
    let mut picked = vec![];
    let mut total = 0u64;
    for i in 0..zip.len() {
        let entry = zip.by_index_raw(i).map_err(|e| e.to_string())?;
        if entry.is_dir() {
            continue;
        }
        let Some(rel) = entry.enclosed_name() else {
            continue;
        };
        let Some(out) = map(&rel) else { continue };
        if out.is_absolute()
            || out
                .components()
                .any(|c| !matches!(c, std::path::Component::Normal(_)))
        {
            continue;
        }
        total += entry.size();
        picked.push((i, out));
    }
    let mut done = 0u64;
    progress(0, total);
    for (i, out) in &picked {
        if cancel.load(Ordering::Relaxed) {
            return Err(CANCELLED.into());
        }
        let mut entry = zip
            .by_index(*i)
            .map_err(|e| format!("ZIP を読めませんでした: {e}"))?;
        let out = dest.join(out);
        if let Some(parent) = out.parent() {
            fs::create_dir_all(parent).map_err(disk_error)?;
        }
        let mut file = File::create(&out).map_err(disk_error)?;
        io::copy(&mut entry, &mut file).map_err(disk_error)?;
        done += entry.size();
        progress(done, total);
    }
    Ok(picked.len())
}

/// 黒い画面を出さずに動かし、終わるまで待つ
pub fn run_hidden(exe: &Path, args: &[&str], cwd: Option<&Path>) -> io::Result<ExitStatus> {
    let mut cmd = Command::new(exe);
    cmd.args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    if let Some(dir) = cwd {
        cmd.current_dir(dir);
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
    cmd.status()
}

/// PATH から実行ファイルを探す
pub fn find_in_path(name: &str) -> Option<PathBuf> {
    std::env::split_paths(&std::env::var_os("PATH")?)
        .map(|d| d.join(name))
        .find(|p| p.is_file())
}

// ---- Ollama ----

const OLLAMA_API: &str = "https://api.github.com/repos/ollama/ollama/releases/latest";
const OLLAMA_PREFIX: &str = "https://github.com/ollama/ollama/releases/download/";
const OLLAMA_SETUP: &str = "OllamaSetup.exe";

static OLLAMA_BUSY: AtomicBool = AtomicBool::new(false);
static OLLAMA_CANCEL: AtomicBool = AtomicBool::new(false);

/// 入っている Ollama。公式のインストーラーの場所を先に見る
pub fn ollama_exe() -> Option<PathBuf> {
    std::env::var_os("LOCALAPPDATA")
        .map(|d| {
            PathBuf::from(d)
                .join("Programs")
                .join("Ollama")
                .join("ollama.exe")
        })
        .filter(|p| p.is_file())
        .or_else(|| find_in_path("ollama.exe"))
}

fn ollama_release(agent: &ureq::Agent) -> Result<(String, Asset), String> {
    let v = fetch_release(agent, OLLAMA_API, "Ollama")?;
    pick_asset(&v, OLLAMA_PREFIX, "Ollama", &|n| n == OLLAMA_SETUP)
}

struct Busy(&'static AtomicBool);
impl Drop for Busy {
    fn drop(&mut self) {
        self.0.store(false, Ordering::SeqCst);
    }
}

/// 一度に 1 つだけ動かすための目印を立てる
pub fn claim(flag: &'static AtomicBool, cancel: &AtomicBool) -> Result<impl Drop, String> {
    if flag.swap(true, Ordering::SeqCst) {
        return Err("いま入れている最中です".into());
    }
    cancel.store(false, Ordering::SeqCst);
    Ok(Busy(flag))
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SetupStatus {
    pub installed: bool,
    pub installing: bool,
    pub path: Option<String>,
}

/// Ollama が入っているか（動いているかは各アプリがつないで確かめる）
pub fn ollama_setup_status() -> SetupStatus {
    let path = ollama_exe();
    SetupStatus {
        installed: path.is_some(),
        installing: OLLAMA_BUSY.load(Ordering::Relaxed),
        path: path.map(|p| p.to_string_lossy().into_owned()),
    }
}

/// 入れる前に見せる版と大きさ
pub async fn ollama_setup_latest() -> Result<Latest, String> {
    tauri::async_runtime::spawn_blocking(|| {
        ollama_release(&web_agent()).map(|(version, a)| Latest {
            version,
            bytes: a.bytes,
        })
    })
    .await
    .map_err(|e| e.to_string())?
}

/// 公式のインストーラーを取って、画面なしで入れる。進み具合は ollama-setup で知らせる。入れた版を返す
pub async fn ollama_setup_install(app: AppHandle) -> Result<String, String> {
    let busy = claim(&OLLAMA_BUSY, &OLLAMA_CANCEL)?;
    tauri::async_runtime::spawn_blocking(move || {
        let _busy = busy;
        let agent = web_agent();
        let (version, asset) = ollama_release(&agent)?;
        let dir = work_dir("ollama");
        let mut emit = |stage, done, total| {
            let _ = app.emit("ollama-setup", Progress { stage, done, total });
        };
        let setup = fetch_verified(&agent, &asset, &dir, &OLLAMA_CANCEL, &mut emit)?;
        emit("install", 0, 0);
        // Inno Setup の画面なしの入れ方。入れ終わると Ollama が起動する（公式のインストーラーの動き）
        let status = run_hidden(
            &setup,
            &["/VERYSILENT", "/SUPPRESSMSGBOXES", "/NORESTART", "/SP-"],
            Some(&dir),
        )
        .map_err(|e| format!("Ollama のインストーラーを起動できませんでした: {e}"))?;
        if !status.success() {
            return Err(format!(
                "Ollama を入れられませんでした（インストーラーの終了コード {}）",
                status.code().unwrap_or(-1)
            ));
        }
        if ollama_exe().is_none() {
            return Err(
                "Ollama のインストーラーは終わりましたが、ollama.exe が見つかりません".into(),
            );
        }
        let _ = fs::remove_dir_all(&dir);
        Ok(version)
    })
    .await
    .map_err(|e| e.to_string())?
}

/// 取っている途中でやめる（途中のファイルは残し、次は続きから）
pub fn ollama_setup_cancel() {
    OLLAMA_CANCEL.store(true, Ordering::SeqCst);
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpListener;

    fn asset_json(name: &str, url: &str, digest: Option<&str>) -> Value {
        serde_json::json!({ "name": name, "size": 7, "digest": digest, "browser_download_url": url })
    }

    #[test]
    fn 公式のurlでハッシュのあるものだけ選ぶ() {
        let ok = format!("sha256:{}", "AB".repeat(32));
        let v = serde_json::json!({ "tag_name": "v0.9.1", "assets": [
            asset_json("OllamaSetup.exe", "https://example.com/OllamaSetup.exe", Some(&ok)),
            asset_json("ollama-windows-amd64.zip", &format!("{OLLAMA_PREFIX}v0.9.1/ollama-windows-amd64.zip"), Some(&ok)),
        ]});
        assert!(pick_asset(&v, OLLAMA_PREFIX, "Ollama", &|n| n == OLLAMA_SETUP).is_err());
        let v = serde_json::json!({ "tag_name": "v0.9.1", "assets": [
            asset_json("OllamaSetup.exe", &format!("{OLLAMA_PREFIX}v0.9.1/OllamaSetup.exe"), Some(&ok)),
        ]});
        let (version, a) = pick_asset(&v, OLLAMA_PREFIX, "Ollama", &|n| n == OLLAMA_SETUP).unwrap();
        assert_eq!(version, "0.9.1");
        assert_eq!(a.sha256, "ab".repeat(32));
        let no_digest = serde_json::json!({ "tag_name": "v0.9.1", "assets": [
            asset_json("OllamaSetup.exe", &format!("{OLLAMA_PREFIX}v0.9.1/OllamaSetup.exe"), None),
        ]});
        assert!(pick_asset(&no_digest, OLLAMA_PREFIX, "Ollama", &|n| n == OLLAMA_SETUP).is_err());
        let bad_tag = serde_json::json!({ "tag_name": "../x", "assets": [] });
        assert!(pick_asset(&bad_tag, OLLAMA_PREFIX, "Ollama", &|_| true).is_err());
    }

    /// Range に答えるサーバー（range=false なら常に全部を返す）
    fn serve(body: Vec<u8>, range: bool) -> String {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!(
            "http://127.0.0.1:{}/f",
            listener.local_addr().unwrap().port()
        );
        std::thread::spawn(move || {
            for s in listener.incoming() {
                let mut s = s.unwrap();
                let mut buf = vec![0u8; 8192];
                let n = s.read(&mut buf).unwrap();
                let req = String::from_utf8_lossy(&buf[..n]).to_ascii_lowercase();
                let from = req
                    .lines()
                    .find_map(|l| l.strip_prefix("range: bytes="))
                    .and_then(|r| r.trim_end_matches('-').parse::<usize>().ok())
                    .filter(|_| range);
                let (status, slice) = match from {
                    Some(f) => ("206 Partial Content", &body[f..]),
                    None => ("200 OK", &body[..]),
                };
                let _ = s.write_all(
                    format!(
                        "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                        slice.len()
                    )
                    .as_bytes(),
                );
                let _ = s.write_all(slice);
            }
        });
        url
    }

    fn sha(b: &[u8]) -> String {
        Sha256::digest(b)
            .iter()
            .map(|x| format!("{x:02x}"))
            .collect()
    }

    fn asset(url: &str, body: &[u8]) -> Asset {
        Asset {
            name: "f".into(),
            url: url.into(),
            bytes: body.len() as u64,
            sha256: sha(body),
        }
    }

    #[test]
    fn 途中のファイルの続きから取って確かめる() {
        let body: Vec<u8> = (0..200_000u32).map(|i| i as u8).collect();
        let d = tempfile::tempdir().unwrap();
        fs::write(d.path().join("f"), &body[..1000]).unwrap();
        let a = asset(&serve(body.clone(), true), &body);
        let mut stages = vec![];
        let path = fetch_verified(
            &ureq::agent(),
            &a,
            d.path(),
            &AtomicBool::new(false),
            &mut |s, _, _| stages.push(s),
        )
        .unwrap();
        assert_eq!(fs::read(path).unwrap(), body);
        assert_eq!(stages.last(), Some(&"verify"));
    }

    #[test]
    fn 続きに対応しないサーバーなら最初から取る() {
        let body = vec![7u8; 5000];
        let d = tempfile::tempdir().unwrap();
        let dest = d.path().join("f");
        fs::write(&dest, vec![1u8; 100]).unwrap();
        download(
            &ureq::agent(),
            &asset(&serve(body.clone(), false), &body),
            &dest,
            &AtomicBool::new(false),
            &mut |_| {},
        )
        .unwrap();
        assert_eq!(fs::read(&dest).unwrap(), body);
    }

    #[test]
    fn やめると止まり_ハッシュが合わなければ消す() {
        let body = vec![7u8; 5000];
        let d = tempfile::tempdir().unwrap();
        let dest = d.path().join("f");
        let err = download(
            &ureq::agent(),
            &asset(&serve(body.clone(), true), &body),
            &dest,
            &AtomicBool::new(true),
            &mut |_| {},
        )
        .unwrap_err();
        assert_eq!(err, CANCELLED);
        fs::write(&dest, b"hello").unwrap();
        let mut a = asset("", b"hello");
        a.sha256 = "00".repeat(32);
        assert!(verify(&a, &dest, &AtomicBool::new(false)).is_err());
        assert!(!dest.exists());
    }

    #[test]
    fn zipは選んだものだけをフォルダの中に展開する() {
        use zip::write::SimpleFileOptions;
        let d = tempfile::tempdir().unwrap();
        let src = d.path().join("a.zip");
        let mut z = zip::ZipWriter::new(File::create(&src).unwrap());
        for (name, data) in [
            ("x/bin/ffmpeg.exe", &b"ff"[..]),
            ("x/doc/readme.txt", b"r"),
            ("../evil.exe", b"e"),
        ] {
            z.start_file(name, SimpleFileOptions::default()).unwrap();
            z.write_all(data).unwrap();
        }
        z.finish().unwrap();
        let out = d.path().join("out");
        let n = extract_zip(
            &src,
            &out,
            &|p| {
                p.file_name()
                    .filter(|f| f.to_string_lossy().ends_with(".exe"))
                    .map(PathBuf::from)
            },
            &AtomicBool::new(false),
            &mut |_, _| {},
        )
        .unwrap();
        assert_eq!(n, 1);
        assert_eq!(fs::read(out.join("ffmpeg.exe")).unwrap(), b"ff");
        assert!(!out.join("readme.txt").exists());
        assert!(!d.path().join("evil.exe").exists());
    }

    /// 本物の配布元を読む（通信するので普段は動かさない）: cargo test --lib 本物の配布元 -- --ignored --nocapture
    #[test]
    #[ignore]
    fn 本物の配布元からollamaのインストーラーを選べる() {
        let (version, a) = ollama_release(&web_agent()).unwrap();
        println!("Ollama {version} {} {} bytes {}", a.name, a.bytes, a.sha256);
    }
}
