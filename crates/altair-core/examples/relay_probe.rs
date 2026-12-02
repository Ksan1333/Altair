//! モデルへの中継だけを窓なしで動かす（本物の OpenCode と偽の上流で確かめる用。`tools/m0/probe-relay-rs.mjs` が使う）。
//!
//!   cargo run -p altair-core --example relay_probe -- <データのフォルダー> <偽の上流の URL>
//!
//! 資格情報マネージャーは読まず、偽の鍵を付ける。上流は `http://127.0.0.1:` のものだけを受け付ける（本物の API へは送らない）。
//! データは渡したフォルダーに置く（本物のデータの場所は使わない）。始まったら `{"port": …, "token": "…"}` を 1 行出す。
//! 止めるときはプロセスを終わらせる。

use altair_core::db::Store;
use altair_core::home::{DB_FILE, SETTINGS_FILE};
use altair_core::relay::{self, KeySource, RelayConfig, Route};
use altair_core::server::AppState;
use altair_core::settings::Settings;
use std::path::PathBuf;
use std::sync::Arc;

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = std::env::args().skip(1);
    let dir = PathBuf::from(args.next().ok_or("データのフォルダーを渡してください")?);
    let upstream = args.next().ok_or("偽の上流の URL を渡してください")?;
    if !upstream.starts_with("http://127.0.0.1:") {
        return Err(
            "上流は http://127.0.0.1: のものだけにしてください（本物の API へは送らない）".into(),
        );
    }
    std::fs::create_dir_all(&dir)?;
    let store = Store::open(&dir.join(DB_FILE))?;
    let settings = Settings::load(&dir.join(SETTINGS_FILE))?;
    let state = AppState::new(store, settings, None, None);
    let routes = ["deepseek", "moonshotai"]
        .map(|p| Route {
            provider: p.into(),
            upstream: upstream.clone(),
            credential: format!("probe.{p}"),
        })
        .to_vec();
    let keys: KeySource = Arc::new(|_: &str| Some("fake-upstream-key".to_string()));
    let relay = relay::start(state, RelayConfig { routes, keys }).await?;
    println!(
        "{}",
        serde_json::json!({ "port": relay.port(), "token": relay.token() })
    );
    std::future::pending::<()>().await;
    Ok(())
}
