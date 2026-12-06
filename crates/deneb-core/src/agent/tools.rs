//! エージェントの道具。定義（Ollama の `tools` に渡す JSON）と実行。
//!
//! 読む・探す道具は許可なしで動かす。書き換えとコマンドは、会話の設定が「毎回聞く」なら
//! 実行の前に差分やコマンドを見せて許可を求める（求めるのは agent::run の役目）。

use std::{
    path::Path,
    process::Stdio,
    time::Duration,
};

use serde_json::{Value, json};
use tokio::io::AsyncReadExt;
use tokio_util::sync::CancellationToken;

use super::{diff, path::Workspace};
use crate::{Error, Result};

/// 読み取る 1 ファイルの上限（文字）。超える分は start_line で続きを読ませる
pub const READ_MAX_CHARS: usize = 12_000;
/// 道具の結果としてモデルへ返す上限（文字）
pub const RESULT_MAX_CHARS: usize = 8_000;
const LIST_MAX_ENTRIES: usize = 300;
const SEARCH_MAX_HITS: usize = 100;
const SEARCH_MAX_FILE_BYTES: u64 = 1_000_000;
const SEARCH_MAX_FILES: usize = 5_000;
pub const COMMAND_TIMEOUT_SECS: u64 = 120;
const COMMAND_MAX_TIMEOUT_SECS: u64 = 600;
/// 探すときに飛ばすフォルダ
const SKIP_DIRS: &[&str] = &[".git", "node_modules", "target", "dist", "build", "bin", "obj", ".venv", "__pycache__", ".next"];

pub const LIST_DIR: &str = "list_dir";
pub const READ_FILE: &str = "read_file";
pub const SEARCH: &str = "search";
pub const WRITE_FILE: &str = "write_file";
pub const EDIT_FILE: &str = "edit_file";
pub const RUN_COMMAND: &str = "run_command";

/// 許可が要る道具か
pub fn needs_approval(tool: &str) -> bool {
    matches!(tool, WRITE_FILE | EDIT_FILE | RUN_COMMAND)
}

fn function(name: &str, description: &str, properties: Value, required: &[&str]) -> Value {
    json!({
        "type": "function",
        "function": {
            "name": name,
            "description": description,
            "parameters": {"type": "object", "properties": properties, "required": required},
        }
    })
}

/// Ollama の `tools` に渡す定義
pub fn definitions() -> Value {
    json!([
        function(
            LIST_DIR,
            "フォルダの中身（ファイルとフォルダ。フォルダは末尾に / を付ける）を一覧にする。",
            json!({"path": {"type": "string", "description": "作業フォルダからの相対パス。根は \".\""}}),
            &[],
        ),
        function(
            READ_FILE,
            "文字のファイルを、行番号つきで読む。長いファイルは start_line と end_line で範囲を指定する。",
            json!({
                "path": {"type": "string", "description": "作業フォルダからの相対パス"},
                "start_line": {"type": "integer", "description": "読み始める行（1 から）"},
                "end_line": {"type": "integer", "description": "読み終える行（この行を含む）"}
            }),
            &["path"],
        ),
        function(
            SEARCH,
            "作業フォルダの中のファイルから、文字列を探す（大文字と小文字は区別しない）。一致した行を「パス:行番号: 行」で返す。",
            json!({
                "pattern": {"type": "string", "description": "探す文字列（正規表現ではない）"},
                "path": {"type": "string", "description": "探すフォルダかファイル（省略すると作業フォルダ全体）"}
            }),
            &["pattern"],
        ),
        function(
            WRITE_FILE,
            "ファイルを新しく作るか、中身を丸ごと書き換える。途中のフォルダもなければ作る。一部だけ直すときは edit_file を使う。",
            json!({
                "path": {"type": "string", "description": "作業フォルダからの相対パス"},
                "content": {"type": "string", "description": "ファイルの中身すべて"}
            }),
            &["path", "content"],
        ),
        function(
            EDIT_FILE,
            "ファイルの一部を置き換える。old_text は今の中身からそのまま写し、ファイルの中でちょうど 1 か所に一致させる（前後の行を含めて一意にする）。",
            json!({
                "path": {"type": "string", "description": "作業フォルダからの相対パス"},
                "old_text": {"type": "string", "description": "置き換える前の文字列（今の中身と完全に同じ）"},
                "new_text": {"type": "string", "description": "置き換えた後の文字列"}
            }),
            &["path", "old_text", "new_text"],
        ),
        function(
            RUN_COMMAND,
            "作業フォルダでコマンドを動かし、出力（標準出力と標準エラー）と終了コードを返す。Windows の cmd で動く。対話を求めるコマンドは使えない。",
            json!({
                "command": {"type": "string", "description": "動かすコマンド"},
                "shell": {"type": "string", "enum": ["cmd", "powershell"], "description": "使うシェル（既定は cmd）"},
                "timeout_sec": {"type": "integer", "description": "時間の上限（秒）。既定 120、最大 600"}
            }),
            &["command"],
        ),
    ])
}

fn arg_str<'a>(args: &'a Value, key: &str) -> Result<&'a str> {
    args[key].as_str().ok_or_else(|| Error::Invalid(format!("引数 {key} がありません")))
}

fn arg_usize(args: &Value, key: &str) -> Option<usize> {
    match &args[key] {
        Value::Number(n) => n.as_u64().map(|n| n as usize),
        Value::String(s) => s.trim().parse().ok(),
        _ => None,
    }
}

/// 長い文字を、先頭と末尾を残して切り詰める
pub fn truncate_middle(text: &str, max: usize) -> String {
    let count = text.chars().count();
    if count <= max {
        return text.to_string();
    }
    let head = max * 2 / 3;
    let tail = max - head;
    let start: String = text.chars().take(head).collect();
    let end: String = text.chars().skip(count - tail).collect();
    format!("{start}\n…（{} 文字を省略）…\n{end}", count - head - tail)
}

/// 許可を求めるときに見せるもの（差分・コマンド）。引数がおかしければここでエラーにして、許可を求めない
pub fn preview(ws: &Workspace, tool: &str, args: &Value) -> Result<String> {
    match tool {
        WRITE_FILE => {
            let path = ws.resolve(arg_str(args, "path")?)?;
            let content = arg_str(args, "content")?;
            let rel = ws.relative(&path);
            if path.is_dir() {
                return Err(Error::Invalid(format!("{rel} はフォルダです")));
            }
            match std::fs::read(&path) {
                Ok(bytes) => {
                    let old = String::from_utf8(bytes).map_err(|_| Error::Invalid(format!("{rel} は文字のファイルではありません")))?;
                    Ok(format!("{rel} を書き換えます\n{}", diff::unified(&old, content)))
                }
                Err(_) => Ok(format!("{rel} を新しく作ります\n{}", diff::unified("", content))),
            }
        }
        EDIT_FILE => {
            let (path, old, new) = edited(ws, args)?;
            Ok(format!("{} を直します\n{}", ws.relative(&path), diff::unified(&old, &new)))
        }
        RUN_COMMAND => {
            let command = arg_str(args, "command")?;
            let shell = if args["shell"].as_str() == Some("powershell") { "PowerShell" } else { "cmd" };
            Ok(format!("{shell}（{}）で動かします\n{command}", ws.display(ws.root())))
        }
        other => Err(Error::Invalid(format!("{other} は許可の要らない道具です"))),
    }
}

/// edit_file の置き換え後の中身。（パス, 前, 後）
fn edited(ws: &Workspace, args: &Value) -> Result<(std::path::PathBuf, String, String)> {
    let path = ws.resolve(arg_str(args, "path")?)?;
    let rel = ws.relative(&path);
    let old_text = arg_str(args, "old_text")?;
    let new_text = arg_str(args, "new_text")?;
    if old_text.is_empty() {
        return Err(Error::Invalid("old_text が空です。新しいファイルは write_file で作ってください".into()));
    }
    let bytes = std::fs::read(&path).map_err(|e| Error::Invalid(format!("{rel} を読めません: {e}")))?;
    let current = String::from_utf8(bytes).map_err(|_| Error::Invalid(format!("{rel} は文字のファイルではありません")))?;
    // ファイルが CRLF で、モデルが LF で書いてくることが多い
    let (old_text, new_text) = if !current.contains(old_text) && current.contains("\r\n") && !old_text.contains('\r') {
        (old_text.replace('\n', "\r\n"), new_text.replace("\r\n", "\n").replace('\n', "\r\n"))
    } else {
        (old_text.to_string(), new_text.to_string())
    };
    match current.matches(old_text.as_str()).count() {
        0 => Err(Error::Invalid(format!("{rel} に old_text が見つかりません。read_file で今の中身を読み、そのまま写してください"))),
        1 => {
            let after = current.replacen(old_text.as_str(), &new_text, 1);
            Ok((path, current, after))
        }
        n => Err(Error::Invalid(format!("{rel} に old_text が {n} か所あります。前後の行も含めて 1 か所に絞ってください"))),
    }
}

/// 道具を動かして、モデルへ返す結果を作る。失敗は Err（結果としてモデルへ返す）
pub async fn execute(ws: &Workspace, tool: &str, args: &Value, cancel: &CancellationToken) -> Result<String> {
    let out = match tool {
        LIST_DIR => list_dir(ws, args["path"].as_str().unwrap_or(".")),
        READ_FILE => read_file(ws, arg_str(args, "path")?, arg_usize(args, "start_line"), arg_usize(args, "end_line")),
        SEARCH => search(ws, arg_str(args, "pattern")?, args["path"].as_str().unwrap_or(".")),
        WRITE_FILE => write_file(ws, args),
        EDIT_FILE => {
            let (path, _, after) = edited(ws, args)?;
            std::fs::write(&path, after).map_err(|e| Error::Invalid(format!("書き込めません: {e}")))?;
            Ok(format!("{} を直しました", ws.relative(&path)))
        }
        RUN_COMMAND => {
            let timeout = arg_usize(args, "timeout_sec").map(|s| s as u64).unwrap_or(COMMAND_TIMEOUT_SECS).clamp(1, COMMAND_MAX_TIMEOUT_SECS);
            run_command(ws.root(), arg_str(args, "command")?, args["shell"].as_str() == Some("powershell"), timeout, cancel).await
        }
        other => Err(Error::Invalid(format!("{other} という道具はありません。使えるのは {LIST_DIR}・{READ_FILE}・{SEARCH}・{WRITE_FILE}・{EDIT_FILE}・{RUN_COMMAND} です"))),
    }?;
    Ok(truncate_middle(&out, RESULT_MAX_CHARS))
}

fn list_dir(ws: &Workspace, input: &str) -> Result<String> {
    let dir = ws.resolve(input)?;
    let rel = ws.relative(&dir);
    let rd = std::fs::read_dir(&dir).map_err(|e| Error::Invalid(format!("{rel} を開けません: {e}")))?;
    let mut entries: Vec<(bool, String)> = rd
        .filter_map(|e| e.ok())
        .map(|e| (e.file_type().map(|t| t.is_dir()).unwrap_or(false), e.file_name().to_string_lossy().into_owned()))
        .collect();
    // フォルダを先に、名前順
    entries.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.to_lowercase().cmp(&b.1.to_lowercase())));
    if entries.is_empty() {
        return Ok(format!("{rel} は空です"));
    }
    let total = entries.len();
    let mut out: Vec<String> = entries.into_iter().take(LIST_MAX_ENTRIES).map(|(d, n)| if d { format!("{n}/") } else { n }).collect();
    if total > LIST_MAX_ENTRIES {
        out.push(format!("…ほかに {} 件", total - LIST_MAX_ENTRIES));
    }
    Ok(out.join("\n"))
}

fn read_file(ws: &Workspace, input: &str, start: Option<usize>, end: Option<usize>) -> Result<String> {
    let path = ws.resolve(input)?;
    let rel = ws.relative(&path);
    if path.is_dir() {
        return Err(Error::Invalid(format!("{rel} はフォルダです。list_dir を使ってください")));
    }
    let bytes = std::fs::read(&path).map_err(|e| Error::Invalid(format!("{rel} を読めません: {e}")))?;
    if bytes.contains(&0) {
        return Err(Error::Invalid(format!("{rel} は文字のファイルではありません")));
    }
    let text = String::from_utf8_lossy(&bytes);
    let lines: Vec<&str> = text.lines().collect();
    if lines.is_empty() {
        return Ok(format!("{rel} は空です"));
    }
    let start = start.unwrap_or(1).max(1);
    if start > lines.len() {
        return Err(Error::Invalid(format!("{rel} は {} 行しかありません", lines.len())));
    }
    let end = end.unwrap_or(lines.len()).clamp(start, lines.len());
    let mut out = String::new();
    let mut last = start - 1;
    for (i, line) in lines[start - 1..end].iter().enumerate() {
        let numbered = format!("{:>5}\t{line}\n", start + i);
        if out.chars().count() + numbered.chars().count() > READ_MAX_CHARS {
            break;
        }
        out.push_str(&numbered);
        last = start + i;
    }
    if last < end || end < lines.len() {
        out.push_str(&format!("（{} 行のうち {start}〜{last} 行目。続きは start_line={} で読める）", lines.len(), last + 1));
    }
    Ok(out)
}

fn search(ws: &Workspace, pattern: &str, input: &str) -> Result<String> {
    if pattern.is_empty() {
        return Err(Error::Invalid("pattern が空です".into()));
    }
    let start = ws.resolve(input)?;
    let needle = pattern.to_lowercase();
    let mut hits = Vec::new();
    let mut files = 0usize;
    let mut stack = vec![start];
    'walk: while let Some(p) = stack.pop() {
        if p.is_dir() {
            let Ok(rd) = std::fs::read_dir(&p) else { continue };
            let mut children: Vec<_> = rd.filter_map(|e| e.ok()).collect();
            children.sort_by_key(|e| std::cmp::Reverse(e.file_name()));
            for e in children {
                let name = e.file_name();
                let is_dir = e.file_type().map(|t| t.is_dir()).unwrap_or(false);
                // リンクはたどらない（作業フォルダの外へ出ないため）
                if e.file_type().map(|t| t.is_symlink()).unwrap_or(true) {
                    continue;
                }
                if is_dir && SKIP_DIRS.iter().any(|s| name.eq_ignore_ascii_case(s)) {
                    continue;
                }
                stack.push(e.path());
            }
            continue;
        }
        files += 1;
        if files > SEARCH_MAX_FILES {
            hits.push(format!("（ファイルが多いので {SEARCH_MAX_FILES} 個で打ち切りました。path で範囲を絞ってください）"));
            break;
        }
        if std::fs::metadata(&p).map(|m| m.len() > SEARCH_MAX_FILE_BYTES).unwrap_or(true) {
            continue;
        }
        let Ok(bytes) = std::fs::read(&p) else { continue };
        if bytes.contains(&0) {
            continue;
        }
        let text = String::from_utf8_lossy(&bytes);
        for (i, line) in text.lines().enumerate() {
            if line.to_lowercase().contains(&needle) {
                let shown: String = line.trim().chars().take(200).collect();
                hits.push(format!("{}:{}: {shown}", ws.relative(&p), i + 1));
                if hits.len() >= SEARCH_MAX_HITS {
                    hits.push(format!("（{SEARCH_MAX_HITS} 件で打ち切りました）"));
                    break 'walk;
                }
            }
        }
    }
    if hits.is_empty() {
        return Ok(format!("「{pattern}」は見つかりませんでした"));
    }
    Ok(hits.join("\n"))
}

fn write_file(ws: &Workspace, args: &Value) -> Result<String> {
    let path = ws.resolve(arg_str(args, "path")?)?;
    let content = arg_str(args, "content")?;
    let rel = ws.relative(&path);
    if path.is_dir() {
        return Err(Error::Invalid(format!("{rel} はフォルダです")));
    }
    let existed = path.exists();
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| Error::Invalid(format!("フォルダを作れません: {e}")))?;
    }
    std::fs::write(&path, content).map_err(|e| Error::Invalid(format!("書き込めません: {e}")))?;
    let lines = content.lines().count();
    Ok(if existed { format!("{rel} を書き換えました（{lines} 行）") } else { format!("{rel} を作りました（{lines} 行）") })
}

/// コマンドを動かす。止めた・時間切れのときは子プロセスごと終わらせる
pub async fn run_command(dir: &Path, command: &str, powershell: bool, timeout_secs: u64, cancel: &CancellationToken) -> Result<String> {
    if command.trim().is_empty() {
        return Err(Error::Invalid("command が空です".into()));
    }
    let mut cmd = if powershell {
        let mut c = tokio::process::Command::new("powershell.exe");
        c.args([
            "-NoProfile",
            "-NonInteractive",
            "-ExecutionPolicy",
            "Bypass",
            "-Command",
            &format!("[Console]::OutputEncoding = [System.Text.Encoding]::UTF8; $OutputEncoding = [System.Text.Encoding]::UTF8; {command}"),
        ]);
        c
    } else {
        shell_command(command)
    };
    cmd.current_dir(dir).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped()).kill_on_drop(true);
    #[cfg(windows)]
    {
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    let mut child = cmd.spawn().map_err(|e| Error::Invalid(format!("コマンドを起動できません: {e}")))?;
    let pid = child.id();
    let mut stdout = child.stdout.take().expect("stdout は piped");
    let mut stderr = child.stderr.take().expect("stderr は piped");
    let read_out = async {
        let mut b = Vec::new();
        let _ = stdout.read_to_end(&mut b).await;
        b
    };
    let read_err = async {
        let mut b = Vec::new();
        let _ = stderr.read_to_end(&mut b).await;
        b
    };
    let run = async { tokio::join!(child.wait(), read_out, read_err) };
    let ended = tokio::select! {
        r = run => Some(r),
        _ = tokio::time::sleep(Duration::from_secs(timeout_secs)) => None,
        _ = cancel.cancelled() => {
            kill_tree(pid);
            return Err(Error::Invalid("止めました".into()));
        }
    };
    let Some((status, out, err)) = ended else {
        kill_tree(pid);
        return Err(Error::Invalid(format!("{timeout_secs} 秒たっても終わらないので止めました（対話を待つコマンドや、終わらないサーバーは動かせません）")));
    };
    let code = status.map_err(|e| Error::Invalid(format!("コマンドの終わりを待てません: {e}")))?.code();
    let mut text = decode_output(&out).trim_end().to_string();
    let err = decode_output(&err).trim_end().to_string();
    if !err.is_empty() {
        if !text.is_empty() {
            text.push('\n');
        }
        text.push_str(&err);
    }
    let code = code.map(|c| c.to_string()).unwrap_or_else(|| "なし".into());
    Ok(if text.is_empty() { format!("終了コード {code}（出力なし）") } else { format!("終了コード {code}\n{}", truncate_middle(&text, RESULT_MAX_CHARS - 40)) })
}

/// 子プロセスとその子をまとめて終わらせる
fn kill_tree(pid: Option<u32>) {
    let Some(pid) = pid else { return };
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        let _ = std::process::Command::new("taskkill")
            .args(["/T", "/F", "/PID", &pid.to_string()])
            .creation_flags(CREATE_NO_WINDOW)
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    }
    #[cfg(not(windows))]
    {
        let _ = std::process::Command::new("kill").args(["-9", &pid.to_string()]).status();
    }
}

/// cmd.exe へは引数をそのまま渡す（Rust の引用符の付け方だと、cmd が中の引用符を読み違える）
#[cfg(windows)]
fn shell_command(command: &str) -> tokio::process::Command {
    let mut c = tokio::process::Command::new("cmd.exe");
    c.raw_arg(format!("/D /S /C \"{command}\""));
    c
}

#[cfg(not(windows))]
fn shell_command(command: &str) -> tokio::process::Command {
    let mut c = tokio::process::Command::new("sh");
    c.args(["-c", command]);
    c
}

/// コマンドの出力を文字にする。node や cargo は UTF-8、cmd の組み込みや Windows の道具は CP932 で書く
pub fn decode_output(bytes: &[u8]) -> String {
    match std::str::from_utf8(bytes) {
        Ok(s) => s.to_string(),
        Err(_) if cfg!(windows) => encoding_rs::SHIFT_JIS.decode(bytes).0.into_owned(),
        Err(_) => String::from_utf8_lossy(bytes).into_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_ws(name: &str) -> (std::path::PathBuf, Workspace) {
        let dir = std::env::temp_dir().join(format!("deneb-tools-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("src")).unwrap();
        std::fs::create_dir_all(dir.join("node_modules").join("x")).unwrap();
        std::fs::write(dir.join("src").join("main.rs"), "fn main() {\n    println!(\"こんにちは\");\n}\n").unwrap();
        std::fs::write(dir.join("node_modules").join("x").join("i.js"), "こんにちは").unwrap();
        std::fs::write(dir.join("README.md"), "# 題\r\n本文\r\n").unwrap();
        let ws = Workspace::open(dir.to_str().unwrap()).unwrap();
        (dir, ws)
    }

    async fn exec(ws: &Workspace, tool: &str, args: Value) -> Result<String> {
        execute(ws, tool, &args, &CancellationToken::new()).await
    }

    #[test]
    fn 定義は六つ() {
        let d = definitions();
        let names: Vec<&str> = d.as_array().unwrap().iter().map(|t| t["function"]["name"].as_str().unwrap()).collect();
        assert_eq!(names, [LIST_DIR, READ_FILE, SEARCH, WRITE_FILE, EDIT_FILE, RUN_COMMAND]);
        assert!(needs_approval(WRITE_FILE) && needs_approval(EDIT_FILE) && needs_approval(RUN_COMMAND));
        assert!(!needs_approval(READ_FILE) && !needs_approval(LIST_DIR) && !needs_approval(SEARCH));
    }

    #[tokio::test]
    async fn 一覧と読み取り() {
        let (_d, ws) = temp_ws("read");
        let list = exec(&ws, LIST_DIR, json!({})).await.unwrap();
        assert_eq!(list, "node_modules/\nsrc/\nREADME.md");
        let r = exec(&ws, READ_FILE, json!({"path": "src/main.rs"})).await.unwrap();
        assert!(r.starts_with("    1\tfn main() {\n"), "{r}");
        let r = exec(&ws, READ_FILE, json!({"path": "src/main.rs", "start_line": 2, "end_line": "2"})).await.unwrap();
        assert!(r.contains("    2\t    println!") && !r.contains("    1\t") && r.contains("続きは start_line=3"), "{r}");
        assert!(exec(&ws, READ_FILE, json!({"path": "../x"})).await.is_err());
        assert!(exec(&ws, READ_FILE, json!({"path": "src"})).await.unwrap_err().to_string().contains("フォルダ"));
    }

    #[tokio::test]
    async fn 探すときは決まったフォルダを飛ばす() {
        let (_d, ws) = temp_ws("search");
        let r = exec(&ws, SEARCH, json!({"pattern": "こんにちは"})).await.unwrap();
        assert_eq!(r, "src/main.rs:2: println!(\"こんにちは\");");
        let r = exec(&ws, SEARCH, json!({"pattern": "PRINTLN", "path": "src"})).await.unwrap();
        assert!(r.contains("main.rs:2"), "大文字と小文字は区別しない: {r}");
        assert!(exec(&ws, SEARCH, json!({"pattern": "ないもの"})).await.unwrap().contains("見つかりません"));
    }

    #[tokio::test]
    async fn 書き込みと置き換え() {
        let (dir, ws) = temp_ws("write");
        let r = exec(&ws, WRITE_FILE, json!({"path": "new/a.txt", "content": "1\n2\n"})).await.unwrap();
        assert!(r.contains("作りました"), "{r}");
        assert_eq!(std::fs::read_to_string(dir.join("new").join("a.txt")).unwrap(), "1\n2\n");

        let p = preview(&ws, EDIT_FILE, &json!({"path": "src/main.rs", "old_text": "こんにちは", "new_text": "さようなら"})).unwrap();
        assert!(p.contains("-     println!(\"こんにちは\");") && p.contains("+     println!(\"さようなら\");"), "{p}");
        exec(&ws, EDIT_FILE, json!({"path": "src/main.rs", "old_text": "こんにちは", "new_text": "さようなら"})).await.unwrap();
        assert!(std::fs::read_to_string(dir.join("src").join("main.rs")).unwrap().contains("さようなら"));

        let e = exec(&ws, EDIT_FILE, json!({"path": "src/main.rs", "old_text": "ないもの", "new_text": "x"})).await.unwrap_err();
        assert!(e.to_string().contains("見つかりません"));
        std::fs::write(dir.join("dup.txt"), "a\na\n").unwrap();
        let e = exec(&ws, EDIT_FILE, json!({"path": "dup.txt", "old_text": "a", "new_text": "b"})).await.unwrap_err();
        assert!(e.to_string().contains("2 か所"), "{e}");
        assert!(preview(&ws, WRITE_FILE, &json!({"path": "../out.txt", "content": "x"})).is_err(), "外へは書けない");
    }

    #[tokio::test]
    async fn crlfのファイルもlfの指定で直せる() {
        let (dir, ws) = temp_ws("crlf");
        exec(&ws, EDIT_FILE, json!({"path": "README.md", "old_text": "# 題\n本文", "new_text": "# 題\n直した"})).await.unwrap();
        assert_eq!(std::fs::read_to_string(dir.join("README.md")).unwrap(), "# 題\r\n直した\r\n");
    }

    #[test]
    fn 出力の文字コードを見分ける() {
        assert_eq!(decode_output("日本語".as_bytes()), "日本語");
        #[cfg(windows)]
        assert_eq!(decode_output(&[0x93, 0xfa, 0x96, 0x7b]), "日本", "CP932");
    }

    #[test]
    fn 長い結果は中を省く() {
        let s = "あ".repeat(100);
        let t = truncate_middle(&s, 30);
        assert!(t.starts_with(&"あ".repeat(20)) && t.ends_with(&"あ".repeat(10)) && t.contains("70 文字を省略"), "{t}");
        assert_eq!(truncate_middle("短い", 30), "短い");
    }

    #[cfg(windows)]
    #[tokio::test]
    async fn コマンドを動かす() {
        let (_d, ws) = temp_ws("cmd");
        let r = exec(&ws, RUN_COMMAND, json!({"command": "echo こんにちは && exit /b 3"})).await.unwrap();
        assert!(r.starts_with("終了コード 3") && r.contains("こんにちは"), "{r}");
        let r = exec(&ws, RUN_COMMAND, json!({"command": "type \"src\\main.rs\""})).await.unwrap();
        assert!(r.contains("fn main()"), "作業フォルダで動く・引用符を渡せる: {r}");
        let r = exec(&ws, RUN_COMMAND, json!({"command": "dir /b nothing_here"})).await.unwrap();
        assert!(!r.starts_with("終了コード 0"), "標準エラーと失敗も返す: {r}");
    }

    #[cfg(windows)]
    #[tokio::test]
    async fn 時間切れと停止で終わらせる() {
        let (_d, ws) = temp_ws("timeout");
        let started = std::time::Instant::now();
        let e = run_command(ws.root(), "ping -n 30 127.0.0.1 >nul", false, 1, &CancellationToken::new()).await.unwrap_err();
        assert!(e.to_string().contains("1 秒"), "{e}");
        assert!(started.elapsed() < Duration::from_secs(10));

        let cancel = CancellationToken::new();
        let c2 = cancel.clone();
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(300)).await;
            c2.cancel();
        });
        let e = run_command(ws.root(), "ping -n 30 127.0.0.1 >nul", false, 60, &cancel).await.unwrap_err();
        assert!(e.to_string().contains("止めました"));
    }
}
