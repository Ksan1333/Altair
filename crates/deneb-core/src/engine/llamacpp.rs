//! llama.cpp server（OpenAI 互換 `POST /v1/chat/completions` の SSE）。
//! モデルの取得・削除などは Ollama 固有なので、ここでは対応しない。

use std::time::Instant;

use async_trait::async_trait;
use futures_util::StreamExt;
use serde_json::{Value, json};
use tokio_util::sync::CancellationToken;

use super::{
    ChatEnd, ChatMessage, ChatRequest, ChatStats, Delta, EngineInfo, LlmEngine, ModelInfo, error_body, estimated_stats,
    map_send_error, stream::LineBuffer,
};
use crate::{Error, Result, net, settings::EngineKind};

pub struct LlamaCpp {
    base: String,
    client: reqwest::Client,
}

impl LlamaCpp {
    pub fn new(base: String) -> Self {
        Self { base, client: net::engine_client() }
    }
}

/// base64 の先頭から画像の種類を見分ける（data URL に要る。分からなければ PNG とする）
fn image_mime(base64: &str) -> &'static str {
    if base64.starts_with("/9j/") {
        "image/jpeg"
    } else if base64.starts_with("R0lGOD") {
        "image/gif"
    } else if base64.starts_with("UklGR") {
        "image/webp"
    } else {
        "image/png"
    }
}

/// OpenAI 互換の messages。画像のある発言は content を「画像 + 文字」の配列にする
pub fn build_messages(messages: &[ChatMessage]) -> Value {
    Value::Array(
        messages
            .iter()
            .map(|m| {
                if m.images.is_empty() {
                    return json!({"role": m.role, "content": m.content});
                }
                let mut parts: Vec<Value> = m
                    .images
                    .iter()
                    .map(|img| json!({"type": "image_url", "image_url": {"url": format!("data:{};base64,{img}", image_mime(img))}}))
                    .collect();
                if !m.content.is_empty() {
                    parts.push(json!({"type": "text", "text": m.content}));
                }
                json!({"role": m.role, "content": parts})
            })
            .collect(),
    )
}

pub fn build_body(req: &ChatRequest) -> Value {
    let p = &req.params;
    let mut b = json!({
        "model": req.model,
        "messages": build_messages(&req.messages),
        "stream": true,
        "stream_options": {"include_usage": true},
    });
    if let Some(v) = p.temperature {
        b["temperature"] = json!(v);
    }
    if let Some(v) = p.top_p {
        b["top_p"] = json!(v);
    }
    if let Some(v) = p.top_k {
        b["top_k"] = json!(v);
    }
    if let Some(v) = p.repeat_penalty {
        b["repeat_penalty"] = json!(v);
    }
    if let Some(v) = p.seed {
        b["seed"] = json!(v);
    }
    if let Some(v) = p.num_predict {
        b["max_tokens"] = json!(v);
    }
    b
}

/// SSE の 1 データ。流れてくる統計（usage / timings）は `stats` に上書きしていく。
pub fn parse_sse_data(data: &str, stats: &mut Option<ChatStats>, on_event: &mut dyn FnMut(Delta)) -> Result<()> {
    let v: Value = serde_json::from_str(data).map_err(|e| Error::Engine(format!("応答を読めませんでした: {e}")))?;
    if let Some(msg) = v["error"]["message"].as_str() {
        return Err(Error::Engine(msg.to_string()));
    }
    let delta = &v["choices"][0]["delta"];
    if let Some(t) = delta["reasoning_content"].as_str().filter(|s| !s.is_empty()) {
        on_event(Delta::Thinking(t.to_string()));
    }
    if let Some(t) = delta["content"].as_str().filter(|s| !s.is_empty()) {
        on_event(Delta::Token(t.to_string()));
    }
    if v["choices"][0]["finish_reason"].as_str() == Some("length") {
        stats.get_or_insert_with(ChatStats::default).limit_reached = true;
    }
    let usage = &v["usage"];
    let timings = &v["timings"];
    if usage.is_object() || timings.is_object() {
        let s = stats.get_or_insert_with(ChatStats::default);
        if let Some(n) = usage["prompt_tokens"].as_u64().or(timings["prompt_n"].as_u64()) {
            s.prompt_tokens = n;
        }
        if let Some(n) = usage["completion_tokens"].as_u64().or(timings["predicted_n"].as_u64()) {
            s.completion_tokens = n;
        }
        if let Some(t) = timings["predicted_per_second"].as_f64() {
            s.tps = t;
        }
    }
    Ok(())
}

#[async_trait]
impl LlmEngine for LlamaCpp {
    async fn health(&self) -> Result<EngineInfo> {
        let resp = self.client.get(format!("{}/v1/models", self.base)).send().await.map_err(map_send_error)?;
        if !resp.status().is_success() {
            return Err(error_body(resp).await);
        }
        Ok(EngineInfo { kind: EngineKind::Llamacpp, version: None })
    }

    async fn list_models(&self) -> Result<Vec<ModelInfo>> {
        let resp = self.client.get(format!("{}/v1/models", self.base)).send().await.map_err(map_send_error)?;
        if !resp.status().is_success() {
            return Err(error_body(resp).await);
        }
        let v: Value = resp.json().await.map_err(|e| Error::Engine(e.to_string()))?;
        Ok(v["data"]
            .as_array()
            .map(|a| {
                a.iter()
                    .filter_map(|m| m["id"].as_str())
                    .map(|id| ModelInfo { name: id.to_string(), ..Default::default() })
                    .collect()
            })
            .unwrap_or_default())
    }

    async fn chat_stream(
        &self,
        req: ChatRequest,
        on_event: &mut (dyn FnMut(Delta) + Send),
        cancel: &CancellationToken,
    ) -> Result<ChatEnd> {
        if req.tools.is_some() {
            return Err(Error::Unsupported("llama.cpp server でのエージェントモード（Ollama を使ってください）"));
        }
        let started = Instant::now();
        let send = self.client.post(format!("{}/v1/chat/completions", self.base)).json(&build_body(&req)).send();
        let resp = tokio::select! {
            r = send => r.map_err(map_send_error)?,
            _ = cancel.cancelled() => return Ok(ChatEnd { stats: estimated_stats(0, started), cancelled: true }),
        };
        if !resp.status().is_success() {
            return Err(error_body(resp).await);
        }
        let mut body = resp.bytes_stream();
        let mut lines = LineBuffer::default();
        let mut stats: Option<ChatStats> = None;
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
                let Some(data) = line.strip_prefix("data:").map(str::trim) else { continue };
                if data == "[DONE]" {
                    let mut s = stats.take().unwrap_or_else(|| estimated_stats(chunks, started));
                    s.duration_ms = started.elapsed().as_millis() as u64;
                    if s.tps == 0.0 && s.duration_ms > 0 {
                        s.tps = s.completion_tokens as f64 / (s.duration_ms as f64 / 1000.0);
                    }
                    return Ok(ChatEnd { stats: s, cancelled: false });
                }
                parse_sse_data(data, &mut stats, &mut |d| {
                    chunks += 1;
                    on_event(d);
                })?;
            }
        }
        Err(Error::Disconnected("応答が途中で終わりました".into()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn 差分と統計を読む() {
        let mut stats = None;
        let mut seen = Vec::new();
        parse_sse_data(r#"{"choices":[{"delta":{"content":"こん"}}]}"#, &mut stats, &mut |d| seen.push(d)).unwrap();
        parse_sse_data(r#"{"choices":[{"delta":{"reasoning_content":"考え"}}]}"#, &mut stats, &mut |d| seen.push(d)).unwrap();
        parse_sse_data(
            r#"{"choices":[],"usage":{"prompt_tokens":5,"completion_tokens":9},"timings":{"predicted_per_second":42.5}}"#,
            &mut stats,
            &mut |d| seen.push(d),
        )
        .unwrap();
        assert_eq!(seen, vec![Delta::Token("こん".into()), Delta::Thinking("考え".into())]);
        let s = stats.unwrap();
        assert_eq!((s.prompt_tokens, s.completion_tokens, s.tps), (5, 9, 42.5));
    }

    #[test]
    fn 画像は内容の配列にして渡す() {
        let mut with_image = ChatMessage::new("user", "これは何？");
        with_image.images = vec!["/9j/AAAA".into(), "iVBORw0KGgo".into()];
        let v = build_messages(&[ChatMessage::new("system", "sys"), with_image]);
        assert_eq!(v[0], json!({"role": "system", "content": "sys"}));
        assert_eq!(v[1]["content"][0]["image_url"]["url"], "data:image/jpeg;base64,/9j/AAAA");
        assert_eq!(v[1]["content"][1]["image_url"]["url"], "data:image/png;base64,iVBORw0KGgo");
        assert_eq!(v[1]["content"][2], json!({"type": "text", "text": "これは何？"}));

        // 文字のない発言は画像だけ
        let mut only = ChatMessage::new("user", "");
        only.images = vec!["R0lGODlh".into()];
        let v = build_messages(&[only]);
        assert_eq!(v[0]["content"].as_array().unwrap().len(), 1);
        assert_eq!(v[0]["content"][0]["image_url"]["url"], "data:image/gif;base64,R0lGODlh");
    }

    #[test]
    fn エラーを伝える() {
        let mut stats = None;
        let r = parse_sse_data(r#"{"error":{"message":"context too long"}}"#, &mut stats, &mut |_| {});
        assert!(r.unwrap_err().to_string().contains("context too long"));
    }
}
