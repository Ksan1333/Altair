//! 声の記録から、反応しなかった例を原因別に集計する。
//!
//!   cargo run -p altair-core --example voice_report -- [--logs <フォルダー>] [--threshold-ms <ミリ秒>] [--write <結果文書>] [--days <日数>]
//!
//! `--logs` を渡さなければ `%USERPROFILE%\.ksanhub\Altair\logs`（`KSANHUB_HOME` があればその下）を読む。
//! `--write` を渡すと、結果文書の `<!-- voice-report: 始まり -->` と `<!-- voice-report: 終わり -->` の間を差し替える。
//! 記録はローカルのものだけを読み、外へ送らない。

use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use altair_core::voice::report;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut logs = None;
    let mut slow_ms = 1000_i64;
    let mut write = None;
    let mut days = 7_u64;
    let mut it = std::env::args().skip(1);
    while let Some(a) = it.next() {
        match a.as_str() {
            "--logs" => {
                logs = Some(PathBuf::from(
                    it.next().ok_or("--logs の後にフォルダーを渡してください")?,
                ))
            }
            "--threshold-ms" => {
                slow_ms = it
                    .next()
                    .ok_or("--threshold-ms の後にミリ秒を渡してください")?
                    .parse()?
            }
            "--write" => {
                write = Some(PathBuf::from(
                    it.next().ok_or("--write の後に結果文書を渡してください")?,
                ))
            }
            "--days" => {
                days = it
                    .next()
                    .ok_or("--days の後に日数を渡してください")?
                    .parse()?
            }
            _ => return Err(format!("知らない引数です: {a}").into()),
        }
    }
    let logs = match logs {
        Some(p) => p,
        None => {
            let home = std::env::var_os("USERPROFILE")
                .or_else(|| std::env::var_os("HOME"))
                .ok_or("ホームの場所が分かりません（--logs でフォルダーを渡してください）")?;
            altair_core::home::data_dir(Path::new(&home)).join("logs")
        }
    };
    let cutoff = SystemTime::now().checked_sub(Duration::from_secs(days.saturating_mul(86_400)));
    let mut files = Vec::new();
    if let Ok(rd) = std::fs::read_dir(&logs) {
        for e in rd.flatten() {
            let name = e.file_name().to_string_lossy().into_owned();
            if !(name.starts_with("altair.") && name.ends_with(".log")) {
                continue;
            }
            if let (Some(cut), Ok(m)) = (cutoff, e.metadata())
                && let Ok(t) = m.modified()
                && t < cut
            {
                continue;
            }
            files.push(e.path());
        }
    }
    files.sort();
    let mut lines = Vec::new();
    for p in &files {
        let text = std::fs::read_to_string(p)?;
        lines.extend(text.lines().map(str::to_string));
    }
    let summary = report::summarize(&lines, slow_ms);
    let md = report::markdown(&summary);
    eprintln!(
        "読んだファイル: {} 件・行: {}・記録: {}",
        files.len(),
        summary.lines,
        summary.total
    );
    print!("{md}");
    if let Some(p) = write {
        report::write_section(&p, &md)?;
        eprintln!("書き込みました: {}", p.display());
    }
    Ok(())
}
