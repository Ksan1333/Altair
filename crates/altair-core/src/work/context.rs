//! 先回りのコンテキスト収集（仕様書 7 章。2026-12-02 の改良）。
//!
//! 命令を受けたら、計画を書く前に「作業の前提」を Altair が自動で集める。集めるのは、リポジトリの様子・
//! 頼みに出てくるパス・関係する文書・同じリポジトリで前に詰まった所だけ。中身はモデルに渡す文にする。
//! 足りない仕様は、この前提とリポジトリの AGENTS.md から安全な仮定を置かせる（勝手に決めすぎない）。

use crate::db::Repo;
use crate::server::AppState;
use std::path::Path;

/// 渡す文の上限（文字）。計画の文が長くなりすぎないように
const MAX: usize = 6_000;
/// 前の作業から写す結果の長さ
const LESSON_MAX: usize = 300;
/// 前の確認の出力から写す長さ
const TAIL_MAX: usize = 500;

/// リポジトリの一番上と、よくあるフォルダーの中を短く並べる
fn top_level(dir: &Path) -> Vec<String> {
    let mut names: Vec<String> = Vec::new();
    let Ok(entries) = std::fs::read_dir(dir) else { return names };
    for e in entries.flatten() {
        let name = e.file_name().to_string_lossy().to_string();
        if name.starts_with('.') || matches!(name.as_str(), "node_modules" | "target" | "dist" | "build") {
            continue;
        }
        let mark = if e.path().is_dir() { "/" } else { "" };
        names.push(format!("{name}{mark}"));
        if names.len() >= 16 {
            break;
        }
    }
    names.sort();
    names
}

/// 過去の同じリポジトリの作業から、詰まった所（失敗・止めて聞いた理由）を新しい順に拾う
fn lessons(app: &AppState, repo: &Repo) -> Vec<String> {
    let mut out = Vec::new();
    let Ok(tasks) = app.store.tasks(Some("altair"), None) else { return out };
    for t in tasks.into_iter().filter(|t| t.repo_id.as_deref() == Some(repo.id.as_str()) && matches!(t.status.as_str(), "failed" | "stuck" | "interrupted")) {
        let mut line = format!("- 「{}」{}", t.title.chars().take(60).collect::<String>(), if t.result.trim().is_empty() { String::new() } else { format!("：{}", t.result.trim().chars().take(LESSON_MAX).collect::<String>()) });
        // 確認に落ちた出力の終わりがあれば、原因の手がかりとして添える
        if let Ok(events) = app.store.task_events(&t.id)
            && let Some(tail) = events.iter().rev().find(|(_, k, _)| k == "check").and_then(|(_, _, b)| b["tail"].as_str()).filter(|s| !s.trim().is_empty())
        {
            line.push_str(&format!("\n  最後の確認の出力：{}", tail.trim().chars().rev().take(TAIL_MAX).collect::<Vec<_>>().into_iter().rev().collect::<String>().replace('\n', " / ")));
        }
        out.push(line);
        if out.len() >= 3 {
            break;
        }
    }
    out
}

/// 先回りの下調べを、モデルに渡す文にする。集められないものは黙って省く（止まらない）
pub fn gather(app: &AppState, repo: &Repo, goal: &str) -> String {
    let dir = Path::new(&repo.path);
    let mut out = String::from("## 先回りの下調べ（Altair が自動で集めた前提。推測で足りない所は、この前提と AGENTS.md から安全な仮定を置く）\n");
    out.push_str(&format!("- リポジトリ：{}（既定のブランチ {}、送り先 {}）\n", repo.name, repo.default_branch, repo.destination));
    if !repo.check_command.trim().is_empty() {
        out.push_str(&format!("- 確認のコマンド：`{}`\n", repo.check_command.trim()));
    }
    let docs: Vec<&str> = ["AGENTS.md", "CLAUDE.md", "README.md", "docs/APP_SPECIFICATION.md"].into_iter().filter(|p| dir.join(p).is_file()).collect();
    if !docs.is_empty() {
        out.push_str(&format!("- ある文書：{}\n", docs.join("・")));
    }
    let top = top_level(dir);
    if !top.is_empty() {
        out.push_str(&format!("- 一番上のファイル・フォルダー：{}\n", top.join(" ")));
    }
    // 頼みに出てくるパスが実在するかを先に見る（違う場所を探し回らないように）
    let paths = super::paths_in(goal);
    if !paths.is_empty() {
        let checked: Vec<String> = paths.iter().take(8).map(|p| if dir.join(p).exists() { format!("{p}（ある）") } else { format!("{p}（見つからない）") }).collect();
        out.push_str(&format!("- 頼みに出てくるパス：{}\n", checked.join("、")));
    }
    let past = lessons(app, repo);
    if !past.is_empty() {
        out.push_str("\n### 同じリポジトリで前に詰まった所（同じ失敗を繰り返さない）\n");
        out.push_str(&past.join("\n"));
        out.push('\n');
    }
    if out.chars().count() > MAX {
        out = out.chars().take(MAX).collect();
        out.push_str("\n…（長いので切った）\n");
    }
    out
}

/// 計画の頼みに、先回りの下調べを添える。空ならそのまま
pub fn with_context(request: String, context: &str) -> String {
    if context.trim().is_empty() {
        return request;
    }
    format!("{request}\n\n{context}")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::{Repo, Store, Task};
    use crate::settings::Settings;

    fn repo(path: &Path) -> Repo {
        Repo {
            id: "r1".into(),
            name: "sample".into(),
            path: path.to_string_lossy().into_owned(),
            default_branch: "main".into(),
            check_command: "npm run check".into(),
            allow_commands: Vec::new(),
            push_mode: "auto".into(),
            destination: "open".into(),
            show_diff: true,
            needs_release: false,
            server_paths: Vec::new(),
            created_ms: 0,
            updated_ms: 0,
        }
    }

    fn state() -> crate::server::Shared {
        AppState::new(Store::open_in_memory().unwrap(), Settings::default(), None, None)
    }

    #[test]
    fn リポジトリの様子とパスの有無を集める() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("AGENTS.md"), "決まり").unwrap();
        std::fs::write(dir.path().join("README.md"), "説明").unwrap();
        std::fs::create_dir(dir.path().join("src")).unwrap();
        std::fs::create_dir(dir.path().join("node_modules")).unwrap();
        let st = state();
        let c = gather(&st, &repo(dir.path()), "src/app.ts の表示を直す。missing/x.ts も見る");
        assert!(c.contains("先回りの下調べ"));
        assert!(c.contains("`npm run check`"));
        assert!(c.contains("AGENTS.md・README.md"));
        assert!(c.contains("src/"));
        assert!(!c.contains("node_modules"));
        assert!(c.contains("src/app.ts（ある）") || c.contains("src/app.ts（見つからない）"));
        assert!(c.contains("missing/x.ts（見つからない）"));
    }

    #[test]
    fn 同じリポジトリで前に詰まった所を新しい順に三つまで写す() {
        let dir = tempfile::tempdir().unwrap();
        let st = state();
        let stored = st.store.add_repo(&repo(dir.path())).unwrap();
        for i in 0..4 {
            let t = st
                .store
                .insert_task(&Task {
                    title: format!("失敗 {i}"),
                    assignee: "altair".into(),
                    repo_id: Some(stored.id.clone()),
                    status: "failed".into(),
                    result: format!("理由 {i}"),
                    ..Default::default()
                })
                .unwrap();
            st.store.add_task_event(&t.id, "check", &serde_json::json!({ "tail": format!("出力 {i}") })).unwrap();
        }
        let other_dir = tempfile::tempdir().unwrap();
        let other = st.store.add_repo(&Repo { name: "other".into(), ..repo(other_dir.path()) }).unwrap();
        st.store
            .insert_task(&Task { title: "別のリポジトリ".into(), assignee: "altair".into(), repo_id: Some(other.id), status: "failed".into(), result: "出さない".into(), ..Default::default() })
            .unwrap();
        let c = gather(&st, &stored, "直す");
        assert!(c.contains("同じリポジトリで前に詰まった所"));
        assert_eq!(c.matches("最後の確認の出力").count(), 3);
        assert!(!c.contains("別のリポジトリ"));
    }

    #[test]
    fn 空の下調べは添えない() {
        assert_eq!(with_context("頼み".into(), "  "), "頼み");
        assert_eq!(with_context("頼み".into(), "前提"), "頼み\n\n前提");
    }
}
