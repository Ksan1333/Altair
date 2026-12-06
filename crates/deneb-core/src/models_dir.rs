//! Ollama のモデルの保存先（環境変数 OLLAMA_MODELS）の変更。
//!
//! トレイの Ollama はログイン時に起動するので、Deneb の設定ではなくユーザー環境変数に保存する。
//! 動作確認のときは普段の環境に触れないよう、ファイルに保存する（`ModelsDirStore::File`）。
//! 移動はコピー → 動作確認 → 元を削除の順に行い、途中で失敗しても元のモデルは残す。
//! 動作確認では、移動先にだけ置いた目印（`Probe`）が Ollama の一覧に出るかを見る。
//! トレイの Ollama は自分の設定（Model location）を優先するので、出なければ元は消さずに設定を案内する。

use std::{
    fs::{self, File},
    io::{Read, Write},
    path::{Path, PathBuf},
    process::{Command, Stdio},
};

use serde::Deserialize;

use crate::{Error, Result};

const ENV_NAME: &str = "OLLAMA_MODELS";

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

fn hidden(cmd: &mut Command) -> &mut Command {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    cmd.stdin(Stdio::null())
}

fn powershell(script: &str, envs: &[(&str, &str)]) -> Result<String> {
    let mut cmd = Command::new("powershell");
    cmd.args(["-NoProfile", "-NonInteractive", "-Command"]);
    // 値は環境変数で渡す（パスの引用符でスクリプトが壊れないように）
    cmd.arg(format!("[Console]::OutputEncoding=[Text.Encoding]::UTF8;{script}"));
    for (k, v) in envs {
        cmd.env(k, v);
    }
    let out = hidden(&mut cmd).output()?;
    if !out.status.success() {
        return Err(Error::Invalid(String::from_utf8_lossy(&out.stderr).trim().to_string()));
    }
    Ok(String::from_utf8_lossy(&out.stdout).trim().to_string())
}

/// 保存先の設定の置き場
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ModelsDirStore {
    UserEnv,
    File(PathBuf),
}

impl ModelsDirStore {
    /// 指定された保存先。既定のままなら None
    pub fn get(&self) -> Option<String> {
        let raw = match self {
            Self::File(p) => fs::read_to_string(p).ok(),
            Self::UserEnv => read_user_env(),
        };
        raw.map(|s| s.trim().to_string()).filter(|s| !s.is_empty())
    }

    pub fn set(&self, value: Option<&str>) -> Result<()> {
        match self {
            Self::File(p) => match value {
                Some(v) => Ok(fs::write(p, v)?),
                None => match fs::remove_file(p) {
                    Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e.into()),
                    _ => Ok(()),
                },
            },
            Self::UserEnv => write_user_env(value),
        }
    }
}

#[cfg(windows)]
fn read_user_env() -> Option<String> {
    let key = winreg::RegKey::predef(winreg::enums::HKEY_CURRENT_USER).open_subkey("Environment").ok()?;
    key.get_value(ENV_NAME).ok()
}

#[cfg(not(windows))]
fn read_user_env() -> Option<String> {
    std::env::var(ENV_NAME).ok()
}

#[cfg(windows)]
fn write_user_env(value: Option<&str>) -> Result<()> {
    // .NET の API なら、ほかのアプリへの変更の通知まで行ってくれる
    let script = "[Environment]::SetEnvironmentVariable('OLLAMA_MODELS',$(if($env:DENEB_VALUE){$env:DENEB_VALUE}else{$null}),'User')";
    powershell(script, &[("DENEB_VALUE", value.unwrap_or(""))]).map(|_| ())
}

#[cfg(not(windows))]
fn write_user_env(_value: Option<&str>) -> Result<()> {
    Err(Error::Invalid("保存先の変更は Windows でのみ使えます".into()))
}

/// Ollama の既定の保存先
pub fn default_dir(home: &Path) -> PathBuf {
    home.join(".ollama").join("models")
}

pub fn home_dir() -> Option<PathBuf> {
    std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" }).map(PathBuf::from)
}

pub fn resolve(configured: Option<&str>, home: &Path) -> PathBuf {
    configured.map(PathBuf::from).unwrap_or_else(|| default_dir(home))
}

fn normalized(p: &Path) -> String {
    let s = p.to_string_lossy().replace('/', "\\");
    let s = s.trim_end_matches('\\');
    if cfg!(windows) { s.to_lowercase() } else { s.to_string() }
}

/// 移動先として使えるか確かめる（フォルダは作る）
pub fn validate_destination(dest: &Path, current: &Path) -> Result<()> {
    if !dest.is_absolute() {
        return Err(Error::Invalid("保存先はフルパスで指定してください".into()));
    }
    let (d, c) = (normalized(dest), normalized(current));
    if d == c {
        return Err(Error::Invalid("今の保存先と同じです".into()));
    }
    if d.starts_with(&format!("{c}\\")) || c.starts_with(&format!("{d}\\")) {
        return Err(Error::Invalid("今の保存先の中や親のフォルダは指定できません".into()));
    }
    fs::create_dir_all(dest).map_err(|e| Error::Invalid(format!("保存先のフォルダを作れません（{e}）")))?;
    let probe = dest.join(".deneb-write-test");
    fs::write(&probe, b"").map_err(|e| Error::Invalid(format!("保存先に書き込めません（{e}）")))?;
    let _ = fs::remove_file(probe);
    Ok(())
}

/// モデルのファイル一覧（保存先からの相対パスとサイズ）。blobs と manifests だけを対象にする
pub fn list_files(dir: &Path) -> Result<Vec<(PathBuf, u64)>> {
    fn walk(root: &Path, dir: &Path, out: &mut Vec<(PathBuf, u64)>) -> Result<()> {
        for entry in fs::read_dir(dir)? {
            let entry = entry?;
            let meta = entry.metadata()?;
            if meta.is_dir() {
                walk(root, &entry.path(), out)?;
            } else if let Ok(rel) = entry.path().strip_prefix(root) {
                out.push((rel.to_path_buf(), meta.len()));
            }
        }
        Ok(())
    }
    let mut out = Vec::new();
    for sub in ["blobs", "manifests"] {
        let path = dir.join(sub);
        if path.is_dir() {
            walk(dir, &path, &mut out)?;
        }
    }
    Ok(out)
}

pub fn total_size(files: &[(PathBuf, u64)]) -> u64 {
    files.iter().map(|(_, s)| s).sum()
}

fn is_blob(rel: &Path) -> bool {
    rel.components().next().is_some_and(|c| c.as_os_str() == "blobs")
}

/// コピーする。戻り値は新しく作ったファイル（失敗したときの片付け用）。
/// blob は中身のハッシュが名前なので、同じ大きさのものがあればコピーを省く（やり直しや、以前の保存先へ戻すときのため）
pub fn copy_models(src: &Path, dest: &Path, files: &[(PathBuf, u64)], progress: &mut dyn FnMut(u64, u64)) -> Result<Vec<PathBuf>> {
    let total = total_size(files);
    let mut done = 0u64;
    let mut created = Vec::new();
    let mut buf = vec![0u8; 4 * 1024 * 1024];
    let run = (|| -> Result<()> {
        for (rel, size) in files {
            let to = dest.join(rel);
            let existed = to.exists();
            if is_blob(rel) && fs::metadata(&to).is_ok_and(|m| m.len() == *size) {
                done += size;
                progress(done, total);
                continue;
            }
            if let Some(parent) = to.parent() {
                fs::create_dir_all(parent)?;
            }
            // 途中で失敗しても、中途半端なファイルが完成品に見えないように別名で書く
            let mut part = to.clone().into_os_string();
            part.push(".deneb-part");
            let part = PathBuf::from(part);
            let written = (|| -> Result<u64> {
                let mut input = File::open(src.join(rel))?;
                let mut output = File::create(&part)?;
                let mut n = 0u64;
                loop {
                    let read = input.read(&mut buf)?;
                    if read == 0 {
                        break;
                    }
                    output.write_all(&buf[..read])?;
                    n += read as u64;
                    progress(done + n, total);
                }
                output.sync_all()?;
                Ok(n)
            })();
            match written {
                Ok(n) if n == *size => {}
                Ok(n) => {
                    let _ = fs::remove_file(&part);
                    return Err(Error::Invalid(format!("{} のコピーで大きさが合いません（{n} / {size}）", rel.display())));
                }
                Err(e) => {
                    let _ = fs::remove_file(&part);
                    return Err(e);
                }
            }
            fs::rename(&part, &to)?;
            if !existed {
                created.push(rel.clone());
            }
            done += size;
        }
        Ok(())
    })();
    match run {
        Ok(()) => Ok(created),
        Err(e) => {
            remove_files(dest, &created);
            Err(e)
        }
    }
}

/// ファイルを消し、空になったフォルダも消す（保存先のフォルダ自体は残す）
pub fn remove_files(dir: &Path, rels: &[PathBuf]) -> usize {
    let mut failed = 0;
    for rel in rels {
        if fs::remove_file(dir.join(rel)).is_err() {
            failed += 1;
        }
        let mut parent = rel.parent();
        while let Some(p) = parent.filter(|p| !p.as_os_str().is_empty()) {
            if fs::remove_dir(dir.join(p)).is_err() {
                break;
            }
            parent = p.parent();
        }
    }
    failed
}

/// 移動先だけに置く目印（コピーした manifest の写し）。
/// 起動し直した Ollama の一覧にこれが出れば、本当に移動先を読んでいると分かる。
/// トレイの Ollama は自分の設定を優先して環境変数を無視することがあるため、名前の一覧だけでは確かめられない
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Probe {
    pub rel: PathBuf,
    tag: String,
}

impl Probe {
    pub fn matches(&self, model_name: &str) -> bool {
        model_name.ends_with(&format!("deneb-check/probe:{}", self.tag))
    }
}

/// 目印を置く。コピーしたモデルが無ければ置けないので None
pub fn write_probe(dest: &Path, files: &[(PathBuf, u64)], tag: &str) -> Result<Option<Probe>> {
    let Some((manifest, _)) = files.iter().find(|(rel, _)| !is_blob(rel)) else {
        return Ok(None);
    };
    let body = fs::read(dest.join(manifest))?;
    let rel = PathBuf::from("manifests").join("registry.ollama.ai").join("deneb-check").join("probe").join(tag);
    if let Some(parent) = dest.join(&rel).parent() {
        fs::create_dir_all(parent)?;
    }
    fs::write(dest.join(&rel), body)?;
    Ok(Some(Probe { rel, tag: tag.to_string() }))
}

pub fn remove_probe(dest: &Path, probe: &Probe) {
    remove_files(dest, std::slice::from_ref(&probe.rel));
}

/// 同じフォルダか（大文字小文字・区切り文字・末尾の区切りの違いは無視）
pub fn same_dir(a: &Path, b: &Path) -> bool {
    normalized(a) == normalized(b)
}

/// トレイの Ollama のログ（起動時の設定の一覧）から、実際に使っている保存先を読む
pub fn models_dir_from_log(log: &str) -> Option<PathBuf> {
    const KEY: &str = "OLLAMA_MODELS:";
    let rest = &log[log.rfind(KEY)? + KEY.len()..];
    let end = rest.find([' ', ']', '\n', '\r']).unwrap_or(rest.len());
    let value = rest[..end].replace("\\\\", "\\");
    (!value.is_empty()).then(|| PathBuf::from(value))
}

/// トレイの Ollama が今使っている保存先（ログが読めなければ None）
pub fn tray_models_dir() -> Option<PathBuf> {
    let log = PathBuf::from(std::env::var_os("LOCALAPPDATA")?).join("Ollama").join("server.log");
    models_dir_from_log(&fs::read_to_string(log).ok()?)
}

/// 指定のポートで待ち受けているプログラム
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PortOwner {
    pub pid: u32,
    pub name: String,
    pub parent_pid: Option<u32>,
    pub parent_name: Option<String>,
    pub parent_path: Option<String>,
}

impl PortOwner {
    fn tray(&self) -> Option<(u32, PathBuf)> {
        let is_tray = self.parent_name.as_deref().is_some_and(|n| n.eq_ignore_ascii_case("ollama app.exe"));
        match (is_tray, self.parent_pid, &self.parent_path) {
            (true, Some(pid), Some(path)) => Some((pid, PathBuf::from(path))),
            _ => None,
        }
    }
}

pub fn find_port_owner(port: u16) -> Result<Option<PortOwner>> {
    let script = "$c=Get-NetTCPConnection -State Listen -LocalPort $env:DENEB_PORT -ErrorAction SilentlyContinue|Select-Object -First 1;\
        if(-not $c){return};\
        $p=Get-CimInstance Win32_Process -Filter \"ProcessId=$($c.OwningProcess)\";\
        $q=Get-CimInstance Win32_Process -Filter \"ProcessId=$($p.ParentProcessId)\" -ErrorAction SilentlyContinue;\
        @{pid=$p.ProcessId;name=$p.Name;parentPid=$q.ProcessId;parentName=$q.Name;parentPath=$q.ExecutablePath}|ConvertTo-Json -Compress";
    let out = powershell(script, &[("DENEB_PORT", &port.to_string())])?;
    if out.is_empty() {
        return Ok(None);
    }
    Ok(Some(serde_json::from_str(&out)?))
}

/// 動いている Ollama を止める。トレイから起動していたらトレイごと止め、その実行ファイルを返す（再開に使う）
pub fn stop_running(owner: &PortOwner) -> Result<Option<PathBuf>> {
    if !owner.name.to_lowercase().starts_with("ollama") {
        return Err(Error::Invalid(format!("Ollama のポートを別のプログラム（{}）が使っています", owner.name)));
    }
    let tray = owner.tray();
    let target = tray.as_ref().map(|(pid, _)| *pid).unwrap_or(owner.pid);
    let status = hidden(Command::new("taskkill").args(["/F", "/T", "/PID", &target.to_string()]))
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()?;
    if !status.success() {
        return Err(Error::Invalid("Ollama を止められませんでした".into()));
    }
    Ok(tray.map(|(_, path)| path))
}

/// トレイの Ollama を起動し直す
pub fn start_tray(exe: &Path, models_dir: Option<&str>) -> Result<()> {
    let mut cmd = Command::new(exe);
    match models_dir {
        Some(dir) => cmd.env(ENV_NAME, dir),
        None => cmd.env_remove(ENV_NAME),
    };
    if let Some(parent) = exe.parent() {
        cmd.current_dir(parent);
    }
    cmd.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::testutil::temp_dir;

    fn seed(dir: &Path) {
        fs::create_dir_all(dir.join("blobs")).unwrap();
        fs::create_dir_all(dir.join("manifests").join("reg").join("lib").join("m")).unwrap();
        fs::write(dir.join("blobs").join("sha256-a"), vec![7u8; 5000]).unwrap();
        fs::write(dir.join("manifests").join("reg").join("lib").join("m").join("latest"), b"{}").unwrap();
        fs::write(dir.join("other.txt"), b"not a model").unwrap();
    }

    #[test]
    fn 既定と指定を解決する() {
        let home = Path::new("C:\\Users\\a");
        assert_eq!(resolve(None, home), home.join(".ollama").join("models"));
        assert_eq!(resolve(Some("E:\\m"), home), PathBuf::from("E:\\m"));
    }

    #[test]
    fn ファイルの保存先を読み書きする() {
        let dir = temp_dir("store");
        let store = ModelsDirStore::File(dir.join("x.txt"));
        assert_eq!(store.get(), None);
        store.set(Some("E:\\m")).unwrap();
        assert_eq!(store.get().as_deref(), Some("E:\\m"));
        store.set(None).unwrap();
        assert_eq!(store.get(), None);
        store.set(None).unwrap();
    }

    #[test]
    fn 使えない移動先を断る() {
        let dir = temp_dir("validate");
        let cur = dir.join("cur");
        fs::create_dir_all(&cur).unwrap();
        assert!(validate_destination(Path::new("relative"), &cur).is_err());
        assert!(validate_destination(&cur, &cur).is_err());
        assert!(validate_destination(&cur.join("sub"), &cur).is_err(), "中");
        assert!(validate_destination(&dir, &cur).is_err(), "親");
        let good = dir.join("new").join("deep");
        validate_destination(&good, &cur).unwrap();
        assert!(good.is_dir());
        assert_eq!(fs::read_dir(&good).unwrap().count(), 0, "確認用のファイルを残さない");
    }

    #[test]
    fn モデルだけをコピーして元を消せる() {
        let dir = temp_dir("copy");
        let (src, dest) = (dir.join("src"), dir.join("dest"));
        seed(&src);
        let files = list_files(&src).unwrap();
        assert_eq!(files.len(), 2, "blobs と manifests だけ");
        assert_eq!(total_size(&files), 5002);

        let mut last = (0, 0);
        let created = copy_models(&src, &dest, &files, &mut |d, t| last = (d, t)).unwrap();
        assert_eq!(created.len(), 2);
        assert_eq!(last.1, 5002);
        assert_eq!(fs::read(dest.join("blobs").join("sha256-a")).unwrap().len(), 5000);
        assert!(!dest.join("other.txt").exists());

        assert_eq!(remove_files(&src, &files.iter().map(|(p, _)| p.clone()).collect::<Vec<_>>()), 0);
        assert!(!src.join("blobs").exists() && !src.join("manifests").exists(), "空のフォルダも消す");
        assert!(src.join("other.txt").exists(), "モデル以外は消さない");
    }

    #[test]
    fn 同じblobはコピーし直さず_戻すときは新しく作った分だけ消す() {
        let dir = temp_dir("resume");
        let (src, dest) = (dir.join("src"), dir.join("dest"));
        seed(&src);
        fs::create_dir_all(dest.join("blobs")).unwrap();
        // 既存の印（中身が変わらなければ、コピーされなかったと分かる）
        fs::write(dest.join("blobs").join("sha256-a"), vec![9u8; 5000]).unwrap();
        let files = list_files(&src).unwrap();
        let created = copy_models(&src, &dest, &files, &mut |_, _| {}).unwrap();
        assert_eq!(fs::read(dest.join("blobs").join("sha256-a")).unwrap()[0], 9);
        assert_eq!(created.len(), 1, "manifest だけ");
        remove_files(&dest, &created);
        assert!(dest.join("blobs").join("sha256-a").exists(), "もともとあったものは消さない");
        assert!(!dest.join("manifests").exists());
    }

    #[test]
    fn コピーに失敗したら作った分を片付ける() {
        let dir = temp_dir("fail");
        let (src, dest) = (dir.join("src"), dir.join("dest"));
        seed(&src);
        let mut files = list_files(&src).unwrap();
        files.push((PathBuf::from("manifests").join("ない"), 1));
        assert!(copy_models(&src, &dest, &files, &mut |_, _| {}).is_err());
        assert!(list_files(&dest).unwrap().is_empty());
    }

    #[test]
    fn 目印を移動先にだけ置いて片付ける() {
        let dir = temp_dir("probe");
        let (src, dest) = (dir.join("src"), dir.join("dest"));
        seed(&src);
        let files = list_files(&src).unwrap();
        copy_models(&src, &dest, &files, &mut |_, _| {}).unwrap();
        let probe = write_probe(&dest, &files, "123").unwrap().expect("manifest があれば置ける");
        assert_eq!(fs::read(dest.join(&probe.rel)).unwrap(), b"{}", "既存の manifest の写し");
        assert!(probe.matches("deneb-check/probe:123"));
        assert!(probe.matches("registry.ollama.ai/deneb-check/probe:123"));
        assert!(!probe.matches("deneb-check/probe:999"));
        assert!(!src.join(&probe.rel).exists(), "元の保存先には置かない");
        remove_probe(&dest, &probe);
        assert!(!dest.join("manifests").join("registry.ollama.ai").exists(), "空になったフォルダも消す");
        assert_eq!(list_files(&dest).unwrap().len(), 2, "モデルは残す");
        assert_eq!(write_probe(&dest, &[], "1").unwrap(), None, "モデルが無ければ置かない");
    }

    #[test]
    fn ログから保存先を読む() {
        let log = "time=1 level=INFO msg=\"server config\" env=\"map[OLLAMA_HOST:http://127.0.0.1:11434 OLLAMA_MODELS:C:\\\\Users\\\\a\\\\.ollama\\\\models OLLAMA_NOPRUNE:false]\"\n\
                   time=2 msg=\"server config\" env=\"map[OLLAMA_MODELS:E:\\\\ollama-models]\"\n";
        assert_eq!(models_dir_from_log(log), Some(PathBuf::from("E:\\ollama-models")), "最後の起動の値");
        assert_eq!(models_dir_from_log("time=1 msg=other"), None);
        assert!(same_dir(Path::new("E:\\Ollama-Models\\"), Path::new("e:/ollama-models")) == cfg!(windows));
    }

    #[test]
    fn トレイから起動した_ollama_を見分ける() {
        let tray = PortOwner {
            pid: 2,
            name: "ollama.exe".into(),
            parent_pid: Some(1),
            parent_name: Some("ollama app.exe".into()),
            parent_path: Some("C:\\o\\ollama app.exe".into()),
        };
        assert_eq!(tray.tray(), Some((1, PathBuf::from("C:\\o\\ollama app.exe"))));
        let bare = PortOwner { parent_name: Some("cmd.exe".into()), ..tray.clone() };
        assert_eq!(bare.tray(), None);
    }

    #[test]
    fn 別のプログラムは止めない() {
        let other = PortOwner { pid: 1, name: "nginx.exe".into(), parent_pid: None, parent_name: None, parent_path: None };
        assert!(stop_running(&other).is_err());
    }
}
