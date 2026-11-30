//! 内蔵サーバーのテスト（誰からの要求を受けるか・ヘッダー・画面の道・本物のソケット）

use super::auth::{self, CSRF_HEADER, OWNER_COOKIE, TOKEN_COOKIE, TS_LOGIN_HEADER};
use super::*;
use crate::settings::{AppIcon, HomeLook, Look, Theme};
use axum::body::Body;
use axum::extract::ConnectInfo;
use axum::http::{HeaderMap, Request, StatusCode, header};
use http_body_util::BodyExt;
use serde_json::{Value, json};
use tower::ServiceExt;

const OWNER: &str = "owner-key-for-test";
const LOOPBACK: [u8; 4] = [127, 0, 0, 1];
const LOGIN: &str = "someone@example.com";

fn state() -> Shared {
    AppState::new(Store::open_in_memory().unwrap(), Settings::default(), None, Some(OWNER.into()))
}

fn get(path: &str) -> axum::http::request::Builder {
    Request::builder().method("GET").uri(path)
}

async fn send(st: &Shared, from: [u8; 4], builder: axum::http::request::Builder, body: Body) -> (StatusCode, HeaderMap, Value) {
    let mut r = builder.body(body).unwrap();
    r.extensions_mut().insert(ConnectInfo(SocketAddr::from((from, 50000))));
    let res = router(st.clone()).oneshot(r).await.unwrap();
    let (status, headers) = (res.status(), res.headers().clone());
    let bytes = res.into_body().collect().await.unwrap().to_bytes();
    (status, headers, serde_json::from_slice(&bytes).unwrap_or(Value::Null))
}

fn owner_cookie() -> String {
    format!("{OWNER_COOKIE}={OWNER}")
}

#[tokio::test]
async fn ping_は鍵なしで答え_守りのヘッダーを付ける() {
    let (s, h, j) = send(&state(), LOOPBACK, get("/api/ping"), Body::empty()).await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(j["app"], "Altair");
    assert_eq!(j["version"], crate::VERSION);
    assert_eq!(h["x-content-type-options"], "nosniff");
    assert_eq!(h["x-frame-options"], "DENY");
    assert_eq!(h["referrer-policy"], "no-referrer");
}

#[tokio::test]
async fn この_pc_の外からの接続は断る() {
    for from in [[192, 168, 1, 20], [100, 64, 0, 7]] {
        let (s, _, j) = send(&state(), from, get("/api/ping"), Body::empty()).await;
        assert_eq!(s, StatusCode::FORBIDDEN, "{from:?}");
        assert_eq!(j["error"]["code"], "forbidden");
    }
}

#[tokio::test]
async fn 鍵がなければ_401_で_日本語の理由を返す() {
    let (s, _, j) = send(&state(), LOOPBACK, get("/api/me"), Body::empty()).await;
    assert_eq!(s, StatusCode::UNAUTHORIZED);
    assert_eq!(j["error"]["code"], "unauthorized");
    assert!(j["error"]["message"].as_str().unwrap().contains("ペアリング"));
}

#[tokio::test]
async fn 窓の鍵を持って来たら持ち主() {
    let st = state();
    let (s, _, j) = send(&st, LOOPBACK, get("/api/me").header(header::COOKIE, owner_cookie()), Body::empty()).await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(j["owner"], true);

    let (s, _, _) = send(&st, LOOPBACK, get("/api/me").header(header::COOKIE, format!("{OWNER_COOKIE}=wrong")), Body::empty()).await;
    assert_eq!(s, StatusCode::UNAUTHORIZED);

    // 鍵を持たない起動（テストや CLI）では、誰も持ち主にならない
    let keyless = AppState::new(Store::open_in_memory().unwrap(), Settings::default(), None, None);
    let (s, _, _) = send(&keyless, LOOPBACK, get("/api/me").header(header::COOKIE, owner_cookie()), Body::empty()).await;
    assert_eq!(s, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn tailscale_serve_を通った要求は_窓の鍵を持っていても持ち主にしない() {
    let st = state();
    st.set_tailscale_login(Some(LOGIN.into()));
    let b = get("/api/me").header(header::COOKIE, owner_cookie()).header(TS_LOGIN_HEADER, LOGIN);
    let (s, _, _) = send(&st, LOOPBACK, b, Body::empty()).await;
    assert_eq!(s, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn tailscale_のログインが自分でなければ断る() {
    let st = state();
    // 自分のログインがまだ分からないうちは、Serve からの要求をすべて断る
    let (s, _, _) = send(&st, LOOPBACK, get("/api/ping").header(TS_LOGIN_HEADER, LOGIN), Body::empty()).await;
    assert_eq!(s, StatusCode::FORBIDDEN);

    st.set_tailscale_login(Some(LOGIN.into()));
    let (s, _, _) = send(&st, LOOPBACK, get("/api/ping").header(TS_LOGIN_HEADER, "other@example.com"), Body::empty()).await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    // 大文字と小文字の違いは同じとみなす
    let (s, _, _) = send(&st, LOOPBACK, get("/api/ping").header(TS_LOGIN_HEADER, "Someone@Example.com"), Body::empty()).await;
    assert_eq!(s, StatusCode::OK);
}

#[tokio::test]
async fn ペアリングした端末の鍵で使え_解除したらすぐ使えない() {
    let st = state();
    st.set_tailscale_login(Some(LOGIN.into()));
    let token = auth::new_secret();
    let id = st.store.add_device("[端末名]", &auth::hash_secret(&token)).unwrap();

    let by_cookie = get("/api/me").header(header::COOKIE, format!("{TOKEN_COOKIE}={token}")).header(TS_LOGIN_HEADER, LOGIN);
    let (s, _, j) = send(&st, LOOPBACK, by_cookie, Body::empty()).await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!((j["owner"].clone(), j["deviceName"].clone()), (json!(false), json!("[端末名]")));
    assert!(st.store.devices().unwrap()[0].last_used_ms.is_some());

    let by_bearer = get("/api/me").header(header::AUTHORIZATION, format!("Bearer {token}")).header(TS_LOGIN_HEADER, LOGIN);
    let (s, _, _) = send(&st, LOOPBACK, by_bearer, Body::empty()).await;
    assert_eq!(s, StatusCode::OK);

    st.store.remove_device(id).unwrap();
    let again = get("/api/me").header(header::COOKIE, format!("{TOKEN_COOKIE}={token}")).header(TS_LOGIN_HEADER, LOGIN);
    let (s, _, _) = send(&st, LOOPBACK, again, Body::empty()).await;
    assert_eq!(s, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn 状態を変える呼び出しは_x_altair_のヘッダーが要る() {
    let st = state();
    let look = json!({ "home": "simple", "icon": "C", "theme": "dark" }).to_string();
    let put = || Request::builder().method("PUT").uri("/api/settings/look").header(header::COOKIE, owner_cookie()).header(header::CONTENT_TYPE, "application/json");

    let (s, _, _) = send(&st, LOOPBACK, put(), Body::from(look.clone())).await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    assert_eq!(st.settings().look, Look::default(), "断ったときは変えない");

    let seen = Arc::new(std::sync::Mutex::new(Vec::new()));
    let seen2 = seen.clone();
    st.on_look_changed(move |l| seen2.lock().unwrap().push(l));
    let (s, _, j) = send(&st, LOOPBACK, put().header(CSRF_HEADER, "1"), Body::from(look)).await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(j["home"], "simple");
    let expected = Look { home: HomeLook::Simple, icon: AppIcon::C, theme: Theme::Dark };
    assert_eq!(st.settings().look, expected);
    assert_eq!(*seen.lock().unwrap(), vec![expected], "窓にも知らせる");

    let (s, _, j) = send(&st, LOOPBACK, get("/api/settings/look").header(header::COOKIE, owner_cookie()), Body::empty()).await;
    assert_eq!((s, j["icon"].clone()), (StatusCode::OK, json!("C")));
}

#[tokio::test]
async fn 見た目を変えたら設定のファイルに書く() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("settings.json");
    let st = AppState::new(Store::open_in_memory().unwrap(), Settings::default(), Some(path.clone()), Some(OWNER.into()));
    let b = Request::builder()
        .method("PUT")
        .uri("/api/settings/look")
        .header(header::COOKIE, owner_cookie())
        .header(CSRF_HEADER, "1")
        .header(header::CONTENT_TYPE, "application/json");
    let (s, _, _) = send(&st, LOOPBACK, b, Body::from(r#"{"home":"simple"}"#)).await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(Settings::load(&path).unwrap().look.home, HomeLook::Simple);
}

#[tokio::test]
async fn ない_api_は_json_の_404() {
    let (s, _, j) = send(&state(), LOOPBACK, get("/api/nothing/here"), Body::empty()).await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    assert_eq!(j["error"]["code"], "not_found");
}

#[tokio::test]
async fn 画面の道() {
    let st = state();
    let (s, _, _) = send(&st, LOOPBACK, get("/assets/nothing.js"), Body::empty()).await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    let (s, _, _) = send(&st, LOOPBACK, Request::builder().method("POST").uri("/").header(CSRF_HEADER, "1"), Body::empty()).await;
    assert_eq!(s, StatusCode::METHOD_NOT_ALLOWED);

    // web/dist は vite build のあとにだけある（cargo test が先に走ることもある）。あるときは中身も確かめる
    let (s, h, _) = send(&st, LOOPBACK, get("/tasks"), Body::empty()).await;
    if web::has_index() {
        assert_eq!(s, StatusCode::OK);
        assert!(h[header::CONTENT_TYPE].to_str().unwrap().starts_with("text/html"));
        assert!(h[header::CONTENT_SECURITY_POLICY].to_str().unwrap().contains("default-src 'self'"));
        assert_eq!(h[header::CACHE_CONTROL], "no-cache");
    } else {
        assert_eq!(s, StatusCode::NOT_FOUND);
    }
}

#[tokio::test]
async fn 本物のソケットで_127_0_0_1_で待ち_止めたら閉じる() {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let srv = start(state(), 0).await.unwrap();
    let port = srv.port();

    let mut s = tokio::net::TcpStream::connect((Ipv4Addr::LOCALHOST, port)).await.unwrap();
    s.write_all(b"GET /api/ping HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\n\r\n").await.unwrap();
    let mut buf = Vec::new();
    s.read_to_end(&mut buf).await.unwrap();
    let text = String::from_utf8_lossy(&buf);
    assert!(text.starts_with("HTTP/1.1 200"), "{text}");
    assert!(text.contains(r#""app":"Altair""#), "{text}");

    // 同じ番号ではもう 1 つ待てない（2 つ目の Altair は起動時に気づく）
    assert!(start(state(), port).await.is_err());

    srv.stop().await;
    assert!(tokio::net::TcpStream::connect((Ipv4Addr::LOCALHOST, port)).await.is_err());
}
