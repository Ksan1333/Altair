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
    AppState::new(
        Store::open_in_memory().unwrap(),
        Settings::default(),
        None,
        Some(OWNER.into()),
    )
}

fn get(path: &str) -> axum::http::request::Builder {
    Request::builder().method("GET").uri(path)
}

async fn send(
    st: &Shared,
    from: [u8; 4],
    builder: axum::http::request::Builder,
    body: Body,
) -> (StatusCode, HeaderMap, Value) {
    let mut r = builder.body(body).unwrap();
    r.extensions_mut()
        .insert(ConnectInfo(SocketAddr::from((from, 50000))));
    let res = router(st.clone()).oneshot(r).await.unwrap();
    let (status, headers) = (res.status(), res.headers().clone());
    let bytes = res.into_body().collect().await.unwrap().to_bytes();
    (
        status,
        headers,
        serde_json::from_slice(&bytes).unwrap_or(Value::Null),
    )
}

/// JSON ではない応答（画像など）をそのまま読む
async fn send_raw(
    st: &Shared,
    from: [u8; 4],
    builder: axum::http::request::Builder,
    body: Body,
) -> (StatusCode, HeaderMap, Vec<u8>) {
    let mut r = builder.body(body).unwrap();
    r.extensions_mut()
        .insert(ConnectInfo(SocketAddr::from((from, 50000))));
    let res = router(st.clone()).oneshot(r).await.unwrap();
    let (status, headers) = (res.status(), res.headers().clone());
    let bytes = res.into_body().collect().await.unwrap().to_bytes().to_vec();
    (status, headers, bytes)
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
    assert!(
        j["error"]["message"]
            .as_str()
            .unwrap()
            .contains("ペアリング")
    );
}

#[tokio::test]
async fn 窓の鍵を持って来たら持ち主() {
    let st = state();
    let (s, _, j) = send(
        &st,
        LOOPBACK,
        get("/api/me").header(header::COOKIE, owner_cookie()),
        Body::empty(),
    )
    .await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(j["owner"], true);

    let (s, _, _) = send(
        &st,
        LOOPBACK,
        get("/api/me").header(header::COOKIE, format!("{OWNER_COOKIE}=wrong")),
        Body::empty(),
    )
    .await;
    assert_eq!(s, StatusCode::UNAUTHORIZED);

    // 鍵を持たない起動（テストや CLI）では、誰も持ち主にならない
    let keyless = AppState::new(
        Store::open_in_memory().unwrap(),
        Settings::default(),
        None,
        None,
    );
    let (s, _, _) = send(
        &keyless,
        LOOPBACK,
        get("/api/me").header(header::COOKIE, owner_cookie()),
        Body::empty(),
    )
    .await;
    assert_eq!(s, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn tailscale_serve_を通った要求は_窓の鍵を持っていても持ち主にしない() {
    let st = state();
    st.set_tailscale_login(Some(LOGIN.into()));
    let b = get("/api/me")
        .header(header::COOKIE, owner_cookie())
        .header(TS_LOGIN_HEADER, LOGIN);
    let (s, _, _) = send(&st, LOOPBACK, b, Body::empty()).await;
    assert_eq!(s, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn tailscale_のログインが自分でなければ断る() {
    let st = state();
    // 自分のログインがまだ分からないうちは、Serve からの要求をすべて断る
    let (s, _, _) = send(
        &st,
        LOOPBACK,
        get("/api/ping").header(TS_LOGIN_HEADER, LOGIN),
        Body::empty(),
    )
    .await;
    assert_eq!(s, StatusCode::FORBIDDEN);

    st.set_tailscale_login(Some(LOGIN.into()));
    let (s, _, _) = send(
        &st,
        LOOPBACK,
        get("/api/ping").header(TS_LOGIN_HEADER, "other@example.com"),
        Body::empty(),
    )
    .await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    // 大文字と小文字の違いは同じとみなす
    let (s, _, _) = send(
        &st,
        LOOPBACK,
        get("/api/ping").header(TS_LOGIN_HEADER, "Someone@Example.com"),
        Body::empty(),
    )
    .await;
    assert_eq!(s, StatusCode::OK);
}

#[tokio::test]
async fn ペアリングした端末の鍵で使え_解除したらすぐ使えない() {
    let st = state();
    st.set_tailscale_login(Some(LOGIN.into()));
    let token = auth::new_secret();
    let id = st
        .store
        .add_device("[端末名]", &auth::hash_secret(&token))
        .unwrap();

    let by_cookie = get("/api/me")
        .header(header::COOKIE, format!("{TOKEN_COOKIE}={token}"))
        .header(TS_LOGIN_HEADER, LOGIN);
    let (s, _, j) = send(&st, LOOPBACK, by_cookie, Body::empty()).await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(
        (j["owner"].clone(), j["deviceName"].clone()),
        (json!(false), json!("[端末名]"))
    );
    assert!(st.store.devices().unwrap()[0].last_used_ms.is_some());

    let by_bearer = get("/api/me")
        .header(header::AUTHORIZATION, format!("Bearer {token}"))
        .header(TS_LOGIN_HEADER, LOGIN);
    let (s, _, _) = send(&st, LOOPBACK, by_bearer, Body::empty()).await;
    assert_eq!(s, StatusCode::OK);

    st.store.remove_device(id).unwrap();
    let again = get("/api/me")
        .header(header::COOKIE, format!("{TOKEN_COOKIE}={token}"))
        .header(TS_LOGIN_HEADER, LOGIN);
    let (s, _, _) = send(&st, LOOPBACK, again, Body::empty()).await;
    assert_eq!(s, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn 状態を変える呼び出しは_x_altair_のヘッダーが要る() {
    let st = state();
    let look = json!({ "home": "simple", "icon": "C", "theme": "dark" }).to_string();
    let put = || {
        Request::builder()
            .method("PUT")
            .uri("/api/settings/look")
            .header(header::COOKIE, owner_cookie())
            .header(header::CONTENT_TYPE, "application/json")
    };

    let (s, _, _) = send(&st, LOOPBACK, put(), Body::from(look.clone())).await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    assert_eq!(st.settings().look, Look::default(), "断ったときは変えない");

    let seen = Arc::new(std::sync::Mutex::new(Vec::new()));
    let seen2 = seen.clone();
    st.on_look_changed(move |l| seen2.lock().unwrap().push(l));
    let (s, _, j) = send(
        &st,
        LOOPBACK,
        put().header(CSRF_HEADER, "1"),
        Body::from(look),
    )
    .await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(j["home"], "simple");
    let expected = Look {
        home: HomeLook::Simple,
        icon: AppIcon::C,
        theme: Theme::Dark,
        ..Default::default()
    };
    assert_eq!(st.settings().look, expected);
    assert_eq!(*seen.lock().unwrap(), vec![expected], "窓にも知らせる");

    let (s, _, j) = send(
        &st,
        LOOPBACK,
        get("/api/settings/look").header(header::COOKIE, owner_cookie()),
        Body::empty(),
    )
    .await;
    assert_eq!((s, j["icon"].clone()), (StatusCode::OK, json!("C")));
}

#[tokio::test]
async fn 見た目を変えたら設定のファイルに書く() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("settings.json");
    let st = AppState::new(
        Store::open_in_memory().unwrap(),
        Settings::default(),
        Some(path.clone()),
        Some(OWNER.into()),
    );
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
async fn モデルの設定でゼロ円だけの切り替えを保存する() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("settings.json");
    let st = AppState::new(
        Store::open_in_memory().unwrap(),
        Settings::default(),
        Some(path.clone()),
        Some(OWNER.into()),
    );
    st.set_tailscale_login(Some(LOGIN.into()));
    let token = auth::new_secret();
    st.store
        .add_device("[端末名]", &auth::hash_secret(&token))
        .unwrap();
    let device = format!("{TOKEN_COOKIE}={token}");
    // Vega からは変えられない
    let (s, _, _) = send(
        &st,
        LOOPBACK,
        json_req("PUT", "/api/models/free-only", &device).header(TS_LOGIN_HEADER, LOGIN),
        Body::from(r#"{"freeOnly":true}"#),
    )
    .await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    assert!(!st.settings().free_only);
    // PC の窓から変えると、返り値・設定・一覧に出る
    let (s, _, j) = send(
        &st,
        LOOPBACK,
        json_req("PUT", "/api/models/free-only", &owner_cookie()),
        Body::from(r#"{"freeOnly":true}"#),
    )
    .await;
    assert_eq!((s, j["freeOnly"].clone()), (StatusCode::OK, json!(true)));
    assert!(Settings::load(&path).unwrap().free_only);
    let (s, _, j) = send(
        &st,
        LOOPBACK,
        get("/api/models").header(header::COOKIE, owner_cookie()),
        Body::empty(),
    )
    .await;
    assert_eq!((s, j["freeOnly"].clone()), (StatusCode::OK, json!(true)));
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
    let (s, _, _) = send(
        &st,
        LOOPBACK,
        Request::builder()
            .method("POST")
            .uri("/")
            .header(CSRF_HEADER, "1"),
        Body::empty(),
    )
    .await;
    assert_eq!(s, StatusCode::METHOD_NOT_ALLOWED);

    // web/dist は vite build のあとにだけある（cargo test が先に走ることもある）。あるときは中身も確かめる
    let (s, h, _) = send(&st, LOOPBACK, get("/tasks"), Body::empty()).await;
    if web::has_index() {
        assert_eq!(s, StatusCode::OK);
        assert!(
            h[header::CONTENT_TYPE]
                .to_str()
                .unwrap()
                .starts_with("text/html")
        );
        assert!(
            h[header::CONTENT_SECURITY_POLICY]
                .to_str()
                .unwrap()
                .contains("default-src 'self'")
        );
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

    let mut s = tokio::net::TcpStream::connect((Ipv4Addr::LOCALHOST, port))
        .await
        .unwrap();
    s.write_all(b"GET /api/ping HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\n\r\n")
        .await
        .unwrap();
    let mut buf = Vec::new();
    s.read_to_end(&mut buf).await.unwrap();
    let text = String::from_utf8_lossy(&buf);
    assert!(text.starts_with("HTTP/1.1 200"), "{text}");
    assert!(text.contains(r#""app":"Altair""#), "{text}");

    // 同じ番号ではもう 1 つ待てない（2 つ目の Altair は起動時に気づく）
    assert!(start(state(), port).await.is_err());

    srv.stop().await;
    assert!(
        tokio::net::TcpStream::connect((Ipv4Addr::LOCALHOST, port))
            .await
            .is_err()
    );
}

#[tokio::test]
async fn 支出は日本時間の月で集計して円にし_月額の契約は合計にだけ入れる() {
    use crate::clock::jst;
    use crate::db::UsageRecord;
    use crate::pricing::Usage;
    let st = state();
    crate::db::add_task(&st.store, "t1", "[作業の名前]", Some("ses_a"), None);
    let rec = |at_ms: i64,
               model: &str,
               task: Option<&str>,
               usd: f64,
               hit: i64,
               miss: i64,
               status: &'static str| UsageRecord {
        at_ms,
        provider: "deepseek".into(),
        model: model.into(),
        task_id: task.map(Into::into),
        usage: Usage {
            hit,
            miss,
            output: 10,
            ..Default::default()
        },
        usd,
        status,
        ..Default::default()
    };
    // 11 月の分：2 回と、上限で断った 1 回。12 月 1 日 0 時半（日本時間）は UTC では 11 月だが、12 月に入れる
    st.store
        .record_usage(&rec(
            jst(2026, 11, 30, 23, 0),
            "deepseek-flash",
            Some("t1"),
            0.01,
            900,
            100,
            "ok",
        ))
        .unwrap();
    st.store
        .record_usage(&rec(
            jst(2026, 11, 2, 10, 0),
            "deepseek-v4-pro",
            None,
            0.02,
            0,
            1000,
            "ok",
        ))
        .unwrap();
    st.store
        .record_usage(&rec(
            jst(2026, 11, 30, 23, 30),
            "deepseek-flash",
            Some("t1"),
            0.0,
            0,
            0,
            "refused",
        ))
        .unwrap();
    st.store
        .record_usage(&rec(
            jst(2026, 12, 1, 0, 30),
            "deepseek-flash",
            None,
            1.0,
            0,
            0,
            "ok",
        ))
        .unwrap();
    st.store
        .add_subscription("[契約]", 3000, jst(2026, 10, 1, 0, 0), None)
        .unwrap();

    let (s, _, j) = send(
        &st,
        LOOPBACK,
        get("/api/spend?month=2026-11").header(header::COOKIE, owner_cookie()),
        Body::empty(),
    )
    .await;
    assert_eq!(s, StatusCode::OK);
    let num = |v: &Value| v.as_f64().unwrap();
    assert_eq!(j["month"], "2026-11");
    assert!((num(&j["apiYen"]) - 0.03 * 159.0).abs() < 1e-9);
    assert_eq!(j["subscriptionsYen"], 3000);
    assert!((num(&j["totalYen"]) - (3000.0 + 0.03 * 159.0)).abs() < 1e-9);
    assert!(
        (num(&j["remainingYen"]) - (5000.0 - 0.03 * 159.0)).abs() < 1e-9,
        "月の上限の残りは API の分だけで見る"
    );
    assert_eq!(
        (
            j["calls"].clone(),
            j["refused"].clone(),
            j["uncounted"].clone()
        ),
        (json!(2), json!(1), json!(0))
    );
    assert!((num(&j["hitRate"]) - 900.0 / 2000.0).abs() < 1e-12);
    let days: Vec<_> = j["byDay"]
        .as_array()
        .unwrap()
        .iter()
        .map(|d| d["day"].as_str().unwrap())
        .collect();
    assert_eq!(days, vec!["2026-11-02", "2026-11-30"]);
    assert_eq!(j["byModel"][0]["model"], "deepseek-v4-pro");
    assert_eq!(j["byModel"][0]["hitRate"], 0.0);
    assert_eq!(
        (
            j["byTask"][0]["title"].clone(),
            j["byTask"][0]["calls"].clone()
        ),
        (json!("[作業の名前]"), json!(1))
    );
    assert_eq!(j["subscriptions"][0]["name"], "[契約]");
    assert_eq!(
        j["budget"],
        json!({ "monthlyYen": 5000, "taskYen": 30, "taskMin": 30 })
    );

    // 形の違う月は断る。鍵がなければ見せない
    let (s, _, _) = send(
        &st,
        LOOPBACK,
        get("/api/spend?month=2026-13").header(header::COOKIE, owner_cookie()),
        Body::empty(),
    )
    .await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    let (s, _, _) = send(&st, LOOPBACK, get("/api/spend"), Body::empty()).await;
    assert_eq!(s, StatusCode::UNAUTHORIZED);
    // 月を指定しなければ今月（記録がなくても形はそろう）
    let (s, _, j) = send(
        &st,
        LOOPBACK,
        get("/api/spend").header(header::COOKIE, owner_cookie()),
        Body::empty(),
    )
    .await;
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
    let no_csrf = Request::builder()
        .method("POST")
        .uri("/api/subscriptions")
        .header(header::COOKIE, owner_cookie())
        .header(header::CONTENT_TYPE, "application/json");
    assert_eq!(
        send(&st, LOOPBACK, no_csrf, Body::from(body.clone()))
            .await
            .0,
        StatusCode::FORBIDDEN
    );

    let (s, _, j) = send(
        &st,
        LOOPBACK,
        req("POST", "/api/subscriptions"),
        Body::from(body),
    )
    .await;
    assert_eq!(s, StatusCode::CREATED);
    assert_eq!(j["name"], "[契約]", "前後の空白は取る");
    let id = j["id"].as_i64().unwrap();
    let changed =
        json!({ "name": "[契約]", "monthlyYen": 1600, "startedMs": 1, "endedMs": 2 }).to_string();
    let (s, _, j) = send(
        &st,
        LOOPBACK,
        req("PUT", &format!("/api/subscriptions/{id}")),
        Body::from(changed.clone()),
    )
    .await;
    assert_eq!((s, j["monthlyYen"].clone()), (StatusCode::OK, json!(1600)));
    let (s, _, j) = send(
        &st,
        LOOPBACK,
        get("/api/subscriptions").header(header::COOKIE, owner_cookie()),
        Body::empty(),
    )
    .await;
    assert_eq!(
        (s, j.as_array().unwrap().len(), j[0]["endedMs"].clone()),
        (StatusCode::OK, 1, json!(2))
    );

    for bad in [
        json!({ "name": "", "monthlyYen": 1, "startedMs": 1 }),
        json!({ "name": "x".repeat(61), "monthlyYen": 1, "startedMs": 1 }),
        json!({ "name": "x", "monthlyYen": -1, "startedMs": 1 }),
        json!({ "name": "x", "monthlyYen": 1, "startedMs": 0 }),
        json!({ "name": "x", "monthlyYen": 1, "startedMs": 5, "endedMs": 4 }),
    ] {
        let (s, _, j) = send(
            &st,
            LOOPBACK,
            req("POST", "/api/subscriptions"),
            Body::from(bad.to_string()),
        )
        .await;
        assert_eq!(
            (s, j["error"]["code"].clone()),
            (StatusCode::BAD_REQUEST, json!("bad_request")),
            "{bad}"
        );
    }
    assert_eq!(
        send(
            &st,
            LOOPBACK,
            req("PUT", "/api/subscriptions/999"),
            Body::from(changed)
        )
        .await
        .0,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        send(
            &st,
            LOOPBACK,
            req("DELETE", &format!("/api/subscriptions/{id}")),
            Body::empty()
        )
        .await
        .0,
        StatusCode::NO_CONTENT
    );
    assert_eq!(
        send(
            &st,
            LOOPBACK,
            req("DELETE", &format!("/api/subscriptions/{id}")),
            Body::empty()
        )
        .await
        .0,
        StatusCode::NOT_FOUND
    );
    assert!(st.store.subscriptions().unwrap().is_empty());
}

fn json_req(method: &str, uri: &str, cookie: &str) -> axum::http::request::Builder {
    Request::builder()
        .method(method)
        .uri(uri)
        .header(header::COOKIE, cookie)
        .header(CSRF_HEADER, "1")
        .header(header::CONTENT_TYPE, "application/json")
}

#[tokio::test]
async fn リポジトリの登録はpcの窓からだけで_vegaからは見るだけ() {
    let st = state();
    st.set_tailscale_login(Some(LOGIN.into()));
    let dir = tempfile::tempdir().unwrap();
    let repo = crate::git::tests::sample_repo(dir.path());
    let token = auth::new_secret();
    st.store
        .add_device("[端末名]", &auth::hash_secret(&token))
        .unwrap();
    let device = format!("{TOKEN_COOKIE}={token}");
    let body = json!({
        "path": repo.join(".").to_string_lossy(), "defaultBranch": "main", "checkCommand": "npm run check",
        "allowCommands": ["npm install", " npm install "], "pushMode": "auto", "destination": "open",
    });

    let (s, _, _) = send(
        &st,
        LOOPBACK,
        json_req("POST", "/api/repos", &device).header(TS_LOGIN_HEADER, LOGIN),
        Body::from(body.to_string()),
    )
    .await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    let inspect = json!({ "path": repo.to_string_lossy() }).to_string();
    let (s, _, j) = send(
        &st,
        LOOPBACK,
        json_req("POST", "/api/repos/inspect", &owner_cookie()),
        Body::from(inspect),
    )
    .await;
    assert_eq!(
        (
            s,
            j["defaultBranch"].clone(),
            j["checkCandidates"][0].clone()
        ),
        (StatusCode::OK, json!("main"), json!("npm run check"))
    );

    let (s, _, j) = send(
        &st,
        LOOPBACK,
        json_req("POST", "/api/repos", &owner_cookie()),
        Body::from(body.to_string()),
    )
    .await;
    assert_eq!(s, StatusCode::CREATED, "{j}");
    assert_eq!(
        (j["name"].clone(), j["allowCommands"].clone()),
        (json!("repo"), json!(["npm install"]))
    );
    let (s, _, _) = send(
        &st,
        LOOPBACK,
        json_req("POST", "/api/repos", &owner_cookie()),
        Body::from(body.to_string()),
    )
    .await;
    assert_eq!(s, StatusCode::BAD_REQUEST, "同じ場所は 2 度登録しない");

    let (s, _, j) = send(
        &st,
        LOOPBACK,
        get("/api/repos")
            .header(header::COOKIE, &device)
            .header(TS_LOGIN_HEADER, LOGIN),
        Body::empty(),
    )
    .await;
    assert_eq!(
        (s, j["repos"].as_array().unwrap().len()),
        (StatusCode::OK, 1)
    );

    for (key, value) in [
        ("allowCommands", json!(["npm run check && git push"])),
        ("allowCommands", json!(["npm *"])),
        ("checkCommand", json!("gh release create v1")),
        ("destination", json!("anywhere")),
        ("defaultBranch", json!("a..b")),
        ("path", json!("relative/path")),
        ("path", json!(dir.path().to_string_lossy())),
    ] {
        let mut b = body.clone();
        b[key] = value.clone();
        let (s, _, j) = send(
            &st,
            LOOPBACK,
            json_req("POST", "/api/repos", &owner_cookie()),
            Body::from(b.to_string()),
        )
        .await;
        assert_eq!(s, StatusCode::BAD_REQUEST, "{key}={value}: {j}");
    }
}

#[tokio::test]
async fn 登録したリポジトリの名前とフォルダーを変えられる() {
    let st = state();
    let dir = tempfile::tempdir().unwrap();
    let old = crate::git::tests::sample_repo(dir.path());
    let moved = crate::git::tests::sample_repo(&dir.path().join("moved"));
    let token = auth::new_secret();
    st.store
        .add_device("[端末名]", &auth::hash_secret(&token))
        .unwrap();
    let device = format!("{TOKEN_COOKIE}={token}");
    let body = json!({
        "path": old.to_string_lossy(), "name": "元の名前", "defaultBranch": "main", "checkCommand": "npm run check",
        "allowCommands": ["npm install"], "pushMode": "review", "destination": "local", "showDiff": false, "needsRelease": true,
    });
    let (s, _, j) = send(
        &st,
        LOOPBACK,
        json_req("POST", "/api/repos", &owner_cookie()),
        Body::from(body.to_string()),
    )
    .await;
    assert_eq!(s, StatusCode::CREATED, "{j}");
    let id = j["id"].as_str().unwrap().to_string();

    let changed = json!({
        "path": moved.to_string_lossy(), "name": "新しい名前", "defaultBranch": "main", "checkCommand": "npm run check",
        "allowCommands": ["npm install"], "pushMode": "review", "destination": "local", "showDiff": false, "needsRelease": true,
    });
    let (s, _, _) = send(
        &st,
        LOOPBACK,
        json_req("PUT", &format!("/api/repos/{id}"), &device),
        Body::from(changed.to_string()),
    )
    .await;
    assert_eq!(s, StatusCode::FORBIDDEN, "変更も PC の窓だけ");
    let (s, _, j) = send(
        &st,
        LOOPBACK,
        json_req("PUT", &format!("/api/repos/{id}"), &owner_cookie()),
        Body::from(changed.to_string()),
    )
    .await;
    assert_eq!(
        (s, j["name"].clone()),
        (StatusCode::OK, json!("新しい名前"))
    );
    assert!(
        j["path"]
            .as_str()
            .unwrap()
            .eq_ignore_ascii_case(&moved.to_string_lossy()),
        "{j}"
    );
    assert!(
        st.store
            .repo_by_path(&old.to_string_lossy())
            .unwrap()
            .is_none(),
        "古い場所は空く"
    );
    assert_eq!(
        st.store
            .repo_by_path(&moved.to_string_lossy())
            .unwrap()
            .unwrap()
            .id,
        id
    );

    // 同じ場所を指しているほかの登録があれば変えられない
    let (s, _, _) = send(
        &st,
        LOOPBACK,
        json_req("POST", "/api/repos", &owner_cookie()),
        Body::from(body.to_string()),
    )
    .await;
    assert_eq!(s, StatusCode::CREATED);
    let mut back = changed.clone();
    back["path"] = json!(old.to_string_lossy());
    let (s, _, j) = send(
        &st,
        LOOPBACK,
        json_req("PUT", &format!("/api/repos/{id}"), &owner_cookie()),
        Body::from(back.to_string()),
    )
    .await;
    assert_eq!(s, StatusCode::BAD_REQUEST, "{j}");
}

#[tokio::test]
async fn 自分のtodoは足して変えて消せ_作業はローカルだけのリポジトリなら断る() {
    let st = state();
    let todo = json!({ "kind": "todo", "title": " [TODO] " }).to_string();
    let (s, _, j) = send(
        &st,
        LOOPBACK,
        json_req("POST", "/api/tasks", &owner_cookie()),
        Body::from(todo),
    )
    .await;
    assert_eq!(
        (
            s,
            j["title"].clone(),
            j["assignee"].clone(),
            j["status"].clone()
        ),
        (
            StatusCode::CREATED,
            json!("[TODO]"),
            json!("me"),
            json!("todo")
        )
    );
    let id = j["id"].as_str().unwrap().to_string();
    let put = json!({ "title": "[TODO]", "priority": 2, "status": "done" }).to_string();
    let (s, _, j) = send(
        &st,
        LOOPBACK,
        json_req("PUT", &format!("/api/tasks/{id}"), &owner_cookie()),
        Body::from(put),
    )
    .await;
    assert_eq!(
        (
            s,
            j["status"].clone(),
            j["priority"].clone(),
            j["yen"].clone()
        ),
        (StatusCode::OK, json!("done"), json!(2), json!(0.0))
    );
    let (s, _, j) = send(
        &st,
        LOOPBACK,
        get(&format!("/api/tasks/{id}")).header(header::COOKIE, owner_cookie()),
        Body::empty(),
    )
    .await;
    assert_eq!(
        (s, j["files"].clone(), j["hitRate"].clone()),
        (StatusCode::OK, Value::Null, Value::Null)
    );
    let (s, _, _) = send(
        &st,
        LOOPBACK,
        json_req("DELETE", &format!("/api/tasks/{id}"), &owner_cookie()),
        Body::empty(),
    )
    .await;
    assert_eq!(s, StatusCode::NO_CONTENT);

    let dir = tempfile::tempdir().unwrap();
    let repo_dir = crate::git::tests::sample_repo(dir.path());
    let repo = st
        .store
        .add_repo(&crate::db::Repo {
            destination: "local".into(),
            ..crate::db::sample_repo(&repo_dir.to_string_lossy())
        })
        .unwrap();
    let edit =
        json!({ "kind": "edit", "repoId": repo.id, "title": "[題名]", "goal": "直す" }).to_string();
    let (s, _, j) = send(
        &st,
        LOOPBACK,
        json_req("POST", "/api/tasks", &owner_cookie()),
        Body::from(edit),
    )
    .await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    // 外へ出さない設定なのでローカルのモデルで作業するが、作業に使えるローカルのモデルがまだない
    assert!(
        j["error"]["message"]
            .as_str()
            .unwrap()
            .contains("ローカルのモデル"),
        "{j}"
    );
    let (_, _, j) = send(
        &st,
        LOOPBACK,
        get("/api/tasks").header(header::COOKIE, owner_cookie()),
        Body::empty(),
    )
    .await;
    assert!(j["tasks"].as_array().unwrap().is_empty());
}

#[tokio::test]
async fn 窓の操作はpcの窓からだけ_窓の側に渡す() {
    let st = state();
    st.set_tailscale_login(Some(LOGIN.into()));
    let body = || Body::from(json!({ "action": "toggle-maximize" }).to_string());
    let (s, _, _) = send(
        &st,
        LOOPBACK,
        json_req("POST", "/api/window", &owner_cookie()),
        body(),
    )
    .await;
    assert_eq!(s, StatusCode::BAD_REQUEST, "窓がないとき");
    let got = Arc::new(std::sync::Mutex::new(Vec::new()));
    let g = got.clone();
    st.on_window(move |a| {
        g.lock().unwrap().push(a);
        a == window::WindowAction::ToggleMaximize
    });
    let (s, _, j) = send(
        &st,
        LOOPBACK,
        json_req("POST", "/api/window", &owner_cookie()),
        body(),
    )
    .await;
    assert_eq!((s, j["maximized"].clone()), (StatusCode::OK, json!(true)));
    let token = auth::new_secret();
    st.store
        .add_device("[端末名]", &auth::hash_secret(&token))
        .unwrap();
    let vega = json_req("POST", "/api/window", &format!("{TOKEN_COOKIE}={token}"))
        .header(TS_LOGIN_HEADER, LOGIN);
    assert_eq!(
        send(&st, LOOPBACK, vega, body()).await.0,
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        *got.lock().unwrap(),
        vec![window::WindowAction::ToggleMaximize]
    );
}

#[tokio::test]
async fn 会話はvegaからも使え_始まりと終わりを流して記録する() {
    let st = state();
    st.set_tailscale_login(Some(LOGIN.into()));
    let token = auth::new_secret();
    st.store
        .add_device("[端末名]", &auth::hash_secret(&token))
        .unwrap();
    let vega = |m: &str, uri: &str| {
        json_req(m, uri, &format!("{TOKEN_COOKIE}={token}")).header(TS_LOGIN_HEADER, LOGIN)
    };
    // 中継のない状態で話す（返事は理由つきの失敗になる）。流れは start → done の順
    let mut r = vega("POST", "/api/chat")
        .body(Body::from(
            json!({ "text": "  はじめまして\n二行目" }).to_string(),
        ))
        .unwrap();
    r.extensions_mut()
        .insert(ConnectInfo(SocketAddr::from((LOOPBACK, 50000))));
    let res = router(st.clone()).oneshot(r).await.unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    assert_eq!(
        res.headers().get(header::CONTENT_TYPE).unwrap(),
        "text/event-stream"
    );
    let text =
        String::from_utf8(res.into_body().collect().await.unwrap().to_bytes().to_vec()).unwrap();
    let events: Vec<Value> = text
        .lines()
        .filter_map(|l| l.strip_prefix("data: "))
        .map(|d| serde_json::from_str(d).unwrap())
        .collect();
    assert_eq!(
        events
            .iter()
            .map(|e| e["type"].as_str().unwrap())
            .collect::<Vec<_>>(),
        ["start", "done"]
    );
    assert_eq!(events[0]["conversation"]["title"], "はじめまして");
    assert_eq!(events[0]["conversation"]["origin"], "vega");
    assert_eq!(events[1]["message"]["status"], "error");
    let id = events[0]["conversation"]["id"]
        .as_str()
        .unwrap()
        .to_string();

    let (s, _, j) = send(
        &st,
        LOOPBACK,
        vega("GET", "/api/conversations"),
        Body::empty(),
    )
    .await;
    assert_eq!(
        (s, j["conversations"][0]["id"].as_str()),
        (StatusCode::OK, Some(id.as_str()))
    );
    let (_, _, j) = send(
        &st,
        LOOPBACK,
        vega("GET", &format!("/api/conversations/{id}")),
        Body::empty(),
    )
    .await;
    assert_eq!(j["messages"].as_array().unwrap().len(), 2);
    // 空のひとことは断る
    let (s, _, _) = send(
        &st,
        LOOPBACK,
        vega("POST", "/api/chat"),
        Body::from(json!({ "text": "   " }).to_string()),
    )
    .await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    let (s, _, _) = send(
        &st,
        LOOPBACK,
        vega("DELETE", &format!("/api/conversations/{id}")),
        Body::empty(),
    )
    .await;
    assert_eq!(s, StatusCode::NO_CONTENT);
    assert!(st.store.conversations(10).unwrap().is_empty());
}

#[tokio::test]
async fn 会話にモデルを呼ばずにひとことを書き足せる() {
    let st = state();
    let pc = |m: &str, uri: &str| json_req(m, uri, &owner_cookie());
    let (s, _, j) = send(
        &st,
        LOOPBACK,
        pc("POST", "/api/conversations/note"),
        Body::from(json!({ "role": "user", "text": "見出しの色を直して" }).to_string()),
    )
    .await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(j["conversation"]["title"], "見出しの色を直して");
    let id = j["conversation"]["id"].as_str().unwrap().to_string();
    let (s, _, _) = send(
        &st,
        LOOPBACK,
        pc("POST", "/api/conversations/note"),
        Body::from(
            json!({ "conversationId": id, "role": "assistant", "text": "頼みました" }).to_string(),
        ),
    )
    .await;
    assert_eq!(s, StatusCode::OK);
    let msgs = st.store.messages(&id).unwrap();
    assert_eq!(
        msgs.iter()
            .map(|m| (m.role.as_str(), m.text.as_str()))
            .collect::<Vec<_>>(),
        [("user", "見出しの色を直して"), ("assistant", "頼みました")]
    );
    // 空の文・知らない role・ない会話は断る
    for (body, want) in [
        (
            json!({ "role": "user", "text": "  " }),
            StatusCode::BAD_REQUEST,
        ),
        (
            json!({ "role": "system", "text": "x" }),
            StatusCode::BAD_REQUEST,
        ),
        (
            json!({ "conversationId": "nope", "role": "user", "text": "x" }),
            StatusCode::NOT_FOUND,
        ),
    ] {
        let (s, _, _) = send(
            &st,
            LOOPBACK,
            pc("POST", "/api/conversations/note"),
            Body::from(body.to_string()),
        )
        .await;
        assert_eq!(s, want);
    }
}

#[tokio::test]
async fn manifestのアイコンは今の案のurlになる() {
    let st = state();
    st.set_tailscale_login(Some(LOGIN.into()));
    let req = || get("/manifest.webmanifest").header(TS_LOGIN_HEADER, LOGIN);
    let (s, h, j) = send(&st, LOOPBACK, req(), Body::empty()).await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(
        h.get(header::CONTENT_TYPE).unwrap(),
        "application/manifest+json"
    );
    assert_eq!(
        (j["display"].clone(), j["start_url"].clone()),
        (json!("standalone"), json!("/"))
    );
    assert_eq!(j["icons"][0]["src"], "/icons/vega-b-192.png");
    st.update_settings(|s| s.look.icon = AppIcon::C).unwrap();
    let (_, _, j) = send(&st, LOOPBACK, req(), Body::empty()).await;
    let srcs: Vec<_> = j["icons"]
        .as_array()
        .unwrap()
        .iter()
        .map(|i| i["src"].as_str().unwrap().to_string())
        .collect();
    assert_eq!(srcs, ["/icons/vega-c-192.png", "/icons/vega-c-512.png"]);
}

/// Vega（tailscale serve を通った要求）からペアリングする
fn pair_req(code: &str, name: &str) -> (axum::http::request::Builder, Body) {
    let b = Request::builder()
        .method("POST")
        .uri("/api/pair")
        .header(CSRF_HEADER, "1")
        .header(TS_LOGIN_HEADER, LOGIN)
        .header(header::CONTENT_TYPE, "application/json");
    (
        b,
        Body::from(json!({ "code": code, "name": name }).to_string()),
    )
}

async fn new_code(st: &Shared) -> String {
    let (s, _, j) = send(
        st,
        LOOPBACK,
        json_req("POST", "/api/pairing", &owner_cookie()),
        Body::empty(),
    )
    .await;
    assert_eq!(s, StatusCode::OK);
    j["code"].as_str().unwrap().to_string()
}

fn wrong(code: &str) -> String {
    format!("{:06}", (code.parse::<u32>().unwrap() + 1) % 1_000_000)
}

#[tokio::test]
async fn ペアリングは6桁の番号で1回きり_鍵はhttponlyのcookieで渡しハッシュだけを持つ() {
    let st = state();
    st.set_tailscale_login(Some(LOGIN.into()));
    // 番号を出せるのは PC の窓だけ
    let (s, _, _) = send(
        &st,
        LOOPBACK,
        Request::builder()
            .method("POST")
            .uri("/api/pairing")
            .header(CSRF_HEADER, "1"),
        Body::empty(),
    )
    .await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    let code = new_code(&st).await;
    assert_eq!(code.len(), 6);

    let (b, body) = pair_req(&wrong(&code), "[端末名]");
    let (s, _, j) = send(&st, LOOPBACK, b, body).await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    assert!(
        j["error"]["message"]
            .as_str()
            .unwrap()
            .contains("あと 4 回"),
        "{j}"
    );

    // tailscale serve を通っていない要求ではペアリングしない
    let no_ts = Request::builder()
        .method("POST")
        .uri("/api/pair")
        .header(CSRF_HEADER, "1")
        .header(header::CONTENT_TYPE, "application/json");
    let (s, _, _) = send(
        &st,
        LOOPBACK,
        no_ts,
        Body::from(json!({ "code": code, "name": "x" }).to_string()),
    )
    .await;
    assert_eq!(s, StatusCode::BAD_REQUEST);

    let (b, body) = pair_req(&code, " [端末名] ");
    let (s, h, j) = send(&st, LOOPBACK, b, body).await;
    assert_eq!(
        (s, j["name"].clone()),
        (StatusCode::CREATED, json!("[端末名]"))
    );
    let cookie = h
        .get(header::SET_COOKIE)
        .unwrap()
        .to_str()
        .unwrap()
        .to_string();
    for part in ["HttpOnly", "Secure", "SameSite=Strict", "Path=/"] {
        assert!(cookie.contains(part), "{cookie}");
    }
    let token = cookie
        .split(';')
        .next()
        .unwrap()
        .strip_prefix(&format!("{TOKEN_COOKIE}="))
        .unwrap()
        .to_string();
    assert_eq!(token.len(), 43);
    // DB には鍵そのものを書かない
    let stored: String = st
        .store
        .conn()
        .query_row("SELECT token_hash FROM devices", [], |r| r.get(0))
        .unwrap();
    assert_eq!(stored, auth::hash_secret(&token));

    let me = get("/api/me")
        .header(header::COOKIE, format!("{TOKEN_COOKIE}={token}"))
        .header(TS_LOGIN_HEADER, LOGIN);
    let (s, _, j) = send(&st, LOOPBACK, me, Body::empty()).await;
    assert_eq!(
        (s, j["deviceName"].clone()),
        (StatusCode::OK, json!("[端末名]"))
    );

    // 1 回きり
    let (b, body) = pair_req(&code, "[端末名 2]");
    assert_eq!(
        send(&st, LOOPBACK, b, body).await.0,
        StatusCode::BAD_REQUEST
    );
    assert_eq!(st.store.devices().unwrap().len(), 1);
}

#[tokio::test]
async fn 番号を5回間違えるか期限が切れたら使えない() {
    let st = state();
    st.set_tailscale_login(Some(LOGIN.into()));
    let code = new_code(&st).await;
    for _ in 0..5 {
        let (b, body) = pair_req(&wrong(&code), "x");
        assert_eq!(
            send(&st, LOOPBACK, b, body).await.0,
            StatusCode::BAD_REQUEST
        );
    }
    let (b, body) = pair_req(&code, "x");
    let (s, _, j) = send(&st, LOOPBACK, b, body).await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    assert!(
        j["error"]["message"]
            .as_str()
            .unwrap()
            .contains("番号がありません"),
        "{j}"
    );

    *st.pairing.lock().unwrap() = Some(pairing::PairCode::expired("123456"));
    let (b, body) = pair_req("123456", "x");
    let (_, _, j) = send(&st, LOOPBACK, b, body).await;
    assert!(
        j["error"]["message"].as_str().unwrap().contains("期限"),
        "{j}"
    );
    assert!(st.store.devices().unwrap().is_empty());
}

#[tokio::test]
async fn 端末の解除はpcの窓かその端末自身だけ() {
    let st = state();
    st.set_tailscale_login(Some(LOGIN.into()));
    let (ta, tb) = (auth::new_secret(), auth::new_secret());
    let a = st
        .store
        .add_device("[端末A]", &auth::hash_secret(&ta))
        .unwrap();
    let b = st
        .store
        .add_device("[端末B]", &auth::hash_secret(&tb))
        .unwrap();
    let as_a = |m: &str, uri: &str| {
        json_req(m, uri, &format!("{TOKEN_COOKIE}={ta}")).header(TS_LOGIN_HEADER, LOGIN)
    };

    let (_, _, j) = send(&st, LOOPBACK, as_a("GET", "/api/devices"), Body::empty()).await;
    let current: Vec<_> = j["devices"]
        .as_array()
        .unwrap()
        .iter()
        .map(|d| (d["name"].clone(), d["current"].clone()))
        .collect();
    assert_eq!(
        current,
        vec![
            (json!("[端末A]"), json!(true)),
            (json!("[端末B]"), json!(false))
        ]
    );
    assert_eq!(
        send(
            &st,
            LOOPBACK,
            as_a("DELETE", &format!("/api/devices/{b}")),
            Body::empty()
        )
        .await
        .0,
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        send(
            &st,
            LOOPBACK,
            as_a("DELETE", &format!("/api/devices/{a}")),
            Body::empty()
        )
        .await
        .0,
        StatusCode::NO_CONTENT
    );
    assert_eq!(
        send(&st, LOOPBACK, as_a("GET", "/api/devices"), Body::empty())
            .await
            .0,
        StatusCode::UNAUTHORIZED,
        "解除はすぐ効く"
    );
    assert_eq!(
        send(
            &st,
            LOOPBACK,
            json_req("DELETE", &format!("/api/devices/{b}"), &owner_cookie()),
            Body::empty()
        )
        .await
        .0,
        StatusCode::NO_CONTENT
    );
}

#[tokio::test]
async fn 鍵は持ち主だけが入れて消せ_中身は返さない() {
    let st = state();
    let req = |m: &str, uri: &str| json_req(m, uri, &owner_cookie());
    let (s, _, j) = send(&st, LOOPBACK, req("GET", "/api/keys"), Body::empty()).await;
    assert_eq!(s, StatusCode::OK);
    let names: Vec<&str> = j["keys"]
        .as_array()
        .unwrap()
        .iter()
        .map(|k| k["name"].as_str().unwrap())
        .collect();
    assert_eq!(
        names,
        [
            "deepseek",
            "moonshot",
            "anthropic",
            "gemini",
            "openrouter",
            "groq",
            "tavily",
            "calendar-ics",
            "kurashi-url",
            "kurashi-token",
            "work-user"
        ]
    );
    assert!(
        j["keys"]
            .as_array()
            .unwrap()
            .iter()
            .all(|k| k["set"] == false)
    );

    let secret = "sk-test-secret-0000";
    let body = |v: &str| Body::from(json!({ "value": v }).to_string());
    let (s, _, _) = send(
        &st,
        LOOPBACK,
        req("PUT", "/api/keys/deepseek"),
        body(&format!(" {secret}\n")),
    )
    .await;
    assert_eq!(s, StatusCode::NO_CONTENT);
    assert_eq!(st.keys().read("altair.deepseek").as_deref(), Some(secret));
    let (_, _, j) = send(&st, LOOPBACK, req("GET", "/api/keys"), Body::empty()).await;
    assert_eq!(j["keys"][0]["set"], true);
    assert!(!j.to_string().contains(secret), "中身を返している");

    // 確かめに通らない鍵・知らない名前
    assert_eq!(
        send(
            &st,
            LOOPBACK,
            req("PUT", "/api/keys/deepseek"),
            body("short")
        )
        .await
        .0,
        StatusCode::BAD_REQUEST
    );
    assert_eq!(
        send(&st, LOOPBACK, req("PUT", "/api/keys/openai"), body(secret))
            .await
            .0,
        StatusCode::NOT_FOUND
    );

    // スマホ（ペアリングした端末）からは入れられない
    st.set_tailscale_login(Some(LOGIN.into()));
    let token = auth::new_secret();
    st.store
        .add_device("[端末名]", &auth::hash_secret(&token))
        .unwrap();
    let vega = Request::builder()
        .method("PUT")
        .uri("/api/keys/moonshot")
        .header(header::COOKIE, format!("{TOKEN_COOKIE}={token}"))
        .header(TS_LOGIN_HEADER, LOGIN)
        .header(CSRF_HEADER, "1")
        .header(header::CONTENT_TYPE, "application/json");
    assert_eq!(
        send(&st, LOOPBACK, vega, body(secret)).await.0,
        StatusCode::FORBIDDEN
    );
    assert!(!st.keys().has("altair.moonshot"));

    assert_eq!(
        send(
            &st,
            LOOPBACK,
            req("DELETE", "/api/keys/deepseek"),
            Body::empty()
        )
        .await
        .0,
        StatusCode::NO_CONTENT
    );
    assert!(!st.keys().has("altair.deepseek"));
}

#[tokio::test]
async fn 取り込み前の画面は一覧に出て画像を返し_ほかの作業の画面は見えない() {
    async fn make(st: &Shared, title: &str) -> String {
        let (s, _, j) = send(
            st,
            LOOPBACK,
            json_req("POST", "/api/tasks", &owner_cookie()),
            Body::from(json!({ "kind": "todo", "title": title }).to_string()),
        )
        .await;
        assert_eq!(s, StatusCode::CREATED);
        j["id"].as_str().unwrap().to_string()
    }
    let st = state();
    let id = make(&st, "画面のある作業").await;
    let other = make(&st, "別の作業").await;
    let png = vec![0x89, b'P', b'N', b'G', 1, 2, 3];
    st.store
        .replace_task_shots(&id, &[("pc-work", "work-detail", "pc", png.as_slice())])
        .unwrap();

    let (s, _, j) = send(
        &st,
        LOOPBACK,
        get(&format!("/api/tasks/{id}")).header(header::COOKIE, owner_cookie()),
        Body::empty(),
    )
    .await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(j["shots"][0]["name"], "pc-work");
    assert_eq!(j["shots"][0]["screen"], "work-detail");
    assert_eq!(j["shots"][0]["surface"], "pc");
    assert!(j["shots"][0]["createdMs"].is_i64());
    assert!(j["shots"][0].get("data").is_none());
    let shot = j["shots"][0]["id"].as_str().unwrap().to_string();

    let (s, h, bytes) = send_raw(
        &st,
        LOOPBACK,
        get(&format!("/api/tasks/{id}/shots/{shot}")).header(header::COOKIE, owner_cookie()),
        Body::empty(),
    )
    .await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(h[header::CONTENT_TYPE], "image/png");
    assert_eq!(
        h[header::CACHE_CONTROL],
        "private, max-age=31536000, immutable"
    );
    assert_eq!(
        h[header::CONTENT_SECURITY_POLICY],
        "default-src 'none'; sandbox"
    );
    assert_eq!(h[header::X_CONTENT_TYPE_OPTIONS], "nosniff");
    assert_eq!(bytes, png);

    // 別の作業の URL からは、その作業の画面として返さない
    let (s, _, _) = send(
        &st,
        LOOPBACK,
        get(&format!("/api/tasks/{other}/shots/{shot}")).header(header::COOKIE, owner_cookie()),
        Body::empty(),
    )
    .await;
    assert_eq!(s, StatusCode::NOT_FOUND);
}

/// 会話で 1 回話して、流れの出来事を返す
async fn say(st: &Shared, text: &str, conversation: Option<&str>) -> Vec<Value> {
    let mut body = json!({ "text": text });
    if let Some(c) = conversation {
        body["conversationId"] = json!(c);
    }
    let mut r = json_req("POST", "/api/chat", &owner_cookie())
        .body(Body::from(body.to_string()))
        .unwrap();
    r.extensions_mut()
        .insert(ConnectInfo(SocketAddr::from((LOOPBACK, 50000))));
    let res = router(st.clone()).oneshot(r).await.unwrap();
    let text =
        String::from_utf8(res.into_body().collect().await.unwrap().to_bytes().to_vec()).unwrap();
    text.lines()
        .filter_map(|l| l.strip_prefix("data: "))
        .map(|d| serde_json::from_str(d).unwrap())
        .collect()
}

#[tokio::test]
async fn 覚えてと忘れては_モデルに頼まずにその場で覚えて消し_返事の下に出す() {
    let st = state();
    let ev = say(&st, "朝は紅茶が好きって覚えておいて", None).await;
    let done = ev.iter().find(|e| e["type"] == "done").unwrap();
    assert_eq!(done["message"]["status"], "ok");
    assert_eq!(done["message"]["text"], "覚えました：「朝は紅茶が好き」");
    let id = ev[0]["conversation"]["id"].as_str().unwrap().to_string();
    let reply = done["message"]["id"].as_i64().unwrap();
    let (_, _, j) = send(
        &st,
        LOOPBACK,
        get(&format!("/api/conversations/{id}")).header(header::COOKIE, owner_cookie()),
        Body::empty(),
    )
    .await;
    assert_eq!(
        j["memories"]["learned"][reply.to_string()][0]["text"],
        "朝は紅茶が好き"
    );
    let m = st.store.memories().unwrap();
    assert_eq!(
        (m.len(), m[0].kind.as_str(), m[0].source.as_str()),
        (1, "preference", "manual")
    );
    // 鍵らしいものは覚えない
    let ev = say(&st, "覚えて：パスワードは hunter2hunter", Some(&id)).await;
    assert!(
        ev.iter().find(|e| e["type"] == "done").unwrap()["message"]["text"]
            .as_str()
            .unwrap()
            .contains("覚えません")
    );
    assert_eq!(st.store.memories().unwrap().len(), 1);
    // 「もう忘れて」のような中身のない言葉では消さずに聞き返す
    let ev = say(&st, "もう忘れて", Some(&id)).await;
    assert!(
        ev.iter().find(|e| e["type"] == "done").unwrap()["message"]["text"]
            .as_str()
            .unwrap()
            .starts_with("何を忘れれば")
    );
    assert_eq!(st.store.memories().unwrap().len(), 1);
    // 忘れる
    let ev = say(&st, "紅茶のことは忘れて", Some(&id)).await;
    assert_eq!(
        ev.iter().find(|e| e["type"] == "done").unwrap()["message"]["text"],
        "忘れました：「朝は紅茶が好き」"
    );
    assert!(st.store.memories().unwrap().is_empty());
}

#[tokio::test]
async fn 記憶はvegaからも見て探して直して消せ_鍵らしいものは断る() {
    let st = state();
    st.set_tailscale_login(Some(LOGIN.into()));
    let token = auth::new_secret();
    st.store
        .add_device("[端末名]", &auth::hash_secret(&token))
        .unwrap();
    let vega = |m: &str, uri: &str| {
        json_req(m, uri, &format!("{TOKEN_COOKIE}={token}")).header(TS_LOGIN_HEADER, LOGIN)
    };
    let (s, _, j) = send(
        &st,
        LOOPBACK,
        vega("POST", "/api/memories"),
        Body::from(json!({ "text": " 返事は短めがいい ", "pinned": true }).to_string()),
    )
    .await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(
        (
            j["memory"]["text"].clone(),
            j["memory"]["kind"].clone(),
            j["memory"]["pinned"].clone()
        ),
        (json!("返事は短めがいい"), json!("preference"), json!(true))
    );
    let id = j["memory"]["id"].as_i64().unwrap();
    send(
        &st,
        LOOPBACK,
        vega("POST", "/api/memories"),
        Body::from(json!({ "text": "Basho は東京に置く", "kind": "decision" }).to_string()),
    )
    .await;
    let (_, _, j) = send(
        &st,
        LOOPBACK,
        vega("GET", "/api/memories?q=%E6%9D%B1%E4%BA%AC"),
        Body::empty(),
    )
    .await;
    assert_eq!(j["items"].as_array().unwrap().len(), 1, "2 文字でも探せる");
    let (_, _, j) = send(
        &st,
        LOOPBACK,
        vega("GET", "/api/memories?q=%E7%9F%AD%E3%82%81%E3%81%8C"),
        Body::empty(),
    )
    .await;
    assert_eq!(j["items"][0]["id"], id);
    let (s, _, _) = send(
        &st,
        LOOPBACK,
        vega("PUT", &format!("/api/memories/{id}")),
        Body::from(json!({ "text": "返事は長くてもいい", "pinned": false }).to_string()),
    )
    .await;
    assert_eq!(s, StatusCode::NO_CONTENT);
    assert!(!st.store.memory(id).unwrap().unwrap().pinned);
    for bad in [
        json!({ "text": "" }),
        json!({ "text": "x", "kind": "weather" }),
        json!({ "text": "token: abcdef123456" }),
    ] {
        let (s, _, _) = send(
            &st,
            LOOPBACK,
            vega("POST", "/api/memories"),
            Body::from(bad.to_string()),
        )
        .await;
        assert_eq!(s, StatusCode::BAD_REQUEST, "{bad}");
    }
    assert_eq!(
        send(
            &st,
            LOOPBACK,
            vega("DELETE", &format!("/api/memories/{id}")),
            Body::empty()
        )
        .await
        .0,
        StatusCode::NO_CONTENT
    );
    assert_eq!(
        send(
            &st,
            LOOPBACK,
            vega("DELETE", &format!("/api/memories/{id}")),
            Body::empty()
        )
        .await
        .0,
        StatusCode::NOT_FOUND
    );
}

#[tokio::test]
async fn ksanhub_の一覧を読むだけで返す() {
    let st = state();
    let home = tempfile::tempdir().unwrap();
    let ksanhub = home.path().join("Documents").join("Claude").join("KsanHub");
    std::fs::create_dir_all(&ksanhub).unwrap();
    let exe = home.path().join("App.exe");
    std::fs::write(&exe, b"x").unwrap();
    let catalog = json!({
        "apps": [
            { "id": "a", "name": "A", "tagline": "説明", "kind": "nsis", "launch": exe.to_string_lossy().into_owned() },
            { "id": "b", "name": "B", "tagline": "", "kind": "pages", "url": "https://example.com/" }
        ]
    });
    std::fs::write(
        ksanhub.join("catalog.json"),
        serde_json::to_vec(&catalog).unwrap(),
    )
    .unwrap();
    st.set_home(Some(home.path().to_path_buf()));

    let (s, _, j) = send(
        &st,
        LOOPBACK,
        get("/api/ksanhub").header(header::COOKIE, owner_cookie()),
        Body::empty(),
    )
    .await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(j["reason"], Value::Null);
    assert_eq!(j["apps"][0]["name"], "A");
    assert_eq!(j["apps"][0]["description"], "説明");
    assert_eq!(j["apps"][0]["installed"], json!(true));
    assert_eq!(j["apps"][1]["kind"], "pages");
    assert_eq!(j["apps"][1]["url"], "https://example.com/");
    assert_eq!(j["apps"][1]["installed"], Value::Null);
}

#[tokio::test]
async fn ksanhub_はホームが分からなければ空と理由() {
    let st = state();
    let (s, _, j) = send(
        &st,
        LOOPBACK,
        get("/api/ksanhub").header(header::COOKIE, owner_cookie()),
        Body::empty(),
    )
    .await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(j["apps"].as_array().unwrap().len(), 0);
    assert_eq!(j["reason"], "ホームのフォルダーが分かりません");
}

#[tokio::test]
async fn ksanhub_の_open_は_catalog_の値だけで開き_危ないものは断る() {
    let st = state();
    let home = tempfile::tempdir().unwrap();
    let ksanhub = home.path().join("Documents").join("Claude").join("KsanHub");
    std::fs::create_dir_all(&ksanhub).unwrap();
    let catalog = json!({
        "apps": [
            { "id": "altair", "name": "Altair", "kind": "velopack", "launch": "%APPDIR%\\Altair.exe" },
            { "id": "gone", "name": "Gone", "kind": "nsis", "launch": "%APPDIR%\\Gone.exe" },
            { "id": "bad", "name": "Bad", "kind": "pages", "url": "http://example.com/" },
            { "id": "web", "name": "Web", "kind": "web" }
        ]
    });
    std::fs::write(
        ksanhub.join("catalog.json"),
        serde_json::to_vec(&catalog).unwrap(),
    )
    .unwrap();
    st.set_home(Some(home.path().to_path_buf()));

    let open = |id: &str| json_req("POST", &format!("/api/ksanhub/{id}/open"), &owner_cookie());

    // Altair 自身は断る
    let (s, _, j) = send(&st, LOOPBACK, open("altair"), Body::empty()).await;
    assert_eq!(
        (s, j["error"]["code"].clone()),
        (StatusCode::FORBIDDEN, json!("forbidden"))
    );

    // 入っていない・URL のない種類・知らない id は見つからない
    for id in ["gone", "web", "nope"] {
        let (s, _, j) = send(&st, LOOPBACK, open(id), Body::empty()).await;
        assert_eq!(
            (s, j["error"]["code"].clone()),
            (StatusCode::NOT_FOUND, json!("not_found")),
            "{id}"
        );
    }

    // https でない URL は断る
    let (s, _, j) = send(&st, LOOPBACK, open("bad"), Body::empty()).await;
    assert_eq!(
        (s, j["error"]["code"].clone()),
        (StatusCode::BAD_REQUEST, json!("bad_request"))
    );

    // Vega からは開けない
    let token = auth::new_secret();
    st.store
        .add_device("[端末名]", &auth::hash_secret(&token))
        .unwrap();
    let vega = json_req(
        "POST",
        "/api/ksanhub/gone/open",
        &format!("{TOKEN_COOKIE}={token}"),
    )
    .header(TS_LOGIN_HEADER, LOGIN);
    assert_eq!(
        send(&st, LOOPBACK, vega, Body::empty()).await.0,
        StatusCode::FORBIDDEN
    );
}

#[tokio::test]
async fn モデルの表はvegaからも見られ_ollamaの読み直しと準備はpcの窓からだけ() {
    let st = state();
    st.set_tailscale_login(Some(LOGIN.into()));
    let token = auth::new_secret();
    st.store
        .add_device("[端末名]", &auth::hash_secret(&token))
        .unwrap();
    let device = format!("{TOKEN_COOKIE}={token}");
    // 見るのは Vega からもできる（既定の表のクラウドのモデルが並ぶ）
    let (s, _, j) = send(
        &st,
        LOOPBACK,
        json_req("GET", "/api/models", &device).header(TS_LOGIN_HEADER, LOGIN),
        Body::empty(),
    )
    .await;
    assert_eq!(s, StatusCode::OK);
    let ids: Vec<&str> = j["models"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|m| m["id"].as_str())
        .collect();
    assert!(ids.contains(&"deepseek/deepseek-flash"), "{ids:?}");
    // 読み直す・準備するは Vega からは断る（Ollama には触れない）
    for (path, body) in [
        ("/api/models/refresh", String::new()),
        (
            "/api/models/local",
            json!({ "model": "qwen3:8b" }).to_string(),
        ),
    ] {
        let (s, _, _) = send(
            &st,
            LOOPBACK,
            json_req("POST", path, &device).header(TS_LOGIN_HEADER, LOGIN),
            Body::from(body),
        )
        .await;
        assert_eq!(s, StatusCode::FORBIDDEN, "{path}");
    }
    // PC の窓からでも、名前の形が正しくなければ Ollama に送らずに断る
    let (s, _, _) = send(
        &st,
        LOOPBACK,
        json_req("POST", "/api/models/local", &owner_cookie()),
        Body::from(json!({ "model": "../x" }).to_string()),
    )
    .await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn releaseはpcの窓からだけで_vegaからは見ることも押すこともできない() {
    let st = state();
    st.set_tailscale_login(Some(LOGIN.into()));
    let token = auth::new_secret();
    st.store
        .add_device("[端末名]", &auth::hash_secret(&token))
        .unwrap();
    let device = format!("{TOKEN_COOKIE}={token}");
    for (method, body) in [
        ("GET", String::new()),
        (
            "POST",
            json!({ "bump": "patch", "version": "0.4.1" }).to_string(),
        ),
    ] {
        let (s, _, _) = send(
            &st,
            LOOPBACK,
            json_req(method, "/api/release", &device).header(TS_LOGIN_HEADER, LOGIN),
            Body::from(body),
        )
        .await;
        assert_eq!(s, StatusCode::FORBIDDEN, "{method}");
    }
    // PC の窓からは見られる（試験のホームには clone がないので、Release はできないと返す）
    let (s, _, j) = send(
        &st,
        LOOPBACK,
        json_req("GET", "/api/release?bump=minor", &owner_cookie()),
        Body::empty(),
    )
    .await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(j["available"], false);
    // 上げ方が違えば断る
    let (s, _, _) = send(
        &st,
        LOOPBACK,
        json_req("GET", "/api/release?bump=huge", &owner_cookie()),
        Body::empty(),
    )
    .await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn 決まった手順の一覧は_pcの窓からだけ変えられ_最初の手順は消せない() {
    let st = state();
    st.set_tailscale_login(Some(LOGIN.into()));
    let token = auth::new_secret();
    st.store
        .add_device("[端末名]", &auth::hash_secret(&token))
        .unwrap();
    let device = format!("{TOKEN_COOKIE}={token}");
    let (s, _, j) = send(
        &st,
        LOOPBACK,
        json_req("GET", "/api/steps", &device).header(TS_LOGIN_HEADER, LOGIN),
        Body::empty(),
    )
    .await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(j["steps"]["list"].as_array().unwrap().len(), 4);
    let body = json!({ "list": [
        { "id": "mine", "name": "見直す", "stage": "end", "kind": "agent", "text": "見直して", "enabled": true },
        { "id": "builtin-docs", "name": "文書", "stage": "end", "kind": "agent", "text": "文書を見て", "enabled": false }
    ], "repoOff": { "r1": ["mine"] } })
    .to_string();
    let (s, _, _) = send(
        &st,
        LOOPBACK,
        json_req("PUT", "/api/steps", &device).header(TS_LOGIN_HEADER, LOGIN),
        Body::from(body.clone()),
    )
    .await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    let (s, _, j) = send(
        &st,
        LOOPBACK,
        json_req("PUT", "/api/steps", &owner_cookie()),
        Body::from(body),
    )
    .await;
    assert_eq!(s, StatusCode::OK);
    let ids: Vec<&str> = j["steps"]["list"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|x| x["id"].as_str())
        .collect();
    assert_eq!(
        ids,
        [
            "mine",
            "builtin-docs",
            "builtin-rebase",
            "builtin-check",
            "builtin-rules"
        ]
    );
    assert_eq!(j["steps"]["list"][1]["enabled"], false);
    assert_eq!(st.settings().steps.repo_off["r1"], ["mine"]);
}

#[tokio::test]
async fn フォルダーを選んで頼めるのはpcの窓からだけ() {
    let st = state();
    st.set_tailscale_login(Some(LOGIN.into()));
    let token = auth::new_secret();
    st.store
        .add_device("[端末名]", &auth::hash_secret(&token))
        .unwrap();
    let device = format!("{TOKEN_COOKIE}={token}");
    let (s, _, _) = send(
        &st,
        LOOPBACK,
        json_req("POST", "/api/folders/check", &device).header(TS_LOGIN_HEADER, LOGIN),
        Body::from(json!({ "path": r"D:\work\site" }).to_string()),
    )
    .await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    let (s, _, _) = send(
        &st,
        LOOPBACK,
        json_req("POST", "/api/tasks", &device).header(TS_LOGIN_HEADER, LOGIN),
        Body::from(
            json!({ "kind": "edit", "folder": { "path": r"D:\work\site" }, "title": "t", "goal": "g" })
                .to_string(),
        ),
    )
    .await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    // PC の窓からでも、選べない場所は断る
    let (s, _, j) = send(
        &st,
        LOOPBACK,
        json_req("POST", "/api/folders/check", &owner_cookie()),
        Body::from(json!({ "path": r"C:\Windows" }).to_string()),
    )
    .await;
    assert_eq!(s, StatusCode::BAD_REQUEST, "{j}");
}

#[tokio::test]
async fn deneb_はpcの窓からだけ_命令の答えを1行ずつ流す() {
    let st = state();
    // 試験では本物の Deneb のデータに触れない（一時フォルダーに作る）
    let dir = tempfile::tempdir().unwrap();
    st.use_deneb_dir(dir.path().join("deneb"));
    st.set_tailscale_login(Some(LOGIN.into()));
    let args = || Body::from(json!({ "model": "qwen3:8b" }).to_string());
    let (s, h, bytes) = send_raw(
        &st,
        LOOPBACK,
        json_req("POST", "/api/deneb/invoke/conv_create", &owner_cookie()),
        args(),
    )
    .await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(h[header::CONTENT_TYPE], "text/event-stream");
    let lines: Vec<Value> = String::from_utf8(bytes)
        .unwrap()
        .lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect();
    assert!(lines.last().unwrap()["ok"]["id"].is_string(), "{lines:?}");
    // 失敗は err の行で返す
    let (_, _, bytes) = send_raw(
        &st,
        LOOPBACK,
        json_req("POST", "/api/deneb/invoke/conv_get", &owner_cookie()),
        Body::from("{}"),
    )
    .await;
    let last: Value =
        serde_json::from_str(String::from_utf8(bytes).unwrap().lines().last().unwrap()).unwrap();
    assert!(last["err"].is_string(), "{last}");
    // 知らない命令は 404
    let (s, _, _) = send(
        &st,
        LOOPBACK,
        json_req("POST", "/api/deneb/invoke/no_such", &owner_cookie()),
        Body::from("{}"),
    )
    .await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    // Vega（ペアリングした端末）からは断る
    let token = auth::new_secret();
    st.store
        .add_device("[端末名]", &auth::hash_secret(&token))
        .unwrap();
    let vega = json_req(
        "POST",
        "/api/deneb/invoke/conv_list",
        &format!("{TOKEN_COOKIE}={token}"),
    )
    .header(TS_LOGIN_HEADER, LOGIN);
    assert_eq!(
        send(&st, LOOPBACK, vega, Body::from("{}")).await.0,
        StatusCode::FORBIDDEN
    );
    // x-altair のヘッダーがなければ断る（他のサイトからのなりすまし）
    let no_csrf = Request::builder()
        .method("POST")
        .uri("/api/deneb/invoke/conv_list")
        .header(header::COOKIE, owner_cookie())
        .header(header::CONTENT_TYPE, "application/json");
    assert_eq!(
        send(&st, LOOPBACK, no_csrf, Body::from("{}")).await.0,
        StatusCode::FORBIDDEN
    );
}

#[tokio::test]
async fn deneb_のページと落としたファイルの名前() {
    assert_eq!(deneb::page_path("deneb"), Some("deneb/index.html"));
    assert_eq!(deneb::page_path("deneb/chat"), Some("deneb/index.html"));
    assert_eq!(deneb::page_path("deneb/assets/a.js"), None);
    assert_eq!(deneb::page_path("denebx"), None);
    assert_eq!(deneb::safe_name(r"..\..\Windows\a.txt"), "a.txt");
    assert_eq!(deneb::safe_name("x/y:z?.png"), "yz.png");
    assert_eq!(deneb::safe_name(".."), "file");
    let st = state();
    let (s, _, j) = send(
        &st,
        LOOPBACK,
        json_req(
            "POST",
            "/api/deneb/drop?name=%E3%83%A1%E3%83%A2.txt",
            &owner_cookie(),
        )
        .header(header::CONTENT_TYPE, "application/octet-stream"),
        Body::from("hello"),
    )
    .await;
    assert_eq!(s, StatusCode::OK);
    let p = std::path::PathBuf::from(j["paths"][0].as_str().unwrap());
    assert!(p.ends_with("メモ.txt"));
    assert_eq!(std::fs::read_to_string(&p).unwrap(), "hello");
    let _ = std::fs::remove_dir_all(p.parent().unwrap());
}
