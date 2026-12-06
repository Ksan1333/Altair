//! 推論エンジンの抽象（SPEC §9.2）。Ollama と llama.cpp server の差をここで吸収する。
//!
//! 仕様書では `on_event` に Tauri の Channel を渡す形だが、中核を UI に依存させないため
//! コールバックにしている（Channel への受け渡しは src-tauri 側で行う）。

pub mod llamacpp;
pub mod ollama;
pub mod stream;

use std::sync::Arc;

use async_trait::async_trait;
use serde::{Deserialize, Serialize};
use tokio_util::sync::CancellationToken;

use crate::{
    Error, Result, net,
    settings::{EngineKind, Settings},
    vram::KvMeta,
};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EngineInfo {
    pub kind: EngineKind,
    pub version: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct ModelInfo {
    pub name: String,
    pub size: u64,
    pub quantization: Option<String>,
    pub parameter_size: Option<String>,
    pub family: Option<String>,
    pub context_length: Option<u64>,
    pub capabilities: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LoadedModel {
    pub name: String,
    pub size: u64,
    pub size_vram: u64,
    pub context_length: Option<u64>,
    pub expires_at: Option<String>,
}

/// モデルの詳細（`/api/show`）
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelDetail {
    pub name: String,
    pub kv_meta: Option<KvMeta>,
    pub context_length: Option<u64>,
    /// MoE（専門家の組み合わせ）のとき、専門家の数と 1 トークンごとに使う数
    #[serde(default)]
    pub experts: Option<Experts>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Experts {
    pub count: u64,
    pub used: u64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PullProgress {
    pub status: String,
    pub total: Option<u64>,
    pub completed: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ChatMessage {
    pub role: String,
    pub content: String,
    /// 画像（base64）。Ollama の `images` の形のまま送る。llama.cpp には content の配列にして渡す
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub images: Vec<String>,
    /// モデルが呼んだ道具（エージェントモード）。Ollama の `tool_calls` の形のまま送る
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tool_calls: Vec<ToolCall>,
    /// role が "tool" のとき、どの道具の結果か
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tool_name: Option<String>,
}

impl ChatMessage {
    pub fn new(role: impl Into<String>, content: impl Into<String>) -> Self {
        Self { role: role.into(), content: content.into(), images: Vec::new(), tool_calls: Vec::new(), tool_name: None }
    }
}

/// モデルからの道具の呼び出し。arguments は JSON の object
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ToolCall {
    pub function: ToolFunction,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ToolFunction {
    pub name: String,
    #[serde(default)]
    pub arguments: serde_json::Value,
}

impl ToolCall {
    pub fn new(name: impl Into<String>, arguments: serde_json::Value) -> Self {
        Self { function: ToolFunction { name: name.into(), arguments } }
    }
}

/// プリセットで指定がないときのコンテキスト長。
/// Ollama の既定（4096）だと長文の先頭が黙って切り捨てられるので、こちらから指定する
pub const DEFAULT_NUM_CTX: u32 = 16384;

/// 生成パラメータ（SPEC F-PRESET-02）。None は「エンジンの既定値に任せる」
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct GenParams {
    pub temperature: Option<f64>,
    pub top_p: Option<f64>,
    pub top_k: Option<u32>,
    pub repeat_penalty: Option<f64>,
    pub num_ctx: Option<u32>,
    pub seed: Option<i64>,
    /// 思考の有無。None はモデルの既定に任せる
    pub think: Option<bool>,
    /// 生成の上限トークン数（タイトル生成などの内部用）
    pub num_predict: Option<i64>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ChatRequest {
    pub model: String,
    pub messages: Vec<ChatMessage>,
    pub params: GenParams,
    pub keep_alive: Option<String>,
    /// 使える道具の定義（Ollama の `tools`）。None は普通のチャット
    pub tools: Option<serde_json::Value>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChatStats {
    pub prompt_tokens: u64,
    pub completion_tokens: u64,
    pub tps: f64,
    pub duration_ms: u64,
    /// コンテキストや生成の上限に達して、応答が途中で終わった
    #[serde(default)]
    pub limit_reached: bool,
}

/// エンジンから流れてくる断片
#[derive(Debug, Clone, PartialEq)]
pub enum Delta {
    Token(String),
    Thinking(String),
    ToolCall(ToolCall),
}

#[derive(Debug, Clone, PartialEq)]
pub struct ChatEnd {
    pub stats: ChatStats,
    /// 利用者の停止で終わったか
    pub cancelled: bool,
}

/// 画面へ送るストリーミングイベント（SPEC §8.3 に thinking を追加）
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "type", rename_all = "camelCase")]
// 画面に JSON で流すだけで数も少ないので、Deneb の形のまま大きさの違いを許す（Altair に統合したとき、新しい clippy で出た。2026-12-07）
#[allow(clippy::large_enum_variant)]
pub enum ChatEvent {
    Token { text: String },
    Thinking { text: String },
    Done { stats: ChatStats, stopped: bool },
    Error { message: String },
    /// エージェントモードの道具の状態（実行中・許可待ち・終わった）。同じ id で何度も届く
    Step { step: crate::db::AgentStep },
}

#[async_trait]
pub trait LlmEngine: Send + Sync {
    async fn health(&self) -> Result<EngineInfo>;
    async fn list_models(&self) -> Result<Vec<ModelInfo>>;
    async fn chat_stream(
        &self,
        req: ChatRequest,
        on_event: &mut (dyn FnMut(Delta) + Send),
        cancel: &CancellationToken,
    ) -> Result<ChatEnd>;

    async fn show(&self, _name: &str) -> Result<ModelDetail> {
        Err(Error::Unsupported("モデル詳細の取得"))
    }
    async fn loaded(&self) -> Result<Vec<LoadedModel>> {
        Err(Error::Unsupported("ロード中のモデルの確認"))
    }
    async fn pull(
        &self,
        _name: &str,
        _on_progress: &mut (dyn FnMut(PullProgress) + Send),
        _cancel: &CancellationToken,
    ) -> Result<()> {
        Err(Error::Unsupported("モデルの取得"))
    }
    async fn delete(&self, _name: &str) -> Result<()> {
        Err(Error::Unsupported("モデルの削除"))
    }
}

/// 設定に合わせてエンジンを作る。宛先はここで必ず検査する。
pub fn make_engine(settings: &Settings) -> Result<Arc<dyn LlmEngine>> {
    let url = net::ensure_local(&settings.engine_url)?;
    let base = url.as_str().trim_end_matches('/').to_string();
    Ok(match settings.engine_kind {
        EngineKind::Ollama => Arc::new(ollama::Ollama::new(base)),
        EngineKind::Llamacpp => Arc::new(llamacpp::LlamaCpp::new(base)),
    })
}

/// reqwest のエラーを、接続の失敗とそれ以外に分ける
pub(crate) fn map_send_error(e: reqwest::Error) -> Error {
    if e.is_connect() || e.is_timeout() {
        Error::Unreachable(e.without_url().to_string())
    } else {
        Error::Disconnected(e.without_url().to_string())
    }
}

/// エラー応答の本文から、エンジンが返した理由を取り出す
pub(crate) async fn error_body(resp: reqwest::Response) -> Error {
    let status = resp.status();
    let text = resp.text().await.unwrap_or_default();
    let msg = serde_json::from_str::<serde_json::Value>(&text)
        .ok()
        .and_then(|v| {
            let e = &v["error"];
            e.as_str().map(str::to_string).or_else(|| e["message"].as_str().map(str::to_string))
        })
        .unwrap_or(if text.is_empty() { format!("HTTP {status}") } else { text });
    Error::Engine(msg)
}

/// 停止したときなど、エンジンの統計が届かない場合の見積もり（断片 1 個 ≒ 1 トークン）
pub(crate) fn estimated_stats(chunks: u64, started: std::time::Instant) -> ChatStats {
    let ms = started.elapsed().as_millis() as u64;
    ChatStats {
        prompt_tokens: 0,
        completion_tokens: chunks,
        tps: if ms > 0 { chunks as f64 / (ms as f64 / 1000.0) } else { 0.0 },
        duration_ms: ms,
        limit_reached: false,
    }
}
