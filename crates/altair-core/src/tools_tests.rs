//! 会話の道具の試験（2026-12-04）。外へ出さない会話・能力・設定の「使わない」・確認・記録。

use crate::chat::Event;
use crate::db::{Repo, Store};
use crate::server::{AppState, Shared};
use crate::settings::Settings;
use crate::tools::{self, MEMORY_ADD, TASKS};
use tokio::sync::mpsc;

fn env() -> (Shared, String) {
    let st = AppState::new(
        Store::open_in_memory().unwrap(),
        Settings::default(),
        None,
        Some("owner".into()),
    );
    let conv = st.store.add_conversation("試し", "pc").unwrap();
    (st, conv.id)
}

fn names(st: &Shared, id: &str, research: bool, model: &str, key: bool) -> Vec<String> {
    tools::specs(st, id, research, model, key)
        .iter()
        .filter_map(|s| s["function"]["name"].as_str().map(str::to_string))
        .collect()
}

#[test]
fn 一覧の名前は重ならない() {
    let mut seen = std::collections::BTreeSet::new();
    for d in tools::catalog() {
        assert!(seen.insert(d.name), "重なり: {}", d.name);
        assert!(!d.spec.is_null(), "仕様がない: {}", d.name);
        assert!(!d.summary.is_empty(), "説明がない: {}", d.name);
    }
}

#[test]
fn 使わない道具は渡さない() {
    let (st, id) = env();
    st.update_settings(|s| s.tools.disabled.push(crate::search::TOOL.into()))
        .unwrap();
    let got = names(&st, &id, false, "deepseek/deepseek-flash", true);
    assert!(!got.iter().any(|n| n == crate::search::TOOL), "{got:?}");
    assert!(got.iter().any(|n| n == TASKS), "{got:?}");
}

#[test]
fn 鍵がなければ検索は渡さない() {
    let (st, id) = env();
    let got = names(&st, &id, false, "deepseek/deepseek-flash", false);
    assert!(!got.iter().any(|n| n == crate::search::TOOL), "{got:?}");
    let with_key = names(&st, &id, false, "deepseek/deepseek-flash", true);
    assert!(
        with_key.iter().any(|n| n == crate::search::TOOL),
        "{with_key:?}"
    );
}

#[test]
fn 外へ出さない会話では外へ出る道具を渡さない() {
    let (st, id) = env();
    let dir = tempfile::tempdir().unwrap();
    let repo = st
        .store
        .add_repo(&Repo {
            id: String::new(),
            name: "r".into(),
            path: dir.path().to_str().unwrap().into(),
            default_branch: "main".into(),
            check_command: String::new(),
            allow_commands: Vec::new(),
            push_mode: "auto".into(),
            destination: "local".into(),
            show_diff: false,
            needs_release: false,
            server_paths: Vec::new(),
            created_ms: 0,
            updated_ms: 0,
        })
        .unwrap();
    st.store
        .conn()
        .execute(
            "UPDATE conversations SET repo_id = ?1 WHERE id = ?2",
            [&repo.id, &id],
        )
        .unwrap();
    let got = names(&st, &id, false, "deepseek/deepseek-flash", true);
    assert!(!got.iter().any(|n| n == TASKS), "{got:?}");
    // 作業の道具（外へ出ない）は残る
    assert!(
        got.iter().any(|n| n == crate::work::assist::LIST),
        "{got:?}"
    );
}

#[tokio::test]
async fn 確認に答えるまで実行しない() {
    let (st, id) = env();
    let (tx, mut rx) = mpsc::channel(8);
    let app = st.clone();
    let conv = id.clone();
    let job = tokio::spawn(async move {
        tools::run(
            &app,
            MEMORY_ADD,
            r#"{"text":"朝は紅茶を飲む"}"#,
            false,
            &conv,
            &tx,
        )
        .await
    });
    let confirm_id = match rx.recv().await.unwrap() {
        Event::Confirm { id, tool, .. } => {
            assert_eq!(tool, MEMORY_ADD);
            assert!(st.store.memories().unwrap().is_empty());
            id
        }
        other => panic!("確認が来ない: {other:?}"),
    };
    assert!(st.answer_confirm(&confirm_id, true));
    let out = job.await.unwrap().unwrap();
    assert!(out.contains("\"saved\":true"), "{out}");
    assert_eq!(st.store.memories().unwrap().len(), 1);
}

#[tokio::test]
async fn 断ったら実行しない() {
    let (st, id) = env();
    let (tx, mut rx) = mpsc::channel(8);
    let app = st.clone();
    let conv = id.clone();
    let job = tokio::spawn(async move {
        tools::run(
            &app,
            MEMORY_ADD,
            r#"{"text":"朝は紅茶を飲む"}"#,
            false,
            &conv,
            &tx,
        )
        .await
    });
    let confirm_id = match rx.recv().await.unwrap() {
        Event::Confirm { id, .. } => id,
        other => panic!("確認が来ない: {other:?}"),
    };
    assert!(st.answer_confirm(&confirm_id, false));
    let out = job.await.unwrap().unwrap();
    assert!(out.contains("\"cancelled\":true"), "{out}");
    assert!(st.store.memories().unwrap().is_empty());
}

#[tokio::test]
async fn 使った道具を記録する() {
    let (st, id) = env();
    let (tx, _rx) = mpsc::channel(8);
    let out = tools::run(&st, TASKS, "{}", false, &id, &tx)
        .await
        .unwrap();
    assert!(out.contains("\"tasks\""), "{out}");
    let events = st.store.tool_events(10).unwrap();
    assert_eq!(events.len(), 1);
    assert_eq!(events[0].name, TASKS);
    assert_eq!(events[0].conversation_id, id);
    assert!(events[0].ok);
}
