//! アーティファクトとピン止めの試験。モデルへの中継は、テストの中に立てる偽のサーバーで試す。

use crate::chat::{self, ChatLink};
use crate::db::Store;
use crate::server::auth::{CSRF_HEADER, OWNER_COOKIE, TOKEN_COOKIE, TS_LOGIN_HEADER};
use crate::server::{AppState, Shared};
use crate::settings::Settings;
use axum::Router;
use axum::body::Body;
use axum::extract::{ConnectInfo, State};
use axum::http::{Request, StatusCode, header};
use axum::response::IntoResponse;
use axum::routing::post;
use http_body_util::BodyExt;
use serde_json::{Value, json};
use std::net::SocketAddr;
use std::sync::{Arc, Mutex};
use tokio::sync::mpsc;
use tower::ServiceExt;

type F = Arc<Mutex<Vec<Value>>>;

/// 返事を 3 つに切って流す（アーティファクトの印が切れ目をまたぐ）
async fn completions(State(f): State<F>, axum::Json(body): axum::Json<Value>) -> impl IntoResponse {
    let n = {
        let mut g = f.lock().unwrap();
        g.push(body);
        g.len()
    };
    let parts = [
        "案です。\n<arti".to_string(),
        format!("fact title=\"ログイン画面\" kind=\"html\">\n<button>入る{n}</button>\n</arti"),
        "fact>\n色は変えられます。".to_string(),
    ];
    let mut out = String::new();
    for p in parts {
        out.push_str(&format!(
            "data: {}\n\n",
            json!({ "choices": [{ "delta": { "content": p } }] })
        ));
    }
    out.push_str("data: [DONE]\n\n");
    ([("content-type", "text/event-stream")], out)
}

async fn env() -> (Shared, F) {
    let f: F = Arc::default();
    let app = Router::new()
        .route("/deepseek/chat/completions", post(completions))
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

async fn call(
    st: &Shared,
    method: &str,
    uri: &str,
    cookie: &str,
    vega: bool,
    body: Option<Value>,
) -> (StatusCode, axum::http::HeaderMap, String) {
    let mut b = Request::builder()
        .method(method)
        .uri(uri)
        .header(header::COOKIE, cookie)
        .header(CSRF_HEADER, "1");
    if vega {
        b = b.header(TS_LOGIN_HEADER, "someone@example.com");
    }
    let body = match body {
        Some(v) => {
            b = b.header(header::CONTENT_TYPE, "application/json");
            Body::from(v.to_string())
        }
        None => Body::empty(),
    };
    let mut r = b.body(body).unwrap();
    r.extensions_mut()
        .insert(ConnectInfo(SocketAddr::from(([127, 0, 0, 1], 50000))));
    let res = crate::server::router(st.clone()).oneshot(r).await.unwrap();
    let (s, h) = (res.status(), res.headers().clone());
    (
        s,
        h,
        String::from_utf8_lossy(&res.into_body().collect().await.unwrap().to_bytes()).into_owned(),
    )
}

#[tokio::test]
async fn 返事のアーティファクトを版にして残し_履歴には最新だけを中身ごと渡す() {
    let (st, f) = env().await;
    let conv = st.store.add_conversation("画面の案", "pc").unwrap();
    st.store
        .add_message(
            &conv.id,
            "user",
            "ログイン画面の案を作って",
            None,
            None,
            "ok",
        )
        .unwrap();
    let (tx, _rx) = mpsc::channel(64);
    let m1 = chat::reply(&st, &conv.id, None, tx).await.unwrap();
    let arts = st.store.artifacts_in(&conv.id).unwrap();
    assert_eq!(arts.len(), 1);
    let a = &arts[0];
    assert_eq!(
        (a.title.as_str(), a.kind.as_str()),
        ("ログイン画面", "html")
    );
    assert_eq!(
        m1.text,
        format!(
            "案です。\n{}\n\n色は変えられます。",
            crate::artifact::marker(&a.id, 1)
        )
    );
    assert_eq!(
        st.store.artifact_body(&a.id, 1).unwrap().as_deref(),
        Some("<button>入る1</button>")
    );
    assert_eq!(
        st.store.artifact_versions(&a.id).unwrap()[0].message_id,
        Some(m1.id)
    );
    {
        let sent = f.lock().unwrap();
        // 上限を付けると DeepSeek が考える部分で使い切り、本文が空になる（2026-12-02）
        assert!(sent[0].get("max_tokens").is_none());
        assert!(
            sent[0]["messages"][0]["content"]
                .as_str()
                .unwrap()
                .contains("<artifact title="),
            "指示に書き方がある"
        );
    }
    // 直してもらう：同じ題名なので版 2。履歴には版 1 の中身を渡し、版 2 のあとは版 1 を短く書く
    st.store
        .add_message(&conv.id, "user", "ボタンを大きく", None, None, "ok")
        .unwrap();
    let (tx, _rx) = mpsc::channel(64);
    chat::reply(&st, &conv.id, None, tx).await.unwrap();
    assert_eq!(st.store.artifact_versions(&a.id).unwrap().len(), 2);
    assert_eq!(st.store.artifacts_in(&conv.id).unwrap().len(), 1);
    let second = f.lock().unwrap()[1].clone();
    let past = second["messages"][2]["content"]
        .as_str()
        .unwrap()
        .to_string();
    assert!(
        past.contains(
            "<artifact title=\"ログイン画面\" kind=\"html\">\n<button>入る1</button>\n</artifact>"
        ),
        "{past}"
    );
    st.store
        .add_message(&conv.id, "user", "もう一度", None, None, "ok")
        .unwrap();
    let (tx, _rx) = mpsc::channel(64);
    chat::reply(&st, &conv.id, None, tx).await.unwrap();
    let third = f.lock().unwrap()[2].clone();
    let all: Vec<&str> = third["messages"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|m| m["content"].as_str())
        .collect();
    assert!(
        all[2].contains("（アーティファクト「ログイン画面」の版 1。あとで書き直した）"),
        "{}",
        all[2]
    );
    assert!(all[4].contains("<button>入る2</button>"), "{}", all[4]);
    assert_eq!(
        all.iter().filter(|t| t.contains("<button>")).count(),
        1,
        "中身は 1 回だけ送る"
    );
}

#[tokio::test]
async fn 会話の中身にアーティファクトが出て_中身と見せる文書を読め_見せる文書は切り離して動かす() {
    let (st, _) = env().await;
    let conv = st.store.add_conversation("画面の案", "pc").unwrap();
    let (a, v) = st
        .store
        .save_artifact(&conv.id, "星", "svg", "<svg viewBox=\"0 0 1 1\"/>", true)
        .unwrap();
    let owner = format!("{OWNER_COOKIE}=owner");
    let (s, _, j) = call(
        &st,
        "GET",
        &format!("/api/conversations/{}", conv.id),
        &owner,
        false,
        None,
    )
    .await;
    assert_eq!(s, StatusCode::OK);
    let j: Value = serde_json::from_str(&j).unwrap();
    assert_eq!(j["artifacts"][0]["title"], "星");
    assert_eq!(j["artifacts"][0]["versions"][0]["version"], v);
    let (s, _, j) = call(
        &st,
        "GET",
        &format!("/api/artifacts/{}/{v}", a.id),
        &owner,
        false,
        None,
    )
    .await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(
        serde_json::from_str::<Value>(&j).unwrap()["body"],
        "<svg viewBox=\"0 0 1 1\"/>"
    );
    let (s, h, doc) = call(
        &st,
        "GET",
        &format!("/api/artifacts/{}/{v}/view", a.id),
        &owner,
        false,
        None,
    )
    .await;
    assert_eq!(s, StatusCode::OK);
    assert!(doc.contains("<body><svg viewBox=\"0 0 1 1\"/></body>"));
    let csp = h
        .get(header::CONTENT_SECURITY_POLICY)
        .unwrap()
        .to_str()
        .unwrap();
    assert!(
        csp.contains("sandbox allow-scripts") && csp.contains("connect-src 'none'"),
        "{csp}"
    );
    assert_eq!(h.get("x-frame-options").unwrap(), "SAMEORIGIN");
    assert!(
        h.get(header::CONTENT_TYPE)
            .unwrap()
            .to_str()
            .unwrap()
            .starts_with("text/html")
    );
    // ほかの道は今までどおり枠に入れさせない
    let (_, h, _) = call(
        &st,
        "GET",
        &format!("/api/artifacts/{}", a.id),
        &owner,
        false,
        None,
    )
    .await;
    assert_eq!(h.get("x-frame-options").unwrap(), "DENY");
    // 鍵がなければ見せない・ない版は 404
    let (s, _, _) = call(
        &st,
        "GET",
        &format!("/api/artifacts/{}/{v}/view", a.id),
        "x=y",
        false,
        None,
    )
    .await;
    assert_eq!(s, StatusCode::UNAUTHORIZED);
    let (s, _, _) = call(
        &st,
        "GET",
        &format!("/api/artifacts/{}/9/view", a.id),
        &owner,
        false,
        None,
    )
    .await;
    assert_eq!(s, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn 会話はvegaからもピン止めでき_一覧の先に出る() {
    let (st, _) = env().await;
    st.set_tailscale_login(Some("someone@example.com".into()));
    let token = crate::server::auth::new_secret();
    st.store
        .add_device("[端末名]", &crate::server::auth::hash_secret(&token))
        .unwrap();
    let vega = format!("{TOKEN_COOKIE}={token}");
    let old = st.store.add_conversation("古い", "pc").unwrap();
    st.store
        .conn()
        .execute(
            "UPDATE conversations SET updated_ms = 1 WHERE id = ?1",
            [&old.id],
        )
        .unwrap();
    st.store.add_conversation("新しい", "pc").unwrap();
    let (s, _, _) = call(
        &st,
        "PUT",
        &format!("/api/conversations/{}/pin", old.id),
        &vega,
        true,
        Some(json!({ "pinned": true })),
    )
    .await;
    assert_eq!(s, StatusCode::NO_CONTENT);
    let (_, _, j) = call(&st, "GET", "/api/conversations", &vega, true, None).await;
    let j: Value = serde_json::from_str(&j).unwrap();
    assert_eq!(j["conversations"][0]["title"], "古い");
    assert!(j["conversations"][0]["pinnedMs"].is_i64());
    assert!(j["conversations"][1]["pinnedMs"].is_null());
    let (s, _, _) = call(
        &st,
        "PUT",
        "/api/conversations/nope/pin",
        &vega,
        true,
        Some(json!({ "pinned": true })),
    )
    .await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    let (s, _, _) = call(
        &st,
        "PUT",
        &format!("/api/conversations/{}/pin", old.id),
        &vega,
        true,
        Some(json!({ "pinned": false })),
    )
    .await;
    assert_eq!(s, StatusCode::NO_CONTENT);
    assert!(
        st.store
            .conversation(&old.id)
            .unwrap()
            .unwrap()
            .pinned_ms
            .is_none()
    );
}

/// 考える部分だけで出力の上限に達し、本文がないまま止まる上流（2026-12-02 に本物の DeepSeek で起きた）
async fn only_thinking() -> impl IntoResponse {
    let mut out = String::new();
    out.push_str(&format!(
        "data: {}\n\n",
        json!({ "choices": [{ "delta": { "reasoning_content": "まず" } }] })
    ));
    out.push_str(&format!(
        "data: {}\n\n",
        json!({ "choices": [{ "delta": { "reasoning_content": "考える" } }] })
    ));
    out.push_str(&format!(
        "data: {}\n\n",
        json!({ "choices": [{ "delta": {}, "finish_reason": "length" }] })
    ));
    out.push_str("data: [DONE]\n\n");
    ([("content-type", "text/event-stream")], out)
}

#[tokio::test]
async fn 考えるだけで上限に達したら_理由を残し_考えている合図を1回送る() {
    let app = Router::new().route("/deepseek/chat/completions", post(only_thinking));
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
    let conv = st.store.add_conversation("試し", "pc").unwrap();
    st.store
        .add_message(&conv.id, "user", "画面を作って", None, None, "ok")
        .unwrap();
    let (tx, mut rx) = mpsc::channel(64);
    let m = chat::reply(&st, &conv.id, None, tx).await.unwrap();
    assert_eq!(
        (m.status.as_str(), m.text.as_str()),
        ("error", chat::CUT_EMPTY)
    );
    let mut events = Vec::new();
    while let Ok(e) = rx.try_recv() {
        events.push(e);
    }
    assert_eq!(events, vec![chat::Event::Thinking]);
}

#[test]
fn 終わった理由と考えている行を読む() {
    assert_eq!(
        chat::finish_of(r#"data: {"choices":[{"delta":{},"finish_reason":"length"}]}"#).as_deref(),
        Some("length")
    );
    assert_eq!(
        chat::finish_of(r#"data: {"choices":[{"delta":{"content":"a"}}]}"#),
        None
    );
    assert!(chat::is_reasoning(
        r#"data: {"choices":[{"delta":{"reasoning_content":"x"}}]}"#
    ));
    assert!(!chat::is_reasoning(
        r#"data: {"choices":[{"delta":{"content":"x"}}]}"#
    ));
}

#[tokio::test]
async fn 直して送り直すと後ろを消し_作り直すと最後の返事だけ入れ替え_探せる() {
    let (st, f) = env().await;
    let owner = format!("{OWNER_COOKIE}=owner");
    let (s, _, _) = call(
        &st,
        "POST",
        "/api/chat",
        &owner,
        false,
        Some(json!({ "text": "ログイン画面を作って" })),
    )
    .await;
    assert_eq!(s, StatusCode::OK);
    let conv = st.store.conversations(10).unwrap()[0].clone();
    call(
        &st,
        "POST",
        "/api/chat",
        &owner,
        false,
        Some(json!({ "conversationId": conv.id, "text": "色を変えて" })),
    )
    .await;
    let msgs = st.store.messages(&conv.id).unwrap();
    assert_eq!(msgs.len(), 4);
    // 作り直す：最後の返事だけを消して作り直す
    let (s, _, _) = call(
        &st,
        "POST",
        &format!("/api/conversations/{}/regenerate", conv.id),
        &owner,
        false,
        Some(json!({})),
    )
    .await;
    assert_eq!(s, StatusCode::OK);
    let after = st.store.messages(&conv.id).unwrap();
    assert_eq!(after.len(), 4);
    assert_eq!(after[2].id, msgs[2].id, "自分のひとことはそのまま");
    assert_ne!(after[3].text, msgs[3].text, "返事は作り直した");
    // 直して送り直す：最初のひとことを直すと、その後ろは消えて返事が 1 つだけになる
    let (s, _, _) = call(&st, "POST", "/api/chat", &owner, false, Some(json!({ "conversationId": conv.id, "text": "登録画面を作って", "editMessageId": msgs[0].id }))).await;
    assert_eq!(s, StatusCode::OK);
    let edited = st.store.messages(&conv.id).unwrap();
    assert_eq!(edited.len(), 2);
    assert_eq!(
        (edited[0].id, edited[0].text.as_str()),
        (msgs[0].id, "登録画面を作って")
    );
    assert_eq!(
        f.lock()
            .unwrap()
            .iter()
            .filter(|b| b["stream"] == true)
            .count(),
        4,
        "返事を頼んだのは 4 回（2 つ・作り直し・直し。題名の頼みは数えない）"
    );
    // 返事ではないひとことは直せない
    let (s, _, _) = call(
        &st,
        "POST",
        "/api/chat",
        &owner,
        false,
        Some(json!({ "conversationId": conv.id, "text": "x", "editMessageId": edited[1].id })),
    )
    .await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    // 探す：ひとことの文字と題名に当たる。% は特別な字にしない
    let (s, _, j) = call(
        &st,
        "GET",
        "/api/conversations/search?q=%E7%99%BB%E9%8C%B2",
        &owner,
        false,
        None,
    )
    .await;
    assert_eq!(s, StatusCode::OK);
    let j: Value = serde_json::from_str(&j).unwrap();
    assert_eq!(j["results"][0]["conversation"]["id"], conv.id.as_str());
    assert!(
        j["results"][0]["message"]["snippet"]
            .as_str()
            .unwrap()
            .contains("登録")
    );
    let (_, _, j) = call(
        &st,
        "GET",
        "/api/conversations/search?q=%25",
        &owner,
        false,
        None,
    )
    .await;
    assert_eq!(
        serde_json::from_str::<Value>(&j).unwrap()["results"]
            .as_array()
            .unwrap()
            .len(),
        0
    );
    // 止める：頼みを受けて、次の返事の途中で見る
    let (s, _, _) = call(
        &st,
        "POST",
        &format!("/api/conversations/{}/stop", conv.id),
        &owner,
        false,
        None,
    )
    .await;
    assert_eq!(s, StatusCode::NO_CONTENT);
    assert!(st.chat_stop_requested(&conv.id, true));
    assert!(st.chat_stop_requested(&conv.id, false));
    assert!(!st.chat_stop_requested(&conv.id, true));
}

#[test]
fn 当たった所の前後を短く切る() {
    let t = format!("{}登録画面{}", "あ".repeat(50), "い".repeat(50));
    let s = crate::server::chat::snippet(&t, "登録");
    assert!(s.starts_with('…') && s.ends_with('…') && s.contains("登録画面"));
    assert_eq!(crate::server::chat::snippet("短い\n文", "文"), "短い 文");
}

#[tokio::test]
async fn 画像の写しは返事の出典にある_https_だけ() {
    let (st, _f) = env().await;
    let owner = format!("{OWNER_COOKIE}=owner");
    let (s, _, _) = call(
        &st,
        "GET",
        "/api/search-image?url=http%3A%2F%2Fi.example%2Fa.png",
        &owner,
        false,
        None,
    )
    .await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    // 返事に書いていない URL は取りに行かない
    let (s, _, _) = call(
        &st,
        "GET",
        "/api/search-image?url=https%3A%2F%2Fi.example%2Fa.png",
        &owner,
        false,
        None,
    )
    .await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    let c = st.store.add_conversation("写真", "pc").unwrap();
    st.store
        .add_message(
            &c.id,
            "assistant",
            &format!(
                "どうぞ{}\n- {}https://i.example/a.png",
                crate::search::SOURCES_HEAD,
                crate::search::IMAGE_MARK
            ),
            None,
            None,
            "ok",
        )
        .unwrap();
    assert!(
        st.store
            .assistant_mentions(&format!(
                "{}https://i.example/a.png",
                crate::search::IMAGE_MARK
            ))
            .unwrap()
    );
    assert!(
        !st.store
            .assistant_mentions(&format!(
                "{}https://i.example/b.png",
                crate::search::IMAGE_MARK
            ))
            .unwrap()
    );
    // 鍵のない人は使えない
    let (s, _, _) = call(
        &st,
        "GET",
        "/api/search-image?url=https%3A%2F%2Fi.example%2Fa.png",
        "",
        false,
        None,
    )
    .await;
    assert_ne!(s, StatusCode::OK);
}

#[tokio::test]
async fn 画像は置いて印を残し_画像を読めるモデルに中身ごと渡す_pdf_は種類で断る() {
    use base64::Engine as _;
    let f: F = Arc::default();
    let app = Router::new()
        .route("/moonshotai/chat/completions", post(completions))
        .route("/deepseek/chat/completions", post(completions))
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
    let owner = format!("{OWNER_COOKIE}=owner");
    // 1×1 の PNG の頭（中身の頭で画像と決める）
    let png = [0x89u8, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A, 1, 2, 3];
    let b64 = base64::engine::general_purpose::STANDARD.encode(png);
    let body =
        json!({ "text": "これは何の画面？", "files": [{ "name": "画面.png", "data": b64 }] });
    let (s, _, _) = call(&st, "POST", "/api/chat", &owner, false, Some(body)).await;
    assert_eq!(s, StatusCode::OK);
    let conv = st.store.conversations(10).unwrap().remove(0);
    let msgs = st.store.messages(&conv.id).unwrap();
    let parts = crate::upload::parts(&msgs[0].text);
    let (id, name) = parts.iter().find_map(|p| p.1.clone()).expect("印が残る");
    assert_eq!(name, "画面.png");
    assert_eq!(st.store.upload(&id).unwrap().unwrap().data, png);
    // DeepSeek を選んでいても、画像のある回は Kimi に頼み、返事にもそのモデルを残す
    assert_eq!(msgs[1].model.as_deref(), Some(crate::upload::VISION_MODEL));
    {
        let sent = f.lock().unwrap();
        let user = sent[0]["messages"]
            .as_array()
            .unwrap()
            .iter()
            .find(|m| m["role"] == "user")
            .unwrap()
            .clone();
        assert_eq!(
            user["content"][0],
            json!({ "type": "text", "text": "これは何の画面？" })
        );
        assert_eq!(
            user["content"][1]["image_url"]["url"],
            json!(format!("data:image/png;base64,{b64}"))
        );
        assert_eq!(sent[0]["model"], json!("kimi-k3.1-pro"));
    }
    // 置いた画像は鍵のある人だけが見られる
    let (s, h, _) = call(
        &st,
        "GET",
        &format!("/api/uploads/{id}"),
        &owner,
        false,
        None,
    )
    .await;
    assert_eq!(
        (s, h[header::CONTENT_TYPE].to_str().unwrap()),
        (StatusCode::OK, "image/png")
    );
    let (s, _, _) = call(&st, "GET", &format!("/api/uploads/{id}"), "", false, None).await;
    assert_ne!(s, StatusCode::OK);
    // 画像でも PDF でもないもの・壊れた PDF は断る
    let exe = base64::engine::general_purpose::STANDARD.encode(b"MZ\x90\x00");
    let (s, _, b) = call(
        &st,
        "POST",
        "/api/chat",
        &owner,
        false,
        Some(json!({ "text": "", "files": [{ "name": "a.exe", "data": exe }] })),
    )
    .await;
    assert_eq!(s, StatusCode::BAD_REQUEST, "{b}");
    let pdf = base64::engine::general_purpose::STANDARD.encode(b"%PDF-1.7\nbroken");
    let (s, _, _) = call(
        &st,
        "POST",
        "/api/chat",
        &owner,
        false,
        Some(json!({ "text": "", "files": [{ "name": "a.pdf", "data": pdf }] })),
    )
    .await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn ローカルのモデルで話しているときは画像を外のモデルへ回さない() {
    use base64::Engine as _;
    let f: F = Arc::default();
    let app = Router::new()
        .route("/moonshotai/chat/completions", post(completions))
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
    let owner = format!("{OWNER_COOKIE}=owner");
    let png = [0x89u8, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A, 1, 2, 3];
    let b64 = base64::engine::general_purpose::STANDARD.encode(png);
    let body = json!({
        "text": "これは何の画面？",
        "model": "local/altair-qwen3_8b:32k",
        "files": [{ "name": "画面.png", "data": b64 }]
    });
    let (s, _, _) = call(&st, "POST", "/api/chat", &owner, false, Some(body)).await;
    assert_eq!(s, StatusCode::OK);
    let conv = st.store.conversations(10).unwrap().remove(0);
    let msgs = st.store.messages(&conv.id).unwrap();
    // 画像を読めないローカルのモデル（能力の表にない＝分からない）なので、Kimi にも送らずに断りを残す
    assert!(f.lock().unwrap().is_empty(), "どのモデルにも送らない");
    assert!(
        msgs[1].text.contains("画像を読めません"),
        "{}",
        msgs[1].text
    );
    // 題名・記憶の候補も、ローカルのモデルで話した会話ならローカルのモデルで作る（能力の表にある＝使えると分かったもの）
    st.store
        .put_model_caps(
            &crate::ai::capability::ModelCaps {
                context_tokens: crate::ai::capability::Fact::known(
                    32_768,
                    crate::ai::capability::Source::Provider,
                    Some(1),
                ),
                ..crate::ai::capability::ModelCaps::new("local/altair-qwen3_8b:32k")
            },
            crate::ai::capability::Source::Provider,
            1,
        )
        .unwrap();
    st.store
        .add_message(
            &conv.id,
            "assistant",
            "ok",
            Some("local/altair-qwen3_8b:32k"),
            None,
            "ok",
        )
        .unwrap();
    assert_eq!(
        crate::ai::side_model(&st, &conv.id, false),
        "local/altair-qwen3_8b:32k"
    );
    let other = st.store.add_conversation("[題名]", "chat").unwrap();
    assert_eq!(
        crate::ai::side_model(&st, &other.id, false),
        crate::opencode::config::DEFAULT_MODEL
    );
}
