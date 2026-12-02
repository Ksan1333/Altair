//! 記憶の試験（M4-1）。モデルへの中継は、テストの中に立てる偽のサーバーで試す。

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
        let out = format!("data: {}\n\ndata: [DONE]\n\n", json!({ "choices": [{ "delta": { "content": "はい。" } }] }));
        ([("content-type", "text/event-stream")], out)
    } else {
        let answer = json!({ "memories": [
            { "kind": "preference", "text": "朝は紅茶を飲む" },
            { "kind": "fact", "text": "パスワードは hunter2hunter" },
            { "kind": "decision", "text": "前に取り消したこと" },
            { "kind": "weather", "text": "明日は晴れ" },
        ] });
        ([("content-type", "application/json")], json!({ "choices": [{ "message": { "content": answer.to_string() } }] }).to_string())
    }
}

async fn env() -> (Shared, F) {
    let f: F = Arc::default();
    let app = Router::new().route("/deepseek/chat/completions", post(completions)).with_state(f.clone());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    let st = AppState::new(Store::open_in_memory().unwrap(), Settings::default(), None, Some("owner".into()));
    st.set_chat_link(Some(ChatLink { base: url, token: "t".into() }));
    (st, f)
}

fn system_of(body: &Value) -> String {
    body["messages"][0]["content"].as_str().unwrap_or_default().to_string()
}

#[tokio::test]
async fn 頼みごとに固定した記憶と関係する記憶を添え_使った記憶を返事に結ぶ() {
    let (st, f) = env().await;
    let pinned = st.store.add_memory(NewMemory { kind: "preference", text: "返事は短めがいい", source: "manual", ..Default::default() }).unwrap();
    st.store.update_memory(pinned.id, None, None, Some(true)).unwrap();
    let tea = st.store.add_memory(NewMemory { kind: "preference", text: "朝は紅茶が好き", source: "manual", ..Default::default() }).unwrap();
    st.store.add_memory(NewMemory { kind: "project", text: "Basho は東京に置く", source: "manual", ..Default::default() }).unwrap();
    let conv = st.store.add_conversation("試し", "pc").unwrap();
    st.store.add_message(&conv.id, "user", "おすすめの紅茶を教えて", None, None, "ok").unwrap();
    let (tx, _rx) = mpsc::channel(64);
    let m = chat::reply(&st, &conv.id, None, tx).await.unwrap();
    let system = system_of(&f.lock().unwrap()[0]);
    assert!(system.contains("返事は短めがいい") && system.contains("朝は紅茶が好き"), "{system}");
    assert!(!system.contains("Basho"), "関係ない記憶は添えない");
    let used: Vec<i64> = st.store.used_memories_in(&conv.id).unwrap().into_iter().map(|(mid, x)| {
        assert_eq!(mid, m.id);
        x.id
    }).collect();
    assert_eq!(used, vec![pinned.id, tea.id]);
}

#[tokio::test]
async fn 止まった会話から候補を作り_鍵らしいものと取り消したものと種類の違うものは覚えない() {
    let (st, f) = env().await;
    let gone = st.store.add_memory(NewMemory { kind: "decision", text: "前に取り消したこと", source: "auto", ..Default::default() }).unwrap();
    st.store.delete_memory(gone.id).unwrap();
    let conv = st.store.add_conversation("試し", "pc").unwrap();
    st.store.add_message(&conv.id, "user", "毎朝紅茶を飲んでるんだ", None, None, "ok").unwrap();
    let reply = st.store.add_message(&conv.id, "assistant", "いいですね。", None, None, "ok").unwrap();
    // まだ 5 分たっていなければ作らない
    crate::memory::tick(&st, crate::now_ms()).await;
    assert!(f.lock().unwrap().is_empty());
    crate::memory::tick(&st, crate::now_ms() + crate::memory::IDLE_MS + 1_000).await;
    let list = st.store.memories().unwrap();
    assert_eq!(list.iter().map(|m| m.text.as_str()).collect::<Vec<_>>(), ["朝は紅茶を飲む"]);
    assert_eq!((list[0].source.as_str(), list[0].message_id), ("auto", Some(reply.id)));
    let sent = f.lock().unwrap()[0].clone();
    assert_eq!(sent["stream"], false);
    assert!(sent["messages"][1]["content"].as_str().unwrap().contains("持ち主：毎朝紅茶を飲んでるんだ"));
    // 同じ会話は、新しく話すまで作り直さない
    crate::memory::tick(&st, crate::now_ms() + 2 * crate::memory::IDLE_MS).await;
    assert_eq!(f.lock().unwrap().len(), 1);
}

#[tokio::test]
async fn 送り先がローカルだけのリポジトリの会話では_記憶を添えず候補も作らない() {
    let (st, f) = env().await;
    let dir = tempfile::tempdir().unwrap();
    let repo = st.store.add_repo(&crate::db::Repo { destination: "local".into(), ..crate::db::sample_repo(&dir.path().to_string_lossy()) }).unwrap();
    let pinned = st.store.add_memory(NewMemory { kind: "preference", text: "返事は短めがいい", source: "manual", ..Default::default() }).unwrap();
    st.store.update_memory(pinned.id, None, None, Some(true)).unwrap();
    let conv = st.store.add_conversation("試し", "pc").unwrap();
    st.store.conn().execute("UPDATE conversations SET repo_id = ?1 WHERE id = ?2", [&repo.id, &conv.id]).unwrap();
    st.store.add_message(&conv.id, "user", "この現場のコードの話", None, None, "ok").unwrap();
    let (tx, _rx) = mpsc::channel(64);
    chat::reply(&st, &conv.id, None, tx).await.unwrap();
    assert!(!system_of(&f.lock().unwrap()[0]).contains("返事は短めがいい"));
    crate::memory::tick(&st, crate::now_ms() + crate::memory::IDLE_MS + 1_000).await;
    assert_eq!(f.lock().unwrap().len(), 1, "候補作りは頼まない");
    assert_eq!(st.store.memories().unwrap().len(), 1);
}

#[tokio::test]
async fn 作業には固定したもの_リポジトリの名前が出るもの_決めたことと好みだけを添える() {
    let st = AppState::new(Store::open_in_memory().unwrap(), Settings::default(), None, Some("owner".into()));
    let pinned = st.store.add_memory(NewMemory { kind: "fact", text: "平日は昼に返事が遅い", source: "manual", ..Default::default() }).unwrap();
    st.store.update_memory(pinned.id, None, None, Some(true)).unwrap();
    let named = st.store.add_memory(NewMemory { kind: "project", text: "Sample のデータは東京に置く", source: "manual", ..Default::default() }).unwrap();
    let liked = st.store.add_memory(NewMemory { kind: "preference", text: "アプリの一覧は名前の順がいい", source: "manual", ..Default::default() }).unwrap();
    // ありふれた言葉（アプリ）で当たるだけの別の話は送らない
    st.store.add_memory(NewMemory { kind: "project", text: "[架空の]健康アプリの画面を作っている", source: "manual", ..Default::default() }).unwrap();
    st.store.add_memory(NewMemory { kind: "fact", text: "アプリの一覧を眺めるのが好きな友達がいる", source: "manual", ..Default::default() }).unwrap();
    let ids: Vec<i64> = crate::memory::related_to_work(&st, "Sample", "アプリの一覧の画面を足す").into_iter().map(|m| m.id).collect();
    assert_eq!(ids, vec![pinned.id, named.id, liked.id]);
}
