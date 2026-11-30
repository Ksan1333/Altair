//! Altair の本体。Tauri に依存しない（窓とトレイは src-tauri）。
//!
//! - [`db`]：SQLite（`altair.db`）。版は `PRAGMA user_version` で持ち、起動時に順に上げる
//! - [`settings`]：`settings.json`（ポート・見た目・予算・レートなど）
//! - [`server`]：内蔵サーバー（`127.0.0.1` だけで待つ）。PC の窓と Vega に同じ画面と API を出す
//! - [`home`]：データの置き場（`%USERPROFILE%\.ksanhub\Altair`）と作業用の worktree の置き場
//! - [`log`]：動作の記録（`logs`。鍵は伏せる）
//! - [`look`]・[`pc_window`]：PC の窓の決まりのうち、Tauri に依存しない部分

pub mod db;
pub mod error;
pub mod home;
pub mod log;
pub mod look;
pub mod pc_window;
pub mod server;
pub mod settings;

pub use error::{Error, Result};

/// Altair の版（Cargo の版と同じ）
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

/// 今の時刻（UNIX ミリ秒）
pub fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

/// 新しい ID（UUID v7。時刻順に並ぶ）
pub fn new_id() -> String {
    uuid::Uuid::now_v7().to_string()
}
