//! OpenCode 1.19.6 の V1 の API（パスに `/api` のないもの。仕様書 13 章）と、出来事の流れ（SSE）。
//! 1.19.6 の V2 の実行部は設定のプロバイダーを使わないので、セッション・頼み・承認は V1 で行う（M0）。

use futures_util::StreamExt;
use reqwest::Method;
use serde_json::{Value, json};
use std::time::Duration;
use tokio::sync::mpsc;

/// OpenCode の出来事 1 つ（`GET /event?directory=` の `{ type, properties }`）
#[derive(Debug, Clone)]
pub struct Event {
    /// どの作業のフォルダーの出来事か（購読した directory）
    pub directory: String,
    pub kind: String,
    pub props: Value,
}

impl Event {
    pub fn session_id(&self) -> Option<&str> {
        self.props["sessionID"].as_str()
    }
}

#[derive(Debug, thiserror::Error)]
pub enum ClientError {
    #[error("OpenCode につながりません: {0}")]
    Network(String),
    #[error("OpenCode が {status} を返しました: {body}")]
    Status { status: u16, body: String },
}

pub type ClientResult<T> = std::result::Result<T, ClientError>;

/// OpenCode の API を呼ぶ。Basic 認証（ユーザーは opencode、パスワードは起動ごと）
#[derive(Clone)]
pub struct Client {
    base: String,
    auth: String,
    http: reqwest::Client,
}

impl std::fmt::Debug for Client {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        // パスワードは出さない
        f.debug_struct("Client")
            .field("base", &self.base)
            .finish_non_exhaustive()
    }
}

impl Client {
    pub fn new(base: &str, password: &str) -> Self {
        use base64::Engine;
        let auth = format!(
            "Basic {}",
            base64::engine::general_purpose::STANDARD.encode(format!("opencode:{password}"))
        );
        // 127.0.0.1 だけと話すので、利用者のプロキシーの設定は使わない。出来事の流れは長く続くので、読みの時間切れは付けない
        let http = reqwest::Client::builder()
            .no_proxy()
            .connect_timeout(Duration::from_secs(5))
            .build()
            .unwrap_or_default();
        Self {
            base: base.trim_end_matches('/').to_string(),
            auth,
            http,
        }
    }

    pub fn base(&self) -> &str {
        &self.base
    }

    async fn call(
        &self,
        method: Method,
        path: &str,
        query: &[(&str, &str)],
        body: Option<Value>,
    ) -> ClientResult<Value> {
        let mut req = self
            .http
            .request(method, format!("{}{path}", self.base))
            .query(query)
            .header("authorization", &self.auth)
            .timeout(Duration::from_secs(30));
        if let Some(b) = body {
            req = req
                .header("content-type", "application/json")
                .body(b.to_string());
        }
        let res = req
            .send()
            .await
            .map_err(|e| ClientError::Network(e.to_string()))?;
        let status = res.status();
        let text = res
            .text()
            .await
            .map_err(|e| ClientError::Network(e.to_string()))?;
        if !status.is_success() {
            return Err(ClientError::Status {
                status: status.as_u16(),
                body: text.chars().take(500).collect(),
            });
        }
        if text.is_empty() {
            return Ok(Value::Null);
        }
        Ok(serde_json::from_str(&text).unwrap_or(Value::String(text)))
    }

    pub async fn health(&self) -> ClientResult<Value> {
        self.call(Method::GET, "/api/health", &[], None).await
    }

    /// セッションを作る（作業のフォルダーは directory。その作業だけの規則は permission）。返すのはセッションの ID
    pub async fn create_session(
        &self,
        directory: &str,
        title: &str,
        agent: &str,
        model: (&str, &str),
        permission: Option<Value>,
    ) -> ClientResult<String> {
        let mut body = json!({ "title": title, "agent": agent, "model": { "providerID": model.0, "id": model.1 } });
        if let Some(p) = permission {
            body["permission"] = p;
        }
        let v = self
            .call(
                Method::POST,
                "/session",
                &[("directory", directory)],
                Some(body),
            )
            .await?;
        v["id"]
            .as_str()
            .map(String::from)
            .ok_or_else(|| ClientError::Status {
                status: 200,
                body: "セッションの ID がありません".into(),
            })
    }

    /// 頼む（受け付けたらすぐ返る。終わりは出来事の session.idle で知る）。system はリポジトリの AGENTS.md など
    pub async fn prompt_async(
        &self,
        session: &str,
        directory: &str,
        text: &str,
        agent: &str,
        model: (&str, &str),
        system: Option<&str>,
    ) -> ClientResult<()> {
        let mut body = json!({
            "parts": [{ "type": "text", "text": text }],
            "agent": agent,
            "model": { "providerID": model.0, "modelID": model.1 },
        });
        if let Some(s) = system {
            body["system"] = json!(s);
        }
        self.call(
            Method::POST,
            &format!("/session/{session}/prompt_async"),
            &[("directory", directory)],
            Some(body),
        )
        .await
        .map(|_| ())
    }

    /// 承認に答える。reply は "once"・"reject"（Altair は "always" を使わない）。reject には理由を付けられる
    pub async fn reply_permission(
        &self,
        request_id: &str,
        directory: &str,
        reply: &str,
        message: Option<&str>,
    ) -> ClientResult<()> {
        let mut body = json!({ "reply": reply });
        if let Some(m) = message {
            body["message"] = json!(m);
        }
        self.call(
            Method::POST,
            &format!("/permission/{request_id}/reply"),
            &[("directory", directory)],
            Some(body),
        )
        .await
        .map(|_| ())
    }

    /// 止める
    /// 聞き返し（question の道具）に答える。answers は問いごとに、選んだ文字の配列（2026-12-06）
    pub async fn reply_question(
        &self,
        request_id: &str,
        directory: &str,
        answers: &Value,
    ) -> ClientResult<()> {
        self.call(
            Method::POST,
            &format!("/question/{request_id}/reply"),
            &[("directory", directory)],
            Some(json!({ "answers": answers })),
        )
        .await
        .map(|_| ())
    }

    /// 聞き返しを断る（作業を止めるとき）
    pub async fn reject_question(&self, request_id: &str, directory: &str) -> ClientResult<()> {
        self.call(
            Method::POST,
            &format!("/question/{request_id}/reject"),
            &[("directory", directory)],
            None,
        )
        .await
        .map(|_| ())
    }

    pub async fn abort(&self, session: &str, directory: &str) -> ClientResult<()> {
        self.call(
            Method::POST,
            &format!("/session/{session}/abort"),
            &[("directory", directory)],
            None,
        )
        .await
        .map(|_| ())
    }

    /// セッションの発言の一覧
    pub async fn messages(&self, session: &str, directory: &str) -> ClientResult<Value> {
        self.call(
            Method::GET,
            &format!("/session/{session}/message"),
            &[("directory", directory)],
            None,
        )
        .await
    }

    /// 出来事の流れを読み、1 つずつ tx に送る。流れが切れたら Ok で返る（つなぎ直すのは呼ぶ側）。
    /// 受け手がいなくなったら止まる
    pub async fn stream_events(
        &self,
        directory: &str,
        tx: &mpsc::Sender<Event>,
    ) -> ClientResult<()> {
        let res = self
            .http
            .get(format!("{}/event", self.base))
            .query(&[("directory", directory)])
            .header("authorization", &self.auth)
            .header("accept", "text/event-stream")
            .send()
            .await
            .map_err(|e| ClientError::Network(e.to_string()))?;
        if !res.status().is_success() {
            let status = res.status().as_u16();
            return Err(ClientError::Status {
                status,
                body: res
                    .text()
                    .await
                    .unwrap_or_default()
                    .chars()
                    .take(500)
                    .collect(),
            });
        }
        let mut parser = SseParser::default();
        let mut body = res.bytes_stream();
        while let Some(chunk) = body.next().await {
            let chunk = chunk.map_err(|e| ClientError::Network(e.to_string()))?;
            for data in parser.feed(&chunk) {
                let Ok(v) = serde_json::from_str::<Value>(&data) else {
                    continue;
                };
                let kind = v["type"].as_str().unwrap_or_default().to_string();
                let props = v.get("properties").cloned().unwrap_or(Value::Null);
                if tx
                    .send(Event {
                        directory: directory.to_string(),
                        kind,
                        props,
                    })
                    .await
                    .is_err()
                {
                    return Ok(());
                }
            }
        }
        Ok(())
    }
}

/// SSE を行に分け、出来事ごとの data（複数行は改行でつなぐ）を返す
#[derive(Default)]
pub struct SseParser {
    buf: Vec<u8>,
    data: Vec<String>,
}

impl SseParser {
    pub fn feed(&mut self, chunk: &[u8]) -> Vec<String> {
        self.buf.extend_from_slice(chunk);
        let mut out = Vec::new();
        while let Some(nl) = self.buf.iter().position(|&b| b == b'\n') {
            let mut line: Vec<u8> = self.buf.drain(..=nl).collect();
            line.pop();
            if line.last() == Some(&b'\r') {
                line.pop();
            }
            let line = String::from_utf8_lossy(&line);
            if line.is_empty() {
                if !self.data.is_empty() {
                    out.push(self.data.join("\n"));
                    self.data.clear();
                }
            } else if let Some(d) = line.strip_prefix("data:") {
                self.data.push(d.strip_prefix(' ').unwrap_or(d).to_string());
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sseは切れ目がどこでも出来事ごとにまとめる() {
        let text = "event: message\r\ndata: {\"type\":\"a\"}\r\n\r\ndata: {\"type\":\ndata: \"b\"}\n\n: ping\n\n";
        for cut in 0..text.len() {
            let mut p = SseParser::default();
            let mut got = p.feed(&text.as_bytes()[..cut]);
            got.extend(p.feed(&text.as_bytes()[cut..]));
            assert_eq!(
                got,
                vec![
                    "{\"type\":\"a\"}".to_string(),
                    "{\"type\":\n\"b\"}".to_string()
                ],
                "{cut}"
            );
        }
    }

    #[test]
    fn 表示にパスワードを出さない() {
        let c = Client::new("http://127.0.0.1:1/", "secret-pw");
        assert!(!format!("{c:?}").contains("secret-pw"));
        assert!(!format!("{c:?}").contains(&c.auth));
        assert_eq!(c.base(), "http://127.0.0.1:1");
    }
}
