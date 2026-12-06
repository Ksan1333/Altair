//! Ollama（SPEC §8.1）。

use std::time::Instant;

use async_trait::async_trait;
use futures_util::StreamExt;
use serde::Deserialize;
use serde_json::{Map, Value, json};
use tokio_util::sync::CancellationToken;

use super::{
    ChatEnd, ChatRequest, ChatStats, DEFAULT_NUM_CTX, Delta, ToolCall, EngineInfo, Experts, GenParams, LlmEngine, LoadedModel, ModelDetail, ModelInfo,
    PullProgress, error_body, estimated_stats, map_send_error, stream::LineBuffer,
};
use crate::{Error, Result, net, settings::EngineKind, vram::KvMeta};

pub struct Ollama {
    base: String,
    client: reqwest::Client,
}

impl Ollama {
    pub fn new(base: String) -> Self {
        Self { base, client: net::engine_client() }
    }

    fn url(&self, path: &str) -> String {
        format!("{}{path}", self.base)
    }
}

/// `options` に渡すパラメータ。None は送らない（エンジンの既定値を使う）。
/// ただし num_ctx は Ollama の既定が短すぎるので、こちらの既定値を送る
pub fn build_options(p: &GenParams) -> Value {
    let mut o = Map::new();
    if let Some(v) = p.temperature {
        o.insert("temperature".into(), json!(v));
    }
    if let Some(v) = p.top_p {
        o.insert("top_p".into(), json!(v));
    }
    if let Some(v) = p.top_k {
        o.insert("top_k".into(), json!(v));
    }
    if let Some(v) = p.repeat_penalty {
        o.insert("repeat_penalty".into(), json!(v));
    }
    o.insert("num_ctx".into(), json!(p.num_ctx.unwrap_or(DEFAULT_NUM_CTX)));
    if let Some(v) = p.seed {
        o.insert("seed".into(), json!(v));
    }
    if let Some(v) = p.num_predict {
        o.insert("num_predict".into(), json!(v));
    }
    Value::Object(o)
}

pub fn build_chat_body(req: &ChatRequest) -> Value {
    let mut body = json!({
        "model": req.model,
        "messages": req.messages,
        "stream": true,
        "options": build_options(&req.params),
    });
    if let Some(k) = &req.keep_alive {
        body["keep_alive"] = json!(k);
    }
    if let Some(t) = req.params.think {
        body["think"] = json!(t);
    }
    if let Some(tools) = &req.tools {
        body["tools"] = tools.clone();
    }
    body
}

/// `/api/chat` の 1 行を処理する。done の行なら統計を返す。
pub fn parse_chat_line(line: &str, on_event: &mut dyn FnMut(Delta)) -> Result<Option<ChatStats>> {
    let v: Value = serde_json::from_str(line).map_err(|e| Error::Engine(format!("応答を読めませんでした: {e}")))?;
    if let Some(err) = v["error"].as_str() {
        return Err(Error::Engine(err.to_string()));
    }
    if let Some(t) = v["message"]["thinking"].as_str().filter(|s| !s.is_empty()) {
        on_event(Delta::Thinking(t.to_string()));
    }
    if let Some(t) = v["message"]["content"].as_str().filter(|s| !s.is_empty()) {
        on_event(Delta::Token(t.to_string()));
    }
    if let Some(calls) = v["message"]["tool_calls"].as_array() {
        for c in calls {
            let f = &c["function"];
            let Some(name) = f["name"].as_str().filter(|s| !s.is_empty()) else { continue };
            // arguments は object のはずだが、文字列の JSON で来るモデルもある
            let args = match &f["arguments"] {
                Value::String(s) => serde_json::from_str(s).unwrap_or_else(|_| json!({})),
                Value::Null => json!({}),
                other => other.clone(),
            };
            on_event(Delta::ToolCall(ToolCall::new(name, args)));
        }
    }
    if v["done"].as_bool() != Some(true) {
        return Ok(None);
    }
    let eval = v["eval_count"].as_u64().unwrap_or(0);
    let eval_ns = v["eval_duration"].as_u64().unwrap_or(0);
    Ok(Some(ChatStats {
        prompt_tokens: v["prompt_eval_count"].as_u64().unwrap_or(0),
        completion_tokens: eval,
        tps: if eval_ns > 0 { eval as f64 / (eval_ns as f64 / 1e9) } else { 0.0 },
        duration_ms: v["total_duration"].as_u64().unwrap_or(0) / 1_000_000,
        limit_reached: v["done_reason"].as_str() == Some("length"),
    }))
}

/// 値が数値でも層ごとの配列でも、最大値を取る（`head_count` は配列のモデルがある）
fn as_count(v: &Value) -> Option<u64> {
    match v {
        Value::Number(n) => n.as_u64(),
        Value::Array(a) => a.iter().filter_map(Value::as_u64).max(),
        _ => None,
    }
}

/// `model_info` から KV キャッシュの計算に要る値を読む。足りなければ None（概算に回す）
pub fn parse_kv_meta(info: &Value) -> Option<KvMeta> {
    let arch = info["general.architecture"].as_str()?;
    let get = |k: &str| as_count(&info[format!("{arch}.{k}")]);
    let n_layers = get("block_count")?;
    let head_count = get("attention.head_count");
    let n_kv_heads = get("attention.head_count_kv").or(head_count).filter(|n| *n > 0)?;
    let head_dim = get("attention.key_length").filter(|n| *n > 0).or_else(|| {
        let e = get("embedding_length")?;
        let h = head_count.filter(|h| *h > 0)?;
        Some(e / h)
    })?;
    Some(KvMeta { n_layers, n_kv_heads, head_dim })
}

/// MoE なら専門家の数と使う数。普通のモデル（専門家が 1 つ以下）は None
pub fn parse_experts(info: &Value) -> Option<Experts> {
    let arch = info["general.architecture"].as_str()?;
    let count = as_count(&info[format!("{arch}.expert_count")]).filter(|n| *n > 1)?;
    let used = as_count(&info[format!("{arch}.expert_used_count")]).filter(|n| *n > 0)?;
    Some(Experts { count, used })
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct TagDetails {
    family: Option<String>,
    parameter_size: Option<String>,
    quantization_level: Option<String>,
    context_length: Option<u64>,
}

#[derive(Deserialize)]
struct TagModel {
    name: String,
    #[serde(default)]
    size: u64,
    #[serde(default)]
    details: TagDetails,
    #[serde(default)]
    capabilities: Vec<String>,
}

#[derive(Deserialize)]
struct Tags {
    #[serde(default)]
    models: Vec<TagModel>,
}

#[derive(Deserialize)]
struct PsModel {
    name: String,
    #[serde(default)]
    size: u64,
    #[serde(default)]
    size_vram: u64,
    context_length: Option<u64>,
    expires_at: Option<String>,
}

#[derive(Deserialize)]
struct Ps {
    #[serde(default)]
    models: Vec<PsModel>,
}

#[async_trait]
impl LlmEngine for Ollama {
    async fn health(&self) -> Result<EngineInfo> {
        let resp = self.client.get(self.url("/api/version")).send().await.map_err(map_send_error)?;
        if !resp.status().is_success() {
            return Err(error_body(resp).await);
        }
        let v: Value = resp.json().await.map_err(|e| Error::Engine(e.to_string()))?;
        Ok(EngineInfo { kind: EngineKind::Ollama, version: v["version"].as_str().map(str::to_string) })
    }

    async fn list_models(&self) -> Result<Vec<ModelInfo>> {
        let resp = self.client.get(self.url("/api/tags")).send().await.map_err(map_send_error)?;
        if !resp.status().is_success() {
            return Err(error_body(resp).await);
        }
        let tags: Tags = resp.json().await.map_err(|e| Error::Engine(e.to_string()))?;
        Ok(tags
            .models
            .into_iter()
            .map(|m| ModelInfo {
                name: m.name,
                size: m.size,
                quantization: m.details.quantization_level,
                parameter_size: m.details.parameter_size,
                family: m.details.family,
                context_length: m.details.context_length,
                capabilities: m.capabilities,
            })
            .collect())
    }

    async fn chat_stream(
        &self,
        req: ChatRequest,
        on_event: &mut (dyn FnMut(Delta) + Send),
        cancel: &CancellationToken,
    ) -> Result<ChatEnd> {
        let started = Instant::now();
        let send = self.client.post(self.url("/api/chat")).json(&build_chat_body(&req)).send();
        let resp = tokio::select! {
            r = send => r.map_err(map_send_error)?,
            _ = cancel.cancelled() => return Ok(ChatEnd { stats: estimated_stats(0, started), cancelled: true }),
        };
        if !resp.status().is_success() {
            return Err(error_body(resp).await);
        }
        let mut body = resp.bytes_stream();
        let mut lines = LineBuffer::default();
        let mut chunks = 0u64;
        loop {
            let next = tokio::select! {
                n = body.next() => n,
                _ = cancel.cancelled() => {
                    return Ok(ChatEnd { stats: estimated_stats(chunks, started), cancelled: true });
                }
            };
            let Some(chunk) = next else { break };
            let chunk = chunk.map_err(|e| Error::Disconnected(e.without_url().to_string()))?;
            for line in lines.push(&chunk) {
                let mut sink = |d: Delta| {
                    chunks += 1;
                    on_event(d);
                };
                if let Some(stats) = parse_chat_line(&line, &mut sink)? {
                    return Ok(ChatEnd { stats, cancelled: false });
                }
            }
        }
        if let Some(line) = lines.finish() {
            let mut sink = |d: Delta| on_event(d);
            if let Some(stats) = parse_chat_line(&line, &mut sink)? {
                return Ok(ChatEnd { stats, cancelled: false });
            }
        }
        // done の行が来ないまま閉じられた
        Err(Error::Disconnected("応答が途中で終わりました".into()))
    }

    async fn show(&self, name: &str) -> Result<ModelDetail> {
        let resp = self
            .client
            .post(self.url("/api/show"))
            .json(&json!({"model": name}))
            .send()
            .await
            .map_err(map_send_error)?;
        if !resp.status().is_success() {
            return Err(error_body(resp).await);
        }
        let v: Value = resp.json().await.map_err(|e| Error::Engine(e.to_string()))?;
        let info = &v["model_info"];
        let context_length = info["general.architecture"]
            .as_str()
            .and_then(|a| info[format!("{a}.context_length")].as_u64());
        Ok(ModelDetail { name: name.to_string(), kv_meta: parse_kv_meta(info), context_length, experts: parse_experts(info) })
    }

    async fn loaded(&self) -> Result<Vec<LoadedModel>> {
        let resp = self.client.get(self.url("/api/ps")).send().await.map_err(map_send_error)?;
        if !resp.status().is_success() {
            return Err(error_body(resp).await);
        }
        let ps: Ps = resp.json().await.map_err(|e| Error::Engine(e.to_string()))?;
        Ok(ps
            .models
            .into_iter()
            .map(|m| LoadedModel {
                name: m.name,
                size: m.size,
                size_vram: m.size_vram,
                context_length: m.context_length,
                expires_at: m.expires_at,
            })
            .collect())
    }

    async fn pull(
        &self,
        name: &str,
        on_progress: &mut (dyn FnMut(PullProgress) + Send),
        cancel: &CancellationToken,
    ) -> Result<()> {
        let resp = self
            .client
            .post(self.url("/api/pull"))
            .json(&json!({"model": name, "stream": true}))
            .send()
            .await
            .map_err(map_send_error)?;
        if !resp.status().is_success() {
            return Err(error_body(resp).await);
        }
        let mut body = resp.bytes_stream();
        let mut lines = LineBuffer::default();
        loop {
            let next = tokio::select! {
                n = body.next() => n,
                // 接続を切ると Ollama 側のダウンロードも止まる（途中までは再開用に残る）
                _ = cancel.cancelled() => return Ok(()),
            };
            let Some(chunk) = next else { break };
            let chunk = chunk.map_err(|e| Error::Disconnected(e.without_url().to_string()))?;
            for line in lines.push(&chunk) {
                let v: Value = serde_json::from_str(&line).map_err(|e| Error::Engine(e.to_string()))?;
                if let Some(err) = v["error"].as_str() {
                    return Err(Error::Engine(err.to_string()));
                }
                on_progress(PullProgress {
                    status: v["status"].as_str().unwrap_or("").to_string(),
                    total: v["total"].as_u64(),
                    completed: v["completed"].as_u64(),
                });
            }
        }
        Ok(())
    }

    async fn delete(&self, name: &str) -> Result<()> {
        let resp = self
            .client
            .delete(self.url("/api/delete"))
            .json(&json!({"model": name}))
            .send()
            .await
            .map_err(map_send_error)?;
        if !resp.status().is_success() {
            return Err(error_body(resp).await);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(line: &str) -> (Vec<Delta>, Result<Option<ChatStats>>) {
        let mut seen = Vec::new();
        let r = parse_chat_line(line, &mut |d| seen.push(d));
        (seen, r)
    }

    #[test]
    fn 実機の思考の行を読める() {
        // 実機の Ollama 0.40 の応答そのまま
        let (d, r) = run(r#"{"model":"qwen3.5:9b","message":{"role":"assistant","content":"","thinking":"Thinking"},"done":false}"#);
        assert_eq!(d, vec![Delta::Thinking("Thinking".into())]);
        assert_eq!(r.unwrap(), None);
    }

    #[test]
    fn 完了の行から統計を取る() {
        let (d, r) = run(r#"{"message":{"role":"assistant","content":""},"done":true,"total_duration":7744639900,"prompt_eval_count":17,"eval_count":60,"eval_duration":1366066000}"#);
        assert!(d.is_empty());
        let s = r.unwrap().unwrap();
        assert_eq!((s.prompt_tokens, s.completion_tokens, s.duration_ms), (17, 60, 7744));
        assert!((s.tps - 43.9).abs() < 0.1, "{}", s.tps);
    }

    #[test]
    fn 上限で終わったことを読み取る() {
        let (_, r) = run(r#"{"message":{"role":"assistant","content":""},"done":true,"done_reason":"length","eval_count":5}"#);
        assert!(r.unwrap().unwrap().limit_reached);
        let (_, r) = run(r#"{"message":{"role":"assistant","content":""},"done":true,"done_reason":"stop","eval_count":5}"#);
        assert!(!r.unwrap().unwrap().limit_reached);
    }

    #[test]
    fn プリセットのnum_ctxを優先する() {
        let p = GenParams { num_ctx: Some(2048), ..Default::default() };
        assert_eq!(build_options(&p), json!({"num_ctx": 2048}));
    }

    #[test]
    fn 道具の呼び出しを読む() {
        let (d, r) = run(r#"{"message":{"role":"assistant","content":"","tool_calls":[{"function":{"name":"read_file","arguments":{"path":"a.txt"}}},{"function":{"name":"list_dir","arguments":"{\"path\":\".\"}"}}]},"done":false}"#);
        assert_eq!(
            d,
            vec![
                Delta::ToolCall(ToolCall::new("read_file", json!({"path": "a.txt"}))),
                Delta::ToolCall(ToolCall::new("list_dir", json!({"path": "."}))),
            ]
        );
        assert_eq!(r.unwrap(), None);
    }

    #[test]
    fn 道具の定義と結果を送る() {
        let mut tool = super::super::ChatMessage::new("tool", "中身");
        tool.tool_name = Some("read_file".into());
        let mut asked = super::super::ChatMessage::new("assistant", "");
        asked.tool_calls = vec![ToolCall::new("read_file", json!({"path": "a"}))];
        let req = ChatRequest {
            model: "m".into(),
            messages: vec![asked, tool],
            params: GenParams::default(),
            keep_alive: None,
            tools: Some(json!([{"type": "function"}])),
        };
        let b = build_chat_body(&req);
        assert_eq!(b["tools"], json!([{"type": "function"}]));
        assert_eq!(b["messages"][0]["tool_calls"][0]["function"]["name"], "read_file");
        assert_eq!(b["messages"][1]["tool_name"], "read_file");
        assert!(b["messages"][1].get("tool_calls").is_none(), "空の tool_calls は送らない");
    }

    #[test]
    fn 途中のエラーを伝える() {
        let (_, r) = run(r#"{"error":"model requires more system memory"}"#);
        assert!(r.unwrap_err().to_string().contains("more system memory"));
    }

    #[test]
    fn 実機のshowからkvの値を読む() {
        let info = json!({
            "general.architecture": "qwen35",
            "qwen35.block_count": 32,
            "qwen35.attention.head_count": 16,
            "qwen35.attention.head_count_kv": 4,
            "qwen35.attention.key_length": 256,
            "qwen35.embedding_length": 4096
        });
        assert_eq!(parse_kv_meta(&info), Some(KvMeta { n_layers: 32, n_kv_heads: 4, head_dim: 256 }));
    }

    #[test]
    fn head_dimがなければ埋め込み長から求める() {
        let info = json!({
            "general.architecture": "llama",
            "llama.block_count": 10,
            "llama.attention.head_count": [8, 8, 8],
            "llama.embedding_length": 4096
        });
        assert_eq!(parse_kv_meta(&info), Some(KvMeta { n_layers: 10, n_kv_heads: 8, head_dim: 512 }));
    }

    #[test]
    fn 足りなければ概算に回す() {
        assert_eq!(parse_kv_meta(&json!({"general.architecture": "x", "x.block_count": 1})), None);
        assert_eq!(parse_kv_meta(&json!({})), None);
    }

    #[test]
    fn moe_の専門家の数を読む() {
        let moe = json!({"general.architecture": "qwen3moe", "qwen3moe.expert_count": 128, "qwen3moe.expert_used_count": 8});
        assert_eq!(parse_experts(&moe), Some(Experts { count: 128, used: 8 }));
        assert_eq!(parse_experts(&json!({"general.architecture": "qwen35", "qwen35.block_count": 32})), None, "普通のモデル");
        assert_eq!(parse_experts(&json!({"general.architecture": "x", "x.expert_count": 1, "x.expert_used_count": 1})), None, "専門家が 1 つなら普通");
    }

    #[test]
    fn 未指定のパラメータは送らない() {
        let p = GenParams { temperature: Some(0.5), ..Default::default() };
        assert_eq!(build_options(&p), json!({"temperature": 0.5, "num_ctx": DEFAULT_NUM_CTX}));
        let req = ChatRequest { model: "m".into(), messages: vec![], params: GenParams::default(), keep_alive: None, tools: None };
        let b = build_chat_body(&req);
        assert!(b.get("think").is_none() && b.get("keep_alive").is_none());
        assert_eq!(b["stream"], true);
    }
}
