//! ローカルのモデル（Ollama。2026-12-04 持ち主の決定で正式に使う。`docs/AI_SYSTEM.md` 3 章）。
//!
//! - 一覧（`/api/tags`）と能力（`/api/show` の capabilities・窓の上限・parameters）を読み、能力の表に「提供元」として残す
//! - OpenAI 互換の窓口（`/v1`）は頼みの num_ctx を無視し、既定の 4096 で動く。作業に使うには、持ち主が「準備」を押したときに
//!   Altair 専用の派生モデル（`altair-<元>:32k`。重みは元と共有）を `/api/create` で作り、道具を本当に呼べるかを試す（試しの結果も残す）
//! - 送る先は `127.0.0.1` だけ（外のマシンの Ollama は使わない）

use super::capability::{Fact, ModelCaps, Source, from_ollama_show, run_ctx_of};
use crate::server::AppState;
use serde_json::{Value, json};
use std::sync::atomic::{AtomicI64, Ordering};
use std::time::Duration;

/// この PC の Ollama
pub const BASE: &str = "http://127.0.0.1:11434";
/// 派生モデルで動かす窓の長さ（qwen3:8b で VRAM 9.2 GB・全部 GPU に載った。2026-12-04、RTX 3060 12GB）
pub const LOCAL_CTX: u32 = 32_768;
/// Altair が作った派生モデルの名前の頭
pub const PREFIX: &str = "altair-";

/// 元のモデルの名前から、Altair 専用の派生モデルの名前（`qwen3:8b` → `altair-qwen3_8b:32k`）。
/// `:` と `/` は `_` にし、`-` はそのまま残す（`qwen3:8b` と `qwen3-8b` が同じ名前にならないように）。長い名前は 100 文字で切る
pub fn derived_name(base: &str) -> String {
    let stem: String = base
        .to_lowercase()
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '.' || c == '-' || c == '_' {
                c
            } else {
                '_'
            }
        })
        .take(100)
        .collect();
    format!(
        "{PREFIX}{}:{}k",
        stem.trim_matches(['-', '_']),
        LOCAL_CTX / 1024
    )
}

/// Ollama のモデルの名前として安全か（Altair が組む URL や本文に入れる前に確かめる）
pub fn valid_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 200
        && !name.starts_with(['-', '.', '/'])
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "-_.:/".contains(c))
        && !name.contains("..")
}

pub struct Ollama {
    base: String,
    client: reqwest::Client,
}

impl Ollama {
    /// この PC の Ollama
    pub fn local() -> Self {
        Self::at(BASE)
    }

    /// 試験用（偽の Ollama）
    pub fn at(base: &str) -> Self {
        Self {
            base: base.trim_end_matches('/').to_string(),
            client: reqwest::Client::builder()
                .no_proxy()
                .connect_timeout(Duration::from_secs(3))
                .build()
                .unwrap_or_default(),
        }
    }

    async fn get(&self, path: &str, secs: u64) -> Result<Value, String> {
        let r = self
            .client
            .get(format!("{}{path}", self.base))
            .timeout(Duration::from_secs(secs))
            .send()
            .await
            .map_err(|e| format!("Ollama につながりません（{e}）"))?;
        read(r).await
    }

    async fn post(&self, path: &str, body: &Value, secs: u64) -> Result<Value, String> {
        let r = self
            .client
            .post(format!("{}{path}", self.base))
            .json(body)
            .timeout(Duration::from_secs(secs))
            .send()
            .await
            .map_err(|e| format!("Ollama につながりません（{e}）"))?;
        read(r).await
    }

    /// 入っているモデルの名前
    pub async fn tags(&self) -> Result<Vec<String>, String> {
        let v = self.get("/api/tags", 10).await?;
        let list = v["models"]
            .as_array()
            .ok_or("Ollama の一覧の形が違います")?;
        Ok(list
            .iter()
            .filter_map(|m| m["name"].as_str())
            .filter(|n| valid_name(n))
            .map(str::to_string)
            .collect())
    }

    pub async fn show(&self, name: &str) -> Result<Value, String> {
        if !valid_name(name) {
            return Err("モデルの名前が正しくありません".into());
        }
        let v = self
            .post("/api/show", &json!({ "model": name }), 20)
            .await?;
        if v.is_object() {
            Ok(v)
        } else {
            Err("Ollama の応答の形が違います".into())
        }
    }

    /// Altair 専用の派生モデルを作る（重みは元と共有。`ollama rm` で消せる）
    pub async fn create_derived(&self, base: &str) -> Result<String, String> {
        if !valid_name(base) || base.starts_with(PREFIX) {
            return Err("元にするモデルの名前が正しくありません".into());
        }
        let name = derived_name(base);
        let v = self
            .post(
                "/api/create",
                &json!({ "model": name, "from": base, "parameters": { "num_ctx": LOCAL_CTX }, "stream": false }),
                120,
            )
            .await?;
        if v["status"].as_str() == Some("success") {
            Ok(name)
        } else {
            Err(format!("派生モデルを作れませんでした（{v}）"))
        }
    }

    /// 道具を本当に呼べるか試す（足し算の道具を 1 回呼ばせる。初めて読み込むときは 1 分ほどかかる）
    pub async fn probe_tools(&self, name: &str) -> Result<bool, String> {
        if !valid_name(name) {
            return Err("モデルの名前が正しくありません".into());
        }
        let body = json!({
            "model": name,
            "stream": false,
            "max_tokens": 512,
            "messages": [{ "role": "user", "content": "Call the add tool with a=2 and b=3. Do not answer in text." }],
            "tools": [{ "type": "function", "function": {
                "name": "add",
                "description": "add two numbers",
                "parameters": { "type": "object", "properties": { "a": { "type": "number" }, "b": { "type": "number" } }, "required": ["a", "b"] }
            } }]
        });
        let v = self.post("/v1/chat/completions", &body, 300).await?;
        Ok(called_add(&v))
    }
}

async fn read(r: reqwest::Response) -> Result<Value, String> {
    let status = r.status();
    let text = r
        .text()
        .await
        .map_err(|e| format!("Ollama の応答を読めません（{e}）"))?;
    if !status.is_success() {
        let msg: String = text.chars().take(300).collect();
        return Err(format!(
            "Ollama が {} を返しました（{msg}）",
            status.as_u16()
        ));
    }
    serde_json::from_str(&text).map_err(|e| format!("Ollama の応答を読めません（{e}）"))
}

/// 道具を試す頼み（足し算の道具を 1 回呼ばせる）
pub(crate) fn probe_body(model: &str) -> Value {
    json!({
        "model": model,
        "stream": false,
        "max_tokens": 512,
        "messages": [{ "role": "user", "content": "Call the add tool with a=2 and b=3. Do not answer in text." }],
        "tools": [{ "type": "function", "function": {
            "name": "add",
            "description": "add two numbers",
            "parameters": { "type": "object", "properties": { "a": { "type": "number" }, "b": { "type": "number" } }, "required": ["a", "b"] }
        } }]
    })
}

/// 試しの答えが、足し算の道具を a=2・b=3 で呼んだか
pub(crate) fn called_add(v: &Value) -> bool {
    v["choices"][0]["message"]["tool_calls"]
        .as_array()
        .is_some_and(|calls| {
            calls.iter().any(|c| {
                c["function"]["name"].as_str() == Some("add")
                    && c["function"]["arguments"]
                        .as_str()
                        .and_then(|a| serde_json::from_str::<Value>(a).ok())
                        .is_some_and(|a| {
                            a["a"].as_f64() == Some(2.0) && a["b"].as_f64() == Some(3.0)
                        })
            })
        })
}

/// 読み直しと準備を 1 つずつにする（読み直しが、準備の途中で作った派生モデルの記録を消さないように）
static BUSY: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

/// 一覧と能力を読み直し、能力の表に「提供元」として残す。Ollama から消えたモデルの記録は消す。読めたモデルの数を返す
pub async fn refresh(app: &AppState, o: &Ollama, now_ms: i64) -> Result<usize, String> {
    let _one = BUSY.lock().await;
    let names = o.tags().await?;
    let mut n = 0;
    for name in &names {
        // 1 つ読めなくても、ほかのモデルと消えたモデルの片付けは続ける
        let caps = o
            .show(name)
            .await
            .and_then(|show| from_ollama_show(name, &show, Some(run_ctx_of(&show)), now_ms));
        match caps {
            Ok(caps) => match app.store.put_model_caps(&caps, Source::Provider, now_ms) {
                Ok(()) => n += 1,
                Err(e) => tracing::warn!("Ollama の {name} の能力を残せません: {e}"),
            },
            // 読めなければ前の記録も消す（前の版で「ローカル」と記録したクラウドのモデルを残さない。安全側）。
            // 次の読み直しで読めれば戻る
            Err(e) => {
                tracing::warn!("Ollama の {name} を読めません（能力の記録を外します）: {e}");
                for s in [Source::Provider, Source::Probe] {
                    let _ = app.store.delete_model_caps(&format!("local/{name}"), s);
                }
            }
        }
    }
    for old in app
        .store
        .model_caps_layers()
        .map_err(|e| e.to_string())?
        .into_iter()
        .filter_map(|m| m.id.strip_prefix("local/").map(str::to_string))
        .filter(|m| !names.contains(m))
    {
        for s in [Source::Provider, Source::Probe] {
            let _ = app.store.delete_model_caps(&format!("local/{old}"), s);
        }
    }
    Ok(n)
}

/// 作業に使えるよう準備する：派生モデルを作り、能力を読み、道具を呼べるか試して残す。準備した能力を返す
pub async fn prepare(
    app: &AppState,
    o: &Ollama,
    base: &str,
    now_ms: i64,
) -> Result<ModelCaps, String> {
    let _one = BUSY.lock().await;
    if !o.tags().await?.iter().any(|n| n == base) {
        return Err(format!("Ollama に {base} が入っていません"));
    }
    // クラウドのモデル（ollama.com へ中継する）は、この PC のモデルとして準備しない
    if super::capability::ollama_remote(base, &o.show(base).await?) {
        return Err(format!(
            "{base} は Ollama のクラウドのモデル（外へ送る）なので、この PC のモデルとしては使いません"
        ));
    }
    let name = o.create_derived(base).await?;
    let show = o.show(&name).await?;
    let caps = from_ollama_show(&name, &show, Some(run_ctx_of(&show)), now_ms)?;
    app.store
        .put_model_caps(&caps, Source::Provider, now_ms)
        .map_err(|e| e.to_string())?;
    let ok = o.probe_tools(&name).await?;
    let probe = ModelCaps {
        tool_calling: Fact::known(ok, Source::Probe, Some(now_ms)),
        ..ModelCaps::new(&caps.id)
    };
    app.store
        .put_model_caps(&probe, Source::Probe, now_ms)
        .map_err(|e| e.to_string())?;
    let t = super::capability::registry(&app.store.model_caps_layers().unwrap_or_default(), now_ms);
    t.get(&caps.id)
        .cloned()
        .ok_or_else(|| "準備したモデルが能力の表にありません".into())
}

/// 見張りから：6 時間に 1 回、Ollama の一覧と能力を読み直す（動いていなければ何もしない）
static LAST: AtomicI64 = AtomicI64::new(0);
const EVERY_MS: i64 = 6 * 60 * 60 * 1000;

pub async fn tick(app: &AppState, now_ms: i64) {
    let last = LAST.load(Ordering::Relaxed);
    if now_ms - last < EVERY_MS {
        return;
    }
    LAST.store(now_ms, Ordering::Relaxed);
    if let Err(e) = refresh(app, &Ollama::local(), now_ms).await {
        tracing::debug!("Ollama の能力を読み直せません: {e}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn 派生モデルの名前() {
        assert_eq!(derived_name("qwen3:8b"), "altair-qwen3_8b:32k");
        assert_eq!(
            derived_name("qwen2.5-coder:7b"),
            "altair-qwen2.5-coder_7b:32k"
        );
        assert_eq!(
            derived_name("hf.co/someone/Model-GGUF:Q5_K_M"),
            "altair-hf.co_someone_model-gguf_q5_k_m:32k"
        );
        // 似た名前が同じ派生モデルにならない
        assert_ne!(derived_name("qwen3:8b"), derived_name("qwen3-8b"));
        assert!(valid_name(&derived_name("qwen3:8b")));
        assert!(valid_name(&derived_name(&"a".repeat(190))));
    }

    #[test]
    fn 名前の形を確かめる() {
        assert!(valid_name("qwen3:8b"));
        assert!(valid_name("hf.co/a/b:Q5_K_M"));
        for bad in ["", "-x", "../x", "a b", "a\"b", "/x", "a..b"] {
            assert!(!valid_name(bad), "{bad}");
        }
    }

    /// 偽の Ollama。qwen3:8b が入っていて、派生モデルを作ると一覧に足す。tools_ok なら道具を呼ぶ
    async fn fake_ollama(
        tools_ok: bool,
    ) -> (String, std::sync::Arc<std::sync::Mutex<Vec<String>>>) {
        use axum::Json;
        use axum::extract::State;
        use axum::routing::{get, post};
        type Names = std::sync::Arc<std::sync::Mutex<Vec<String>>>;
        let names: Names = std::sync::Arc::new(std::sync::Mutex::new(vec!["qwen3:8b".into()]));
        let app = axum::Router::new()
            .route(
                "/api/tags",
                get(|State(n): State<Names>| async move {
                    let list: Vec<Value> = n
                        .lock()
                        .unwrap()
                        .iter()
                        .map(|m| json!({ "name": m }))
                        .collect();
                    Json(json!({ "models": list }))
                }),
            )
            .route(
                "/api/show",
                post(|Json(b): Json<Value>| async move {
                    let derived = b["model"].as_str().unwrap_or("").starts_with(PREFIX);
                    Json(json!({
                        "capabilities": ["completion", "tools", "thinking"],
                        "model_info": { "qwen3.context_length": 40960 },
                        "parameters": if derived { "num_ctx 32768" } else { "top_k 20" },
                    }))
                }),
            )
            .route(
                "/api/create",
                post(|State(n): State<Names>, Json(b): Json<Value>| async move {
                    assert_eq!(b["parameters"]["num_ctx"], LOCAL_CTX);
                    n.lock()
                        .unwrap()
                        .push(b["model"].as_str().unwrap().to_string());
                    Json(json!({ "status": "success" }))
                }),
            )
            .route(
                "/v1/chat/completions",
                post(move || async move {
                    if tools_ok {
                        Json(json!({ "choices": [{ "message": { "tool_calls": [
                            { "function": { "name": "add", "arguments": "{\"a\":2,\"b\":3}" } }
                        ] } }] }))
                    } else {
                        Json(json!({ "choices": [{ "message": { "content": "5" } }] }))
                    }
                }),
            )
            .with_state(names.clone());
        let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", l.local_addr().unwrap());
        tokio::spawn(async move { axum::serve(l, app).await.unwrap() });
        (url, names)
    }

    fn app() -> std::sync::Arc<AppState> {
        AppState::new(
            crate::db::Store::open_in_memory().unwrap(),
            crate::settings::Settings::default(),
            None,
            None,
        )
    }

    #[tokio::test]
    async fn 読み直すと元のモデルは既定の窓で作業に使えず_準備すると使える() {
        let (url, names) = fake_ollama(true).await;
        let st = app();
        let o = Ollama::at(&url);
        assert_eq!(refresh(&st, &o, 10).await.unwrap(), 1);
        let t = crate::ai::models(&st);
        let base = &t["local/qwen3:8b"];
        assert_eq!(
            base.context_tokens.value,
            Some(super::super::capability::OLLAMA_DEFAULT_CTX)
        );
        assert_eq!(
            crate::ai::local_for_task(&t),
            None,
            "窓 4096 では作業に使わない"
        );
        // 準備：派生モデルを作り、道具を試す
        let caps = prepare(&st, &o, "qwen3:8b", 20).await.unwrap();
        assert_eq!(caps.id, "local/altair-qwen3_8b:32k");
        assert_eq!(caps.context_tokens.value, Some(32_768));
        assert_eq!(caps.tool_calling.source, Source::Probe);
        let t = crate::ai::models(&st);
        assert_eq!(
            crate::ai::local_for_task(&t).as_deref(),
            Some("local/altair-qwen3_8b:32k")
        );
        assert!(
            names
                .lock()
                .unwrap()
                .contains(&"altair-qwen3_8b:32k".to_string())
        );
        // Ollama から消えたモデルの記録は、読み直すと消える
        names.lock().unwrap().retain(|n| n == "qwen3:8b");
        refresh(&st, &o, 30).await.unwrap();
        assert_eq!(crate::ai::local_for_task(&crate::ai::models(&st)), None);
    }

    #[tokio::test]
    async fn 道具を呼べなければ準備しても作業に使わない_入っていないモデルは準備できない() {
        let (url, _) = fake_ollama(false).await;
        let st = app();
        let o = Ollama::at(&url);
        let caps = prepare(&st, &o, "qwen3:8b", 1).await.unwrap();
        assert_eq!(caps.tool_calling.value, Some(false));
        assert_eq!(crate::ai::local_for_task(&crate::ai::models(&st)), None);
        assert!(prepare(&st, &o, "nothing:1b", 1).await.is_err());
    }

    #[tokio::test]
    async fn ollamaが動いていなければ断りを返す() {
        let st = app();
        // 閉じた番号
        let o = Ollama::at("http://127.0.0.1:9");
        let e = refresh(&st, &o, 1).await.unwrap_err();
        assert!(e.contains("Ollama につながりません"), "{e}");
    }

    #[test]
    fn 道具を呼んだかを答えから読む() {
        let ok = json!({ "choices": [{ "message": { "tool_calls": [
            { "function": { "name": "add", "arguments": "{\"a\":2,\"b\":3}" } }
        ] } }] });
        assert!(called_add(&ok));
        let wrong = json!({ "choices": [{ "message": { "tool_calls": [
            { "function": { "name": "add", "arguments": "{\"a\":2,\"b\":4}" } }
        ] } }] });
        assert!(!called_add(&wrong));
        let text = json!({ "choices": [{ "message": { "content": "5" } }] });
        assert!(!called_add(&text));
        assert!(!called_add(&json!({})));
    }
}
