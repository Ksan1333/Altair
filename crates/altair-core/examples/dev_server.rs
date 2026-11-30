//! 窓なしで内蔵サーバーだけを動かす（画面をヘッドレスのブラウザーで確かめるときや、Vega を作るとき用）。
//!
//!   cargo run -p altair-core --example dev_server -- <データのフォルダー> [ポート]
//!
//! データは渡したフォルダーに置く（本物のデータの場所は使わない）。ポートを省くと空いている番号。
//! 始まったら `{"port": …, "ownerKey": "…"}` を 1 行出す。ownerKey はこの起動だけの持ち主の鍵で、
//! ブラウザーの Cookie（`altair_owner`）に入れると PC の窓と同じに扱われる。止めるときはプロセスを終わらせる。

use altair_core::db::Store;
use altair_core::home::{DB_FILE, SETTINGS_FILE};
use altair_core::server::{self, AppState, auth};
use altair_core::settings::Settings;
use std::path::PathBuf;

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = std::env::args().skip(1);
    let dir = PathBuf::from(args.next().ok_or("データのフォルダーを渡してください")?);
    let port: u16 = match args.next() {
        Some(p) => p.parse()?,
        None => 0,
    };
    std::fs::create_dir_all(&dir)?;
    let store = Store::open(&dir.join(DB_FILE))?;
    let settings_path = dir.join(SETTINGS_FILE);
    let settings = Settings::load(&settings_path)?;
    let key = auth::new_secret();
    let state = AppState::new(store, settings, Some(settings_path), Some(key.clone()));
    let running = server::start(state, port).await?;
    println!("{}", serde_json::json!({ "port": running.port(), "ownerKey": key }));
    std::future::pending::<()>().await;
    Ok(())
}
