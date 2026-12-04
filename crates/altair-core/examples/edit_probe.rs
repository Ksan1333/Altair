//! 内蔵サーバー・中継・OpenCode を窓なしでまとめて動かす（本物の OpenCode と偽の上流で、API から編集を頼む流れを
//! 確かめる用。`tools/m0/probe-edit-rs.mjs` と `tools/m0/probe-m1.mjs` が使う。鍵もお金も使わない）。
//!
//!   cargo run -p altair-core --example edit_probe -- <データのフォルダー> <偽の上流の URL> <opencode.exe> <作業の場所>
//!
//! 偽の上流は `http://127.0.0.1:` のものだけ。始まったら `{"port": …, "ownerKey": "…", "tailscaleLogin": "…"}` を 1 行出す
//! （ownerKey はこの起動だけの持ち主の鍵。Cookie の `altair_owner` に入れると PC の窓と同じに扱われる。tailscaleLogin は
//! Vega として頼むときに `Tailscale-User-Login` に付ける架空の名前）。止めるときはプロセスを終わらせる。

use altair_core::db::Store;
use altair_core::home::DB_FILE;
use altair_core::opencode::{LaunchPlan, OpenCode, config, env};
use altair_core::relay::{self, KeySource, RelayConfig, Route};
use altair_core::server::{self, AppState, auth};
use altair_core::settings::Settings;
use std::path::PathBuf;
use std::sync::Arc;

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = std::env::args().skip(1);
    let dir = PathBuf::from(args.next().ok_or("データのフォルダーを渡してください")?);
    let upstream = args.next().ok_or("偽の上流の URL を渡してください")?;
    let bin = PathBuf::from(args.next().ok_or("opencode.exe を渡してください")?);
    let work_root = PathBuf::from(args.next().ok_or("作業の場所を渡してください")?);
    if !upstream.starts_with("http://127.0.0.1:") {
        return Err(
            "上流は http://127.0.0.1: のものだけにしてください（本物の API へは送らない）".into(),
        );
    }
    std::fs::create_dir_all(&dir)?;
    let owner = auth::new_secret();
    let state = AppState::new(
        Store::open(&dir.join(DB_FILE))?,
        Settings::default(),
        None,
        Some(owner.clone()),
    );
    let srv = server::start(state.clone(), 0).await?;
    let mut routes = ["deepseek", "moonshotai"]
        .map(|p| Route {
            provider: p.into(),
            upstream: upstream.clone(),
            credential: format!("probe.{p}"),
        })
        .to_vec();
    // ALTAIR_PROBE_OLLAMA=1 なら、ローカルの道だけはこの PC の本物の Ollama（127.0.0.1:11434）へ送る（tools/m0/probe-local.mjs。お金は使わない）
    let ollama = std::env::var("ALTAIR_PROBE_OLLAMA").is_ok_and(|v| v == "1");
    if ollama {
        routes.push(Route {
            provider: "local".into(),
            upstream: format!("{}/v1", altair_core::ai::ollama::BASE),
            credential: String::new(),
        });
    }
    let keys: KeySource = Arc::new(|_: &str| Some("fake-upstream-key".to_string()));
    let relay = relay::start(state.clone(), RelayConfig { routes, keys }).await?;
    state.set_chat_link(Some(relay.chat_link()));
    let mut providers = ["deepseek", "moonshotai"]
        .map(|p| config::ProviderLink {
            id: p.into(),
            base_url: relay.base_url(p),
            api_key: relay.token().into(),
        })
        .to_vec();
    if ollama {
        providers.push(config::ProviderLink {
            id: "local".into(),
            base_url: relay.base_url("local"),
            api_key: relay.token().into(),
        });
    }
    let plan = LaunchPlan {
        bin,
        root: dir.join("opencode"),
        shell: if cfg!(windows) {
            env::git_bash_path()
        } else {
            None
        },
        bin_dir: None,
        providers,
        allow_net: false,
        webfetch: "ask".into(),
        run_as: None,
        source_bin_dir: None,
        rust_home: None,
    };
    state.set_opencode(Some(OpenCode::new(&state, plan)));
    state.set_work_root(work_root);
    // 5 つ目に watch を渡すと、見張り（時間の上限・知らせ・予約。30 秒ごと）も動かす（tools/m0/probe-m2.mjs）
    if args.next().as_deref() == Some("watch") {
        tokio::spawn(altair_core::work::watch(
            Arc::downgrade(&state),
            altair_core::power::KeepAwake::start(),
        ));
    }
    // Vega として頼むときに付ける `Tailscale-User-Login`（架空の名前。本物の Tailscale は読まない）
    let login = "probe@example.invalid";
    state.set_tailscale_login(Some(login.into()));
    println!(
        "{}",
        serde_json::json!({ "port": srv.port(), "ownerKey": owner, "tailscaleLogin": login })
    );
    std::future::pending::<()>().await;
    Ok(())
}
