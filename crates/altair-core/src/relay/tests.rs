//! 中継のテスト。偽の上流（DeepSeek・Moonshot の形をまねた架空のもの）を 127.0.0.1 に立てて、本物のソケットで確かめる

use super::*;
use crate::db::{Store, add_task};
use crate::settings::Budget;
use axum::extract::State as UpState;
use axum::http::Uri;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};

/// 偽の上流に付ける鍵（本物の鍵ではない）
const UPSTREAM_KEY: &str = "fake-upstream-key-for-relay-tests";
const MARKER: &str = "PROMPT_CONTENT_MARKER";

/// OpenCode 1.19.6 が「やり直す」と決める文の型（exe の中の一覧を写したもの。`tools/m0/lib/usage-relay.mjs` と同じ）。
/// 状態が 402 でも、本文がこれに合うとやり直す。OpenCode の版を上げたら写し直す
const OPENCODE_RETRY_PATTERNS: &[&str] = &[
    r"(?i)429|500|502|503|504|524",
    r"(?i)rate increased too quickly|rate limit|rate-limit|rate_limit|too many requests",
    r"(?i)overloaded|service unavailable|service_unavailable|service-unavailable|internal error|internal_error|internal server error|server error|server_error|server-error|provider returned error|provider_returned_error|provider-returned-error",
    r"(?i)terminated|fetch failed|failed to fetch|network[-_\s]error|upstream connect|connection error|connection refused|connection lost|socket connection was closed|socket hang up|reset before headers|getaddrinfo|enotfound|eai_again|econnrefused|econnreset|etimedout",
    r"(?i)^timeout$|\b(?:request|response|connection|network|stream|read) (?:timeout|timed out|time out)\b",
    r"(?i)try your request again|retry your request|resource exhausted|resource_exhausted",
    r"(?i)\btry again (?:later|in\b)|\b(?:currently|temporarily) at capacity\b",
];

fn retried_by_opencode(text: &str) -> bool {
    OPENCODE_RETRY_PATTERNS
        .iter()
        .any(|p| regex::Regex::new(p).unwrap().is_match(text))
}

/// 偽の上流が受けた頼み
#[derive(Debug, Clone)]
struct Seen {
    path: String,
    authorization: String,
    user_agent: String,
    session: Option<String>,
    body: Value,
    /// 答えを流し終える前に、頼んだ側（中継）が切った
    closed_early: Arc<AtomicBool>,
}

type SeenLog = Arc<Mutex<Vec<Seen>>>;

async fn fake_upstream() -> (String, SeenLog) {
    let seen = SeenLog::default();
    let app = Router::new()
        .fallback(fake_handler)
        .with_state(seen.clone());
    let listener = tokio::net::TcpListener::bind((Ipv4Addr::LOCALHOST, 0))
        .await
        .unwrap();
    let url = format!("http://127.0.0.1:{}", listener.local_addr().unwrap().port());
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    (url, seen)
}

fn header_text(h: &HeaderMap, name: &str) -> Option<String> {
    h.get(name).and_then(|v| v.to_str().ok()).map(String::from)
}

/// モデルが gone なら 404。最後の発言で筋書きを選ぶ：busy・broke・quota・tpd・badkey・toolong は失敗、slow はゆっくり流す、nousage は使った量を返さない
async fn fake_handler(
    UpState(seen): UpState<SeenLog>,
    uri: Uri,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    let req: Value = serde_json::from_slice(&body).unwrap_or(Value::Null);
    let closed = Arc::new(AtomicBool::new(false));
    seen.lock().unwrap().push(Seen {
        path: uri.path().to_string(),
        authorization: header_text(&headers, "authorization").unwrap_or_default(),
        user_agent: header_text(&headers, "user-agent").unwrap_or_default(),
        session: header_text(&headers, SESSION_HEADER),
        body: req.clone(),
        closed_early: closed.clone(),
    });
    if uri.path().ends_with("/models") {
        return Json(json!({ "data": [{ "id": "deepseek-flash" }] })).into_response();
    }
    let mode = req["messages"]
        .as_array()
        .and_then(|m| m.last())
        .and_then(|m| m["content"].as_str())
        .unwrap_or_default()
        .to_string();
    // 入っていないローカルのモデル（Ollama の 404）
    if req["model"].as_str() == Some("gone") {
        return (
            StatusCode::NOT_FOUND,
            Json(json!({ "error": { "message": "model 'gone' not found" } })),
        )
            .into_response();
    }
    // 0 円のモデル（free-…）と、Altair が作るローカルの派生モデル（altair-…）は、筋書きの失敗を返さない
    // （altair-down… だけは、ローカルのモデルが失敗するときを試すために筋書きどおり失敗する）
    let free = req["model"].as_str().is_some_and(|m| {
        m.starts_with("free-") || (m.starts_with("altair-") && !m.starts_with("altair-down"))
    });
    let fail = if free {
        None
    } else {
        match mode.as_str() {
            "busy" => Some((429, json!({ "message": "Rate limit reached (fake)" }))),
            "broke" => Some((
                402,
                json!({ "message": "Insufficient Balance", "type": "unknown_error" }),
            )),
            "quota" => Some((
                429,
                json!({ "message": "Your account is suspended, please check your plan and billing details (fake)", "type": "exceeded_current_quota_error" }),
            )),
            "tpd" => Some((
                429,
                json!({ "message": "Your account reached organization max TPD rate limit (fake)", "type": "rate_limit_reached_error" }),
            )),
            "badkey" => Some((
                401,
                json!({ "message": "Invalid Authentication", "type": "invalid_authentication_error" }),
            )),
            "toolong" => Some((
                400,
                json!({ "message": "context length exceeded (fake)", "type": "invalid_request_error" }),
            )),
            _ => None,
        }
    };
    if let Some((status, error)) = fail {
        return (
            StatusCode::from_u16(status).unwrap(),
            [(header::RETRY_AFTER, "3")],
            Json(json!({ "error": error })),
        )
            .into_response();
    }
    let usage = json!({ "prompt_tokens": 1000, "completion_tokens": 20, "prompt_cache_hit_tokens": 896, "prompt_cache_miss_tokens": 104 });
    if req["stream"].as_bool() != Some(true) {
        return Json(json!({ "choices": [{ "message": { "role": "assistant", "content": "ok" } }], "usage": usage })).into_response();
    }
    let with_usage =
        req["stream_options"]["include_usage"].as_bool() == Some(true) && mode != "nousage";
    let (n, delay) = if mode == "slow" { (20, 100) } else { (3, 5) };
    let (tx, rx) = tokio::sync::mpsc::channel::<Bytes>(1);
    tokio::spawn(async move {
        let mut lines: Vec<String> = (0..n)
            .map(|i| {
                format!(
                    "data: {}\n\n",
                    json!({ "choices": [{ "delta": { "content": format!("part{i} ") } }] })
                )
            })
            .collect();
        if with_usage {
            lines.push(format!(
                "data: {}\n\n",
                json!({ "choices": [], "usage": usage })
            ));
        }
        lines.push("data: [DONE]\n\n".into());
        for line in lines {
            if tx.send(Bytes::from(line)).await.is_err() {
                closed.store(true, Ordering::SeqCst);
                return;
            }
            tokio::time::sleep(Duration::from_millis(delay)).await;
        }
    });
    let body = Body::from_stream(futures_util::stream::unfold(rx, |mut rx| async move {
        rx.recv()
            .await
            .map(|b| (Ok::<_, std::convert::Infallible>(b), rx))
    }));
    ([(header::CONTENT_TYPE, "text/event-stream")], body).into_response()
}

/// 記録の 1 行
#[derive(Debug, Clone, PartialEq)]
struct Row {
    at_ms: i64,
    provider: String,
    model: String,
    task_id: Option<String>,
    oc_session: Option<String>,
    hit: i64,
    miss: i64,
    output: i64,
    cache_write: i64,
    peak: bool,
    usd: f64,
    status: String,
    note: Option<String>,
}

struct Env {
    st: Shared,
    relay: RunningRelay,
    seen: SeenLog,
    http: reqwest::Client,
}

/// 偽の上流と、鍵が deepseek だけにある中継
async fn env() -> Env {
    env_full(Settings::default(), None, &["altair.deepseek"]).await
}

/// 準備したローカルのモデル（この PC から出ない・道具を試した・窓 32k）を能力の表に入れる
fn register_local(st: &AppState, id: &str) {
    let caps = crate::ai::capability::ModelCaps {
        tool_calling: crate::ai::capability::Fact::known(
            true,
            crate::ai::capability::Source::Probe,
            Some(1),
        ),
        context_tokens: crate::ai::capability::Fact::known(
            32_768,
            crate::ai::capability::Source::Provider,
            Some(1),
        ),
        ..crate::ai::capability::ModelCaps::new(id)
    };
    st.store
        .put_model_caps(&caps, crate::ai::capability::Source::Probe, 1)
        .unwrap();
}

/// 0 円のモデルの道も付けた中継（偽の上流は同じ）
async fn env_with_fallback(settings: Settings) -> Env {
    let (url, seen) = fake_upstream().await;
    let chain = settings.fallback.chain.clone();
    let st = AppState::new(Store::open_in_memory().unwrap(), settings, None, None);
    // 能力の表（G-6）：chain のモデルの能力を記録しておく。OpenRouter の無料は道具あり・長い窓、
    // ローカルは Ollama の既定のまま（道具あり・窓 4096。派生モデルを準備していない）
    for id in chain {
        let local = id.starts_with("local/");
        let caps = crate::ai::capability::ModelCaps {
            tool_calling: crate::ai::capability::Fact::known(
                true,
                crate::ai::capability::Source::Probe,
                Some(1),
            ),
            context_tokens: crate::ai::capability::Fact::known(
                if local {
                    crate::ai::capability::OLLAMA_DEFAULT_CTX
                } else {
                    131_072
                },
                crate::ai::capability::Source::Provider,
                Some(1),
            ),
            ..crate::ai::capability::ModelCaps::new(&id)
        };
        st.store
            .put_model_caps(&caps, crate::ai::capability::Source::Probe, 1)
            .unwrap();
    }
    let routes = vec![
        Route {
            provider: "deepseek".into(),
            upstream: url.clone(),
            credential: "altair.deepseek".into(),
        },
        Route {
            provider: "openrouter".into(),
            upstream: format!("{url}/v1"),
            credential: "altair.openrouter".into(),
        },
        Route {
            provider: "local".into(),
            upstream: format!("{url}/v1"),
            credential: String::new(),
        },
    ];
    let keys: KeySource = Arc::new(|name: &str| {
        matches!(name, "altair.deepseek" | "altair.openrouter").then(|| UPSTREAM_KEY.to_string())
    });
    let relay = start(st.clone(), RelayConfig { routes, keys })
        .await
        .unwrap();
    Env {
        st,
        relay,
        seen,
        http: reqwest::Client::builder().no_proxy().build().unwrap(),
    }
}

/// upstream が None なら偽の上流を立てる。with_keys は鍵がある資格情報の名前
async fn env_full(
    settings: Settings,
    upstream: Option<&str>,
    with_keys: &'static [&'static str],
) -> Env {
    let (url, seen) = match upstream {
        Some(u) => (u.to_string(), SeenLog::default()),
        None => fake_upstream().await,
    };
    let st = AppState::new(Store::open_in_memory().unwrap(), settings, None, None);
    let routes = vec![
        Route {
            provider: "deepseek".into(),
            upstream: url.clone(),
            credential: "altair.deepseek".into(),
        },
        Route {
            provider: "moonshotai".into(),
            upstream: format!("{url}/v1"),
            credential: "altair.moonshot".into(),
        },
    ];
    let keys: KeySource =
        Arc::new(move |name: &str| with_keys.contains(&name).then(|| UPSTREAM_KEY.to_string()));
    let relay = start(st.clone(), RelayConfig { routes, keys })
        .await
        .unwrap();
    Env {
        st,
        relay,
        seen,
        http: reqwest::Client::builder().no_proxy().build().unwrap(),
    }
}

fn ask(content: &str) -> Value {
    json!({ "model": "deepseek-flash", "messages": [{ "role": "user", "content": content }] })
}

fn ask_stream(content: &str) -> Value {
    json!({ "model": "deepseek-flash", "stream": true, "stream_options": { "include_usage": true }, "messages": [{ "role": "user", "content": content }] })
}

async fn json_of(res: reqwest::Response) -> Value {
    serde_json::from_slice(&res.bytes().await.unwrap()).unwrap_or(Value::Null)
}

impl Env {
    fn url(&self, path: &str) -> String {
        format!("http://127.0.0.1:{}{path}", self.relay.port())
    }

    async fn post(&self, provider: &str, body: &Value, session: Option<&str>) -> reqwest::Response {
        let mut req = self
            .http
            .post(format!(
                "{}/chat/completions",
                self.relay.base_url(provider)
            ))
            .bearer_auth(self.relay.token())
            .header(header::CONTENT_TYPE, "application/json")
            .body(serde_json::to_vec(body).unwrap());
        if let Some(s) = session {
            req = req.header(SESSION_HEADER, s);
        }
        req.send().await.unwrap()
    }

    /// deepseek に送り、状態と本文（JSON）を返す
    async fn call(&self, body: &Value, session: Option<&str>) -> (StatusCode, Value) {
        let res = self.post("deepseek", body, session).await;
        (res.status(), json_of(res).await)
    }

    fn seen(&self) -> Vec<Seen> {
        self.seen.lock().unwrap().clone()
    }

    fn rows(&self) -> Vec<Row> {
        let c = self.st.store.conn();
        let mut st = c
            .prepare("SELECT at_ms, provider, model, task_id, oc_session, input_hit, input_miss, output, cache_write, peak, usd, status, note FROM usage ORDER BY id")
            .unwrap();
        st.query_map([], |r| {
            Ok(Row {
                at_ms: r.get(0)?,
                provider: r.get(1)?,
                model: r.get(2)?,
                task_id: r.get(3)?,
                oc_session: r.get(4)?,
                hit: r.get(5)?,
                miss: r.get(6)?,
                output: r.get(7)?,
                cache_write: r.get(8)?,
                peak: r.get(9)?,
                usd: r.get(10)?,
                status: r.get(11)?,
                note: r.get(12)?,
            })
        })
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap()
    }

    /// 記録が n 行になるまで待つ（頼んだ側が切ったときは、中継が気づいてから書く）
    async fn wait_rows(&self, n: usize) -> Vec<Row> {
        for _ in 0..150 {
            let rows = self.rows();
            if rows.len() >= n {
                return rows;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        panic!("記録が {n} 行にならない: {:?}", self.rows());
    }
}

fn flash_cost(peak: bool) -> f64 {
    let price = pricing::default_prices()["deepseek/deepseek-flash"];
    pricing::call_cost_usd(
        &price,
        &Usage {
            prompt: 1000,
            hit: 896,
            miss: 104,
            output: 20,
            ..Default::default()
        },
        peak,
    )
}

#[tokio::test]
async fn 鍵を付け替えて流し_使った量と金額を記録する_中身と鍵は残さない() {
    let e = env().await;
    add_task(&e.st.store, "t1", "[作業の名前]", Some("ses_a"), None);
    let body = json!({
        "model": "deepseek-flash",
        "stream": true,
        "stream_options": { "include_usage": true },
        "messages": [{ "role": "system", "content": MARKER }, { "role": "user", "content": MARKER }],
        "tools": [{ "type": "function", "function": { "name": "bash" } }],
    });
    let res = e
        .http
        .post(format!("{}/chat/completions", e.relay.base_url("deepseek")))
        .bearer_auth(e.relay.token())
        .header(SESSION_HEADER, "ses_a")
        .header(header::USER_AGENT, "opencode/test")
        .body(serde_json::to_vec(&body).unwrap())
        .send()
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    assert_eq!(res.headers()["content-type"], "text/event-stream");
    let text = res.text().await.unwrap();
    assert!(
        text.contains("part0 ") && text.ends_with("data: [DONE]\n\n"),
        "{text}"
    );

    let seen = e.seen();
    assert_eq!(seen.len(), 1);
    assert_eq!(seen[0].path, "/chat/completions");
    assert_eq!(
        seen[0].authorization,
        format!("Bearer {UPSTREAM_KEY}"),
        "本物の鍵に付け替える"
    );
    assert_eq!(seen[0].user_agent, "opencode/test");
    assert_eq!(seen[0].session, None, "セッションの ID は上流に送らない");
    assert_eq!(seen[0].body, body, "本文は変えない");

    let rows = e.wait_rows(1).await;
    let r = &rows[0];
    assert_eq!(
        (r.status.as_str(), r.hit, r.miss, r.output, r.cache_write),
        ("ok", 896, 104, 20, 0)
    );
    assert_eq!(
        (r.provider.as_str(), r.model.as_str()),
        ("deepseek", "deepseek-flash")
    );
    assert_eq!(
        (r.task_id.as_deref(), r.oc_session.as_deref()),
        (Some("t1"), Some("ses_a"))
    );
    assert_eq!(r.peak, pricing::is_deepseek_peak(r.at_ms, &[]));
    assert!((r.usd - flash_cost(r.peak)).abs() < 1e-15);
    let spent =
        e.st.store
            .task_by_session("ses_a")
            .unwrap()
            .unwrap()
            .spent_usd;
    assert!((spent - r.usd).abs() < 1e-15, "作業の使った額にも足す");

    // 記録に、頼みの中身・鍵・合言葉を残さない
    let dump = format!("{rows:?}");
    for secret in [MARKER, UPSTREAM_KEY, e.relay.token()] {
        assert!(!dump.contains(secret), "{secret}");
    }
}

#[tokio::test]
async fn 流す頼みに_include_usage_がなければ足し_流さない頼みも数える() {
    let e = env().await;
    let mut no_options = ask("a");
    no_options["stream"] = json!(true);
    let mut off = ask_stream("b");
    off["stream_options"]["include_usage"] = json!(false);
    for body in [no_options, off] {
        let res = e.post("deepseek", &body, None).await;
        assert_eq!(res.status(), StatusCode::OK);
        res.text().await.unwrap();
    }
    let (s, j) = e.call(&ask("c"), None).await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(j["choices"][0]["message"]["content"], "ok");
    // 上流が使った量を返さない流し
    let res = e.post("deepseek", &ask_stream("nousage"), None).await;
    res.text().await.unwrap();

    let seen = e.seen();
    assert_eq!(seen[0].body["stream_options"]["include_usage"], true);
    assert_eq!(seen[1].body["stream_options"]["include_usage"], true);
    assert!(
        seen[2].body.get("stream_options").is_none(),
        "流さない頼みは変えない"
    );
    let rows = e.wait_rows(4).await;
    let got: Vec<_> = rows
        .iter()
        .map(|r| (r.status.as_str(), r.note.as_deref(), r.hit))
        .collect();
    assert_eq!(
        got,
        vec![
            ("ok", None, 896),
            ("ok", None, 896),
            ("ok", None, 896),
            ("uncounted", Some("no_usage"), 0)
        ]
    );
    assert!(rows[3].usd.abs() < f64::EPSILON);
}

#[tokio::test]
async fn 合言葉のない頼みと_ない道は_上流に送らずに断る() {
    let e = env().await;
    let url = format!("{}/chat/completions", e.relay.base_url("deepseek"));
    let body = serde_json::to_vec(&ask("x")).unwrap();
    for res in [
        e.http.post(&url).body(body.clone()).send().await.unwrap(),
        e.http
            .post(&url)
            .bearer_auth("wrong")
            .body(body.clone())
            .send()
            .await
            .unwrap(),
        e.http
            .post(&url)
            .header(header::AUTHORIZATION, e.relay.token())
            .body(body.clone())
            .send()
            .await
            .unwrap(),
        e.http.get(e.url("/")).send().await.unwrap(),
    ] {
        assert_eq!(res.status(), StatusCode::UNAUTHORIZED);
        assert_eq!(
            json_of(res).await["error"],
            json!({ "message": MSG_TOKEN, "type": "altair_token" })
        );
    }
    for (method, path) in [
        (Method::POST, "/deepseek/user/balance"),
        (Method::GET, "/deepseek/chat/completions"),
        (Method::POST, "/zai/chat/completions"),
        (Method::POST, "/chat/completions"),
        (Method::GET, "/"),
    ] {
        let res = e
            .http
            .request(method.clone(), e.url(path))
            .bearer_auth(e.relay.token())
            .body(body.clone())
            .send()
            .await
            .unwrap();
        assert_eq!(res.status(), StatusCode::NOT_FOUND, "{method} {path}");
        assert_eq!(json_of(res).await["error"]["type"], "altair_path");
    }
    assert!(e.seen().is_empty());
    assert!(e.rows().is_empty());

    // モデルの一覧は、鍵を付けて通す（記録しない）
    let res = e
        .http
        .get(format!("{}/models", e.relay.base_url("deepseek")))
        .bearer_auth(e.relay.token())
        .send()
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    assert_eq!(json_of(res).await["data"][0]["id"], "deepseek-flash");
    let seen = e.seen();
    assert_eq!(
        (seen[0].path.as_str(), seen[0].authorization.clone()),
        ("/models", format!("Bearer {UPSTREAM_KEY}"))
    );
    assert!(e.rows().is_empty());
}

#[tokio::test]
async fn 料金表にないモデルと読めない本文は_上流に送らずに_400() {
    let e = env().await;
    let unknown =
        json!({ "model": "deepseek-unknown", "messages": [{ "role": "user", "content": "x" }] });
    let (s, j) = e.call(&unknown, Some("ses_x")).await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    assert_eq!(
        j["error"],
        json!({ "message": MSG_UNPRICED, "type": "altair_unpriced" })
    );
    let res = e
        .http
        .post(format!("{}/chat/completions", e.relay.base_url("deepseek")))
        .bearer_auth(e.relay.token())
        .body("{")
        .send()
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::BAD_REQUEST);
    assert_eq!(json_of(res).await["error"]["type"], "altair_unreadable");
    assert!(e.seen().is_empty());
    let got: Vec<_> = e
        .rows()
        .iter()
        .map(|r| {
            (
                r.status.clone(),
                r.model.clone(),
                r.note.clone(),
                r.oc_session.clone(),
            )
        })
        .collect();
    assert_eq!(
        got,
        vec![
            (
                "unpriced".into(),
                "deepseek-unknown".into(),
                None,
                Some("ses_x".into())
            ),
            (
                "unpriced".into(),
                String::new(),
                Some("unreadable".into()),
                None
            ),
        ]
    );

    // 設定の料金表に足せば通り、その値で数える（混む時間帯の倍率は 1）
    e.st.update_settings(|s| {
        s.prices.insert(
            "deepseek/deepseek-unknown".into(),
            Price {
                hit: 0.01,
                miss: 0.1,
                output: 0.2,
                cache_write: 0.0,
                peak_multiplier: 1.0,
                long_from: 0,
                long_multiplier: 1.0,
            },
        );
    })
    .unwrap();
    assert_eq!(e.call(&unknown, None).await.0, StatusCode::OK);
    assert_eq!(e.seen().len(), 1);
    let rows = e.wait_rows(3).await;
    assert!((rows[2].usd - (896.0 * 0.01 + 104.0 * 0.1 + 20.0 * 0.2) / 1e6).abs() < 1e-15);
}

#[tokio::test]
async fn 作業の上限_達する_1_回の分は越え_それからは断る() {
    let e = env().await;
    add_task(&e.st.store, "t1", "[作業 1]", Some("ses_a"), Some(1));
    add_task(&e.st.store, "t2", "[作業 2]", Some("ses_b"), None);
    assert_eq!(
        e.call(&ask("one"), Some("ses_a")).await.0,
        StatusCode::OK,
        "上限の前は通す"
    );
    // 使った額を、上限（1 円 = 1/159 ドル）を少し越えたところにする
    e.st.store
        .conn()
        .execute(
            "UPDATE tasks SET spent_usd = ?1 WHERE id = 't1'",
            [1.0 / 159.0 + 1e-9],
        )
        .unwrap();
    let (s, j) = e.call(&ask("two"), Some("ses_a")).await;
    assert_eq!(s, StatusCode::PAYMENT_REQUIRED);
    assert_eq!(
        j["error"],
        json!({ "message": MSG_TASK_CAP, "type": "altair_cap" })
    );
    assert_eq!(e.seen().len(), 1, "断った呼び出しは上流に送らない");
    // 上限のない作業は設定の既定（300 円）で見る。作業に結びつかない呼び出しは月の上限だけで見る
    assert_eq!(e.call(&ask("three"), Some("ses_b")).await.0, StatusCode::OK);
    assert_eq!(
        e.call(&ask("four"), Some("ses_unknown")).await.0,
        StatusCode::OK
    );
    assert_eq!(e.call(&ask("five"), None).await.0, StatusCode::OK);
    let rows = e.wait_rows(5).await;
    let got: Vec<_> = rows
        .iter()
        .map(|r| {
            (
                r.status.as_str(),
                r.note.as_deref(),
                r.task_id.as_deref(),
                r.oc_session.as_deref(),
            )
        })
        .collect();
    assert_eq!(
        got,
        vec![
            ("ok", None, Some("t1"), Some("ses_a")),
            ("refused", Some("task_cap"), Some("t1"), Some("ses_a")),
            ("ok", None, Some("t2"), Some("ses_b")),
            ("ok", None, None, Some("ses_unknown")),
            ("ok", None, None, None),
        ]
    );
    // 設定の既定の上限も効く
    e.st.update_settings(|s| s.budget.task_yen = 0).unwrap();
    assert_eq!(
        e.call(&ask("six"), Some("ses_b")).await.0,
        StatusCode::PAYMENT_REQUIRED
    );
}

#[tokio::test]
async fn 月の上限は日本時間の今月の_api_の額で見て_どの呼び出しも断る() {
    let e = env_full(
        Settings {
            budget: Budget {
                monthly_yen: 1,
                task_yen: 300,
                task_min: 120,
            },
            ..Default::default()
        },
        None,
        &["altair.deepseek"],
    )
    .await;
    add_task(&e.st.store, "t1", "[作業]", Some("ses_a"), Some(1000));
    let (y, m) = clock::month_jst(crate::now_ms());
    let (from, _) = clock::month_range_jst(y, m);
    let past = |at_ms: i64, usd: f64| UsageRecord {
        at_ms,
        provider: "deepseek".into(),
        model: "deepseek-flash".into(),
        usd,
        status: "ok",
        ..Default::default()
    };
    // 先月の分は数えない
    record(&e.st, &past(from - 1, 1.0));
    assert_eq!(e.call(&ask("one"), Some("ses_a")).await.0, StatusCode::OK);
    // 今月の分で 1 円（1/159 ドル）に達したら、作業に結びつくかどうかに関わらず断る
    record(&e.st, &past(from, 1.0 / 159.0));
    for session in [Some("ses_a"), None] {
        let (s, j) = e.call(&ask("two"), session).await;
        assert_eq!(s, StatusCode::PAYMENT_REQUIRED);
        assert_eq!(
            j["error"],
            json!({ "message": MSG_MONTH_CAP, "type": "altair_cap" })
        );
    }
    assert_eq!(e.seen().len(), 1);
    let notes: Vec<_> = e
        .rows()
        .into_iter()
        .filter(|r| r.status == "refused")
        .map(|r| r.note)
        .collect();
    assert_eq!(notes, vec![Some("month_cap".to_string()); 2]);
}

#[tokio::test]
async fn 円のレートが正しくなければ_上限と比べられないので断る() {
    for rate in [0.0, -1.0, f64::NAN, f64::INFINITY] {
        let e = env_full(
            Settings {
                yen_per_usd: rate,
                ..Default::default()
            },
            None,
            &["altair.deepseek"],
        )
        .await;
        let (s, j) = e.call(&ask("x"), None).await;
        assert_eq!(s, StatusCode::PAYMENT_REQUIRED, "{rate}");
        assert_eq!(
            j["error"],
            json!({ "message": MSG_BAD_RATE, "type": "altair_cap" }),
            "{rate}"
        );
        assert!(e.seen().is_empty());
        assert_eq!(e.rows()[0].note.as_deref(), Some("bad_rate"));
    }
}

#[test]
fn 断りの文は数字も英字も入れず_opencode_がやり直す型に合わない() {
    let mut all = vec![
        MSG_TOKEN,
        MSG_PATH,
        MSG_UNREADABLE,
        MSG_UNPRICED,
        MSG_TASK_CAP,
        MSG_MONTH_CAP,
        MSG_BAD_RATE,
        MSG_LEDGER,
        MSG_NO_KEY,
        MSG_NETWORK,
    ];
    all.extend(["balance", "auth", "daily_limit", "nokey"].map(fatal_message));
    for m in &all {
        assert!(!m.chars().any(|c| c.is_ascii_alphanumeric()), "{m}");
        assert!(!retried_by_opencode(m), "{m}");
    }
    // 本文全体（type も入る）でも合わない
    for kind in [
        "altair_token",
        "altair_path",
        "altair_unreadable",
        "altair_unpriced",
        "altair_cap",
        "altair_stop",
        "altair_network",
    ] {
        for m in &all {
            let body = json!({ "error": { "message": m, "type": kind } }).to_string();
            assert!(!retried_by_opencode(&body), "{body}");
        }
    }
    // 写した型そのものは働く（M0 の前の文「上限 0.32172314500000004 円」は 500 を含むので、やり直された）
    assert!(retried_by_opencode("上限 0.32172314500000004 円"));
    assert!(retried_by_opencode("Rate limit reached"));
    assert!(retried_by_opencode("The engine is currently overloaded"));
}

#[test]
fn 上流の失敗の見分け_残高切れ_鍵の誤り_一日の上限だけを待っても直らないものとする() {
    let body = |message: &str, kind: &str| {
        json!({ "error": { "message": message, "type": kind } })
            .to_string()
            .into_bytes()
    };
    assert_eq!(
        classify_upstream_error(402, &body("Insufficient Balance", "unknown_error")),
        Some("balance")
    );
    assert_eq!(
        classify_upstream_error(
            429,
            &body(
                "Your account is suspended, please check your plan and billing details",
                "exceeded_current_quota_error"
            )
        ),
        Some("balance")
    );
    assert_eq!(
        classify_upstream_error(403, br#"{"error":{"message":"insufficient balance"}}"#),
        Some("balance")
    );
    assert_eq!(
        classify_upstream_error(
            401,
            &body("Invalid Authentication", "invalid_authentication_error")
        ),
        Some("auth")
    );
    assert_eq!(
        classify_upstream_error(
            429,
            &body(
                "Your account reached organization max TPD rate limit",
                "rate_limit_reached_error"
            )
        ),
        Some("daily_limit")
    );
    // 1 分ごとの上限や混雑は、待てば直るので見分けない（OpenCode がやり直す）
    assert_eq!(
        classify_upstream_error(
            429,
            &body(
                "Your account reached max RPM: 3, please try again after 1 seconds",
                "rate_limit_reached_error"
            )
        ),
        None
    );
    assert_eq!(
        classify_upstream_error(
            429,
            &body(
                "The engine is currently overloaded",
                "engine_overloaded_error"
            )
        ),
        None
    );
    assert_eq!(
        classify_upstream_error(500, b"<html>bad gateway</html>"),
        None
    );
    assert_eq!(
        classify_upstream_error(
            400,
            &body("context length exceeded", "invalid_request_error")
        ),
        None
    );
    // 語の一部に TPD があるだけなら、一日の上限としない
    assert_eq!(
        classify_upstream_error(429, &body("max stpd reached", "")),
        None
    );
}

#[tokio::test]
async fn 待っても直らない上流の失敗は_402_で返し_ほかの失敗はそのまま返す() {
    let e = env().await;
    for (mode, kind) in [
        ("broke", "balance"),
        ("quota", "balance"),
        ("tpd", "daily_limit"),
        ("badkey", "auth"),
    ] {
        let (s, j) = e.call(&ask(mode), None).await;
        assert_eq!(s, StatusCode::PAYMENT_REQUIRED, "{mode}");
        // 上流の状態と文は返さない（429・rate limit などで OpenCode がやり直すため）
        assert_eq!(
            j,
            json!({ "error": { "message": fatal_message(kind), "type": "altair_stop" } }),
            "{mode}"
        );
    }
    // 1 分ごとの上限はそのまま 429 で返し、retry-after も渡す
    let res = e.post("deepseek", &ask("busy"), None).await;
    assert_eq!(res.status(), StatusCode::TOO_MANY_REQUESTS);
    assert_eq!(res.headers()["retry-after"], "3");
    assert!(
        res.text()
            .await
            .unwrap()
            .contains("Rate limit reached (fake)")
    );
    let (s, j) = e.call(&ask("toolong"), None).await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    assert_eq!(j["error"]["type"], "invalid_request_error");

    let rows = e.rows();
    let got: Vec<_> = rows
        .iter()
        .map(|r| (r.status.as_str(), r.note.as_deref().unwrap_or_default()))
        .collect();
    assert_eq!(
        got,
        vec![
            ("error", "balance"),
            ("error", "balance"),
            ("error", "daily_limit"),
            ("error", "auth"),
            ("error", "http_429"),
            ("error", "http_400")
        ]
    );
    // 上流の文（アカウントの番号などが入る）は記録に残さない
    assert!(!format!("{rows:?}").contains("fake"));
}

#[tokio::test]
async fn つながらない上流は_502_で返して記録する() {
    let e = env_full(
        Settings::default(),
        Some("http://127.0.0.1:0"),
        &["altair.deepseek"],
    )
    .await;
    let (s, j) = e.call(&ask("x"), None).await;
    assert_eq!(s, StatusCode::BAD_GATEWAY);
    assert_eq!(
        j["error"],
        json!({ "message": MSG_NETWORK, "type": "altair_network" })
    );
    let rows = e.rows();
    assert_eq!(
        (rows[0].status.as_str(), rows[0].note.as_deref()),
        ("error", Some("network"))
    );
}

#[tokio::test]
async fn 混雑したら0円のモデルへ切り替えて答えを返す() {
    let mut settings = Settings::default();
    settings.fallback.chain = vec!["openrouter/free-model:free".into()];
    let e = env_with_fallback(settings).await;
    let (s, j) = e.call(&ask("busy"), None).await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(j["choices"][0]["message"]["content"], "ok");
    let seen = e.seen();
    assert_eq!(seen.len(), 2, "1 回目は DeepSeek、2 回目は OpenRouter");
    assert_eq!(seen[1].body["model"], "free-model:free");
    assert_eq!(seen[1].authorization, format!("Bearer {UPSTREAM_KEY}"));
    let rows = e.wait_rows(2).await;
    let got: Vec<_> = rows
        .iter()
        .map(|r| {
            (
                r.provider.as_str(),
                r.model.as_str(),
                r.status.as_str(),
                r.note.as_deref(),
            )
        })
        .collect();
    assert_eq!(
        got,
        vec![
            ("deepseek", "deepseek-flash", "error", Some("http_429")),
            ("openrouter", "free-model:free", "ok", None)
        ]
    );
    assert!(
        rows[1].usd.abs() < f64::EPSILON,
        "0 円のモデルは支出に足さない"
    );
}

#[tokio::test]
async fn 月の上限に達しても0円のモデルで続けられる() {
    let mut settings = Settings::default();
    settings.budget.monthly_yen = 0;
    settings.fallback.chain = vec!["openrouter/free-model:free".into()];
    let e = env_with_fallback(settings).await;
    let (s, _) = e.call(&ask("x"), None).await;
    assert_eq!(s, StatusCode::OK);
    let rows = e.wait_rows(2).await;
    assert_eq!(
        (rows[0].status.as_str(), rows[0].note.as_deref()),
        ("refused", Some("month_cap"))
    );
    assert_eq!(
        (rows[1].provider.as_str(), rows[1].status.as_str()),
        ("openrouter", "ok")
    );
}

#[tokio::test]
async fn 外へ出さない作業がローカルのモデルを持たなければ外へも予備へも送らない() {
    // 送り先が「ローカルだけ」のリポジトリの作業で、モデルが外のもの（前の版の作業）なら、外へ送らずに断る（2026-12-04。
    // 前は DeepSeek に送ってから失敗を返していた）
    let mut settings = Settings::default();
    settings.fallback.chain = vec![
        "openrouter/free-open:free".into(),
        "local/free-local".into(),
    ];
    let e = env_with_fallback(settings).await;
    let repo =
        e.st.store
            .add_repo(&crate::db::Repo {
                destination: "local".into(),
                ..crate::db::sample_repo("/tmp/[repo]")
            })
            .unwrap();
    let t =
        e.st.store
            .insert_task(&crate::db::Task {
                title: "[作業]".into(),
                assignee: "altair".into(),
                status: "running".into(),
                repo_id: Some(repo.id),
                oc_session: Some("ses_local".into()),
                ..Default::default()
            })
            .unwrap();
    assert!(!t.id.is_empty());
    let (s, _) = e.call(&ask("busy"), Some("ses_local")).await;
    assert_eq!(s, StatusCode::PAYMENT_REQUIRED);
    assert!(e.seen().is_empty(), "外へも 0 円のモデルへも送らない");
}

#[tokio::test]
async fn 作業は窓の足りないローカルを能力で外して外の0円モデルに切り替える() {
    let mut settings = Settings::default();
    // 0 円のクラウドの一覧は、この試験では使わない（予備の順だけを見る）
    settings.free_cloud.enabled = false;
    settings.fallback.chain = vec![
        "local/free-local".into(),
        "openrouter/free-open:free".into(),
    ];
    let e = env_with_fallback(settings).await;
    let t =
        e.st.store
            .insert_task(&crate::db::Task {
                title: "[作業]".into(),
                assignee: "altair".into(),
                status: "running".into(),
                oc_session: Some("ses_open".into()),
                ..Default::default()
            })
            .unwrap();
    assert!(!t.id.is_empty());
    let (s, _) = e.call(&ask("busy"), Some("ses_open")).await;
    assert_eq!(s, StatusCode::OK);
    let seen = e.seen();
    assert_eq!(seen.len(), 2);
    assert_eq!(seen[1].body["model"], "free-open:free");
    // ローカル（Ollama の既定の窓 4096）は作業の窓（32k）に足りないので外し、そのわけと、予備に切り替えたことを残す（G-6・G-7）
    let ev = e.st.store.task_events(&t.id).unwrap();
    let kinds: Vec<&str> = ev.iter().map(|(_, k, _)| k.as_str()).collect();
    let (_, _, rej) = ev
        .iter()
        .find(|(_, k, _)| k == "model.capability_rejected")
        .expect("能力で外した記録");
    assert_eq!(rej["model"], "local/free-local");
    assert!(
        rej["reasons"].as_str().unwrap().contains("窓の長さ"),
        "{rej}"
    );
    let (_, _, fb) = ev
        .iter()
        .find(|(_, k, _)| k == "model.fallback")
        .expect("予備に切り替えた記録");
    assert_eq!(fb["from"], "deepseek/deepseek-flash");
    assert_eq!(fb["to"], "openrouter/free-open:free");
    assert_eq!(fb["reason"], "http_429");
    assert!(kinds.contains(&"model.unavailable"), "{kinds:?}");
}

#[tokio::test]
async fn 作業は準備した派生モデル_窓32kならローカルへ切り替える() {
    let mut settings = Settings::default();
    settings.fallback.chain = vec!["local/qwen3:8b".into()];
    let e = env_with_fallback(settings).await;
    // 持ち主が「準備」した派生モデル（道具を試して通った・窓 32k）
    let derived = crate::ai::capability::ModelCaps {
        tool_calling: crate::ai::capability::Fact::known(
            true,
            crate::ai::capability::Source::Probe,
            Some(1),
        ),
        context_tokens: crate::ai::capability::Fact::known(
            32_768,
            crate::ai::capability::Source::Provider,
            Some(1),
        ),
        ..crate::ai::capability::ModelCaps::new("local/altair-qwen3_8b:32k")
    };
    e.st.store
        .put_model_caps(&derived, crate::ai::capability::Source::Probe, 1)
        .unwrap();
    let t =
        e.st.store
            .insert_task(&crate::db::Task {
                title: "[作業]".into(),
                assignee: "altair".into(),
                status: "running".into(),
                oc_session: Some("ses_d".into()),
                ..Default::default()
            })
            .unwrap();
    let (s, _) = e.call(&ask("busy"), Some("ses_d")).await;
    assert_eq!(s, StatusCode::OK);
    let seen = e.seen();
    assert_eq!(seen.len(), 2);
    assert_eq!(seen[1].body["model"], "altair-qwen3_8b:32k");
    assert_eq!(seen[1].authorization, "", "ローカルには鍵を付けない");
    let ev = e.st.store.task_events(&t.id).unwrap();
    assert!(
        ev.iter()
            .any(|(_, k, b)| k == "model.fallback" && b["to"] == "local/altair-qwen3_8b:32k")
    );
}

#[tokio::test]
async fn 外へ出さない作業は外のモデルを名指しされてもローカルのモデルに回し_ローカルがなければ断る()
{
    let e = env_with_fallback(Settings::default()).await;
    register_local(&e.st, "local/altair-qwen3_8b:32k");
    let repo =
        e.st.store
            .add_repo(&crate::db::Repo {
                destination: "local".into(),
                ..crate::db::sample_repo("/tmp/[repo]")
            })
            .unwrap();
    // ローカルのモデルで動いている作業：OpenCode が題名のために外のモデル（small_model）を呼んでも、ローカルに回す
    e.st.store
        .insert_task(&crate::db::Task {
            title: "[作業]".into(),
            assignee: "altair".into(),
            status: "running".into(),
            repo_id: Some(repo.id.clone()),
            model: "local/altair-qwen3_8b:32k".into(),
            oc_session: Some("ses_l".into()),
            ..Default::default()
        })
        .unwrap();
    let (s, _) = e.call(&ask("x"), Some("ses_l")).await;
    assert_eq!(s, StatusCode::OK);
    let seen = e.seen();
    assert_eq!(seen.len(), 1);
    assert_eq!(seen[0].body["model"], "altair-qwen3_8b:32k");
    assert_eq!(seen[0].authorization, "", "外の鍵を付けない");
    // ローカルのモデルを持たない（古い）作業は、外へ送らずに断る
    e.st.store
        .insert_task(&crate::db::Task {
            title: "[作業]".into(),
            assignee: "altair".into(),
            status: "running".into(),
            repo_id: Some(repo.id.clone()),
            model: "deepseek/deepseek-flash".into(),
            oc_session: Some("ses_x".into()),
            ..Default::default()
        })
        .unwrap();
    let (s, j) = e.call(&ask("x"), Some("ses_x")).await;
    assert_eq!(s, StatusCode::PAYMENT_REQUIRED, "{j}");
    assert_eq!(j["error"]["type"], "altair_stop");
    assert_eq!(e.seen().len(), 1, "外へは送らない");
}

#[tokio::test]
async fn ローカルのモデルを直接使うときは鍵も予算も見ずに0円で通す() {
    // 月の予算を 0 円にしても、ローカル（0 円）は断らない
    let mut settings = Settings::default();
    settings.budget.monthly_yen = 0;
    let e = env_with_fallback(settings).await;
    register_local(&e.st, "local/altair-qwen3_8b:32k");
    let r = e
        .post(
            "local",
            &json!({ "model": "altair-qwen3_8b:32k", "messages": [{ "role": "user", "content": "x" }] }),
            None,
        )
        .await;
    assert_eq!(r.status(), StatusCode::OK);
    let seen = e.seen();
    assert_eq!(seen.len(), 1);
    assert_eq!(seen[0].authorization, "");
    assert_eq!(seen[0].body["model"], "altair-qwen3_8b:32k");
}

#[tokio::test]
async fn ローカルの道でも確かめていないモデルとollamaのクラウドのモデルは送らない() {
    let e = env_with_fallback(Settings::default()).await;
    // Ollama のクラウドのモデル（外へ中継する）：名前が local/ でも、能力の表では外
    let cloud = crate::ai::capability::from_ollama_show(
        "gpt-oss:120b-cloud",
        &json!({ "capabilities": ["tools"], "remote_host": "https://ollama.com:443" }),
        Some(32_768),
        1,
    )
    .unwrap();
    e.st.store
        .put_model_caps(&cloud, crate::ai::capability::Source::Provider, 1)
        .unwrap();
    for model in ["gpt-oss:120b-cloud", "never-seen:7b"] {
        let r = e
            .post(
                "local",
                &json!({ "model": model, "messages": [{ "role": "user", "content": "x" }] }),
                None,
            )
            .await;
        assert_eq!(r.status(), StatusCode::BAD_REQUEST, "{model}");
    }
    assert!(e.seen().is_empty(), "どこにも送らない");
}

#[tokio::test]
async fn ローカルのモデルの会話は失敗しても外の予備へ切り替えない() {
    let mut settings = Settings::default();
    settings.fallback.chain = vec!["openrouter/free-open:free".into()];
    let e = env_with_fallback(settings).await;
    register_local(&e.st, "local/altair-down:32k");
    // ローカルのモデルが混雑を返しても、外の OpenRouter には回さない（ローカルで話した中身を外へ出さない）
    let r = e
        .post(
            "local",
            &json!({ "model": "altair-down:32k", "messages": [{ "role": "user", "content": "busy" }] }),
            None,
        )
        .await;
    assert_eq!(r.status(), StatusCode::TOO_MANY_REQUESTS);
    let seen = e.seen();
    assert_eq!(seen.len(), 1, "外の予備には送らない");
    assert_eq!(seen[0].body["model"], "altair-down:32k");
}

#[tokio::test]
async fn 出どころの分からない頼みは外へ出さない作業が動いている間は外へ送らない() {
    let e = env_with_fallback(Settings::default()).await;
    let repo =
        e.st.store
            .add_repo(&crate::db::Repo {
                destination: "local".into(),
                ..crate::db::sample_repo("/tmp/[repo]")
            })
            .unwrap();
    // 動いていなければ、出どころの分からない頼み（会話・作業・リポジトリの印なし）は今までどおり
    let (s, _) = e.call(&ask("x"), None).await;
    assert_eq!(s, StatusCode::OK);
    e.st.store
        .insert_task(&crate::db::Task {
            title: "[作業]".into(),
            assignee: "altair".into(),
            status: "running".into(),
            repo_id: Some(repo.id.clone()),
            model: "local/altair-x:32k".into(),
            oc_session: Some("ses_k".into()),
            ..Default::default()
        })
        .unwrap();
    let (s, _) = e.call(&ask("x"), None).await;
    assert_eq!(s, StatusCode::PAYMENT_REQUIRED);
    // 分ける頼みはリポジトリの印で決める：外へ出さないリポジトリなら外へ送らない
    let r = e
        .http
        .post(format!("{}/chat/completions", e.relay.base_url("deepseek")))
        .bearer_auth(e.relay.token())
        .header(header::CONTENT_TYPE, "application/json")
        .header(crate::relay::REPO_HEADER, &repo.id)
        .body(serde_json::to_vec(&ask("x")).unwrap())
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), StatusCode::PAYMENT_REQUIRED);
    assert_eq!(e.seen().len(), 1, "外へは最初の 1 回だけ");
}

#[tokio::test]
async fn 本番どおり能力を記録していない予備は使わない() {
    // 試験用に能力を書き込まない形（本番の既定の chain の OpenRouter と同じ）
    let mut settings = Settings::default();
    settings.fallback.chain = vec!["openrouter/free-open:free".into()];
    let e = env_with_fallback(settings).await;
    e.st.store
        .delete_model_caps(
            "openrouter/free-open:free",
            crate::ai::capability::Source::Probe,
        )
        .unwrap();
    let (s, _) = e.call(&ask("busy"), None).await;
    assert_eq!(s, StatusCode::TOO_MANY_REQUESTS);
    assert_eq!(e.seen().len(), 1, "能力が分からない予備には送らない");
}

#[tokio::test]
async fn 残高切れで0円のモデルも入っていなければ残高切れを返して知らせる() {
    let mut settings = Settings::default();
    settings.fallback.chain = vec!["local/gone".into()];
    let e = env_with_fallback(settings).await;
    let (s, j) = e.call(&ask("broke"), None).await;
    assert_eq!(s, StatusCode::PAYMENT_REQUIRED, "{j}");
    assert_eq!(
        j["error"]["type"], "altair_stop",
        "model not found ではなく残高切れを返す"
    );
    assert_eq!(e.seen().len(), 2);
    let mut found = false;
    for _ in 0..50 {
        if e.st
            .store
            .notice_key_since("balance-empty:deepseek", 0)
            .unwrap()
        {
            found = true;
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
    assert!(found, "残高がなくなった知らせを出す");
}

#[tokio::test]
async fn ローカルだけの会話では外の0円モデルへは切り替えない() {
    let mut settings = Settings::default();
    settings.fallback.chain = vec![
        "openrouter/free-open:free".into(),
        "local/free-local".into(),
    ];
    let e = env_with_fallback(settings).await;
    let repo =
        e.st.store
            .add_repo(&crate::db::Repo {
                destination: "local".into(),
                ..crate::db::sample_repo("/tmp/[repo]")
            })
            .unwrap();
    let conv = e.st.store.add_conversation("[会話]", "pc").unwrap();
    e.st.store
        .conn()
        .execute(
            "UPDATE conversations SET repo_id = ?2 WHERE id = ?1",
            rusqlite::params![conv.id, repo.id],
        )
        .unwrap();
    let res = e
        .http
        .post(format!("{}/chat/completions", e.relay.base_url("deepseek")))
        .bearer_auth(e.relay.token())
        .header(header::CONTENT_TYPE, "application/json")
        .header(CONVERSATION_HEADER, &conv.id)
        .body(serde_json::to_vec(&ask("busy")).unwrap())
        .send()
        .await
        .unwrap();
    // 外へ出さない会話は、外のモデル（DeepSeek）を名指しされても外へ送らずに断る（2026-12-04。前は DeepSeek に送ってから
    // 0 円のモデルを探していた）。会話はローカルのモデルを選んで話す
    assert_eq!(res.status(), StatusCode::PAYMENT_REQUIRED);
    assert!(e.seen().is_empty(), "外へは何も送らない");
    let rows = e.rows();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].note.as_deref(), Some("local_only"));
}

#[test]
fn ゼロ円と分かるモデルだけをフォールバックに使う() {
    let mut prices = std::collections::BTreeMap::new();
    prices.insert(
        "openrouter/free-zero".to_string(),
        Price {
            hit: 0.0,
            miss: 0.0,
            output: 0.0,
            cache_write: 0.0,
            peak_multiplier: 1.0,
            long_from: 0,
            long_multiplier: 1.0,
        },
    );
    prices.insert(
        "openrouter/paid".to_string(),
        Price {
            hit: 1.0,
            miss: 1.0,
            output: 1.0,
            cache_write: 0.0,
            peak_multiplier: 1.0,
            long_from: 0,
            long_multiplier: 1.0,
        },
    );
    assert!(is_free_model("openrouter", "free-zero", &prices));
    assert!(is_free_model("openrouter", "some-model:free", &prices));
    assert!(is_free_model("local", "anything", &prices));
    assert!(!is_free_model("openrouter", "paid", &prices));
    assert!(!is_free_model("openrouter", "unknown", &prices));
}

#[tokio::test]
async fn 有料のモデルは0円としてフォールバックに使わない() {
    let mut settings = Settings::default();
    settings.fallback.chain = vec!["openrouter/paid-model".into()];
    let e = env_with_fallback(settings).await;
    let (s, _) = e.call(&ask("busy"), None).await;
    assert_ne!(s, StatusCode::OK, "有料モデルへは切り替えない");
    let seen = e.seen();
    assert_eq!(
        seen.len(),
        1,
        "DeepSeek の 1 回だけで、有料モデルへは送らない"
    );
    assert_eq!(seen[0].body["model"], "deepseek-flash");
}

#[tokio::test]
async fn 鍵が登録されていなければ_上流に送らずに_402() {
    let e = env().await;
    let res = e
        .post(
            "moonshotai",
            &json!({ "model": "kimi-k3.1-pro", "messages": [{ "role": "user", "content": "x" }] }),
            None,
        )
        .await;
    assert_eq!(res.status(), StatusCode::PAYMENT_REQUIRED);
    assert_eq!(
        json_of(res).await["error"],
        json!({ "message": MSG_NO_KEY, "type": "altair_stop" })
    );
    assert!(e.seen().is_empty());
    let rows = e.rows();
    assert_eq!(
        (
            rows[0].provider.as_str(),
            rows[0].status.as_str(),
            rows[0].note.as_deref()
        ),
        ("moonshotai", "error", Some("nokey"))
    );
}

#[tokio::test]
async fn moonshot_は_v1_の下に送り_混む時間帯の倍率をかけない() {
    let e = env_full(
        Settings::default(),
        None,
        &["altair.deepseek", "altair.moonshot"],
    )
    .await;
    let res = e
        .post(
            "moonshotai",
            &json!({ "model": "kimi-k3.1-pro", "messages": [{ "role": "user", "content": "x" }] }),
            None,
        )
        .await;
    assert_eq!(res.status(), StatusCode::OK);
    res.bytes().await.unwrap();
    assert_eq!(e.seen()[0].path, "/v1/chat/completions");
    let rows = e.wait_rows(1).await;
    assert!(!rows[0].peak);
    // 偽の上流は DeepSeek の形で使った量を返す：896×0.2＋104×2＋20×10（100 万トークンあたりのドル）
    assert!((rows[0].usd - 587.2e-6).abs() < 1e-12, "{}", rows[0].usd);
}

#[tokio::test]
async fn 頼んだ側が途中で切ったら上流も切り_数えられなかったと記録する() {
    let e = env().await;
    let mut res = e.post("deepseek", &ask_stream("slow"), Some("ses_a")).await;
    assert_eq!(res.status(), StatusCode::OK);
    let first = res.chunk().await.unwrap().unwrap();
    assert!(String::from_utf8_lossy(&first).contains("part0"));
    drop(res);
    let rows = e.wait_rows(1).await;
    assert_eq!(
        (
            rows[0].status.as_str(),
            rows[0].note.as_deref(),
            rows[0].oc_session.as_deref()
        ),
        ("uncounted", Some("aborted"), Some("ses_a"))
    );
    let closed = e.seen()[0].closed_early.clone();
    for _ in 0..150 {
        if closed.load(Ordering::SeqCst) {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert!(closed.load(Ordering::SeqCst), "上流への接続が切れていない");
}

#[tokio::test]
async fn 止めたら閉じる() {
    let e = env().await;
    let port = e.relay.port();
    e.relay.stop().await;
    assert!(
        tokio::net::TcpStream::connect((Ipv4Addr::LOCALHOST, port))
            .await
            .is_err()
    );
}

#[test]
fn 流す答えから最後の使った量を読む() {
    // 先頭は途中で切れた行、途中の塊の usage は null、改行は CRLF のこともある
    let sse = "\": 1}\n\ndata: {\"choices\":[],\"usage\":null}\r\n\r\ndata: {\"usage\":{\"prompt_tokens\":5}}\n\ndata: {\"choices\":[{}],\"usage\":{\"prompt_tokens\":7}}\r\n\r\ndata: [DONE]\n\n";
    assert_eq!(
        last_usage_from_sse(sse.as_bytes()),
        Some(json!({ "prompt_tokens": 7 }))
    );
    assert_eq!(last_usage_from_sse(b"data: {\"usage\":null}\n\n"), None);
    assert_eq!(last_usage_from_sse(b""), None);
}

#[tokio::test]
async fn 会話は中継を通して返事を流し_会話の_id_付きで金額を記録する() {
    let e = env().await;
    e.st.set_chat_link(Some(e.relay.chat_link()));
    let conv = e.st.store.add_conversation("試し", "vega").unwrap();
    e.st.store
        .add_message(&conv.id, "user", "こんにちは", None, None, "ok")
        .unwrap();
    let (tx, mut rx) = tokio::sync::mpsc::channel(64);
    let m = crate::chat::reply(&e.st, &conv.id, None, tx).await.unwrap();
    assert_eq!(
        (m.role.as_str(), m.status.as_str(), m.text.as_str()),
        ("assistant", "ok", "part0 part1 part2 ")
    );
    assert_eq!(m.model.as_deref(), Some("deepseek/deepseek-flash"));
    let mut deltas = String::new();
    while let Ok(crate::chat::Event::Delta(t)) = rx.try_recv() {
        deltas.push_str(&t);
    }
    assert_eq!(deltas, m.text);
    // 上流には system と前の会話を送る
    let sent = e.seen()[0].body["messages"].as_array().unwrap().clone();
    assert_eq!(sent[0]["role"], "system");
    assert_eq!(sent.last().unwrap()["content"], "こんにちは");
    let rows = e.rows();
    assert_eq!(rows.len(), 1);
    let cid: Option<String> =
        e.st.store
            .conn()
            .query_row("SELECT conversation_id FROM usage", [], |r| r.get(0))
            .unwrap();
    assert_eq!(cid.as_deref(), Some(conv.id.as_str()));
    assert!(rows[0].usd > 0.0 && (m.usd.unwrap() - rows[0].usd).abs() < 1e-12);
    assert_eq!(e.st.store.messages(&conv.id).unwrap().len(), 2);
}

#[tokio::test]
async fn 会話で上流が断ったら_中継の文を返事の代わりに残し_次からは送らない() {
    let e = env().await;
    e.st.set_chat_link(Some(e.relay.chat_link()));
    let conv = e.st.store.add_conversation("試し", "pc").unwrap();
    e.st.store
        .add_message(&conv.id, "user", "broke", None, None, "ok")
        .unwrap();
    let (tx, _rx) = tokio::sync::mpsc::channel(64);
    let m = crate::chat::reply(&e.st, &conv.id, None, tx).await.unwrap();
    assert_eq!(m.status, "error");
    assert!(m.text.contains("残高切れ"), "{}", m.text);
    // 失敗の返事は、次の頼みの前の会話に入れない
    e.st.store
        .add_message(&conv.id, "user", "もう一度", None, None, "ok")
        .unwrap();
    // モデルを選ばなければ、残高切れのふだんのモデルは Model Router が外す（代わりもないので、送らずに断りを残す）
    let (tx, _rx) = tokio::sync::mpsc::channel(64);
    let m = crate::chat::reply(&e.st, &conv.id, None, tx).await.unwrap();
    assert_eq!(m.status, "error");
    assert!(m.text.contains("残高切れ"), "{}", m.text);
    assert_eq!(e.seen().len(), 1);
    // 持ち主が選べば送る
    let (tx, _rx) = tokio::sync::mpsc::channel(64);
    crate::chat::reply(
        &e.st,
        &conv.id,
        Some(crate::opencode::config::DEFAULT_MODEL),
        tx,
    )
    .await
    .unwrap();
    let sent = e.seen()[1].body["messages"].as_array().unwrap().clone();
    assert!(sent.iter().all(|m| m["role"] != "assistant"));
}

#[tokio::test]
async fn 中継がなければ会話は理由を残して終わる() {
    let st = AppState::new(
        Store::open_in_memory().unwrap(),
        Settings::default(),
        None,
        None,
    );
    let conv = st.store.add_conversation("試し", "pc").unwrap();
    let (tx, _rx) = tokio::sync::mpsc::channel(64);
    let m = crate::chat::reply(&st, &conv.id, Some("deepseek/deepseek-flash"), tx)
        .await
        .unwrap();
    assert_eq!(m.status, "error");
    assert!(m.text.contains("中継"));
}

#[tokio::test]
async fn 前の版でローカルと記録したollamaのクラウドのモデルも送らない() {
    let e = env_with_fallback(Settings::default()).await;
    // 古い記録：名前は -cloud なのに「この PC から出ない」と残っている
    register_local(&e.st, "local/gpt-oss:120b-cloud");
    let r = e
        .post(
            "local",
            &json!({ "model": "gpt-oss:120b-cloud", "messages": [{ "role": "user", "content": "x" }] }),
            None,
        )
        .await;
    assert_eq!(r.status(), StatusCode::BAD_REQUEST);
    assert!(e.seen().is_empty());
}

#[tokio::test]
async fn 見つからないリポジトリの印の頼みと計画の承認待ちの間の出どころの分からない頼みは外へ送らない()
 {
    let e = env_with_fallback(Settings::default()).await;
    let send = |repo: &'static str| {
        let (http, url, token) = (
            e.http.clone(),
            e.relay.base_url("deepseek"),
            e.relay.token(),
        );
        async move {
            http.post(format!("{url}/chat/completions"))
                .bearer_auth(token)
                .header(header::CONTENT_TYPE, "application/json")
                .header(crate::relay::REPO_HEADER, repo)
                .body(serde_json::to_vec(&ask("x")).unwrap())
                .send()
                .await
                .unwrap()
                .status()
        }
    };
    assert_eq!(send("no-such-repo").await, StatusCode::PAYMENT_REQUIRED);
    let repo =
        e.st.store
            .add_repo(&crate::db::Repo {
                destination: "local".into(),
                ..crate::db::sample_repo("/tmp/[repo]")
            })
            .unwrap();
    e.st.store
        .insert_task(&crate::db::Task {
            title: "[作業]".into(),
            assignee: "altair".into(),
            status: "plan".into(),
            repo_id: Some(repo.id.clone()),
            model: "local/altair-x:32k".into(),
            ..Default::default()
        })
        .unwrap();
    let (s, _) = e.call(&ask("x"), None).await;
    assert_eq!(s, StatusCode::PAYMENT_REQUIRED);
    assert!(e.seen().is_empty(), "外へは 1 回も送らない");
}

#[tokio::test]
async fn 無料のクラウドが混雑したら無料の予備へ切り替え_個人の話の会話は学習に使うモデルへ送らない()
{
    let (url, seen) = fake_upstream().await;
    let mut settings = Settings::default();
    settings.fallback.chain = vec![
        "openrouter/free-open:free".into(),
        "local/altair-free:32k".into(),
    ];
    let st = AppState::new(Store::open_in_memory().unwrap(), settings, None, None);
    register_local(&st, "local/altair-free:32k");
    let caps = crate::ai::capability::ModelCaps {
        tool_calling: crate::ai::capability::Fact::known(
            true,
            crate::ai::capability::Source::Probe,
            Some(1),
        ),
        context_tokens: crate::ai::capability::Fact::known(
            131_072,
            crate::ai::capability::Source::Provider,
            Some(1),
        ),
        ..crate::ai::capability::ModelCaps::new("openrouter/free-open:free")
    };
    st.store
        .put_model_caps(&caps, crate::ai::capability::Source::Probe, 1)
        .unwrap();
    let routes = vec![
        Route {
            provider: "gemini".into(),
            upstream: url.clone(),
            credential: "altair.gemini".into(),
        },
        Route {
            provider: "openrouter".into(),
            upstream: format!("{url}/v1"),
            credential: "altair.openrouter".into(),
        },
        Route {
            provider: "local".into(),
            upstream: format!("{url}/v1"),
            credential: String::new(),
        },
    ];
    let keys: KeySource = Arc::new(|name: &str| {
        matches!(name, "altair.gemini" | "altair.openrouter").then(|| UPSTREAM_KEY.to_string())
    });
    let relay = start(st.clone(), RelayConfig { routes, keys })
        .await
        .unwrap();
    let http = reqwest::Client::builder().no_proxy().build().unwrap();
    let send = |conv: String| {
        let http = http.clone();
        let url = format!("{}/chat/completions", relay.base_url("gemini"));
        let token = relay.token().to_string();
        async move {
            http.post(url)
                .bearer_auth(token)
                .header(header::CONTENT_TYPE, "application/json")
                .header(CONVERSATION_HEADER, conv)
                .body(serde_json::to_vec(&json!({ "model": "gemini-3.8-flash", "messages": [{ "role": "user", "content": "busy" }] })).unwrap())
                .send()
                .await
                .unwrap()
        }
    };
    // 個人の話でない会話：Gemini（料金表になくても 0 円）→ 429 → OpenRouter の無料
    let plain = st.store.add_conversation("[会話]", "pc").unwrap();
    st.store
        .add_message(&plain.id, "user", "busy", None, None, "ok")
        .unwrap();
    let res = send(plain.id.clone()).await;
    assert_eq!(res.status(), StatusCode::OK);
    let models: Vec<String> = seen
        .lock()
        .unwrap()
        .iter()
        .map(|s| s.body["model"].as_str().unwrap_or_default().to_string())
        .collect();
    assert_eq!(models, ["gemini-3.8-flash", "free-open:free"]);
    seen.lock().unwrap().clear();
    // 個人の話の会話：Gemini には送らずに断る（境目）。名指しされなければルーターも選ばない
    let personal = st.store.add_conversation("[会話]", "pc").unwrap();
    st.store
        .add_message(
            &personal.id,
            "user",
            "明日の病院の予定を教えて",
            None,
            None,
            "ok",
        )
        .unwrap();
    let res = send(personal.id.clone()).await;
    assert_eq!(res.status(), StatusCode::PAYMENT_REQUIRED);
    assert!(
        seen.lock().unwrap().is_empty(),
        "学習に使うモデルへは何も送らない"
    );
    assert!(crate::ai::personal_chat(&st, &personal.id));
    assert!(!crate::ai::personal_chat(&st, &plain.id));
}

#[test]
fn 無料枠の回数が8割を超えたプロバイダーを後ろへ回す() {
    let daily = std::collections::BTreeMap::from([
        ("openrouter".to_string(), 10),
        ("groq".to_string(), 100),
    ]);
    let row = |m: &str, s: &str| (m.to_string(), s.to_string(), None::<String>);
    let mut today: Vec<_> = (0..8).map(|_| row("openrouter/x:free", "ok")).collect();
    today.push(row("groq/y", "error"));
    today.push(row("openrouter/x:free", "refused"));
    let low = crate::ai::quota_low(&today, &daily);
    assert!(low.contains("openrouter"));
    assert!(!low.contains("groq"));
}

#[test]
fn 無料枠のプロバイダーは0円_料金表に値を書けばそちら() {
    let mut prices = std::collections::BTreeMap::new();
    assert!(is_free_model("gemini", "gemini-3.8-flash", &prices));
    assert!(is_free_model("groq", "openai/gpt-oss-120b", &prices));
    assert!(!is_free_model("deepseek", "unknown", &prices));
    prices.insert(
        "gemini/gemini-3.8-flash".to_string(),
        Price {
            hit: 0.01,
            miss: 0.1,
            output: 0.4,
            cache_write: 0.0,
            peak_multiplier: 1.0,
            long_from: 0,
            long_multiplier: 1.0,
        },
    );
    assert!(!is_free_model("gemini", "gemini-3.8-flash", &prices));
}

#[test]
fn openrouter_のモデル一覧から窓の長さを読む() {
    let list = json!({ "data": [{ "id": "a/b:free", "context_length": 163840 }, { "id": "c", "context_length": null }] });
    assert_eq!(crate::ai::context_of(&list, "a/b:free"), Some(163_840));
    assert_eq!(crate::ai::context_of(&list, "c"), None);
    assert_eq!(crate::ai::context_of(&list, "x"), None);
}

/// 偽の Claude（Messages API の形をまねた架空のもの）が受けた頼み：道・x-api-key・版・本文
type ClaudeSeen = Arc<Mutex<Vec<(String, String, String, Value)>>>;

/// 偽の Claude。最後の発言が "nocredit" ならクレジット切れの 400、ほかは使った量つきで答える（流すときは長い本文をはさむ）
async fn fake_claude() -> (String, ClaudeSeen) {
    async fn h(
        UpState(seen): UpState<ClaudeSeen>,
        uri: Uri,
        headers: HeaderMap,
        body: Bytes,
    ) -> Response {
        let req: Value = serde_json::from_slice(&body).unwrap_or(Value::Null);
        seen.lock().unwrap().push((
            uri.path().to_string(),
            header_text(&headers, "x-api-key").unwrap_or_default(),
            header_text(&headers, "anthropic-version").unwrap_or_default(),
            req.clone(),
        ));
        let last = req["messages"]
            .as_array()
            .and_then(|m| m.last())
            .and_then(|m| m["content"].as_str())
            .unwrap_or_default()
            .to_string();
        if last == "nocredit" {
            return (
                StatusCode::BAD_REQUEST,
                Json(json!({ "type": "error", "error": { "type": "invalid_request_error", "message": "Your credit balance is too low to access the Anthropic API (fake)" } })),
            )
                .into_response();
        }
        let big = last == "big";
        let input = if big { 120_000 } else { 50 };
        if req["stream"].as_bool() != Some(true) {
            return Json(json!({
                "type": "message", "role": "assistant",
                "content": [{ "type": "text", "text": "ok" }],
                "usage": { "input_tokens": input, "cache_creation_input_tokens": 2000, "cache_read_input_tokens": 8000, "output_tokens": 300 }
            }))
            .into_response();
        }
        let mut s = format!(
            "event: message_start\ndata: {}\n\n",
            json!({ "type": "message_start", "message": { "usage": { "input_tokens": input, "cache_creation_input_tokens": 2000, "cache_read_input_tokens": 8000, "output_tokens": 1 } } })
        );
        // 頭の message_start が、後ろだけを残す入れ物（64KB の 2 倍）から押し出されるくらい長く流す
        let chunk = "x".repeat(1000);
        for _ in 0..200 {
            s.push_str(&format!(
                "event: content_block_delta\ndata: {}\n\n",
                json!({ "type": "content_block_delta", "delta": { "type": "text_delta", "text": chunk } })
            ));
        }
        s.push_str(&format!(
            "event: message_delta\ndata: {}\n\nevent: message_stop\ndata: {{\"type\":\"message_stop\"}}\n\n",
            json!({ "type": "message_delta", "delta": { "stop_reason": "end_turn" }, "usage": { "output_tokens": 300 } })
        ));
        ([(header::CONTENT_TYPE, "text/event-stream")], s).into_response()
    }
    let seen = ClaudeSeen::default();
    let app = Router::new().fallback(h).with_state(seen.clone());
    let listener = tokio::net::TcpListener::bind((Ipv4Addr::LOCALHOST, 0))
        .await
        .unwrap();
    let url = format!("http://127.0.0.1:{}", listener.local_addr().unwrap().port());
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    (url, seen)
}

#[tokio::test]
async fn claude_の道は_messages_をそのまま通し_キャッシュの書き込みまで数える() {
    let (url, claude_seen) = fake_claude().await;
    let (deepseek_url, _) = fake_upstream().await;
    let st = AppState::new(
        Store::open_in_memory().unwrap(),
        Settings::default(),
        None,
        None,
    );
    let routes = vec![
        Route {
            provider: "deepseek".into(),
            upstream: deepseek_url,
            credential: "altair.deepseek".into(),
        },
        Route {
            provider: ANTHROPIC.into(),
            upstream: format!("{url}/v1"),
            credential: "altair.anthropic".into(),
        },
    ];
    let keys: KeySource = Arc::new(|name: &str| {
        matches!(name, "altair.deepseek" | "altair.anthropic").then(|| UPSTREAM_KEY.to_string())
    });
    let relay = start(st.clone(), RelayConfig { routes, keys })
        .await
        .unwrap();
    let env = Env {
        st,
        relay,
        seen: SeenLog::default(),
        http: reqwest::Client::builder().no_proxy().build().unwrap(),
    };
    // @ai-sdk/anthropic と同じく、合言葉を x-api-key で送る
    let send = |model: &str, content: &str, stream: bool| {
        let body = json!({ "model": model, "max_tokens": 1024, "temperature": 0.5, "stream": stream,
            "messages": [{ "role": "user", "content": content }] });
        env.http
            .post(format!("{}/messages", env.relay.base_url(ANTHROPIC)))
            .header("x-api-key", env.relay.token())
            .header(header::CONTENT_TYPE, "application/json")
            .body(serde_json::to_vec(&body).unwrap())
            .send()
    };
    // 流す答え（Sonnet 5.5）：頭の message_start の入力と、終わりの message_delta の出力を合わせて数える
    let res = send("claude-sonnet-5-5", "hello", true).await.unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let text = res.text().await.unwrap();
    assert!(text.contains("message_stop"));
    let rows = env.wait_rows(1).await;
    let r = &rows[0];
    assert_eq!(
        (r.provider.as_str(), r.model.as_str(), r.status.as_str()),
        ("anthropic", "claude-sonnet-5-5", "ok")
    );
    assert_eq!(
        (r.miss, r.cache_write, r.hit, r.output),
        (50, 2000, 8000, 300)
    );
    // Sonnet 5.5：入力 $2・書き込み $2.50・読み込み $0.10・出力 $10（100 万トークンあたり）
    let want = (50.0 * 2.0 + 2000.0 * 2.5 + 8000.0 * 0.1 + 300.0 * 10.0) / 1e6;
    assert!((r.usd - want).abs() < 1e-12, "{} != {want}", r.usd);
    // 上流には本物の鍵を x-api-key で、版を付けて送る。temperature は外す（Sonnet 5.5 は断る）
    let seen = claude_seen.lock().unwrap().clone();
    assert_eq!(seen[0].0, "/v1/messages");
    assert_eq!(seen[0].1, UPSTREAM_KEY);
    assert_eq!(seen[0].2, ANTHROPIC_VERSION);
    assert!(seen[0].3.get("temperature").is_none());
    assert!(!seen[0].3.to_string().contains(env.relay.token()));
    // Haiku 5.5 は入力が 10 万トークンを超えると 5 倍
    let res = send("claude-haiku-5-5", "big", false).await.unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let _ = res.bytes().await;
    let rows = env.wait_rows(2).await;
    let p = pricing::default_prices()["anthropic/claude-haiku-5-5"];
    let small =
        (120_000.0 * p.miss + 2000.0 * p.cache_write + 8000.0 * p.hit + 300.0 * p.output) / 1e6;
    assert!((rows[1].usd - small * 5.0).abs() < 1e-12, "{}", rows[1].usd);
    // クレジット切れは「残高切れ」として 402 で止める（OpenCode にやり直させない）
    let res = send("claude-sonnet-5-5", "nocredit", false).await.unwrap();
    assert_eq!(res.status(), StatusCode::PAYMENT_REQUIRED);
    let rows = env.wait_rows(3).await;
    assert_eq!(rows[2].note.as_deref(), Some("balance"));
    // OpenAI 互換の道（chat/completions）では Claude を受けない
    let res = env
        .http
        .post(format!(
            "{}/chat/completions",
            env.relay.base_url(ANTHROPIC)
        ))
        .bearer_auth(env.relay.token())
        .body("{}")
        .send()
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::NOT_FOUND);
    // 合言葉のない頼みは x-api-key の道でも断る
    let res = env
        .http
        .post(format!("{}/messages", env.relay.base_url(ANTHROPIC)))
        .header("x-api-key", "wrong")
        .body("{}")
        .send()
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::UNAUTHORIZED);
}

#[test]
fn claude_の料金はキャッシュの書き込みを入力の_1_25_倍で数える() {
    let t = pricing::default_prices();
    let s = t["anthropic/claude-sonnet-5-5"];
    assert_eq!(
        (s.miss, s.output, s.cache_write, s.hit),
        (2.0, 10.0, 2.5, 0.10)
    );
    let o = t["anthropic/claude-opus-5-5"];
    assert_eq!((o.miss, o.output, o.cache_write), (4.0, 20.0, 5.0));
    assert!((o.hit - 0.2).abs() < 1e-12);
    let h = t["anthropic/claude-haiku-5-5"];
    assert_eq!(
        (h.miss, h.output, h.long_from, h.long_multiplier),
        (0.10, 0.50, 100_000, 5.0)
    );
    assert!((h.cache_write - 0.125).abs() < 1e-12 && (h.hit - 0.01).abs() < 1e-12);
    // 10 万ちょうどは安いほう、超えたら 5 倍
    let u = |prompt: i64| Usage {
        prompt,
        miss: prompt,
        output: 0,
        ..Default::default()
    };
    assert!((pricing::call_cost_usd(&h, &u(100_000), false) - 0.01).abs() < 1e-12);
    assert!((pricing::call_cost_usd(&h, &u(100_001), false) - 100_001.0 * 0.5 / 1e6).abs() < 1e-12);
}

#[tokio::test]
async fn claude_の呼び出しは使い道を残し_財布の_1_回の上限で断る() {
    let (url, _claude_seen) = fake_claude().await;
    let st = AppState::new(
        Store::open_in_memory().unwrap(),
        Settings::default(),
        None,
        None,
    );
    let routes = vec![Route {
        provider: ANTHROPIC.into(),
        upstream: format!("{url}/v1"),
        credential: "altair.anthropic".into(),
    }];
    let keys: KeySource =
        Arc::new(|name: &str| (name == "altair.anthropic").then(|| UPSTREAM_KEY.to_string()));
    let relay = start(st.clone(), RelayConfig { routes, keys })
        .await
        .unwrap();
    let env = Env {
        st,
        relay,
        seen: SeenLog::default(),
        http: reqwest::Client::builder().no_proxy().build().unwrap(),
    };
    add_task(&env.st.store, "t1", "[作業の名前]", Some("ses_c"), None);
    let send = || {
        let body = json!({ "model": "claude-sonnet-5-5", "max_tokens": 1024,
            "messages": [{ "role": "user", "content": "hello" }] });
        env.http
            .post(format!("{}/messages", env.relay.base_url(ANTHROPIC)))
            .header("x-api-key", env.relay.token())
            .header(SESSION_HEADER, "ses_c")
            .header(header::CONTENT_TYPE, "application/json")
            .body(serde_json::to_vec(&body).unwrap())
            .send()
    };
    // 計画中でない作業の Claude は「格上げ」として数える。財布を始めた月も残る
    let res = send().await.unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let _ = res.bytes().await;
    let rows = env.wait_rows(1).await;
    assert_eq!(
        (
            rows[0].status.as_str(),
            rows[0].note.as_deref(),
            rows[0].task_id.as_deref()
        ),
        ("ok", Some("upgrade"), Some("t1"))
    );
    assert!(env.st.settings().claude_wallet.start_month.is_some());
    // この作業の格上げで 350 円に達したら、次の Claude の頼みは断る（402。作業は止まって聞く）
    let rate = env.st.settings().yen_per_usd;
    env.st
        .store
        .record_usage(&crate::db::UsageRecord {
            at_ms: crate::now_ms(),
            provider: "anthropic".into(),
            model: "claude-sonnet-5-5".into(),
            task_id: Some("t1".into()),
            usd: 350.0 / rate,
            status: "ok",
            note: Some("upgrade".into()),
            ..Default::default()
        })
        .unwrap();
    let res = send().await.unwrap();
    assert_eq!(res.status(), StatusCode::PAYMENT_REQUIRED);
    let body = json_of(res).await;
    assert_eq!(body["error"]["type"], "altair_cap");
    let rows = env.wait_rows(3).await;
    assert_eq!(
        (rows[2].status.as_str(), rows[2].note.as_deref()),
        ("refused", Some("wallet_call"))
    );
    // 財布を止めると、Claude には頼まない
    env.st
        .update_settings(|s| s.claude_wallet.enabled = false)
        .unwrap();
    let res = send().await.unwrap();
    assert_eq!(res.status(), StatusCode::PAYMENT_REQUIRED);
    let rows = env.wait_rows(4).await;
    assert_eq!(rows[3].note.as_deref(), Some("wallet_off"));
}

#[test]
fn 予備はクラウドを先に_ローカルを最後に試す() {
    let chain = vec!["openrouter/a:free".to_string(), "local/qwen3:8b".to_string()];
    let free = vec!["gemini/g".to_string(), "openrouter/a:free".to_string(), "groq/x".to_string()];
    assert_eq!(
        super::fallback_order(&chain, &free),
        vec!["openrouter/a:free", "gemini/g", "groq/x", "local/qwen3:8b"]
    );
    assert_eq!(super::fallback_order(&chain, &[]), chain);
}

#[test]
fn うまくいった予備を先にし_gemini_には確かめない印を付ける() {
    let o = vec!["gemini/g".to_string(), "groq/x".to_string(), "local/q".to_string()];
    assert_eq!(super::sticky_first(o.clone(), "groq/x"), vec!["groq/x", "gemini/g", "local/q"]);
    assert_eq!(super::sticky_first(o.clone(), "none/x"), o);
    let mut b = serde_json::json!({ "messages": [
        { "role": "user", "content": "a" },
        { "role": "assistant", "tool_calls": [{ "id": "1" }, { "id": "2", "extra_content": { "google": { "thought_signature": "keep" } } }] }
    ]});
    super::gemini_signatures(&mut b);
    assert_eq!(b["messages"][1]["tool_calls"][0]["extra_content"]["google"]["thought_signature"], "skip_thought_signature_validator");
    assert_eq!(b["messages"][1]["tool_calls"][1]["extra_content"]["google"]["thought_signature"], "keep");
}

#[test]
fn 前の既定の無料の並びは_cerebras_を足した並びに替え_変えた並びは触らない() {
    let old = crate::settings::FreeCloud {
        models: vec![
            "gemini/gemini-3.8-flash".into(),
            "openrouter/deepseek/deepseek-chat-v3.1:free".into(),
            "groq/openai/gpt-oss-120b".into(),
        ],
        ..Default::default()
    };
    assert_eq!(old.upgraded().models[1], "cerebras/gpt-oss-120b");
    let mine = crate::settings::FreeCloud { models: vec!["groq/openai/gpt-oss-120b".into()], ..Default::default() };
    assert_eq!(mine.clone().upgraded().models, mine.models);
    assert!(crate::pricing::free_by_rule("cerebras/gpt-oss-120b"));
}
