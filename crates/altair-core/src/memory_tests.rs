//! 記憶の試験（M4-1）。モデルへの中継は、テストの中に立てる偽のサーバーで試す。

use crate::ai::capability::{Fact, ModelCaps, Source};
use crate::chat::{self, ChatLink};
use crate::db::{NewMemory, Store};
use crate::server::{AppState, Shared};
use crate::settings::Settings;
use axum::Router;
use axum::extract::State;
use axum::response::IntoResponse;
use axum::routing::post;
use serde_json::{Value, json};
use std::sync::{Arc, Mutex};
use tokio::sync::mpsc;

type F = Arc<Mutex<Vec<Value>>>;

/// 流す頼み（会話）には短い返事、流さない頼み（候補作り）には候補の JSON を返す
async fn completions(State(f): State<F>, axum::Json(body): axum::Json<Value>) -> impl IntoResponse {
    let stream = body["stream"].as_bool().unwrap_or(false);
    f.lock().unwrap().push(body);
    if stream {
        let out = format!(
            "data: {}\n\ndata: [DONE]\n\n",
            json!({ "choices": [{ "delta": { "content": "はい。" } }] })
        );
        ([("content-type", "text/event-stream")], out)
    } else {
        let answer = json!({ "memories": [
            { "kind": "preference", "text": "朝は紅茶を飲む" },
            { "kind": "fact", "text": "パスワードは hunter2hunter" },
            { "kind": "decision", "text": "前に取り消したこと" },
            { "kind": "weather", "text": "明日は晴れ" },
        ] });
        (
            [("content-type", "application/json")],
            json!({ "choices": [{ "message": { "content": answer.to_string() } }] }).to_string(),
        )
    }
}

async fn env() -> (Shared, F) {
    let f: F = Arc::default();
    let app = Router::new()
        .route("/deepseek/chat/completions", post(completions))
        .route("/local/chat/completions", post(completions))
        .with_state(f.clone());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    let st = AppState::new(
        Store::open_in_memory().unwrap(),
        Settings::default(),
        None,
        Some("owner".into()),
    );
    st.set_chat_link(Some(ChatLink {
        base: url,
        token: "t".into(),
    }));
    (st, f)
}

fn system_of(body: &Value) -> String {
    body["messages"][0]["content"]
        .as_str()
        .unwrap_or_default()
        .to_string()
}

fn tool_names(body: &Value) -> Vec<String> {
    body["tools"]
        .as_array()
        .map(|list| {
            list.iter()
                .filter_map(|t| t["function"]["name"].as_str().map(str::to_string))
                .collect()
        })
        .unwrap_or_default()
}

#[tokio::test]
async fn 頼みごとに固定した記憶と関係する記憶を添え_使った記憶を返事に結ぶ() {
    let (st, f) = env().await;
    let pinned = st
        .store
        .add_memory(NewMemory {
            kind: "preference",
            text: "返事は短めがいい",
            source: "manual",
            ..Default::default()
        })
        .unwrap();
    st.store
        .update_memory(pinned.id, None, None, Some(true))
        .unwrap();
    let tea = st
        .store
        .add_memory(NewMemory {
            kind: "preference",
            text: "朝は紅茶が好き",
            source: "manual",
            ..Default::default()
        })
        .unwrap();
    st.store
        .add_memory(NewMemory {
            kind: "project",
            text: "Basho は東京に置く",
            source: "manual",
            ..Default::default()
        })
        .unwrap();
    let conv = st.store.add_conversation("試し", "pc").unwrap();
    st.store
        .add_message(&conv.id, "user", "おすすめの紅茶を教えて", None, None, "ok")
        .unwrap();
    let (tx, _rx) = mpsc::channel(64);
    let m = chat::reply(&st, &conv.id, None, tx).await.unwrap();
    let system = system_of(&f.lock().unwrap()[0]);
    assert!(
        system.contains("返事は短めがいい") && system.contains("朝は紅茶が好き"),
        "{system}"
    );
    assert!(!system.contains("Basho"), "関係ない記憶は添えない");
    let used: Vec<i64> = st
        .store
        .used_memories_in(&conv.id)
        .unwrap()
        .into_iter()
        .map(|(mid, x)| {
            assert_eq!(mid, m.id);
            x.id
        })
        .collect();
    assert_eq!(used, vec![pinned.id, tea.id]);
}

#[tokio::test]
async fn 止まった会話から候補を作り_鍵らしいものと取り消したものと種類の違うものは覚えない() {
    let (st, f) = env().await;
    let gone = st
        .store
        .add_memory(NewMemory {
            kind: "decision",
            text: "前に取り消したこと",
            source: "auto",
            ..Default::default()
        })
        .unwrap();
    st.store.delete_memory(gone.id).unwrap();
    let conv = st.store.add_conversation("試し", "pc").unwrap();
    st.store
        .add_message(&conv.id, "user", "毎朝紅茶を飲んでるんだ", None, None, "ok")
        .unwrap();
    let reply = st
        .store
        .add_message(&conv.id, "assistant", "いいですね。", None, None, "ok")
        .unwrap();
    // まだ 5 分たっていなければ作らない
    crate::memory::tick(&st, crate::now_ms()).await;
    assert!(f.lock().unwrap().is_empty());
    crate::memory::tick(&st, crate::now_ms() + crate::memory::IDLE_MS + 1_000).await;
    let list = st.store.memories().unwrap();
    assert_eq!(
        list.iter().map(|m| m.text.as_str()).collect::<Vec<_>>(),
        ["朝は紅茶を飲む"]
    );
    assert_eq!(
        (list[0].source.as_str(), list[0].message_id),
        ("auto", Some(reply.id))
    );
    let sent = f.lock().unwrap()[0].clone();
    assert_eq!(sent["stream"], false);
    assert!(
        sent["messages"][1]["content"]
            .as_str()
            .unwrap()
            .contains("持ち主：毎朝紅茶を飲んでるんだ")
    );
    // 同じ会話は、新しく話すまで作り直さない
    crate::memory::tick(&st, crate::now_ms() + 2 * crate::memory::IDLE_MS).await;
    assert_eq!(f.lock().unwrap().len(), 1);
}

#[tokio::test]
async fn 別の会話の候補作りはお互いを邪魔しない() {
    // 返事を少し待たせるサーバー（A）。返事を待っている間に別の会話（B）の候補作りが進めることを確かめる
    let received = Arc::new(tokio::sync::Notify::new());
    let a_received = received.clone();
    let a_app = Router::new()
        .route(
            "/deepseek/chat/completions",
            post(
                move |State(f): State<F>, axum::Json(body): axum::Json<Value>| async move {
                    f.lock().unwrap().push(body);
                    a_received.notify_one();
                    tokio::time::sleep(std::time::Duration::from_millis(500)).await;
                    let answer =
                        json!({ "memories": [{ "kind": "preference", "text": "夜は早く寝る" }] });
                    (
                        [("content-type", "application/json")],
                        json!({ "choices": [{ "message": { "content": answer.to_string() } }] })
                            .to_string(),
                    )
                },
            ),
        )
        .with_state(Arc::<Mutex<Vec<Value>>>::default());
    let a_listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let a_url = format!("http://{}", a_listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(a_listener, a_app).await.unwrap() });
    let a = AppState::new(
        Store::open_in_memory().unwrap(),
        Settings::default(),
        None,
        Some("owner".into()),
    );
    a.set_chat_link(Some(ChatLink {
        base: a_url,
        token: "t".into(),
    }));
    let a_conv = a.store.add_conversation("試し", "pc").unwrap();
    a.store
        .add_message(&a_conv.id, "user", "夜は早く寝てる", None, None, "ok")
        .unwrap();
    a.store
        .add_message(&a_conv.id, "assistant", "そうですね。", None, None, "ok")
        .unwrap();

    let (b, _b_f) = env().await;
    let b_gone = b
        .store
        .add_memory(NewMemory {
            kind: "decision",
            text: "前に取り消したこと",
            source: "auto",
            ..Default::default()
        })
        .unwrap();
    b.store.delete_memory(b_gone.id).unwrap();
    let b_conv = b.store.add_conversation("試し", "pc").unwrap();
    b.store
        .add_message(
            &b_conv.id,
            "user",
            "毎朝紅茶を飲んでるんだ",
            None,
            None,
            "ok",
        )
        .unwrap();
    b.store
        .add_message(&b_conv.id, "assistant", "いいですね。", None, None, "ok")
        .unwrap();

    // A の候補作りを始め、返事を待たせているところで B の候補作りを進める
    let a2 = a.clone();
    let a_tick = tokio::spawn(async move {
        crate::memory::tick(&a2, crate::now_ms() + crate::memory::IDLE_MS + 1_000).await
    });
    received.notified().await;
    crate::memory::tick(&b, crate::now_ms() + crate::memory::IDLE_MS + 1_000).await;
    let texts: Vec<String> = b
        .store
        .memories()
        .unwrap()
        .into_iter()
        .map(|m| m.text)
        .collect();
    assert_eq!(texts, vec!["朝は紅茶を飲む".to_string()]);
    a_tick.await.unwrap();
}

#[tokio::test]
async fn 送り先がローカルだけのリポジトリの会話では_記憶を添えず候補も作らない() {
    let (st, f) = env().await;
    let dir = tempfile::tempdir().unwrap();
    let repo = st
        .store
        .add_repo(&crate::db::Repo {
            destination: "local".into(),
            ..crate::db::sample_repo(&dir.path().to_string_lossy())
        })
        .unwrap();
    let pinned = st
        .store
        .add_memory(NewMemory {
            kind: "preference",
            text: "返事は短めがいい",
            source: "manual",
            ..Default::default()
        })
        .unwrap();
    st.store
        .update_memory(pinned.id, None, None, Some(true))
        .unwrap();
    let conv = st.store.add_conversation("試し", "pc").unwrap();
    st.store
        .conn()
        .execute(
            "UPDATE conversations SET repo_id = ?1 WHERE id = ?2",
            [&repo.id, &conv.id],
        )
        .unwrap();
    st.store
        .add_message(&conv.id, "user", "この現場のコードの話", None, None, "ok")
        .unwrap();
    // モデルを選ばなければ Model Router が決める：使えるローカルのモデルがないので、外へは送らずに断る
    let (tx, _rx) = mpsc::channel(64);
    assert_eq!(
        chat::reply(&st, &conv.id, None, tx).await.unwrap().status,
        "error"
    );
    assert!(f.lock().unwrap().is_empty(), "外のモデルに送らない");
    let (tx, _rx) = mpsc::channel(64);
    chat::reply(
        &st,
        &conv.id,
        Some(crate::opencode::config::DEFAULT_MODEL),
        tx,
    )
    .await
    .unwrap();
    assert!(!system_of(&f.lock().unwrap()[0]).contains("返事は短めがいい"));
    assert!(
        !tool_names(&f.lock().unwrap()[0])
            .iter()
            .any(|n| n == crate::memory::TOOL),
        "外へ出さない会話では、外のモデルに記憶を探させない"
    );
    crate::memory::tick(&st, crate::now_ms() + crate::memory::IDLE_MS + 1_000).await;
    assert_eq!(f.lock().unwrap().len(), 1, "候補作りは頼まない");
    assert_eq!(st.store.memories().unwrap().len(), 1);
}

#[tokio::test]
async fn 作業には固定したもの_リポジトリの名前が出るもの_決めたことと好みだけを添える() {
    let st = AppState::new(
        Store::open_in_memory().unwrap(),
        Settings::default(),
        None,
        Some("owner".into()),
    );
    let pinned = st
        .store
        .add_memory(NewMemory {
            kind: "fact",
            text: "平日は昼に返事が遅い",
            source: "manual",
            ..Default::default()
        })
        .unwrap();
    st.store
        .update_memory(pinned.id, None, None, Some(true))
        .unwrap();
    let named = st
        .store
        .add_memory(NewMemory {
            kind: "project",
            text: "Sample のデータは東京に置く",
            source: "manual",
            ..Default::default()
        })
        .unwrap();
    let liked = st
        .store
        .add_memory(NewMemory {
            kind: "preference",
            text: "アプリの一覧は名前の順がいい",
            source: "manual",
            ..Default::default()
        })
        .unwrap();
    // ありふれた言葉（アプリ）で当たるだけの別の話は送らない
    st.store
        .add_memory(NewMemory {
            kind: "project",
            text: "[架空の]健康アプリの画面を作っている",
            source: "manual",
            ..Default::default()
        })
        .unwrap();
    st.store
        .add_memory(NewMemory {
            kind: "fact",
            text: "アプリの一覧を眺めるのが好きな友達がいる",
            source: "manual",
            ..Default::default()
        })
        .unwrap();
    let ids: Vec<i64> = crate::memory::related_to_work(&st, "Sample", "アプリの一覧の画面を足す")
        .into_iter()
        .map(|m| m.id)
        .collect();
    assert_eq!(ids, vec![pinned.id, named.id, liked.id]);
}

#[tokio::test]
async fn ローカルのモデルで話した会話の続きはモデルを選ばなくても外へ送らず_題名と候補も作らない() {
    let (st, f) = env().await;
    let conv = st.store.add_conversation("試し", "pc").unwrap();
    st.store
        .add_message(&conv.id, "user", "家の話", None, None, "ok")
        .unwrap();
    // 前の返事はローカルのモデル（いまは Ollama から消えていて使えない）
    st.store
        .add_message(
            &conv.id,
            "assistant",
            "はい",
            Some("local/altair-gone:32k"),
            None,
            "ok",
        )
        .unwrap();
    st.store
        .add_message(&conv.id, "user", "続き", None, None, "ok")
        .unwrap();
    let (tx, _rx) = mpsc::channel(64);
    assert_eq!(
        chat::reply(&st, &conv.id, None, tx).await.unwrap().status,
        "error"
    );
    // 付き物のモデルも選べない（空）ので、題名・記憶の候補は外へ頼まない
    assert_eq!(crate::ai::side_model(&st, &conv.id, false), "");
    crate::memory::tick(&st, crate::now_ms() + crate::memory::IDLE_MS + 1_000).await;
    assert!(f.lock().unwrap().is_empty(), "外のモデルに 1 回も送らない");
    let rows = st.store.routing_decisions(10).unwrap();
    assert!(rows.iter().all(|r| r.1.is_none()), "選べなかったと残す");
}

fn local_with_tools(st: &Shared) {
    let mut caps = ModelCaps::new("local/x");
    caps.tool_calling = Fact::known(true, Source::Probe, Some(crate::now_ms()));
    st.store
        .put_model_caps(&caps, Source::Probe, crate::now_ms())
        .unwrap();
}

#[tokio::test]
async fn ローカルのモデルには道具が分かったときだけ記憶を探す道具を渡す() {
    let (st, f) = env().await;
    let conv = st.store.add_conversation("試し", "pc").unwrap();
    st.store
        .add_message(&conv.id, "user", "こんにちは", None, None, "ok")
        .unwrap();
    // 道具を呼べると分かるまでは渡さない
    let (tx, _rx) = mpsc::channel(64);
    chat::reply(&st, &conv.id, Some("local/x"), tx)
        .await
        .unwrap();
    assert!(
        !tool_names(&f.lock().unwrap()[0])
            .iter()
            .any(|n| n == crate::memory::TOOL),
        "分からないうちは渡さない"
    );
    local_with_tools(&st);
    let (tx, _rx) = mpsc::channel(64);
    chat::reply(&st, &conv.id, Some("local/x"), tx)
        .await
        .unwrap();
    assert!(
        tool_names(&f.lock().unwrap()[1])
            .iter()
            .any(|n| n == crate::memory::TOOL),
        "試して分かったら渡す"
    );
}

#[tokio::test]
async fn 外へ出さない会話でもローカルのモデルには記憶を探させ_外のモデルには渡さない() {
    let (st, f) = env().await;
    local_with_tools(&st);
    let dir = tempfile::tempdir().unwrap();
    let repo = st
        .store
        .add_repo(&crate::db::Repo {
            destination: "local".into(),
            ..crate::db::sample_repo(&dir.path().to_string_lossy())
        })
        .unwrap();
    let conv = st.store.add_conversation("試し", "pc").unwrap();
    st.store
        .conn()
        .execute(
            "UPDATE conversations SET repo_id = ?1 WHERE id = ?2",
            [&repo.id, &conv.id],
        )
        .unwrap();
    st.store
        .add_message(&conv.id, "user", "この現場のコードの話", None, None, "ok")
        .unwrap();
    let (tx, _rx) = mpsc::channel(64);
    chat::reply(&st, &conv.id, Some("local/x"), tx)
        .await
        .unwrap();
    let names = tool_names(&f.lock().unwrap()[0]);
    assert!(names.iter().any(|n| n == crate::memory::TOOL), "{names:?}");
    assert!(!names.iter().any(|n| n == crate::search::TOOL), "{names:?}");
    let (tx, _rx) = mpsc::channel(64);
    chat::reply(
        &st,
        &conv.id,
        Some(crate::opencode::config::DEFAULT_MODEL),
        tx,
    )
    .await
    .unwrap();
    assert!(
        !tool_names(&f.lock().unwrap()[1])
            .iter()
            .any(|n| n == crate::memory::TOOL),
        "外のモデルには記憶を探させない"
    );
}

#[test]
fn 記憶の道具は言葉で探し_種類を絞り_秘密を返さない() {
    let st = AppState::new(
        Store::open_in_memory().unwrap(),
        Settings::default(),
        None,
        Some("owner".into()),
    );
    for i in 0..12 {
        st.store
            .add_memory(NewMemory {
                kind: "preference",
                text: &format!("紅茶の話 {i}"),
                source: "manual",
                ..Default::default()
            })
            .unwrap();
    }
    st.store
        .add_memory(NewMemory {
            kind: "decision",
            text: "紅茶は朝に飲むと決めた",
            source: "manual",
            ..Default::default()
        })
        .unwrap();
    st.store
        .add_memory(NewMemory {
            kind: "fact",
            text: "紅茶のパスワードは hunter2hunter",
            source: "manual",
            ..Default::default()
        })
        .unwrap();
    let (said, found) = crate::memory::tool_run(&st, r#"{"query":"紅茶"}"#);
    assert_eq!(found.len(), 10);
    assert!(said.contains("\"date\"") && said.contains("\"kind\""));
    assert!(!found.iter().any(|m| m.text.contains("パスワード")));
    let (_, decisions) = crate::memory::tool_run(&st, r#"{"query":"紅茶","kind":"decision"}"#);
    assert_eq!(decisions.len(), 1);
    assert!(decisions.iter().all(|m| m.kind == "decision"));
    let (err, none) = crate::memory::tool_run(&st, r#"{"query":"  "}"#);
    assert!(err.contains("error") && none.is_empty());
}

async fn recalling(State(f): State<F>, axum::Json(body): axum::Json<Value>) -> impl IntoResponse {
    let has_tool_result = body["messages"]
        .as_array()
        .unwrap()
        .iter()
        .any(|m| m["role"] == "tool");
    f.lock().unwrap().push(body);
    let out = if has_tool_result {
        json!({ "choices": [{ "delta": { "content": "朝は紅茶が好きでしたね。" } }] })
    } else {
        json!({ "choices": [{ "delta": { "tool_calls": [{ "index": 0, "id": "call_m", "type": "function", "function": { "name": crate::memory::TOOL, "arguments": "{\"query\":\"紅茶\"}" } }] } }] })
    };
    (
        [("content-type", "text/event-stream")],
        format!("data: {out}\n\ndata: [DONE]\n\n"),
    )
}

#[tokio::test]
async fn モデルが道具で探した記憶も使った記憶として残す() {
    let f: F = Arc::default();
    let app = Router::new()
        .route("/deepseek/chat/completions", post(recalling))
        .with_state(f.clone());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    let st = AppState::new(
        Store::open_in_memory().unwrap(),
        Settings::default(),
        None,
        Some("owner".into()),
    );
    st.set_chat_link(Some(ChatLink {
        base: url,
        token: "t".into(),
    }));
    let tea = st
        .store
        .add_memory(NewMemory {
            kind: "preference",
            text: "朝は紅茶が好き",
            source: "manual",
            ..Default::default()
        })
        .unwrap();
    let conv = st.store.add_conversation("試し", "pc").unwrap();
    st.store
        .add_message(
            &conv.id,
            "user",
            "前に話した飲み物を教えて",
            None,
            None,
            "ok",
        )
        .unwrap();
    let (tx, _rx) = mpsc::channel(64);
    chat::reply(
        &st,
        &conv.id,
        Some(crate::opencode::config::DEFAULT_MODEL),
        tx,
    )
    .await
    .unwrap();
    let bodies = f.lock().unwrap();
    assert!(!system_of(&bodies[0]).contains("朝は紅茶"));
    let tool_msg = bodies[1]["messages"]
        .as_array()
        .unwrap()
        .iter()
        .find(|m| m["role"] == "tool")
        .unwrap();
    assert!(
        tool_msg["content"]
            .as_str()
            .unwrap()
            .contains("朝は紅茶が好き")
    );
    let used = st.store.used_memories_in(&conv.id).unwrap();
    assert_eq!(used.len(), 1);
    assert_eq!(used[0].1.id, tea.id);
}

#[test]
fn 言い換えただけの記憶は同じとみる() {
    use crate::memory::similar;
    assert!(similar("体重は Kurashi で記録する", "体重の記録は Kurashi アプリで行う"));
    assert!(similar("天気の説明は実際の気温に基づいて正確に", "天気の説明は実際の気温に即して正確にしてほしい"));
    assert!(!similar("体重は Kurashi で記録する", "返事は短いほうがいい"));
    assert!(!similar("Basho のデータは東京に置く", "Kurashi のデータはこの PC に置く"));
}
