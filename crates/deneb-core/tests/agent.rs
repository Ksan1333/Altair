//! エージェントモードを、偽の Ollama サーバーで通しで確かめる（道具の呼び出し → 実行 → 最終応答）。

use std::{
    future::Future,
    path::PathBuf,
    pin::Pin,
    sync::{Arc, Mutex},
    time::Duration,
};

use deneb_core::{
    agent::{self, Approver, FixedApprover, MAX_ROUNDS},
    chat::{self, SharedStore},
    db::{ConvOptions, ConvPatch, Store},
    engine::{ChatEvent, LlmEngine, make_engine},
    settings::{EngineKind, Settings},
};
use serde_json::{Value, json};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::{TcpListener, TcpStream},
};
use tokio_util::sync::CancellationToken;

async fn read_request(stream: &mut TcpStream) -> String {
    let mut buf = vec![0u8; 1 << 20];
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
            if len - (end + 4) >= cl || n == 0 {
                return text[end + 4..].to_string();
            }
        } else if n == 0 {
            return String::new();
        }
    }
}

/// `route` が要求（JSON）ごとに、送る行の並びを決める。受け取った要求を記録して返す
async fn spawn(route: impl Fn(&Value) -> Vec<Value> + Send + Sync + 'static) -> (String, Arc<Mutex<Vec<Value>>>) {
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
                let body = read_request(&mut stream).await;
                let v: Value = serde_json::from_str(&body).unwrap_or(Value::Null);
                seen.lock().unwrap().push(v.clone());
                let _ = stream.write_all(b"HTTP/1.1 200 OK\r\nConnection: close\r\n\r\n").await;
                for line in route(&v) {
                    let _ = stream.write_all(format!("{line}\n").as_bytes()).await;
                    let _ = stream.flush().await;
                }
            });
        }
    });
    (format!("http://{addr}"), seen)
}

fn text(t: &str) -> Value {
    json!({"message": {"role": "assistant", "content": t}, "done": false})
}

fn call(name: &str, args: Value) -> Value {
    json!({"message": {"role": "assistant", "content": "", "tool_calls": [{"function": {"name": name, "arguments": args}}]}, "done": false})
}

fn done() -> Value {
    json!({"message": {"role": "assistant", "content": ""}, "done": true, "prompt_eval_count": 50, "eval_count": 5, "eval_duration": 1_000_000_000u64})
}

/// 要求の中の tool の発言の数（何回目のやり取りか）
fn tool_results(req: &Value) -> usize {
    req["messages"].as_array().map(|a| a.iter().filter(|m| m["role"] == "tool").count()).unwrap_or(0)
}

fn engine(url: &str) -> Arc<dyn LlmEngine> {
    make_engine(&Settings { engine_url: url.into(), engine_kind: EngineKind::Ollama, ..Default::default() }).unwrap()
}

fn workspace(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("deneb-agent-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// エージェントの会話を作って 1 回送る。（ストア, 応答の ID）
fn setup(dir: &std::path::Path, auto: bool, prompt: &str) -> (SharedStore, String, String) {
    let s: SharedStore = Arc::new(Mutex::new(Store::open_in_memory().unwrap()));
    let (conv, id) = {
        let g = s.lock().unwrap();
        let opts = ConvOptions { workspace: Some(dir.display().to_string()), agent_auto: auto, ..Default::default() };
        let c = g.create_conversation_with("m", None, &opts).unwrap();
        let id = chat::prepare_send(&g, &c.id, prompt, None).unwrap().message_id;
        (c.id, id)
    };
    (s, conv, id)
}

async fn run(s: &SharedStore, url: &str, id: &str, approver: &dyn Approver, cancel: &CancellationToken) -> Vec<ChatEvent> {
    let mut events = Vec::new();
    agent::run(s, engine(url), id, None, approver, &mut |e| events.push(e), cancel).await.unwrap();
    events
}

fn steps_of(events: &[ChatEvent]) -> Vec<(String, String)> {
    events
        .iter()
        .filter_map(|e| if let ChatEvent::Step { step } = e { Some((step.tool.clone(), step.status.clone())) } else { None })
        .collect()
}

#[tokio::test]
async fn 道具を使って書き込み_読み直してから答える() {
    let (url, seen) = spawn(|req| match tool_results(req) {
        0 => vec![text("作ります。"), call("write_file", json!({"path": "hello.txt", "content": "やあ\n"})), done()],
        1 => vec![call("read_file", json!({"path": "hello.txt"})), done()],
        _ => vec![text("hello.txt を作りました。"), done()],
    })
    .await;
    let dir = workspace("basic");
    let (s, _, id) = setup(&dir, false, "hello.txt を作って");
    let events = run(&s, &url, &id, &FixedApprover(true), &CancellationToken::new()).await;

    assert_eq!(std::fs::read_to_string(dir.join("hello.txt")).unwrap(), "やあ\n");
    assert_eq!(
        steps_of(&events),
        [
            ("write_file".into(), "pending".into()),
            ("write_file".into(), "running".into()),
            ("write_file".into(), "done".into()),
            ("read_file".into(), "running".into()),
            ("read_file".into(), "done".into()),
        ],
        "書き込みは許可を求め、読み取りは求めない"
    );
    assert!(matches!(events.last(), Some(ChatEvent::Done { stopped: false, .. })));

    let g = s.lock().unwrap();
    let m = g.message(&id).unwrap();
    assert_eq!(m.content, "hello.txt を作りました。", "本文は最後の回の文だけ");
    let steps = g.steps_of_message(&id).unwrap();
    assert_eq!(steps.len(), 2);
    assert_eq!((steps[0].round, steps[0].preface.as_str(), steps[0].status.as_str()), (0, "作ります。", "done"));
    assert!(steps[0].preview.as_deref().unwrap().contains("+ やあ"), "許可を求めたときの差分を残す");
    assert!(steps[1].result.contains("    1\tやあ"));
    assert_eq!(g.conversation_detail(&m.conversation_id).unwrap().messages.last().unwrap().steps.len(), 2, "画面にも渡る");

    let reqs = seen.lock().unwrap().clone();
    assert_eq!(reqs.len(), 3);
    assert_eq!(reqs[0]["tools"].as_array().unwrap().len(), 6);
    assert_eq!(reqs[0]["options"]["num_ctx"], agent::AGENT_NUM_CTX);
    assert!(reqs[0]["messages"][0]["content"].as_str().unwrap().contains("コーディングエージェント"));
    let msgs = reqs[1]["messages"].as_array().unwrap();
    let n = msgs.len();
    assert_eq!(msgs[n - 2]["role"], "assistant");
    assert_eq!(msgs[n - 2]["content"], "作ります。");
    assert_eq!(msgs[n - 2]["tool_calls"][0]["function"]["name"], "write_file");
    assert_eq!(msgs[n - 1]["role"], "tool");
    assert_eq!(msgs[n - 1]["tool_name"], "write_file");
    assert!(msgs[n - 1]["content"].as_str().unwrap().contains("作りました"));
}

#[tokio::test]
async fn 次の発言では前の道具の記録も送る() {
    let (url, seen) = spawn(|req| {
        let users = req["messages"].as_array().unwrap().iter().filter(|m| m["role"] == "user").count();
        match (users, tool_results(req)) {
            (1, 0) => vec![call("list_dir", json!({})), done()],
            _ => vec![text("はい"), done()],
        }
    })
    .await;
    let dir = workspace("history");
    let (s, conv, id) = setup(&dir, false, "一覧");
    run(&s, &url, &id, &FixedApprover(true), &CancellationToken::new()).await;
    let id2 = {
        let g = s.lock().unwrap();
        chat::prepare_send(&g, &conv, "続き", Some(&id)).unwrap().message_id
    };
    run(&s, &url, &id2, &FixedApprover(true), &CancellationToken::new()).await;
    let last = seen.lock().unwrap().last().unwrap().clone();
    let roles: Vec<&str> = last["messages"].as_array().unwrap().iter().map(|m| m["role"].as_str().unwrap()).collect();
    assert_eq!(roles, ["system", "user", "assistant", "tool", "assistant", "user"]);
}

#[tokio::test]
async fn 拒否したら書かずに_拒否をモデルへ伝える() {
    let (url, seen) = spawn(|req| match tool_results(req) {
        0 => vec![call("write_file", json!({"path": "x.txt", "content": "x"})), done()],
        _ => vec![text("やめました"), done()],
    })
    .await;
    let dir = workspace("deny");
    let (s, _, id) = setup(&dir, false, "x");
    let events = run(&s, &url, &id, &FixedApprover(false), &CancellationToken::new()).await;
    assert!(!dir.join("x.txt").exists());
    assert_eq!(steps_of(&events).last().unwrap().1, "denied");
    let reqs = seen.lock().unwrap().clone();
    let last = reqs[1]["messages"].as_array().unwrap().last().unwrap().clone();
    assert!(last["content"].as_str().unwrap().contains("拒否"));
    assert_eq!(s.lock().unwrap().message(&id).unwrap().content, "やめました");
}

#[tokio::test]
async fn すべて自動なら許可を求めない_途中で切り替えもできる() {
    let (url, _) = spawn(|req| match tool_results(req) {
        0 => vec![call("write_file", json!({"path": "a.txt", "content": "a"})), done()],
        _ => vec![text("ok"), done()],
    })
    .await;
    let dir = workspace("auto");
    let (s, conv, id) = setup(&dir, true, "a");
    // 拒否する Approver でも、聞かずに動く
    let events = run(&s, &url, &id, &FixedApprover(false), &CancellationToken::new()).await;
    assert!(dir.join("a.txt").exists());
    assert!(!steps_of(&events).iter().any(|(_, st)| st == "pending"));

    s.lock().unwrap().update_conversation(&conv, &ConvPatch { agent_auto: Some(false), ..Default::default() }).unwrap();
    std::fs::remove_file(dir.join("a.txt")).unwrap();
    let id2 = chat::prepare_regenerate(&s.lock().unwrap(), &id).unwrap();
    run(&s, &url, &id2, &FixedApprover(false), &CancellationToken::new()).await;
    assert!(!dir.join("a.txt").exists(), "毎回聞くに戻したら拒否が効く");
}

#[tokio::test]
async fn 作業フォルダの外は許可を求める前にエラーにする() {
    let (url, _) = spawn(|req| match tool_results(req) {
        0 => vec![call("write_file", json!({"path": "../escape.txt", "content": "x"})), done()],
        _ => vec![text("できませんでした"), done()],
    })
    .await;
    let dir = workspace("escape");
    let (s, _, id) = setup(&dir, false, "x");
    let events = run(&s, &url, &id, &FixedApprover(true), &CancellationToken::new()).await;
    assert_eq!(steps_of(&events), [("write_file".into(), "error".into())]);
    assert!(!dir.parent().unwrap().join("escape.txt").exists());
    let step = &s.lock().unwrap().steps_of_message(&id).unwrap()[0];
    assert!(step.result.contains("作業フォルダの外"), "{}", step.result);
}

/// 答えを返さない（停止のテスト）
struct NeverApprover;

impl Approver for NeverApprover {
    fn ask(&self, _: &str) -> Pin<Box<dyn Future<Output = bool> + Send>> {
        Box::pin(std::future::pending())
    }
}

#[tokio::test]
async fn 許可を待っている間に止められる() {
    let (url, _) = spawn(|_| vec![call("run_command", json!({"command": "echo x"})), done()]).await;
    let dir = workspace("cancel");
    let (s, _, id) = setup(&dir, false, "x");
    let cancel = CancellationToken::new();
    let c2 = cancel.clone();
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(300)).await;
        c2.cancel();
    });
    let events = tokio::time::timeout(Duration::from_secs(5), run(&s, &url, &id, &NeverApprover, &cancel)).await.expect("止まる");
    assert_eq!(steps_of(&events).last().unwrap().1, "cancelled");
    assert!(matches!(events.last(), Some(ChatEvent::Done { stopped: true, .. })));
    let g = s.lock().unwrap();
    assert!(g.message(&id).unwrap().stopped);
    assert_eq!(g.steps_of_message(&id).unwrap()[0].status, "cancelled");
}

#[tokio::test]
async fn 道具を使い続けたら上限で止める() {
    let (url, seen) = spawn(|_| vec![call("list_dir", json!({})), done()]).await;
    let dir = workspace("limit");
    let (s, _, id) = setup(&dir, false, "x");
    let events = run(&s, &url, &id, &FixedApprover(true), &CancellationToken::new()).await;
    assert_eq!(seen.lock().unwrap().len(), MAX_ROUNDS);
    assert!(matches!(events.last(), Some(ChatEvent::Done { stopped: true, .. })));
    let g = s.lock().unwrap();
    assert!(g.message(&id).unwrap().content.contains("上限"));
    assert_eq!(g.steps_of_message(&id).unwrap().len(), MAX_ROUNDS);
}

#[tokio::test]
async fn 作業フォルダがなければ知らせて入れ物を消す() {
    let (url, seen) = spawn(|_| vec![text("x"), done()]).await;
    let dir = workspace("missing");
    let (s, _, id) = setup(&dir, false, "x");
    std::fs::remove_dir_all(&dir).unwrap();
    let events = run(&s, &url, &id, &FixedApprover(true), &CancellationToken::new()).await;
    assert!(matches!(&events[..], [ChatEvent::Error { message }] if message.contains("作業フォルダが見つかりません")));
    assert!(s.lock().unwrap().message(&id).is_err());
    assert!(seen.lock().unwrap().is_empty(), "モデルへは送らない");
}

/// 実物の Ollama で動かす（手動: `cargo test -p deneb-core --test agent -- --ignored --nocapture`）。
/// モデルは環境変数 DENEB_AGENT_MODEL（既定 qwen3:8b）
#[tokio::test]
#[ignore]
async fn 実物のollamaで一巡する() {
    let model = std::env::var("DENEB_AGENT_MODEL").unwrap_or_else(|_| "qwen3:8b".into());
    let dir = workspace("real");
    std::fs::write(dir.join("greet.txt"), "こんにちは\n").unwrap();
    let s: SharedStore = Arc::new(Mutex::new(Store::open_in_memory().unwrap()));
    let id = {
        let g = s.lock().unwrap();
        let opts = ConvOptions { workspace: Some(dir.display().to_string()), agent_auto: true, ..Default::default() };
        let c = g.create_conversation_with(&model, None, &opts).unwrap();
        chat::prepare_send(
            &g,
            &c.id,
            "greet.txt の「こんにちは」を「こんばんは」に直し、new.txt に「追加」と書いたファイルを作って、最後に dir コマンドでファイルの一覧を確かめてください。",
            None,
        )
        .unwrap()
        .message_id
    };
    let events = run(&s, "http://127.0.0.1:11434", &id, &FixedApprover(true), &CancellationToken::new()).await;
    for e in &events {
        if let ChatEvent::Step { step } = e
            && step.status != "running"
        {
            println!("[{}] {} {} -> {}", step.status, step.tool, step.args, step.result.lines().next().unwrap_or(""));
        }
    }
    println!("応答: {}", s.lock().unwrap().message(&id).unwrap().content);
    println!("greet.txt: {:?}", std::fs::read_to_string(dir.join("greet.txt")).ok());
    println!("new.txt: {:?}", std::fs::read_to_string(dir.join("new.txt")).ok());
}
