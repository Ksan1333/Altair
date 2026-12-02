//! 先回りして集める文脈（2026-12-02 の Issue #1）。命令を受けてすぐ手を動かすのではなく、
//! 関連しそうなファイル・リポジトリの様子・環境の前提を先に調べ、計画と実行の入口に添える。
//!
//! 集めるのは **ファイルの名前と、git の様子（短いもの）だけ**。中身はエージェントが必要なときに read で開く。
//! 送る量を増やしすぎないため、見つけたファイルは 20 個まで、git の記録は 5 行までにする。
//! 足りない仕様は「安全な側（既存の設計に沿う・外に影響しない）」で仮定し、計画に「仮定：」として書かせる。

use crate::db::{Repo, Task};
use crate::git::Wt;
use std::path::Path;

/// 関連ファイルの数と、調べるファイルの数（大きいリポジトリでも待たせない）
const MAX_RELATED: usize = 20;
const MAX_SCAN: usize = 2_000;
/// 読むファイルの大きさ（これを超えるものは名前だけでは探さない）
const MAX_BYTES: u64 = 512 * 1024;
/// 探さないフォルダー
const SKIP_DIRS: &[&str] = &[".git", "node_modules", "target", "dist", "build", ".next", ".nuxt", ".venv", "venv", "vendor", "coverage", "tmp", ".cache", ".ksanhub"];

/// 頼みから、ファイルを探す言葉を取り出す（パスと、3 文字以上の英数字・2 文字以上の日本語）
pub fn keywords(text: &str) -> Vec<String> {
    const STOP: &[&str] = &[
        "the", "and", "for", "with", "from", "this", "that", "into", "code", "file", "files",
        "これ", "それ", "ため", "よう", "する", "した", "ある", "いる", "から", "まで", "こと", "もの",
        "今回", "作業", "対応", "実装", "修正", "追加", "機能", "画面", "場合", "ください",
    ];
    fn push(out: &mut Vec<String>, w: &str) {
        let w = w.trim_matches(|c| c == '.' || c == '/' || c == '_' || c == '-');
        if w.is_empty() {
            return;
        }
        let jp = !w.is_ascii();
        if w.chars().count() < if jp { 2 } else { 3 } {
            return;
        }
        let lower = w.to_lowercase();
        if STOP.contains(&lower.as_str()) || out.iter().any(|o| o.eq_ignore_ascii_case(w)) {
            return;
        }
        out.push(w.to_string());
        // パスは、最後の名前だけでも探す（`web/src/lib/chat.ts` → `chat.ts`）
        if w.contains('/')
            && let Some(name) = w.rsplit('/').next()
            && name.chars().count() >= 3
            && !out.iter().any(|o| o == name)
        {
            out.push(name.to_string());
        }
    }
    let mut out: Vec<String> = Vec::new();
    for raw in text.split(|c: char| !(c.is_alphanumeric() || "/._-@".contains(c))) {
        push(&mut out, raw);
        // 日本語は助詞で区切って、短い言葉でもファイルを探せるようにする（「の会話の題名を直して」→ 会話・題名）
        if !raw.is_ascii() && raw.chars().count() > 4 {
            for part in raw.split(['の', 'を', 'は', 'が', 'に', 'で', 'と', 'へ', 'や', 'か', 'も']) {
                push(&mut out, part);
                if out.len() >= 16 {
                    break;
                }
            }
        }
        if out.len() >= 16 {
            break;
        }
    }
    out
}

fn skip_dir(name: &str) -> bool {
    SKIP_DIRS.iter().any(|d| name.eq_ignore_ascii_case(d))
}

fn walk(dir: &Path, root: &Path, terms: &[String], out: &mut Vec<(usize, String)>, scanned: &mut usize, depth: usize) {
    if depth > 10 || *scanned >= MAX_SCAN {
        return;
    }
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    for entry in entries.flatten() {
        if *scanned >= MAX_SCAN {
            return;
        }
        let path = entry.path();
        let name = entry.file_name().to_string_lossy().into_owned();
        let Ok(kind) = entry.file_type() else { continue };
        if kind.is_dir() {
            if !skip_dir(&name) {
                walk(&path, root, terms, out, scanned, depth + 1);
            }
            continue;
        }
        if !kind.is_file() {
            continue;
        }
        *scanned += 1;
        let Ok(meta) = entry.metadata() else { continue };
        if meta.len() > MAX_BYTES {
            continue;
        }
        let Ok(bytes) = std::fs::read(&path) else { continue };
        if bytes.iter().take(4096).any(|b| *b == 0) {
            continue;
        }
        let text = String::from_utf8_lossy(&bytes);
        let mut score = 0usize;
        for t in terms {
            let hits = text.to_lowercase().matches(&t.to_lowercase()).count();
            score += hits.min(5);
            if hits > 0 && name.to_lowercase().contains(&t.to_lowercase()) {
                score += 5;
            }
        }
        if score > 0
            && let Ok(rel) = path.strip_prefix(root)
        {
            out.push((score, rel.to_string_lossy().replace('\\', "/")));
        }
    }
}

/// 頼みの言葉に合うファイルを、点の高い順に返す（中身は返さない）
pub fn related_files(root: &Path, terms: &[String], limit: usize) -> Vec<String> {
    if terms.is_empty() {
        return Vec::new();
    }
    let mut found = Vec::new();
    let mut scanned = 0usize;
    walk(root, root, terms, &mut found, &mut scanned, 0);
    found.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
    found.into_iter().map(|(_, p)| p).take(limit).collect()
}

/// 計画・実行の入口に添える文脈。git を動かせないときは、その部分だけ省く
pub fn block(repo: &Repo, task: &Task, wt: &Wt) -> String {
    let terms = keywords(&format!("{} {}", task.title, task.goal));
    let related = related_files(Path::new(&repo.path), &terms, MAX_RELATED);
    let status = crate::git::run_wt(wt, &["status", "--short"]).unwrap_or_default();
    let log = crate::git::run_wt(wt, &["log", "--oneline", "-5"]).unwrap_or_default();
    let cut = |s: &str, n: usize| s.trim().chars().take(n).collect::<String>();
    let mut out = String::from("# 先回りして集めた文脈（作業に入る前に読むこと）\n\n## 環境\n");
    out.push_str(&format!(
        "- リポジトリ：{}（既定のブランチ {}・確認のコマンド `{}`・送り先 {}）\n",
        repo.name,
        repo.default_branch,
        repo.check_command.trim(),
        repo.destination
    ));
    out.push_str(&format!("- 作業のブランチ：{}\n", task.branch.as_deref().unwrap_or("（まだありません）")));
    if !status.trim().is_empty() {
        out.push_str(&format!("- 手を入れる前の git status：\n```\n{}\n```\n", cut(&status, 2000)));
    }
    if !log.trim().is_empty() {
        out.push_str(&format!("- 最近の commit：\n```\n{}\n```\n", cut(&log, 1500)));
    }
    if related.is_empty() {
        out.push_str("\n## 関係しそうなファイル\n- 頼みの言葉からは見つかりませんでした。AGENTS.md・README と、変える場所の近くを read・grep で確かめてください。\n");
    } else {
        out.push_str("\n## 関係しそうなファイル（点の高い順。中身は必要なら read で開く）\n");
        for p in &related {
            out.push_str(&format!("- `{p}`\n"));
        }
    }
    out.push_str(
        "\n## 足りない仕様の補い方\n\
         - 決まっていないことは、既存の設計・AGENTS.md・このリポジトリの書き方に沿う側で仮定します。外のサービス・お金・権限・\
         公開の設定を増やす仮定はしません。\n\
         - 仮定したことは、計画に「仮定：」として 1 行で書き、承認のときに持ち主が直せるようにします。\n\
         - 危ない仮定しかできないとき（秘密情報が要る・取り返しがつかない）は、決めずに「気になること」に質問として書きます。\n",
    );
    out
}

/// 関連ファイルの名前だけを、短い 1 行にする（記録に残す用）
pub fn summary(repo: &Repo, task: &Task) -> String {
    let terms = keywords(&format!("{} {}", task.title, task.goal));
    related_files(Path::new(&repo.path), &terms, 5).join(", ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn 頼みから探す言葉を取り出す_路径と日本語() {
        let k = keywords("web/src/lib/chat.ts の会話の題名を直して。the file を読み、README.md も見る");
        assert!(k.iter().any(|w| w == "web/src/lib/chat.ts"));
        assert!(k.iter().any(|w| w == "chat.ts"));
        assert!(k.iter().any(|w| w == "会話"));
        assert!(!k.iter().any(|w| w == "the"));
    }

    #[test]
    fn 頼みに合うファイルを点の高い順に返し_中身は返さない() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        std::fs::create_dir_all(root.join("src")).unwrap();
        std::fs::create_dir_all(root.join("node_modules/x")).unwrap();
        std::fs::write(root.join("src/chat.ts"), "会話 会話 会話\n").unwrap();
        std::fs::write(root.join("src/other.ts"), "会話\n").unwrap();
        std::fs::write(root.join("node_modules/x/chat.ts"), "会話 会話 会話\n").unwrap();
        std::fs::write(root.join("README.md"), "説明\n").unwrap();
        let got = related_files(root, &["会話".into()], 10);
        assert_eq!(got, vec!["src/chat.ts", "src/other.ts"]);
        assert!(!got.iter().any(|p| p.contains("node_modules")));
    }

    #[test]
    fn 言葉がなければ何も返さない() {
        let dir = tempfile::tempdir().unwrap();
        assert!(related_files(dir.path(), &[], 10).is_empty());
    }
}
