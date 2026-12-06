//! Altair の中で Deneb（完全ローカルの会話）を動かす（2026-12-07 に Deneb を Altair へ統合）。
//!
//! Deneb の Tauri のコマンド（`app.rs`。元は Deneb の `src-tauri/src/lib.rs`）を、Tauri の代わりの薄い型（`tauri.rs`）でほぼそのまま動かす。
//! 画面からは Altair の内蔵サーバーの `/api/deneb/invoke/<命令>` で呼ぶ（PC の窓からだけ）。Altair の機能とは互いに干渉しない。

// app.rs は Deneb の lib.rs をできるだけ元のまま写したので、元の書き方に出る clippy の指摘は直さずに許す（直すと Deneb との差が読みにくくなる）
#![allow(
    clippy::type_complexity,
    clippy::too_many_arguments,
    clippy::unnecessary_lazy_evaluations,
    clippy::cloned_ref_to_slice_refs
)]

mod app;

mod gpu;
pub mod tauri;
mod tool_install;

pub use app::dispatch::{COMMANDS, invoke};
pub use app::{moving, open, shutdown};
pub use tauri::{AppHandle, Emitted};

#[cfg(test)]
mod tests;
