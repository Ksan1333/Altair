//! 頼む前に、Altair が先回りして文脈を集める（Issue #3）。
//!
//! モデルが計画を書く前に「リポジトリの今の様子」と「関係しそうなファイル」を 1 つの文にまとめ、
//! system に添える。git とファイルを読むだけで、変更はしない。集める量には上限を置き、
//! 鍵らしいファイル・バイナリ・巨大なファイルは読まない。送り先が「ローカルだけ」でも、この文は
//! そのローカルのモデルにだけ渡る（Altair は外へ送らない）。

use crate::db::Repo;
use crate::git::{self, Wt};
use std::collections::HashSet;

/// 文脈として読むファイルの数と、1 つ・全体の文字数の上限
const FILES_MAX: usize = 10;
const FILE_CHARS: usize = 1600;
const TOTAL_CHARS: usize = 12_000;

/// 先回りして集めた文脈
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Context {
    pub text: String,
    /// 読んだファイル（記録に残す。中身は残さない）
    pub files: Vec<String>,
}

/// リポジトリの様子（git）と、頼みに関係しそうなファイルを集める
pub fn collect(repo: &Repo, wt: &Wt, goal: &str) -> Context {
    let log = git::run_wt(wt, &["log", "--oneline", "--decorate", "-8"]).unwrap_or_default();
    let status = git::run_wt(wt, &["status", "--short"]).unwrap_or_default();
    let files = git::run_wt(wt, &["ls-files"]).unwrap_or_default();
    let tracked: Vec<String> = files
        .lines()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .collect();
    let picked = pick_files(&tracked, goal, FILES_MAX);
    let mut text = String::from(
        "先回りして集めた文脈（Altair が git とファイルから読んだもの。まだ変更していません）\n",
    );
    text.push_str(&format!(
        "- リポジトリ：{}\n- 既定のブランチ：{}\n",
        repo.name, repo.default_branch
    ));
    if !repo.check_command.trim().is_empty() {
        text.push_str(&format!(
            "- 確認のコマンド：`{}`\n",
            repo.check_command.trim()
        ));
    }
    let cut = |s: &str, n: usize| -> String { s.trim().chars().take(n).collect() };
    text.push_str(&format!(
        "\n## 最近の commit\n\n```\n{}\n```\n",
        cut(&log, 2000)
    ));
    if !status.trim().is_empty() {
        text.push_str(&format!(
            "\n## git status\n\n```\n{}\n```\n",
            cut(&status, 2000)
        ));
    }
    if picked.is_empty() {
        text.push_str("\n（頼みに関係しそうなファイルは見つかりませんでした）\n");
        return Context {
            text,
            files: Vec::new(),
        };
    }
    text.push_str("\n## 関係しそうなファイル\n\n");
    let mut used = 0usize;
    let mut read = Vec::new();
    for rel in picked {
        if used >= TOTAL_CHARS {
            break;
        }
        let Ok(bytes) = std::fs::read(wt.dir.join(&rel)) else {
            continue;
        };
        if bytes.iter().take(2048).any(|b| *b == 0) {
            continue;
        }
        let Ok(content) = String::from_utf8(bytes) else {
            continue;
        };
        if looks_secret(&content) {
            continue;
        }
        let room = FILE_CHARS.min(TOTAL_CHARS - used);
        let body: String = content.chars().take(room).collect();
        used += body.chars().count();
        text.push_str(&format!(
            "### `{rel}`\n\n```{}\n{}\n```\n\n",
            lang(&rel),
            body.trim_end()
        ));
        read.push(rel);
    }
    Context { text, files: read }
}

/// 頼みの言葉とパスから、読む価値のありそうなファイルを選ぶ
pub fn pick_files(files: &[String], goal: &str, max: usize) -> Vec<String> {
    let lower = goal.to_lowercase();
    let words: Vec<String> = lower
        .split(|c: char| !(c.is_ascii_alphanumeric() || c == '_' || c == '-'))
        .filter(|w| w.chars().count() >= 2)
        .map(str::to_string)
        .collect();
    let mentioned: HashSet<String> = super::paths_in(goal).into_iter().collect();
    let mut scored: Vec<(i32, String)> = files
        .iter()
        .filter(|p| !skip(p))
        .map(|p| {
            let pl = p.to_lowercase();
            let name = pl.rsplit('/').next().unwrap_or(&pl);
            let mut score = 0;
            if mentioned.contains(p) {
                score += 100;
            }
            for w in &words {
                if pl.contains(w) {
                    score += 10;
                }
                if name.contains(w) {
                    score += 5;
                }
            }
            if score > 0 {
                if [
                    "agents.md",
                    "claude.md",
                    "readme.md",
                    "cargo.toml",
                    "package.json",
                ]
                .contains(&name)
                {
                    score += 20;
                }
                if pl.contains("app_specification") || pl.contains("/docs/") {
                    score += 5;
                }
                if is_source(&pl) {
                    score += 3;
                }
            }
            (score, p.clone())
        })
        .filter(|(score, _)| *score > 0)
        .collect();
    // 点が同じならパスの短いもの（radme・設定）を先に
    scored.sort_by(|a, b| {
        b.0.cmp(&a.0)
            .then_with(|| a.1.len().cmp(&b.1.len()))
            .then_with(|| a.1.cmp(&b.1))
    });
    scored.into_iter().take(max).map(|(_, p)| p).collect()
}

fn skip(path: &str) -> bool {
    let p = path.to_lowercase();
    let name = p.rsplit('/').next().unwrap_or(&p);
    if name.starts_with(".env")
        || name == ".env"
        || name.ends_with(".pem")
        || name.ends_with(".key")
        || name.ends_with(".p12")
        || name.ends_with(".pfx")
    {
        return true;
    }
    if [
        "id_rsa",
        "id_ed25519",
        "credentials",
        "secrets",
        ".npmrc",
        ".netrc",
    ]
    .contains(&name)
    {
        return true;
    }
    const DENY: [&str; 14] = [
        ".png", ".jpg", ".jpeg", ".gif", ".webp", ".pdf", ".zip", ".gz", ".tar", ".exe", ".dll",
        ".woff", ".woff2", ".lock",
    ];
    DENY.iter().any(|e| p.ends_with(e))
}

fn is_source(p: &str) -> bool {
    const EXT: [&str; 18] = [
        ".rs", ".ts", ".tsx", ".js", ".jsx", ".mjs", ".cjs", ".css", ".html", ".md", ".json",
        ".toml", ".yaml", ".yml", ".sql", ".sh", ".py", ".go",
    ];
    EXT.iter().any(|e| p.ends_with(e))
}

fn looks_secret(text: &str) -> bool {
    let head: String = text.chars().take(4096).collect();
    let lower = head.to_lowercase();
    lower.contains("-----begin") && lower.contains("private key")
        || lower.contains("aws_secret_access_key")
}

fn lang(path: &str) -> &'static str {
    let p = path.to_lowercase();
    if p.ends_with(".rs") {
        "rust"
    } else if p.ends_with(".ts") || p.ends_with(".tsx") {
        "ts"
    } else if p.ends_with(".js") || p.ends_with(".jsx") || p.ends_with(".mjs") {
        "js"
    } else if p.ends_with(".json") {
        "json"
    } else if p.ends_with(".toml") {
        "toml"
    } else if p.ends_with(".md") {
        "md"
    } else if p.ends_with(".css") {
        "css"
    } else if p.ends_with(".html") {
        "html"
    } else if p.ends_with(".py") {
        "python"
    } else if p.ends_with(".go") {
        "go"
    } else if p.ends_with(".yaml") || p.ends_with(".yml") {
        "yaml"
    } else {
        ""
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn 頼みの言葉とパスに合うファイルを選ぶ() {
        let files = vec![
            "src/relay/mod.rs".to_string(),
            "src/chat.rs".to_string(),
            "README.md".to_string(),
            "docs/APP_SPECIFICATION.md".to_string(),
            ".env".to_string(),
            "logo.png".to_string(),
            "web/src/App.tsx".to_string(),
        ];
        let got = pick_files(&files, "src/relay/mod.rs の 429 を直す", 4);
        assert_eq!(got[0], "src/relay/mod.rs");
        assert!(!got.contains(&".env".to_string()) && !got.contains(&"logo.png".to_string()));
        assert!(
            pick_files(&files, "今日の天気", 2).is_empty(),
            "合う言葉がなければ読まない"
        );
    }

    #[test]
    fn 鍵らしいファイルとバイナリは読まない() {
        assert!(skip("config/.env.local"));
        assert!(skip("certs/server.key"));
        assert!(skip("assets/logo.png"));
        assert!(!skip("src/main.rs"));
        assert!(looks_secret("-----BEGIN RSA PRIVATE KEY-----\nabc"));
        assert!(!looks_secret("fn main() {}"));
    }
}
