//! 偽の Ollama / llama.cpp サーバーを立てて、送信〜保存までを通しで確かめる（テスト用の一時 DB）。

use std::{
    sync::{Arc, Mutex},
    time::Duration,
};

use deneb_core::{
    bench,
    chat::{self, SharedStore},
    db::{ConvPatch, Store},
    engine::{ChatEvent, LlmEngine, make_engine},
    settings::{EngineKind, Settings},
};
use serde_json::{Value, json};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::{TcpListener, TcpStream},
};
use tokio_util::sync::CancellationToken;

/// 応答の組み立て。塊ごとに少し待って送る
#[derive(Clone)]
enum Reply {
    /// 塊を順に送り、接続を閉じる（Content-Length なし）
    Chunks(Vec<Vec<u8>>),
    /// 塊を送ったあと、切らずに待ち続ける（停止のテスト）
    Hang(Vec<Vec<u8>>),
    Status(u16, String),
    Json(Value),
}

async fn read_request(stream: &mut TcpStream) -> (String, String) {
    let mut buf = vec![0u8; 1 << 16];
    let mut len = 0;
    loop {
        let n = stream.read(&mut buf[len..]).await.unwrap_or(0);
        len += n;
        let text = String::from_utf8_lossy(&buf[..len]).to_string();
        if let Some(end) = text.find("\r\n\r\n") {
            let cl = text
                .lines()
                .find_map(|l| l.to_ascii_lowercase().strip_prefix("content-length:").map(|v| v.trim().parse::<usize>().unwrap()))
                .unwrap_or(0);
            let body_bytes = len - (end + 4);
            if body_bytes >= cl || n == 0 {
                let line = text.lines().next().unwrap_or("").to_string();
                return (line, text[end + 4..].to_string());
            }
        } else if n == 0 {
            return (String::new(), String::new());
        }
    }
}

/// `route` がリクエストごとに応答を決める。受け取った本文を記録して返す
async fn spawn(route: impl Fn(&str, &Value) -> Reply + Send + Sync + 'static) -> (String, Arc<Mutex<Vec<Value>>>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let seen = Arc::new(Mutex::new(Vec::new()));
    let seen2 = seen.clone();
    let route = Arc::new(route);
    tokio::spawn(async move {
        loop {
            let (mut stream, _) = listener.accept().await.unwrap();
            let route = route.clone();
            let seen = seen2.clone();
            tokio::spawn(async move {
                let (line, body) = read_request(&mut stream).await;
                let v: Value = serde_json::from_str(&body).unwrap_or(Value::Null);
                if !v.is_null() {
                    seen.lock().unwrap().push(v.clone());
                }
                match route(&line, &v) {
                    Reply::Json(j) => {
                        let b = j.to_string();
                        let head = format!(
                            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                            b.len()
                        );
                        let _ = stream.write_all(head.as_bytes()).await;
                        let _ = stream.write_all(b.as_bytes()).await;
                    }
                    Reply::Status(code, b) => {
                        let head = format!("HTTP/1.1 {code} X\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", b.len());
                        let _ = stream.write_all(head.as_bytes()).await;
                        let _ = stream.write_all(b.as_bytes()).await;
                    }
                    Reply::Chunks(chunks) => {
                        let _ = stream.write_all(b"HTTP/1.1 200 OK\r\nConnection: close\r\n\r\n").await;
                        for c in chunks {
                            let _ = stream.write_all(&c).await;
                            let _ = stream.flush().await;
                            tokio::time::sleep(Duration::from_millis(5)).await;
                        }
                    }
                    Reply::Hang(chunks) => {
                        let _ = stream.write_all(b"HTTP/1.1 200 OK\r\nConnection: close\r\n\r\n").await;
                        for c in chunks {
                            let _ = stream.write_all(&c).await;
                            let _ = stream.flush().await;
                        }
                        tokio::time::sleep(Duration::from_secs(30)).await;
                    }
                }
            });
        }
    });
    (format!("http://{addr}"), seen)
}

fn token_line(text: &str) -> String {
    format!("{}\n", json!({"message": {"role": "assistant", "content": text}, "done": false}))
}

fn done_line() -> String {
    format!(
        "{}\n",
        json!({"message": {"role": "assistant", "content": ""}, "done": true, "total_duration": 2_000_000_000u64,
               "prompt_eval_count": 7, "eval_count": 3, "eval_duration": 1_000_000_000u64})
    )
}

fn engine(url: &str, kind: EngineKind) -> Arc<dyn LlmEngine> {
    make_engine(&Settings { engine_url: url.into(), engine_kind: kind, ..Default::default() }).unwrap()
}

fn store() -> SharedStore {
    Arc::new(Mutex::new(Store::open_in_memory().unwrap()))
}

/// 生成を最後まで動かし、イベントを集める
async fn run_generate(s: &SharedStore, e: Arc<dyn LlmEngine>, id: &str, cancel: &CancellationToken) -> Vec<ChatEvent> {
    let mut events = Vec::new();
    chat::generate(s, e, id, None, &mut |ev| events.push(ev), cancel).await.unwrap();
    events
}

#[tokio::test]
async fn 送信すると逐次届き保存され統計が残る() {
    let (url, seen) = spawn(|_, _| {
        // 「こんにちは」の途中で TCP の塊が切れても文字化けしない
        let all = format!("{}{}{}", token_line("こんにちは"), token_line("、世界"), done_line()).into_bytes();
        Reply::Chunks(all.chunks(7).map(|c| c.to_vec()).collect())
    })
    .await;
    let s = store();
    let (conv, start) = {
        let g = s.lock().unwrap();
        let conv = g.create_conversation("m1", Some("default")).unwrap();
        let start = chat::prepare_send(&g, &conv.id, "やあ", None).unwrap();
        (conv, start)
    };
    let events = run_generate(&s, engine(&url, EngineKind::Ollama), &start.message_id, &CancellationToken::new()).await;

    let text: String = events
        .iter()
        .filter_map(|e| if let ChatEvent::Token { text } = e { Some(text.as_str()) } else { None })
        .collect();
    assert_eq!(text, "こんにちは、世界");
    assert!(matches!(events.last(), Some(ChatEvent::Done { stopped: false, .. })));

    let g = s.lock().unwrap();
    let m = g.message(&start.message_id).unwrap();
    assert_eq!(m.content, "こんにちは、世界");
    assert!(!m.stopped);
    assert_eq!((m.prompt_tokens, m.completion_tokens, m.duration_ms), (Some(7), Some(3), Some(2000)));
    assert_eq!(m.tokens_per_sec, Some(3.0));
    assert_eq!(g.conversation(&conv.id).unwrap().active_leaf_id, Some(start.message_id.clone()));

    let sent = seen.lock().unwrap()[0].clone();
    assert_eq!(sent["model"], "m1");
    assert_eq!(sent["stream"], true);
    assert_eq!(sent["options"]["temperature"], 0.7, "プリセットが送られる");
    assert_eq!(sent["messages"][0]["content"], "やあ");
}

#[tokio::test]
async fn システムプロンプトと履歴を分岐に沿って送る() {
    let (url, seen) = spawn(|_, _| Reply::Chunks(vec![token_line("次の回答").into_bytes(), done_line().into_bytes()])).await;
    let s = store();
    let (a2, wrong) = {
        let g = s.lock().unwrap();
        let p = g
            .save_preset(
                None,
                &deneb_core::db::PresetInput {
                    name: "p".into(),
                    system_prompt: "簡潔に".into(),
                    params: Default::default(),
                    default_for_model: None,
                },
            )
            .unwrap();
        let c = g.create_conversation("m", Some(&p.id)).unwrap();
        let first = chat::prepare_send(&g, &c.id, "質問1", None).unwrap();
        g.finish_message(&first.message_id, "回答1", "", &Default::default(), false).unwrap();
        // 別の枝（履歴に入らないはず）
        let wrong = chat::prepare_regenerate(&g, &first.message_id).unwrap();
        g.finish_message(&wrong, "別の枝の回答", "", &Default::default(), false).unwrap();
        let second = chat::prepare_send(&g, &c.id, "質問2", Some(&first.message_id)).unwrap();
        (second.message_id, wrong)
    };
    run_generate(&s, engine(&url, EngineKind::Ollama), &a2, &CancellationToken::new()).await;
    let msgs = seen.lock().unwrap()[0]["messages"].clone();
    let got: Vec<(&str, &str)> = msgs.as_array().unwrap().iter().map(|m| (m["role"].as_str().unwrap(), m["content"].as_str().unwrap())).collect();
    assert_eq!(
        got,
        vec![("system", "簡潔に"), ("user", "質問1"), ("assistant", "回答1"), ("user", "質問2")],
        "{wrong} の枝は入らない"
    );
}

#[tokio::test]
async fn 思考は本文と分けて保存する() {
    let (url, _) = spawn(|_, _| {
        let thinking = format!("{}\n", json!({"message": {"role": "assistant", "content": "", "thinking": "考えて"}, "done": false}));
        Reply::Chunks(vec![thinking.into_bytes(), token_line("答え").into_bytes(), done_line().into_bytes()])
    })
    .await;
    let s = store();
    let id = {
        let g = s.lock().unwrap();
        let c = g.create_conversation("m", None).unwrap();
        chat::prepare_send(&g, &c.id, "q", None).unwrap().message_id
    };
    let events = run_generate(&s, engine(&url, EngineKind::Ollama), &id, &CancellationToken::new()).await;
    assert!(events.contains(&ChatEvent::Thinking { text: "考えて".into() }));
    let m = s.lock().unwrap().message(&id).unwrap();
    assert_eq!((m.content.as_str(), m.thinking.as_deref()), ("答え", Some("考えて")));
}

#[tokio::test]
async fn 停止すると途中まで保存して停止扱いになる() {
    let (url, _) = spawn(|_, _| Reply::Hang(vec![token_line("途中まで").into_bytes()])).await;
    let s = store();
    let id = {
        let g = s.lock().unwrap();
        let c = g.create_conversation("m", None).unwrap();
        chat::prepare_send(&g, &c.id, "q", None).unwrap().message_id
    };
    let cancel = CancellationToken::new();
    let c2 = cancel.clone();
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(200)).await;
        c2.cancel();
    });
    let events = tokio::time::timeout(
        Duration::from_secs(5),
        run_generate(&s, engine(&url, EngineKind::Ollama), &id, &cancel),
    )
    .await
    .expect("停止で待ちが解ける");
    assert!(matches!(events.last(), Some(ChatEvent::Done { stopped: true, .. })));
    let m = s.lock().unwrap().message(&id).unwrap();
    assert_eq!(m.content, "途中まで");
    assert!(m.stopped);
    assert_eq!(m.completion_tokens, Some(1), "停止時は断片の数で見積もる");
}

#[tokio::test]
async fn 切断されたら途中までを残して知らせる() {
    let (url, _) = spawn(|_, _| Reply::Chunks(vec![token_line("途中").into_bytes()])).await;
    let s = store();
    let id = {
        let g = s.lock().unwrap();
        let c = g.create_conversation("m", None).unwrap();
        chat::prepare_send(&g, &c.id, "q", None).unwrap().message_id
    };
    let events = run_generate(&s, engine(&url, EngineKind::Ollama), &id, &CancellationToken::new()).await;
    assert!(matches!(events.last(), Some(ChatEvent::Error { message }) if message.contains("切れました")));
    let m = s.lock().unwrap().message(&id).unwrap();
    assert_eq!(m.content, "途中");
    assert!(m.stopped, "stopped=1（SPEC §11）");
}

#[tokio::test]
async fn ロード失敗は入れ物を消して対処を案内する() {
    let (url, _) = spawn(|_, _| Reply::Status(500, json!({"error": "model requires more system memory"}).to_string())).await;
    let s = store();
    let (conv, start) = {
        let g = s.lock().unwrap();
        let c = g.create_conversation("m", None).unwrap();
        let st = chat::prepare_send(&g, &c.id, "q", None).unwrap();
        (c, st)
    };
    let events = run_generate(&s, engine(&url, EngineKind::Ollama), &start.message_id, &CancellationToken::new()).await;
    assert!(matches!(events.last(), Some(ChatEvent::Error { message }) if message.contains("more system memory") && message.contains("num_ctx")));
    let g = s.lock().unwrap();
    assert!(g.message(&start.message_id).is_err());
    assert_eq!(g.conversation(&conv.id).unwrap().active_leaf_id, Some(start.user_message_id.clone()));

    // 発言からやり直せる
    let again = chat::prepare_regenerate(&g, &start.user_message_id).unwrap();
    assert_eq!(g.message(&again).unwrap().parent_id, Some(start.user_message_id));
}

#[tokio::test]
async fn エンジンが止まっていれば分かる() {
    let e = engine("http://127.0.0.1:1", EngineKind::Ollama);
    let err = e.health().await.unwrap_err();
    assert!(err.to_string().contains("接続できません"), "{err}");
}

#[tokio::test]
async fn 外部の宛先はエンジンに指定できない() {
    let cfg = Settings { engine_url: "http://192.168.0.5:11434".into(), ..Default::default() };
    assert!(make_engine(&cfg).is_err());
}

#[tokio::test]
async fn 自動タイトルは最初の応答のあとだけ付く() {
    let (url, seen) = spawn(|_, _| Reply::Chunks(vec![token_line("「猫の飼い方」").into_bytes(), done_line().into_bytes()])).await;
    let s = store();
    let conv = {
        let g = s.lock().unwrap();
        let c = g.create_conversation("m", None).unwrap();
        let st = chat::prepare_send(&g, &c.id, "猫の飼い方は", None).unwrap();
        g.finish_message(&st.message_id, "こうします", "", &Default::default(), false).unwrap();
        c
    };
    let e = engine(&url, EngineKind::Ollama);
    assert!(chat::auto_title(&s, e.clone(), &conv.id, None).await.unwrap());
    assert_eq!(s.lock().unwrap().conversation(&conv.id).unwrap().title, "猫の飼い方");
    assert_eq!(seen.lock().unwrap()[0]["think"], false, "タイトルに思考を使わない");

    // 2 回目は付け直さない
    assert!(!chat::auto_title(&s, e, &conv.id, None).await.unwrap());
}

#[tokio::test]
async fn タイトル生成に失敗したら発言の先頭を使う() {
    let (url, _) = spawn(|_, _| Reply::Status(500, "{}".into())).await;
    let s = store();
    let conv = {
        let g = s.lock().unwrap();
        let c = g.create_conversation("m", None).unwrap();
        let st = chat::prepare_send(&g, &c.id, "短い質問", None).unwrap();
        g.finish_message(&st.message_id, "a", "", &Default::default(), false).unwrap();
        c
    };
    assert!(chat::auto_title(&s, engine(&url, EngineKind::Ollama), &conv.id, None).await.unwrap());
    assert_eq!(s.lock().unwrap().conversation(&conv.id).unwrap().title, "短い質問");
}

#[tokio::test]
async fn 利用者が付けたタイトルは上書きしない() {
    let (url, seen) = spawn(|_, _| Reply::Chunks(vec![done_line().into_bytes()])).await;
    let s = store();
    let conv = {
        let mut g = s.lock().unwrap();
        let c = g.create_conversation("m", None).unwrap();
        let st = chat::prepare_send(&g, &c.id, "q", None).unwrap();
        g.finish_message(&st.message_id, "a", "", &Default::default(), false).unwrap();
        g.update_conversation(&c.id, &ConvPatch { title: Some("自分の題".into()), ..Default::default() }).unwrap();
        c
    };
    assert!(!chat::auto_title(&s, engine(&url, EngineKind::Ollama), &conv.id, None).await.unwrap());
    assert!(seen.lock().unwrap().is_empty(), "LLM を呼ばない");
}

#[tokio::test]
async fn ollamaのモデル管理() {
    let (url, seen) = spawn(|line, _| {
        if line.starts_with("GET /api/version") {
            Reply::Json(json!({"version": "0.40.15"}))
        } else if line.starts_with("GET /api/tags") {
            Reply::Json(json!({"models": [{"name": "qwen3.5:9b", "size": 6550825550u64, "capabilities": ["thinking"],
                "details": {"family": "qwen35", "parameter_size": "9.0B", "quantization_level": "Q4_K_M", "context_length": 262144}}]}))
        } else if line.starts_with("GET /api/ps") {
            Reply::Json(json!({"models": [{"name": "qwen3.5:9b", "size": 6147423600u64, "size_vram": 6147423600u64, "context_length": 16384, "expires_at": "2026-11-09T20:52:23+09:00"}]}))
        } else if line.starts_with("POST /api/show") {
            Reply::Json(json!({"model_info": {"general.architecture": "qwen35", "qwen35.block_count": 32, "qwen35.context_length": 262144,
                "qwen35.attention.head_count_kv": 4, "qwen35.attention.key_length": 256}}))
        } else if line.starts_with("POST /api/pull") {
            Reply::Chunks(vec![
                format!("{}\n{}\n", json!({"status": "pulling manifest"}), json!({"status": "pulling abc", "total": 100, "completed": 50})).into_bytes(),
                format!("{}\n", json!({"status": "success"})).into_bytes(),
            ])
        } else if line.starts_with("DELETE /api/delete") {
            Reply::Json(json!({}))
        } else {
            Reply::Status(404, json!({"error": "not found"}).to_string())
        }
    })
    .await;
    let e = engine(&url, EngineKind::Ollama);
    assert_eq!(e.health().await.unwrap().version.as_deref(), Some("0.40.15"));

    let models = e.list_models().await.unwrap();
    assert_eq!(models[0].quantization.as_deref(), Some("Q4_K_M"));
    assert_eq!(models[0].parameter_size.as_deref(), Some("9.0B"));
    assert_eq!(models[0].capabilities, vec!["thinking"]);

    assert_eq!(e.loaded().await.unwrap()[0].size_vram, 6147423600);

    let d = e.show("qwen3.5:9b").await.unwrap();
    assert_eq!(d.context_length, Some(262144));
    assert_eq!(d.kv_meta.unwrap().n_kv_heads, 4);

    let mut progress = Vec::new();
    e.pull("hf.co/u/r:Q4_K_M", &mut |p| progress.push(p), &CancellationToken::new()).await.unwrap();
    assert_eq!(progress.len(), 3);
    assert_eq!((progress[1].total, progress[1].completed), (Some(100), Some(50)));
    assert_eq!(progress[2].status, "success");

    e.delete("old").await.unwrap();
    let sent = seen.lock().unwrap();
    assert!(sent.iter().any(|v| v["model"] == "hf.co/u/r:Q4_K_M"));
    assert!(sent.iter().any(|v| v["model"] == "old"));
}

#[tokio::test]
async fn 取得の途中のエラーを伝える() {
    let (url, _) = spawn(|_, _| Reply::Chunks(vec![format!("{}\n", json!({"error": "file does not exist"})).into_bytes()])).await;
    let e = engine(&url, EngineKind::Ollama);
    let err = e.pull("x", &mut |_| {}, &CancellationToken::new()).await.unwrap_err();
    assert!(err.to_string().contains("file does not exist"));
}

#[tokio::test]
async fn llamacppでも同じように動く() {
    let (url, seen) = spawn(|line, _| {
        if line.starts_with("GET /v1/models") {
            Reply::Json(json!({"data": [{"id": "local.gguf"}]}))
        } else {
            let sse = |v: Value| format!("data: {v}\n\n").into_bytes();
            Reply::Chunks(vec![
                sse(json!({"choices": [{"delta": {"content": "こん"}}]})),
                sse(json!({"choices": [{"delta": {"content": "にちは"}}]})),
                sse(json!({"choices": [], "usage": {"prompt_tokens": 4, "completion_tokens": 2}, "timings": {"predicted_per_second": 33.5}})),
                b"data: [DONE]\n\n".to_vec(),
            ])
        }
    })
    .await;
    let e = engine(&url, EngineKind::Llamacpp);
    assert_eq!(e.health().await.unwrap().kind, EngineKind::Llamacpp);
    assert_eq!(e.list_models().await.unwrap()[0].name, "local.gguf");
    assert!(e.delete("x").await.is_err(), "Ollama 固有の操作は使えない");

    let s = store();
    let id = {
        let g = s.lock().unwrap();
        let c = g.create_conversation("local.gguf", Some("default")).unwrap();
        chat::prepare_send(&g, &c.id, "q", None).unwrap().message_id
    };
    let events = run_generate(&s, e, &id, &CancellationToken::new()).await;
    assert!(matches!(events.last(), Some(ChatEvent::Done { stopped: false, .. })));
    let m = s.lock().unwrap().message(&id).unwrap();
    assert_eq!(m.content, "こんにちは");
    assert_eq!((m.prompt_tokens, m.completion_tokens, m.tokens_per_sec), (Some(4), Some(2), Some(33.5)));
    assert_eq!(seen.lock().unwrap()[0]["temperature"], 0.7);
}

#[tokio::test]
async fn ベンチマークを最後まで実行して採点する() {
    let (url, seen) = spawn(|_, body| {
        let q = body["messages"][0]["content"].as_str().unwrap_or("");
        let a = if q.contains("足す") { "<think>考える</think>答えは２です" } else { "分かりません" };
        Reply::Chunks(vec![token_line(a).into_bytes(), done_line().into_bytes()])
    })
    .await;
    let s = store();
    let suite = bench::Suite {
        id: "t".into(),
        name: "t".into(),
        questions: vec![
            bench::Question { id: "a".into(), category: "計算".into(), prompt: "1足す1は".into(), answers: vec!["2".into()], rubric: None },
            bench::Question { id: "b".into(), category: "事実".into(), prompt: "首都は".into(), answers: vec!["東京".into()], rubric: None },
            bench::Question { id: "c".into(), category: "要約".into(), prompt: "要約して".into(), answers: vec![], rubric: Some("目安".into()) },
        ],
    };
    let mut events = Vec::new();
    let run_id = bench::run(&s, engine(&url, EngineKind::Ollama), &suite, "m", None, &mut |e| events.push(e), &CancellationToken::new())
        .await
        .unwrap();
    assert!(events.iter().any(|e| matches!(e, bench::BenchEvent::Progress { index: 2, total: 3, .. })));
    assert!(matches!(events.last(), Some(bench::BenchEvent::Done { cancelled: false, .. })));

    let d = s.lock().unwrap().bench_run_detail(&run_id).unwrap();
    assert_eq!(d.results.len(), 3);
    assert_eq!(d.results[0].answer, "答えは２です", "思考は採点に入れない");
    assert_eq!(d.results[0].auto_score, Some(1.0));
    assert_eq!(d.results[1].auto_score, Some(0.0));
    assert_eq!(d.results[2].auto_score, None);
    assert_eq!(d.run.score, Some(50.0));
    assert_eq!(d.run.avg_tps, Some(3.0));
    let sent = seen.lock().unwrap();
    assert_eq!(sent[0]["options"]["temperature"], 0.0);
    assert_eq!(sent[0]["options"]["seed"], 42);
    assert_eq!(sent[0]["think"], false, "思考が暴走すると答えが出ない");
}

#[tokio::test]
async fn ベンチマークは止められる() {
    let (url, _) = spawn(|_, _| Reply::Hang(vec![token_line("途中").into_bytes()])).await;
    let s = store();
    let suite = bench::load_suites(None).unwrap().remove(0);
    let cancel = CancellationToken::new();
    let c2 = cancel.clone();
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(200)).await;
        c2.cancel();
    });
    let mut events = Vec::new();
    let run_id = bench::run(&s, engine(&url, EngineKind::Ollama), &suite, "m", None, &mut |e| events.push(e), &cancel).await.unwrap();
    assert!(matches!(events.last(), Some(bench::BenchEvent::Done { cancelled: true, .. })));
    assert!(s.lock().unwrap().bench_results(&run_id).unwrap().is_empty());
}

fn reply_text(text: &str) -> Reply {
    Reply::Chunks(vec![token_line(text).into_bytes(), done_line().into_bytes()])
}

fn image_attachment() -> deneb_core::db::NewAttachment {
    deneb_core::db::NewAttachment {
        kind: "image".into(),
        name: "写真.jpg".into(),
        mime: "image/jpeg".into(),
        data: "/9j/4AAQSkZJRg==".into(),
        thumb: Some("data:image/jpeg;base64,/9j/".into()),
        size: 2048,
    }
}

fn file_attachment() -> deneb_core::db::NewAttachment {
    deneb_core::db::NewAttachment {
        kind: "file".into(),
        name: "議事録.md".into(),
        mime: "text/markdown".into(),
        data: "# 議事録\n- 次回は金曜".into(),
        thumb: None,
        size: 40,
    }
}

#[tokio::test]
async fn 画像とファイルを添えて送る() {
    let (url, seen) = spawn(|_, _| reply_text("写っているのは山です")).await;
    let s = store();
    let id = {
        let g = s.lock().unwrap();
        let c = g.create_conversation("vision", None).unwrap();
        chat::prepare_send_with(&g, &c.id, "これは何？", None, &[image_attachment(), file_attachment()], None).unwrap().message_id
    };
    let events = run_generate(&s, engine(&url, EngineKind::Ollama), &id, &CancellationToken::new()).await;
    assert!(matches!(events.last(), Some(ChatEvent::Done { stopped: false, .. })));
    let sent = seen.lock().unwrap()[0].clone();
    let user = &sent["messages"][0];
    assert_eq!(user["images"], json!(["/9j/4AAQSkZJRg=="]), "Ollama には images で渡す");
    assert_eq!(user["content"], "<file name=\"議事録.md\">\n# 議事録\n- 次回は金曜\n</file>\n\nこれは何？");

    // 同じ会話を llama.cpp に送ると、OpenAI 互換の形になる
    let (url2, seen2) = spawn(|_, _| {
        Reply::Chunks(vec![
            format!("data: {}\n\n", json!({"choices": [{"delta": {"content": "山"}}]})).into_bytes(),
            b"data: [DONE]\n\n".to_vec(),
        ])
    })
    .await;
    let again = chat::prepare_regenerate(&s.lock().unwrap(), &id).unwrap();
    run_generate(&s, engine(&url2, EngineKind::Llamacpp), &again, &CancellationToken::new()).await;
    let content = seen2.lock().unwrap()[0]["messages"][0]["content"].clone();
    assert_eq!(content[0]["image_url"]["url"], "data:image/jpeg;base64,/9j/4AAQSkZJRg==");
    assert!(content[1]["text"].as_str().unwrap().ends_with("これは何？"));
}

#[tokio::test]
async fn メモリをシステムプロンプトに入れる_オフや比較では入れない() {
    let (url, seen) = spawn(|_, _| reply_text("はい")).await;
    let s = store();
    let (normal, off, compare) = {
        let g = s.lock().unwrap();
        g.add_memory("ユーザーは猫を飼っている").unwrap();
        let c = g.create_conversation("m", None).unwrap();
        let normal = chat::prepare_send(&g, &c.id, "おすすめのおもちゃは？", None).unwrap().message_id;
        let c2 = g.create_conversation_with("m", None, &deneb_core::db::ConvOptions { use_memory: false, temporary: false, ..Default::default() }).unwrap();
        let off = chat::prepare_send(&g, &c2.id, "おすすめのおもちゃは？", None).unwrap().message_id;
        let cmp = g.start_compare("比べて", "m", "m2", None).unwrap();
        (normal, off, cmp.left_message_id)
    };
    let e = engine(&url, EngineKind::Ollama);
    for id in [&normal, &off, &compare] {
        run_generate(&s, e.clone(), id, &CancellationToken::new()).await;
    }
    {
        let sent = seen.lock().unwrap();
        let system = sent[0]["messages"][0].clone();
        assert_eq!(system["role"], "system");
        let text = system["content"].as_str().unwrap();
        assert!(text.contains(chat::MEMORY_GUIDE) && text.ends_with("- ユーザーは猫を飼っている"), "{text}");
        assert_eq!(sent[1]["messages"][0]["role"], "user", "会話でオフならメモリを入れない");
        assert_eq!(sent[2]["messages"][0]["role"], "user", "比較では入れない");
    }

    // 全体でオフにすると、どの会話にも入れない
    {
        let g = s.lock().unwrap();
        let mut cfg = g.settings().unwrap();
        cfg.memory_enabled = false;
        g.save_settings(&cfg).unwrap();
    }
    let again = chat::prepare_regenerate(&s.lock().unwrap(), &normal).unwrap();
    run_generate(&s, e, &again, &CancellationToken::new()).await;
    assert_eq!(seen.lock().unwrap()[3]["messages"][0]["role"], "user");
}

#[tokio::test]
async fn 発言から自動で覚える() {
    let (url, seen) = spawn(|_, _| reply_text("- ユーザーは札幌に住んでいる\n- ユーザーは猫を飼っている。\n補足はありません")).await;
    let s = store();
    let (conv, start) = {
        let g = s.lock().unwrap();
        g.add_memory("ユーザーは猫を飼っている").unwrap();
        let c = g.create_conversation("m", Some("default")).unwrap();
        let st = chat::prepare_send(&g, &c.id, "札幌で猫と暮らしています。冬のおすすめは？", None).unwrap();
        g.finish_message(&st.message_id, "雪まつりです", "", &Default::default(), false).unwrap();
        (c, st)
    };
    let e = engine(&url, EngineKind::Ollama);
    let added = chat::extract_memories(&s, e.clone(), &start.user_message_id, None).await.unwrap();
    assert_eq!(added.iter().map(|m| m.content.as_str()).collect::<Vec<_>>(), ["ユーザーは札幌に住んでいる"], "覚えていることは重ねない");
    assert_eq!(added[0].conversation_id.as_deref(), Some(conv.id.as_str()));
    {
        let sent = seen.lock().unwrap();
        assert_eq!(sent[0]["think"], false);
        assert_eq!(sent[0]["messages"][0]["content"], chat::MEMORY_EXTRACT_PROMPT);
        let user = sent[0]["messages"][1]["content"].as_str().unwrap();
        assert!(user.contains("- ユーザーは猫を飼っている") && user.contains("札幌で猫と暮らしています"), "{user}");
    }
    let detail = s.lock().unwrap().conversation_detail(&conv.id).unwrap();
    assert_eq!(detail.memories.len(), 1);
    assert_eq!(detail.memories[0].message_id, start.user_message_id);

    // 短い発言は飛ばす。自動で覚えるのをオフにすると、LLM を呼ばない
    let short = {
        let g = s.lock().unwrap();
        chat::prepare_send(&g, &conv.id, "ありがとう", Some(&start.message_id)).unwrap()
    };
    assert!(chat::extract_memories(&s, e.clone(), &short.user_message_id, None).await.unwrap().is_empty());
    {
        let g = s.lock().unwrap();
        let mut cfg = g.settings().unwrap();
        cfg.memory_auto = false;
        g.save_settings(&cfg).unwrap();
    }
    let long = {
        let g = s.lock().unwrap();
        chat::prepare_send(&g, &conv.id, "週末は登山に行くことが多いです", Some(&short.message_id)).unwrap()
    };
    assert!(chat::extract_memories(&s, e, &long.user_message_id, None).await.unwrap().is_empty());
    assert_eq!(seen.lock().unwrap().len(), 1, "2 回目以降は呼ばない");
}

#[tokio::test]
async fn 長い会話を要約して新しい会話で続ける() {
    let (url, seen) = spawn(|_, body| {
        if body["messages"][0]["content"] == chat::HANDOFF_PROMPT {
            reply_text("## 目的\n- 札幌旅行の計画")
        } else {
            reply_text("続きです")
        }
    })
    .await;
    let s = store();
    let old = {
        let mut g = s.lock().unwrap();
        let c = g.create_conversation("m", Some("default")).unwrap();
        g.update_conversation(&c.id, &ConvPatch { title: Some("旅行".into()), tags: Some(vec!["旅".into()]), ..Default::default() })
            .unwrap();
        let st = chat::prepare_send_with(&g, &c.id, "冬の札幌に行きたい", None, &[file_attachment()], None).unwrap();
        g.finish_message(&st.message_id, "<think>考え</think>雪まつりがあります", "", &Default::default(), false).unwrap();
        g.conversation(&c.id).unwrap()
    };
    let e = engine(&url, EngineKind::Ollama);
    let mut events = Vec::new();
    let next = chat::handoff(&s, e.clone(), &old.id, None, &mut |ev| events.push(ev), &CancellationToken::new())
        .await
        .unwrap()
        .expect("止めていない");
    assert_eq!(next.title, "旅行（続き）");
    assert_eq!(next.tags, vec!["旅"]);
    assert_eq!(next.continued_from.as_deref(), Some(old.id.as_str()));
    assert_eq!(next.handoff_summary.as_deref(), Some("## 目的\n- 札幌旅行の計画"));
    assert_eq!(events[0], chat::HandoffEvent::Progress { step: 1, total: 1 });
    assert!(events.iter().any(|e| matches!(e, chat::HandoffEvent::Token { .. })));
    {
        let sent = seen.lock().unwrap();
        let user = sent[0]["messages"][1]["content"].as_str().unwrap();
        assert!(user.contains("ユーザー: （添付: 議事録.md）冬の札幌に行きたい"), "{user}");
        assert!(user.contains("アシスタント: 雪まつりがあります") && !user.contains("考え"), "思考は入れない: {user}");
        assert_eq!(sent[0]["think"], false);
    }

    // 前後の会話へのリンク
    let first = {
        let g = s.lock().unwrap();
        assert_eq!(g.conversation_detail(&old.id).unwrap().continued_by.map(|l| l.id), Some(next.id.clone()));
        assert_eq!(g.conversation_detail(&next.id).unwrap().continued_from.map(|l| l.title), Some("旅行".into()));
        chat::prepare_send(&g, &next.id, "では日程を決めましょう", None).unwrap()
    };

    // 新しい会話では、生成のたびに要約をシステムプロンプトに入れる
    run_generate(&s, e, &first.message_id, &CancellationToken::new()).await;
    let sent = seen.lock().unwrap();
    let system = sent[1]["messages"][0]["content"].as_str().unwrap();
    assert!(system.contains(chat::HANDOFF_GUIDE) && system.contains("札幌旅行の計画"), "{system}");
}

#[tokio::test]
async fn コンテキストに収まらない会話は分けて要約する() {
    let (url, seen) = spawn(|_, body| {
        let user = body["messages"][1]["content"].as_str().unwrap_or("");
        reply_text(if user.contains("これまでの要約") { "最後の要約" } else { "途中の要約" })
    })
    .await;
    let s = store();
    let conv = {
        let g = s.lock().unwrap();
        let p = g
            .save_preset(
                None,
                &deneb_core::db::PresetInput {
                    name: "短い".into(),
                    system_prompt: String::new(),
                    params: deneb_core::engine::GenParams { num_ctx: Some(3600), ..Default::default() },
                    default_for_model: None,
                },
            )
            .unwrap();
        let c = g.create_conversation("m", Some(&p.id)).unwrap();
        let mut parent: Option<String> = None;
        for i in 0..3 {
            let st = chat::prepare_send(&g, &c.id, &format!("{i}{}", "長".repeat(600)), parent.as_deref()).unwrap();
            g.finish_message(&st.message_id, &"答".repeat(300), "", &Default::default(), false).unwrap();
            parent = Some(st.message_id);
        }
        c
    };
    let mut events = Vec::new();
    let next = chat::handoff(&s, engine(&url, EngineKind::Ollama), &conv.id, None, &mut |ev| events.push(ev), &CancellationToken::new())
        .await
        .unwrap()
        .unwrap();
    let steps: Vec<_> = events
        .iter()
        .filter_map(|e| if let chat::HandoffEvent::Progress { step, total } = e { Some((*step, *total)) } else { None })
        .collect();
    assert!(steps.len() >= 2, "{steps:?}");
    assert_eq!(next.handoff_summary.as_deref(), Some("最後の要約"));
    let sent = seen.lock().unwrap();
    assert_eq!(sent.len(), steps.len());
    let second = sent[1]["messages"][1]["content"].as_str().unwrap();
    assert!(second.starts_with("これまでの要約:\n途中の要約"), "{second}");
    assert_eq!(sent[0]["options"]["num_ctx"], 3600, "本文と同じ長さで読む");
}

#[tokio::test]
async fn 引き継ぎは止められ_応答のない会話では始めない() {
    let (url, _) = spawn(|_, _| Reply::Hang(vec![token_line("要約の途中").into_bytes()])).await;
    let s = store();
    let (empty, conv) = {
        let g = s.lock().unwrap();
        let empty = g.create_conversation("m", None).unwrap();
        chat::prepare_send(&g, &empty.id, "まだ応答がない", None).unwrap();
        let c = g.create_conversation("m", None).unwrap();
        let st = chat::prepare_send(&g, &c.id, "q", None).unwrap();
        g.finish_message(&st.message_id, "a", "", &Default::default(), false).unwrap();
        (empty, c)
    };
    let e = engine(&url, EngineKind::Ollama);
    assert!(chat::handoff(&s, e.clone(), &empty.id, None, &mut |_| {}, &CancellationToken::new()).await.is_err());

    let cancel = CancellationToken::new();
    let c2 = cancel.clone();
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(200)).await;
        c2.cancel();
    });
    let r = tokio::time::timeout(Duration::from_secs(5), chat::handoff(&s, e, &conv.id, None, &mut |_| {}, &cancel)).await.unwrap();
    assert!(r.unwrap().is_none(), "止めたら新しい会話を作らない");
    assert_eq!(s.lock().unwrap().list_conversations(&Default::default()).unwrap().len(), 2);
}
