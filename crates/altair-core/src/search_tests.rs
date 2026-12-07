//! 会話の Web 検索の試験。モデルへの中継と Tavily は、テストの中に立てる偽のサーバーで試す。

use crate::chat::{self, ChatLink, Event, ToolCalls};
use crate::db::Store;
use crate::server::{AppState, Shared};
use crate::settings::Settings;
use axum::Router;
use axum::extract::State;
use axum::http::HeaderMap;
use axum::response::IntoResponse;
use axum::routing::post;
use serde_json::{Value, json};
use std::sync::{Arc, Mutex};
use tokio::sync::mpsc;

#[derive(Default)]
struct Fake {
    /// モデルに送られた本文（順に）
    bodies: Mutex<Vec<Value>>,
    /// Tavily に送られた検索の言葉と鍵
    searches: Mutex<Vec<(String, String)>>,
    /// Tavily に送られた調べ方（basic・advanced）
    depths: Mutex<Vec<String>>,
}

type F = Arc<Fake>;

fn sse(parts: &[Value]) -> String {
    let mut out: String = parts.iter().map(|p| format!("data: {p}\n\n")).collect();
    out.push_str("data: [DONE]\n\n");
    out
}

/// 道具の結果がまだなければ検索を頼み（引数は 2 つに切れて届く）、あれば答える
async fn completions(State(f): State<F>, axum::Json(body): axum::Json<Value>) -> impl IntoResponse {
    let has_tool_result = body["messages"]
        .as_array()
        .unwrap()
        .iter()
        .any(|m| m["role"] == "tool");
    // 会話には作業の道具（work_*）も渡るので、検索の道具があるときだけ検索を頼む
    let wants_tools = body["tools"]
        .as_array()
        .is_some_and(|t| t.iter().any(|x| x["function"]["name"] == "web_search"));
    f.bodies.lock().unwrap().push(body);
    let out = if wants_tools && !has_tool_result {
        sse(&[
            json!({ "choices": [{ "delta": { "reasoning_content": "天気なので" } }] }),
            json!({ "choices": [{ "delta": { "reasoning_content": "調べる" } }] }),
            json!({ "choices": [{ "delta": { "content": "調べます。" } }] }),
            json!({ "choices": [{ "delta": { "tool_calls": [{ "index": 0, "id": "call_a", "type": "function", "function": { "name": "web_search", "arguments": "{\"query\":\"東京" } }] } }] }),
            json!({ "choices": [{ "delta": { "tool_calls": [{ "index": 0, "function": { "arguments": " 天気 明日\"}" } }] } }] }),
        ])
    } else {
        sse(&[json!({ "choices": [{ "delta": { "content": "明日の東京は晴れです。" } }] })])
    };
    ([("content-type", "text/event-stream")], out)
}

async fn tavily(
    State(f): State<F>,
    headers: HeaderMap,
    axum::Json(body): axum::Json<Value>,
) -> axum::Json<Value> {
    let auth = headers
        .get("authorization")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("")
        .to_string();
    f.searches
        .lock()
        .unwrap()
        .push((body["query"].as_str().unwrap_or("").into(), auth));
    f.depths
        .lock()
        .unwrap()
        .push(body["search_depth"].as_str().unwrap_or("").into());
    axum::Json(
        json!({ "answer": "晴れ", "results": [{ "title": "東京の天気", "url": "https://weather.example/tokyo", "content": "明日 晴れ 最高 14 度" }] }),
    )
}

async fn env(with_key: bool) -> (Shared, F) {
    let f: F = Arc::default();
    let app = Router::new()
        .route("/deepseek/chat/completions", post(completions))
        .route("/search", post(tavily))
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
        base: url.clone(),
        token: "t".into(),
    }));
    st.set_search_base(&url);
    if with_key {
        st.keys().write("altair.tavily", "tvly-test-key").unwrap();
    }
    (st, f)
}

async fn ask(st: &Shared, text: &str) -> (crate::db::Message, Vec<Event>) {
    let conv = st.store.add_conversation("試し", "pc").unwrap();
    st.store
        .add_message(&conv.id, "user", text, None, None, "ok")
        .unwrap();
    let (tx, mut rx) = mpsc::channel(64);
    let m = chat::reply(st, &conv.id, None, tx).await.unwrap();
    let mut events = Vec::new();
    while let Ok(e) = rx.try_recv() {
        events.push(e);
    }
    (m, events)
}

#[tokio::test]
async fn 鍵があれば_モデルが検索を頼み_結果を渡して答えさせ_出典を残す() {
    let (st, f) = env(true).await;
    let (m, events) = ask(&st, "明日の東京の天気は？").await;
    assert_eq!(m.status, "ok");
    assert!(
        m.text.starts_with("調べます。\n明日の東京は晴れです。"),
        "{}",
        m.text
    );
    assert!(
        m.text
            .ends_with("調べたところ：\n- 東京の天気 https://weather.example/tokyo"),
        "{}",
        m.text
    );
    // 検索の言葉は、切れて届いた引数をつないだもの。鍵は Bearer で送る
    assert_eq!(
        f.searches.lock().unwrap().clone(),
        vec![(
            "東京 天気 明日".to_string(),
            "Bearer tvly-test-key".to_string()
        )]
    );
    assert!(events.contains(&Event::Searching("東京 天気 明日".into())));
    // 2 回目には、道具の呼び出しと結果を付けて頼む
    let bodies = f.bodies.lock().unwrap().clone();
    assert_eq!(bodies.len(), 2);
    let msgs = bodies[1]["messages"].as_array().unwrap();
    let call = msgs.iter().find(|m| m["role"] == "assistant").unwrap();
    assert_eq!(call["tool_calls"][0]["id"], "call_a");
    assert_eq!(
        call["tool_calls"][0]["function"]["arguments"],
        "{\"query\":\"東京 天気 明日\"}"
    );
    // 考えるモードで道具を呼んだ回は、考えた文も返す（返さないと DeepSeek が 400 で断る。2026-12-02）
    assert_eq!(call["reasoning_content"], "天気なので調べる");
    let result = msgs.iter().find(|m| m["role"] == "tool").unwrap();
    assert_eq!(result["tool_call_id"], "call_a");
    assert!(result["content"].as_str().unwrap().contains("最高 14 度"));
    // 指示には今日の日付が入る
    assert!(
        bodies[0]["messages"][0]["content"]
            .as_str()
            .unwrap()
            .contains("（日本時間）です。")
    );
}

#[tokio::test]
async fn 鍵がなければ道具を見せず_検索もしない() {
    let (st, f) = env(false).await;
    let (m, _) = ask(&st, "明日の東京の天気は？").await;
    assert_eq!(m.text, "明日の東京は晴れです。");
    assert!(f.searches.lock().unwrap().is_empty());
    let tools = f.bodies.lock().unwrap()[0]["tools"].clone();
    let names: Vec<&str> = tools
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["function"]["name"].as_str().unwrap())
        .collect();
    assert!(!names.contains(&"web_search"), "{names:?}");
    // 天気の話では作業のキットは渡さず、use_kit で足せるようにする（toolkit.rs）
    assert!(names.contains(&"use_kit"), "{names:?}");
}

#[test]
fn 切れて届く道具の呼び出しを番号ごとにつなぐ() {
    let mut c = ToolCalls::default();
    c.push_line(r#"data: {"choices":[{"delta":{"tool_calls":[{"index":0,"id":"x","function":{"name":"web_","arguments":"{\"q"}},{"index":1,"function":{"name":"web_search","arguments":"{}"}}]}}]}"#);
    c.push_line(r#"data: {"choices":[{"delta":{"tool_calls":[{"index":0,"function":{"name":"search","arguments":"uery\":\"a\"}"}}]}}]}"#);
    c.push_line("data: [DONE]");
    let list = c.finish();
    assert_eq!(list.len(), 2);
    assert_eq!(
        (
            list[0].id.as_str(),
            list[0].name.as_str(),
            list[0].arguments.as_str()
        ),
        ("x", "web_search", r#"{"query":"a"}"#)
    );
    assert_eq!(list[1].id, "call_1");
}

#[tokio::test]
async fn リサーチは深く調べ_出典に番号を付け_鍵がなければ断る() {
    let (st, f) = env(true).await;
    let conv = st.store.add_conversation("試し", "pc").unwrap();
    st.store
        .add_message(
            &conv.id,
            "user",
            "東京の天気の傾向を調べて",
            None,
            None,
            "ok",
        )
        .unwrap();
    let (tx, _rx) = mpsc::channel(64);
    let m = chat::reply_research(&st, &conv.id, None, tx).await.unwrap();
    assert_eq!(m.status, "ok");
    assert!(
        m.text
            .ends_with("調べたところ：\n- [1] 東京の天気 https://weather.example/tokyo"),
        "{}",
        m.text
    );
    assert_eq!(
        f.depths.lock().unwrap().clone(),
        vec!["advanced".to_string()]
    );
    let bodies = f.bodies.lock().unwrap().clone();
    assert!(
        bodies[0]["messages"][0]["content"]
            .as_str()
            .unwrap()
            .contains("これはリサーチの頼みです")
    );
    let result = bodies[1]["messages"]
        .as_array()
        .unwrap()
        .iter()
        .find(|m| m["role"] == "tool")
        .unwrap()
        .clone();
    let v: Value = serde_json::from_str(result["content"].as_str().unwrap()).unwrap();
    assert_eq!(v["results"][0]["no"], json!(1));
    // ふつうの会話は浅く調べる
    ask(&st, "明日の東京の天気は？").await;
    assert_eq!(
        f.depths.lock().unwrap().last().map(String::as_str),
        Some("basic")
    );

    let (st, _f) = env(false).await;
    let conv = st.store.add_conversation("試し", "pc").unwrap();
    st.store
        .add_message(&conv.id, "user", "調べて", None, None, "ok")
        .unwrap();
    let (tx, _rx) = mpsc::channel(64);
    let m = chat::reply_research(&st, &conv.id, None, tx).await.unwrap();
    assert_eq!(m.status, "error");
    assert!(m.text.contains("Tavily"), "{}", m.text);
}
