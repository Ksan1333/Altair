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
    tools::specs(st, id, research, model, key, None)
        .iter()
        .filter_map(|s| s["function"]["name"].as_str().map(str::to_string))
        .collect()
}

#[test]
fn キットを決めると基本とそのキットだけを渡し_ほかは_use_kit_で足せる() {
    let (st, id) = env();
    let got: Vec<String> = tools::specs(&st, &id, false, "deepseek/deepseek-flash", true, Some(&["kurashi"]))
        .iter()
        .filter_map(|s| s["function"]["name"].as_str().map(str::to_string))
        .collect();
    assert!(got.iter().any(|n| n == "kurashi_update"), "{got:?}");
    assert!(got.iter().any(|n| n == "memory_add"), "{got:?}");
    assert!(!got.iter().any(|n| n == "pc_script" || n == "basho_add"), "{got:?}");
    assert_eq!(got.last().map(String::as_str), Some(crate::toolkit::USE_KIT));
    let all = names(&st, &id, false, "deepseek/deepseek-flash", true);
    assert!(all.len() > got.len());
    let basho = tools::kit_specs(&st, &id, "deepseek/deepseek-flash", true, "basho");
    assert!(basho.iter().all(|s| s["function"]["name"].as_str().unwrap().starts_with("basho_")) && !basho.is_empty());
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
    let out = tools::run(&st, TASKS, "{}", false, &id, &tx).await.unwrap();
    assert!(out.contains("\"tasks\""), "{out}");
    let events = st.store.tool_events(10).unwrap();
    assert_eq!(events.len(), 1);
    assert_eq!(events[0].name, TASKS);
    assert_eq!(events[0].conversation_id, id);
    assert!(events[0].ok);
}

#[tokio::test]
async fn ask_は答えを待って返す() {
    let (st, id) = env();
    let (tx, mut rx) = mpsc::channel(8);
    let app = st.clone();
    let conv = id.clone();
    let job = tokio::spawn(async move {
        tools::run(
            &app,
            tools::ASK,
            r#"{"question":"どちらの画面ですか","options":["作業の一覧","会話の一覧"]}"#,
            false,
            &conv,
            &tx,
        )
        .await
    });
    let ask_id = match rx.recv().await.unwrap() {
        Event::Ask { id, options, .. } => {
            assert_eq!(options, vec!["作業の一覧", "会話の一覧"]);
            id
        }
        other => panic!("問いが来ない: {other:?}"),
    };
    assert!(st.choice_open(&ask_id));
    assert!(st.answer_choice(&ask_id, "会話の一覧"));
    let out = job.await.unwrap().unwrap();
    assert!(out.contains("会話の一覧"), "{out}");
    assert!(!st.choice_open(&ask_id));
}

#[test]
fn ask_の引数を確かめる() {
    assert!(tools::parse_ask(r#"{"question":"","options":["a","b"]}"#).is_err());
    assert!(tools::parse_ask(r#"{"question":"q","options":["a"]}"#).is_err());
    // 重なりは 1 つにする（1 つになれば断る）
    assert!(tools::parse_ask(r#"{"question":"q","options":["a","a"]}"#).is_err());
    assert!(tools::parse_ask(r#"{"question":"q","options":["a","b","c","d","e"]}"#).is_err());
    let (q, o) = tools::parse_ask(r#"{"question":" q ","options":["a"," b "]}"#).unwrap();
    assert_eq!(q, "q");
    assert_eq!(o, vec!["a", "b"]);
}

type Bodies = std::sync::Arc<std::sync::Mutex<Vec<serde_json::Value>>>;

/// 偽のモデル：1 回目は ask を呼び、道具の答えが来たら、その答えを使って返事する
async fn asking(
    axum::extract::State(f): axum::extract::State<Bodies>,
    axum::Json(body): axum::Json<serde_json::Value>,
) -> impl axum::response::IntoResponse {
    let answer = body["messages"]
        .as_array()
        .unwrap()
        .iter()
        .find(|m| m["role"] == "tool")
        .map(|m| m["content"].as_str().unwrap_or_default().to_string());
    f.lock().unwrap().push(body);
    let out = match answer {
        Some(a) => {
            serde_json::json!({ "choices": [{ "delta": { "content": format!("分かりました（{a}）") } }] })
        }
        None => {
            serde_json::json!({ "choices": [{ "delta": { "tool_calls": [{ "index": 0, "id": "call_a", "type": "function", "function": { "name": tools::ASK, "arguments": "{\"question\":\"どちらにしますか\",\"options\":[\"明日\",\"来週\"]}" } }] } }] })
        }
    };
    (
        [("content-type", "text/event-stream")],
        format!("data: {out}\n\ndata: [DONE]\n\n"),
    )
}

#[tokio::test]
async fn 偽のモデルが_ask_で聞き_画面で答えると返事が続く() {
    let f: Bodies = Default::default();
    let router = axum::Router::new()
        .route("/deepseek/chat/completions", axum::routing::post(asking))
        .with_state(f.clone());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
    let st = AppState::new(
        Store::open_in_memory().unwrap(),
        Settings::default(),
        None,
        Some("owner".into()),
    );
    st.set_chat_link(Some(crate::chat::ChatLink {
        base: url,
        token: "t".into(),
    }));
    let conv = st.store.add_conversation("試し", "pc").unwrap();
    st.store
        .add_message(&conv.id, "user", "予定を入れたい", None, None, "ok")
        .unwrap();
    let (tx, mut rx) = mpsc::channel(64);
    let app = st.clone();
    let cid = conv.id.clone();
    let job = tokio::spawn(async move {
        crate::chat::reply(&app, &cid, Some(crate::opencode::config::DEFAULT_MODEL), tx).await
    });
    // 画面に問いが出るまで、返事は止まっている
    let ask_id = loop {
        match rx.recv().await.expect("問いが来ない") {
            Event::Ask { id, options, .. } => {
                assert_eq!(options, vec!["明日", "来週"]);
                break id;
            }
            _ => continue,
        }
    };
    assert_eq!(f.lock().unwrap().len(), 1);
    assert!(st.answer_choice(&ask_id, "来週"));
    let m = job.await.unwrap().unwrap();
    assert!(m.text.contains("来週"), "{}", m.text);
    assert_eq!(f.lock().unwrap().len(), 2);
}

#[tokio::test]
async fn スクリプトは決まりで止めているものなら確認を出さずに断る() {
    let (st, id) = env();
    let (tx, mut rx) = mpsc::channel(8);
    let out = tools::run(
        &st,
        crate::pctools::PC_SCRIPT,
        r#"{"purpose":"公開する","script":"git push origin main"}"#,
        false,
        &id,
        &tx,
    )
    .await
    .unwrap();
    assert!(out.contains("git push"), "{out}");
    assert!(rx.try_recv().is_err(), "確認を出してはいけない");
}

#[tokio::test]
async fn スクリプトは確認の画面に中身を出し_断ったら動かさない() {
    let (st, id) = env();
    let (tx, mut rx) = mpsc::channel(8);
    let app = st.clone();
    let conv = id.clone();
    let job = tokio::spawn(async move {
        tools::run(
            &app,
            crate::pctools::PC_SCRIPT,
            r#"{"purpose":"ダウンロードの一覧","script":"Get-ChildItem $env:USERPROFILE/Downloads"}"#,
            false,
            &conv,
            &tx,
        )
        .await
    });
    let Some(first) = rx.recv().await else {
        panic!("確認が来ないまま終わった: {:?}", job.await);
    };
    let confirm_id = match first {
        Event::Confirm { id, tool, summary } => {
            assert_eq!(tool, crate::pctools::PC_SCRIPT);
            assert!(
                summary.starts_with("スクリプトを動かす：ダウンロードの一覧\n\n"),
                "{summary}"
            );
            assert!(summary.contains("Get-ChildItem"), "{summary}");
            id
        }
        other => panic!("確認が来ない: {other:?}"),
    };
    assert!(st.answer_confirm(&confirm_id, false));
    let out = job.await.unwrap().unwrap();
    assert!(out.contains("\"cancelled\":true"), "{out}");
}

#[test]
fn pc_の道具は学習に使うモデルの開いた道具に入らない() {
    for (name, ..) in crate::pctools::specs() {
        assert!(!crate::ai::OPEN_TOOLS.contains(&name), "{name}");
        assert!(
            tools::catalog()
                .iter()
                .any(|d| d.name == name && d.outbound),
            "{name}"
        );
    }
    let confirm: Vec<&str> = tools::catalog()
        .iter()
        .filter(|d| d.confirm)
        .map(|d| d.name)
        .collect();
    assert!(confirm.contains(&crate::pctools::PC_SCRIPT));
    assert!(confirm.contains(&crate::pctools::PC_APP_OPEN));
}
