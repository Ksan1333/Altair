//! 動作の記録（仕様書 12 章：`<データ>\logs` に日ごとのファイルで書き、7 日で消す。11 章：鍵やトークンらしい文字列は伏せる）。
//! 時刻は UTC（日の切り替わりも UTC。日本の 9 時）。

use std::borrow::Cow;
use std::io::{self, Write};
use std::path::Path;
use std::time::{Duration, SystemTime};
use tracing_subscriber::fmt::MakeWriter;

/// 残す日数
pub const KEEP_DAYS: u64 = 7;
const PREFIX: &str = "altair";
const SUFFIX: &str = "log";
/// 伏せたところに置く印
pub const MASK: &str = "***";

fn is_word_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.')
}

fn is_uuid(w: &str) -> bool {
    let parts: Vec<&str> = w.split('-').collect();
    parts.len() == 5
        && [8, 4, 4, 4, 12]
            .iter()
            .zip(&parts)
            .all(|(n, p)| p.len() == *n && p.bytes().all(|b| b.is_ascii_hexdigit()))
}

fn is_git_sha(w: &str) -> bool {
    w.len() == 40 && w.bytes().all(|b| b.is_ascii_hexdigit())
}

/// 鍵らしい語か：`sk-` で始まる 20 字以上か、文字と数字の両方を含む 32 字以上（UUID と git のコミットの ID は除く）
fn looks_secret(w: &str) -> bool {
    if w.starts_with("sk-") && w.len() >= 20 {
        return true;
    }
    w.len() >= 32
        && w.bytes().any(|b| b.is_ascii_digit())
        && w.bytes().any(|b| b.is_ascii_alphabetic())
        && !is_uuid(w)
        && !is_git_sha(w)
}

/// 鍵やトークンらしい語を `***` にする。語は英数字と `-`・`_`・`.` の続き（それ以外の文字で区切る）
pub fn redact(text: &str) -> Cow<'_, str> {
    let b = text.as_bytes();
    let mut out: Option<String> = None;
    let (mut last, mut i) = (0, 0);
    while i < b.len() {
        if !is_word_byte(b[i]) {
            i += 1;
            continue;
        }
        let start = i;
        while i < b.len() && is_word_byte(b[i]) {
            i += 1;
        }
        // 語は ASCII だけなので、ここで切っても文字の途中にならない
        if looks_secret(&text[start..i]) {
            let o = out.get_or_insert_with(|| String::with_capacity(text.len()));
            o.push_str(&text[last..start]);
            o.push_str(MASK);
            last = i;
        }
    }
    match out {
        None => Cow::Borrowed(text),
        Some(mut o) => {
            o.push_str(&text[last..]);
            Cow::Owned(o)
        }
    }
}

/// 書く前に伏せる。tracing は 1 つの出来事を 1 回の write で書く
pub struct RedactWriter<W>(pub W);

impl<W: Write> Write for RedactWriter<W> {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        let text = String::from_utf8_lossy(buf);
        self.0.write_all(redact(&text).as_bytes())?;
        Ok(buf.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        self.0.flush()
    }
}

/// tracing の書き先を、伏せてから書く形にする
pub struct Redacting<M>(pub M);

impl<'a, M: MakeWriter<'a>> MakeWriter<'a> for Redacting<M> {
    type Writer = RedactWriter<M::Writer>;

    fn make_writer(&'a self) -> Self::Writer {
        RedactWriter(self.0.make_writer())
    }
}

/// 古い記録を消す（起動のたび）。動き続けているあいだは、日が変わるたびに書き手が数で消す
pub fn prune(dir: &Path, now: SystemTime) -> io::Result<usize> {
    let limit = Duration::from_secs(KEEP_DAYS * 24 * 3600);
    let mut removed = 0;
    for entry in std::fs::read_dir(dir)? {
        let entry = entry?;
        let name = entry.file_name();
        let name = name.to_string_lossy();
        if !(name.starts_with(&format!("{PREFIX}.")) && name.ends_with(&format!(".{SUFFIX}"))) {
            continue;
        }
        let modified = entry.metadata()?.modified()?;
        if now.duration_since(modified).is_ok_and(|age| age > limit) {
            std::fs::remove_file(entry.path())?;
            removed += 1;
        }
    }
    Ok(removed)
}

/// 記録を始める（`altair.<日付>.log`）。失敗しても Altair は記録なしで動く
pub fn init(dir: &Path) -> io::Result<()> {
    std::fs::create_dir_all(dir)?;
    let _ = prune(dir, SystemTime::now());
    let appender = tracing_appender::rolling::RollingFileAppender::builder()
        .rotation(tracing_appender::rolling::Rotation::DAILY)
        .filename_prefix(PREFIX)
        .filename_suffix(SUFFIX)
        .max_log_files(KEEP_DAYS as usize + 1)
        .build(dir)
        .map_err(io::Error::other)?;
    tracing_subscriber::fmt()
        .with_writer(Redacting(appender))
        .with_max_level(tracing::Level::INFO)
        .with_ansi(false)
        .with_target(false)
        .try_init()
        .map_err(io::Error::other)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn 鍵らしい語だけを伏せる() {
        let token = "q3Jx9_Lk2-ZpQ8vN0aBcDeFgHiJkLmNoPqRsTuVwXyZ"; // 43 字（端末の鍵の形）
        assert_eq!(
            redact(&format!("端末の鍵 {token} を受けた")),
            "端末の鍵 *** を受けた"
        );
        assert_eq!(
            redact("key=sk-0123456789abcdef0123456789abcdef;"),
            "key=***;"
        );
        assert_eq!(
            redact("Authorization: Bearer sk-live1234567890abcd"),
            "Authorization: Bearer ***"
        );
        // Z.ai の形（ID.秘密）も、まとめて伏せる
        assert_eq!(
            redact("0123456789abcdef0123456789abcdef.AbCdEf0123456789"),
            "***"
        );
        // SHA-256（鍵のハッシュ）も伏せる
        assert_eq!(redact(&"ab12".repeat(16)), "***");
    }

    #[test]
    fn ふつうの語_uuid_コミットの_id_は伏せない() {
        for s in [
            "作業 0193a7c2-1f2e-7abc-8def-0123456789ab を始めた",
            "commit 0123456789abcdef0123456789abcdef01234567 を取り込んだ",
            "内蔵サーバー: http://127.0.0.1:8790/",
            r"C:\Users\someone\.altair-work\sample-app-0193a7c2",
            "tauri_plugin_single_instance_and_a_very_long_identifier",
            "altair.2026-11-30.log",
            "",
        ] {
            assert_eq!(redact(s), s);
        }
    }

    #[test]
    fn 書き手は伏せてから書く() {
        let mut w = RedactWriter(Vec::new());
        let line = "鍵 sk-0123456789abcdef0123456789abcdef を使う\n";
        assert_eq!(w.write(line.as_bytes()).unwrap(), line.len());
        assert_eq!(String::from_utf8(w.0).unwrap(), "鍵 *** を使う\n");
    }

    #[test]
    fn 七日より古い記録だけを消す() {
        let dir = tempfile::tempdir().unwrap();
        let old = dir.path().join("altair.2026-11-01.log");
        let new = dir.path().join("altair.2026-11-29.log");
        let other = dir.path().join("memo.txt");
        for p in [&old, &new, &other] {
            std::fs::write(p, "x").unwrap();
        }
        let now = SystemTime::now() + Duration::from_secs(8 * 24 * 3600);
        std::fs::File::options()
            .write(true)
            .open(&new)
            .unwrap()
            .set_modified(now - Duration::from_secs(3600))
            .unwrap();
        assert_eq!(prune(dir.path(), now).unwrap(), 1);
        assert!(!old.exists());
        assert!(new.exists());
        assert!(other.exists(), "記録でないファイルは触らない");
    }
}
