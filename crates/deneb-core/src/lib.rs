//! Deneb の中核ロジック。UI（Tauri）に依存しない。

pub mod agent;
pub mod autostart;
pub mod bench;
pub mod chat;
pub mod compare;
pub mod db;
pub mod engine;
pub mod error;
pub mod export;
pub mod hf;
pub mod kiln;
pub mod lock;
pub mod models_dir;
pub mod net;
pub mod settings;
pub mod vram;

pub use error::{Error, Result};

/// 現在時刻（UNIX ミリ秒）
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
