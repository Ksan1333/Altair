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

#[tokio::test]
async fn 支出は日本時間の月で集計して円にし_月額の契約は合計にだけ入れる() {
    use crate::clock::jst;
    use crate::db::UsageRecord;
    use crate::pricing::Usage;
    let st = state();
    crate::db::add_task(&st.store, "t1", "[作業の名前]", Some("ses_a"), None);
    let rec = |at_ms: i64, model: &str, task: Option<&str>, usd: f64, hit: i64, miss: i64, status: &'static str| UsageRecord {
        at_ms,
        provider: "deepseek".into(),
        model: model.into(),
        task_id: task.map(Into::into),
        usage: Usage { hit, miss, output: 10, ..Default::default() },
        usd,
        status,
        ..Default::default()
    };
    // 11 月の分：2 回と、上限で断った 1 回。12 月 1 日 0 時半（日本時間）は UTC では 11 月だが、12 月に入れる
    st.store.record_usage(&rec(jst(2026, 11, 30, 23, 0), "deepseek-flash", Some("t1"), 0.01, 900, 100, "ok")).unwrap();
    st.store.record_usage(&rec(jst(2026, 11, 2, 10, 0), "deepseek-v4-pro", None, 0.02, 0, 1000, "ok")).unwrap();
    st.store.record_usage(&rec(jst(2026, 11, 30, 23, 30), "deepseek-flash", Some("t1"), 0.0, 0, 0, "refused")).unwrap();
    st.store.record_usage(&rec(jst(2026, 12, 1, 0, 30), "deepseek-flash", None, 1.0, 0, 0, "ok")).unwrap();
    st.store.add_subscription("[契約]", 3000, jst(2026, 10, 1, 0, 0), None).unwrap();

    let (s, _, j) = send(&st, LOOPBACK, get("/api/spend?month=2026-11").header(header::COOKIE, owner_cookie()), Body::empty()).await;
    assert_eq!(s, StatusCode::OK);
    let num = |v: &Value| v.as_f64().unwrap();
    assert_eq!(j["month"], "2026-11");
    assert!((num(&j["apiYen"]) - 0.03 * 159.0).abs() < 1e-9);
    assert_eq!(j["subscriptionsYen"], 3000);
    assert!((num(&j["totalYen"]) - (3000.0 + 0.03 * 159.0)).abs() < 1e-9);
    assert!((num(&j["remainingYen"]) - (5000.0 - 0.03 * 159.0)).abs() < 1e-9, "月の上限の残りは API の分だけで見る");
    assert_eq!((j["calls"].clone(), j["refused"].clone(), j["uncounted"].clone()), (json!(2), json!(1), json!(0)));
    assert!((num(&j["hitRate"]) - 900.0 / 2000.0).abs() < 1e-12);
    let days: Vec<_> = j["byDay"].as_array().unwrap().iter().map(|d| d["day"].as_str().unwrap()).collect();
    assert_eq!(days, vec!["2026-11-02", "2026-11-30"]);
    assert_eq!(j["byModel"][0]["model"], "deepseek-v4-pro");
    assert_eq!(j["byModel"][0]["hitRate"], 0.0);
    assert_eq!((j["byTask"][0]["title"].clone(), j["byTask"][0]["calls"].clone()), (json!("[作業の名前]"), json!(1)));
    assert_eq!(j["subscriptions"][0]["name"], "[契約]");
    assert_eq!(j["budget"], json!({ "monthlyYen": 5000, "taskYen": 300 }));

    // 形の違う月は断る。鍵がなければ見せない
    let (s, _, _) = send(&st, LOOPBACK, get("/api/spend?month=2026-13").header(header::COOKIE, owner_cookie()), Body::empty()).await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    let (s, _, _) = send(&st, LOOPBACK, get("/api/spend"), Body::empty()).await;
    assert_eq!(s, StatusCode::UNAUTHORIZED);
    // 月を指定しなければ今月（記録がなくても形はそろう）
    let (s, _, j) = send(&st, LOOPBACK, get("/api/spend").header(header::COOKIE, owner_cookie()), Body::empty()).await;
    assert_eq!(s, StatusCode::OK);
    let (y, m) = crate::clock::month_jst(crate::now_ms());
    assert_eq!(j["month"], format!("{y:04}-{m:02}"));
    assert!(j["byDay"].is_array() && j["usedRatio"].is_number());
}

#[tokio::test]
async fn 月額の契約を足して変えて消せる() {
    let st = state();
    let req = |method: &str, uri: &str| {
        Request::builder()
            .method(method)
            .uri(uri)
            .header(header::COOKIE, owner_cookie())
            .header(CSRF_HEADER, "1")
            .header(header::CONTENT_TYPE, "application/json")
    };
    let body = json!({ "name": " [契約] ", "monthlyYen": 3000, "startedMs": 1 }).to_string();
    let no_csrf = Request::builder().method("POST").uri("/api/subscriptions").header(header::COOKIE, owner_cookie()).header(header::CONTENT_TYPE, "application/json");
    assert_eq!(send(&st, LOOPBACK, no_csrf, Body::from(body.clone())).await.0, StatusCode::FORBIDDEN);

    let (s, _, j) = send(&st, LOOPBACK, req("POST", "/api/subscriptions"), Body::from(body)).await;
    assert_eq!(s, StatusCode::CREATED);
    assert_eq!(j["name"], "[契約]", "前後の空白は取る");
    let id = j["id"].as_i64().unwrap();
    let changed = json!({ "name": "[契約]", "monthlyYen": 1600, "startedMs": 1, "endedMs": 2 }).to_string();
    let (s, _, j) = send(&st, LOOPBACK, req("PUT", &format!("/api/subscriptions/{id}")), Body::from(changed.clone())).await;
    assert_eq!((s, j["monthlyYen"].clone()), (StatusCode::OK, json!(1600)));
    let (s, _, j) = send(&st, LOOPBACK, get("/api/subscriptions").header(header::COOKIE, owner_cookie()), Body::empty()).await;
    assert_eq!((s, j.as_array().unwrap().len(), j[0]["endedMs"].clone()), (StatusCode::OK, 1, json!(2)));

    for bad in [
        json!({ "name": "", "monthlyYen": 1, "startedMs": 1 }),
        json!({ "name": "x".repeat(61), "monthlyYen": 1, "startedMs": 1 }),
        json!({ "name": "x", "monthlyYen": -1, "startedMs": 1 }),
        json!({ "name": "x", "monthlyYen": 1, "startedMs": 0 }),
        json!({ "name": "x", "monthlyYen": 1, "startedMs": 5, "endedMs": 4 }),
    ] {
        let (s, _, j) = send(&st, LOOPBACK, req("POST", "/api/subscriptions"), Body::from(bad.to_string())).await;
        assert_eq!((s, j["error"]["code"].clone()), (StatusCode::BAD_REQUEST, json!("bad_request")), "{bad}");
    }
    assert_eq!(send(&st, LOOPBACK, req("PUT", "/api/subscriptions/999"), Body::from(changed)).await.0, StatusCode::NOT_FOUND);
    assert_eq!(send(&st, LOOPBACK, req("DELETE", &format!("/api/subscriptions/{id}")), Body::empty()).await.0, StatusCode::NO_CONTENT);
    assert_eq!(send(&st, LOOPBACK, req("DELETE", &format!("/api/subscriptions/{id}")), Body::empty()).await.0, StatusCode::NOT_FOUND);
    assert!(st.store.subscriptions().unwrap().is_empty());
}
