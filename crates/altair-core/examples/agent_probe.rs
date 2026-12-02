//! 本物の OpenCode 1.19.6 を Altair の Rust の作り（起こし方・中継・出来事・承認の API）で動かして確かめる
//! （`tools/m0/probe-agent-rs.mjs` が使う。鍵もお金も使わない）。
//!
//!   cargo run -p altair-core --example agent_probe -- <データのフォルダー> <偽の上流の URL> <opencode.exe> <作業のフォルダー>
//!
//! 偽の上流は `http://127.0.0.1:` のものだけ。場面（[scenario:…]）を 1 つずつ頼み、承認は内蔵サーバーの API
//! （`/api/approvals`。PC の窓と同じ Cookie と X-Altair）で答える。場面ごとに JSON を 1 行出し、最後に
//! `{"done": true, "pid": …}` を出して待つ（道具がこのプロセスを強く終わらせ、OpenCode が残らないかを見る）。

use altair_core::db::Store;
use altair_core::home::DB_FILE;
use altair_core::opencode::{self, AGENT, Event, LaunchPlan, OpenCode, Status, config};
use altair_core::relay::{self, KeySource, RelayConfig, Route};
use altair_core::server::{self, AppState, auth};
use altair_core::settings::Settings;
use serde_json::{Value, json};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

const MODEL: (&str, &str) = ("deepseek", "deepseek-flash");
/// 承認への答え（once・reject と、断る理由）
type Answer = (&'static str, Option<&'static str>);

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = std::env::args().skip(1);
    let dir = PathBuf::from(args.next().ok_or("データのフォルダーを渡してください")?);
    let upstream = args.next().ok_or("偽の上流の URL を渡してください")?;
    let bin = PathBuf::from(args.next().ok_or("opencode.exe を渡してください")?);
    let wt = args.next().ok_or("作業のフォルダーを渡してください")?;
    if !upstream.starts_with("http://127.0.0.1:") {
        return Err(
            "上流は http://127.0.0.1: のものだけにしてください（本物の API へは送らない）".into(),
        );
    }
    std::fs::create_dir_all(&dir)?;
    let store = Store::open(&dir.join(DB_FILE))?;
    let owner = auth::new_secret();
    let state = AppState::new(store, Settings::default(), None, Some(owner.clone()));
    let srv = server::start(state.clone(), 0).await?;
    let routes = vec![Route {
        provider: "deepseek".into(),
        upstream: upstream.clone(),
        credential: "probe.deepseek".into(),
    }];
    let keys: KeySource = Arc::new(|_: &str| Some("fake-upstream-key".to_string()));
    let relay = relay::start(state.clone(), RelayConfig { routes, keys }).await?;
    let plan = LaunchPlan {
        bin,
        root: dir.join("opencode"),
        shell: if cfg!(windows) {
            opencode::env::git_bash_path()
        } else {
            None
        },
        bin_dir: None,
        providers: vec![config::ProviderLink {
            id: "deepseek".into(),
            base_url: relay.base_url("deepseek"),
            api_key: relay.token().into(),
        }],
        allow_net: false,
        webfetch: "ask".into(),
        run_as: None,
        source_bin_dir: None,
        rust_home: None,
    };
    let oc = OpenCode::new(&state, plan);
    state.set_opencode(Some(oc.clone()));
    let client = oc.ensure().await?;
    let pid = match oc.status() {
        Status::Running { pid, .. } => pid,
        s => return Err(format!("動いていません: {s:?}").into()),
    };
    oc.watch(&wt).await?;
    // 2 度目は同じ流れを使う（つなぎ直さない）
    oc.watch(&wt).await?;
    let mut rx = oc.subscribe();
    let http = reqwest::Client::builder().no_proxy().build()?;
    let api = format!("http://127.0.0.1:{}", srv.port());
    let cookie = format!("{}={owner}", auth::OWNER_COOKIE);

    // 場面 → 承認への答え（None なら聞かれないはず）
    let scenarios: [(&str, Option<Answer>); 4] = [
        ("shell", Some(("once", None))),
        ("push", None),
        ("reject", Some(("reject", Some("[断る理由]")))),
        ("hooks", None),
    ];
    for (name, answer) in scenarios {
        let session = client
            .create_session(
                &wt,
                name,
                AGENT,
                MODEL,
                Some(config::session_rules(&["npm run check".into()])),
            )
            .await?;
        let task = format!("task-{name}");
        state.store.conn().execute(
            "INSERT INTO tasks (id, title, assignee, oc_session, created_ms, updated_ms) VALUES (?1, ?2, 'altair', ?3, 0, 0)",
            rusqlite::params![task, name, session],
        )?;
        client
            .prompt_async(
                &session,
                &wt,
                &format!("[scenario:{name}] 試す"),
                AGENT,
                MODEL,
                Some("[system:altair-probe]"),
            )
            .await?;
        let mut asked = Vec::new();
        let mut answered = Vec::new();
        let mut error = Value::Null;
        let deadline = tokio::time::Instant::now() + Duration::from_secs(90);
        loop {
            let ev: Event = tokio::time::timeout_at(deadline, rx.recv())
                .await
                .map_err(|_| format!("{name}: 終わらない"))??;
            if ev.session_id() != Some(session.as_str()) {
                continue;
            }
            match ev.kind.as_str() {
                "permission.asked" => {
                    asked.push(
                        ev.props["permission"]
                            .as_str()
                            .unwrap_or_default()
                            .to_string(),
                    );
                    // 出来事は DB に写したあとで流れてくるので、ここではもう一覧にある
                    let list: Value = serde_json::from_str(
                        &http
                            .get(format!("{api}/api/approvals"))
                            .header("cookie", &cookie)
                            .send()
                            .await?
                            .text()
                            .await?,
                    )?;
                    let a = list["approvals"]
                        .as_array()
                        .and_then(|l| l.iter().find(|a| a["ocSession"] == session.as_str()))
                        .cloned()
                        .unwrap_or(Value::Null);
                    if let (Some((reply, message)), Some(id)) = (answer, a["id"].as_i64()) {
                        let r = http
                            .post(format!("{api}/api/approvals/{id}"))
                            .header("cookie", &cookie)
                            .header(auth::CSRF_HEADER, "1")
                            .header("content-type", "application/json")
                            .body(json!({ "reply": reply, "message": message }).to_string())
                            .send()
                            .await?;
                        // 2 度目の答えは断られる
                        let again = http
                            .post(format!("{api}/api/approvals/{id}"))
                            .header("cookie", &cookie)
                            .header(auth::CSRF_HEADER, "1")
                            .header("content-type", "application/json")
                            .body(json!({ "reply": "once" }).to_string())
                            .send()
                            .await?;
                        answered.push(json!({ "approval": a, "status": r.status().as_u16(), "again": again.status().as_u16() }));
                    }
                }
                "session.error" => error = ev.props["error"].clone(),
                "session.idle" => break,
                _ => {}
            }
        }
        println!(
            "{}",
            json!({ "scenario": name, "session": session, "task": task, "asked": asked, "answered": answered, "error": error })
        );
    }
    let agent: Value = serde_json::from_str(
        &http
            .get(format!("{api}/api/agent"))
            .header("cookie", &cookie)
            .send()
            .await?
            .text()
            .await?,
    )?;
    println!("{}", json!({ "done": true, "pid": pid, "agent": agent }));
    std::future::pending::<()>().await;
    Ok(())
}
