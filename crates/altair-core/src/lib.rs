//! Altair の本体。Tauri に依存しない（窓とトレイは src-tauri）。
//!
//! - [`db`]：SQLite（`altair.db`）。版は `PRAGMA user_version` で持ち、起動時に順に上げる
//! - [`settings`]：`settings.json`（ポート・見た目・予算・レートなど）
//! - [`server`]：内蔵サーバー（`127.0.0.1` だけで待つ）。PC の窓と Vega に同じ画面と API を出す
//! - [`home`]：データの置き場（`%USERPROFILE%\.ksanhub\Altair`）と作業用の worktree の置き場
//! - [`log`]：動作の記録（`logs`。鍵は伏せる）
//! - [`look`]・[`pc_window`]：PC の窓の決まりのうち、Tauri に依存しない部分
//! - [`relay`]：モデルへの中継（`127.0.0.1` の空いている番号。鍵を付けて送り、使った量を数えて、上限で止める）
//! - [`pricing`]・[`clock`]：料金表と混む時間帯、日本時間の月と日
//! - [`credential`]：資格情報マネージャー（API の鍵の置き場）
//! - [`work`]・[`git`]：短い編集の依頼（worktree を作って OpenCode に頼む）と、Altair 自身の git
//! - [`tailscale`]：自分のログイン名と `tailscale serve`（Vega の入り口の 8443）
//! - [`voice`]：声の会話（whisper.cpp と VOICEVOX・話し終わりの見分け・1 文ずつの読み上げ・声で頼んだ作業の確かめ）
//! - [`tools`]：会話の道具の一覧（どれをモデルに見せるか・確認が要るか・外へ出るか）
//! - [`opencode`]：OpenCode（1.19.6）を子プロセスで動かし、V1 の API と出来事の流れでつなぐ。承認の記録

pub mod acl;
pub mod ai;
pub mod apps;
pub mod artifact;
#[cfg(test)]
mod artifact_tests;
pub mod chat;
pub mod clock;
pub mod codemap;
pub mod credential;
pub mod db;
pub mod error;
pub mod folder;
pub mod git;
pub mod github;
pub mod home;
pub mod keys;
pub mod links;
pub mod ksanhub;
pub mod kurashi;
pub mod log;
pub mod look;
pub mod browser;
pub mod memory;
pub mod miniapp;
pub mod routine;
#[cfg(test)]
mod memory_tests;
pub mod notify;
pub mod opencode;
pub mod pc_window;
pub mod pctools;
pub mod power;
pub mod pricing;
pub mod relay;
pub mod release;
pub mod repofs;
pub mod search;
#[cfg(test)]
mod search_tests;
pub mod selfupdate;
pub mod server;
pub mod settings;
pub mod title;
pub mod toolkit;
pub mod tools;
#[cfg(test)]
mod tools_tests;
pub mod upload;
pub mod voice;
pub mod wallet;
pub mod work;
pub mod workuser;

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
