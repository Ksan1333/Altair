//! 声のやりとりの試験。whisper-server・VOICEVOX・モデルへの中継は、テストの中に立てる偽のサーバーで試す。

use super::audio;
use super::flow::{self, Out, TurnRequest};
use crate::chat::ChatLink;
use crate::db::{Repo, Store};
use crate::server::{AppState, Shared};
use crate::settings::Settings;
use axum::Router;
use axum::extract::{Query, State};
use axum::response::IntoResponse;
use axum::routing::{get, post};
use serde_json::{Value, json};
use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Mutex};
use tokio::sync::mpsc;

#[derive(Default)]
struct Fake {
    /// 聞き取りが返す文（順に）
    heard: Mutex<VecDeque<String>>,
    /// モデルが返す文（順に）
    replies: Mutex<VecDeque<String>>,
    /// 合成を頼まれた文と速さ
    spoken: Mutex<Vec<(String, f64)>>,
    /// モデルに送られた system
    systems: Mutex<Vec<String>>,
}

type F = Arc<Fake>;

async fn inference(State(f): State<F>) -> axum::Json<Value> {
    axum::Json(json!({ "text": f.heard.lock().unwrap().pop_front().unwrap_or_default() }))
}

async fn audio_query(Query(q): Query<HashMap<String, String>>) -> axum::Json<Value> {
    axum::Json(
        json!({ "speedScale": 1.0, "outputSamplingRate": 24000, "text": q.get("text").cloned().unwrap_or_default() }),
    )
}

async fn synthesis(State(f): State<F>, axum::Json(q): axum::Json<Value>) -> impl IntoResponse {
    f.spoken.lock().unwrap().push((
        q["text"].as_str().unwrap_or("").into(),
        q["speedScale"].as_f64().unwrap_or(0.0),
    ));
    (
        [("content-type", "audio/wav")],
        audio::wav_pcm16(&[0; 2400], 24_000),
    )
}

async fn speakers() -> axum::Json<Value> {
    axum::Json(
        json!([{ "name": "ずんだもん", "speaker_uuid": "x", "styles": [{ "id": 3, "name": "ノーマル", "type": "talk" }] }]),
    )
}

async fn completions(
    State(f): State<F>,
    axum::Json(body): axum::Json<Value>,
) -> axum::response::Response {
    // 題名を付ける頼み（流さない）は、返事の数に数えずに題名を返す
    if body["stream"] != true {
        return axum::Json(json!({ "choices": [{ "message": { "content": "「試しの題名」" } }] }))
            .into_response();
    }
    f.systems
        .lock()
        .unwrap()
        .push(body["messages"][0]["content"].as_str().unwrap_or("").into());
    let text = f
        .replies
        .lock()
        .unwrap()
        .pop_front()
        .unwrap_or_else(|| "はい。".into());
    // 3 つに分けて流す
    let chars: Vec<char> = text.chars().collect();
    let n = chars.len().div_ceil(3).max(1);
    let mut out = String::new();
    for part in chars.chunks(n) {
        let s: String = part.iter().collect();
        out.push_str(&format!(
            "data: {}\n\n",
            json!({ "choices": [{ "delta": { "content": s } }] })
        ));
    }
    out.push_str("data: [DONE]\n\n");
    ([("content-type", "text/event-stream")], out).into_response()
}

async fn env() -> (Shared, F) {
    let f: F = Arc::default();
    let app = Router::new()
        .route("/inference", post(inference))
        .route("/audio_query", post(audio_query))
        .route("/synthesis", post(synthesis))
        .route("/speakers", get(speakers))
        .route("/deepseek/chat/completions", post(completions))
        .with_state(f.clone());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    let st = AppState::new(
        Store::open_in_memory().unwrap(),
        Settings::default(),
        None,
        Some("owner".into()),
    );
    st.voice().engines.use_fixed(&url, &url);
    st.set_chat_link(Some(ChatLink {
        base: url,
        token: "t".into(),
    }));
    st.update_settings(|s| s.voice.enabled = true).unwrap();
    (st, f)
}

fn speech_wav() -> Vec<u8> {
    audio::wav_pcm16(&vec![1000i16; 16_000], 16_000)
}

async fn run(st: &Shared, conversation_id: Option<String>) -> Vec<Out> {
    let (tx, mut rx) = mpsc::channel(256);
    flow::turn(
        st,
        TurnRequest {
            conversation_id,
            origin: "pc".into(),
            model: None,
            wav: speech_wav(),
            end_wait_ms: 800,
            heard: None,
            follow: false,
            listen_started_ms: None,
        },
        tx,
    )
    .await;
    let mut out = Vec::new();
    while let Ok(o) = rx.try_recv() {
        out.push(o);
    }
    out
}

fn audios(out: &[Out]) -> Vec<String> {
    out.iter()
        .filter_map(|o| {
            if let Out::Audio { text, .. } = o {
                Some(text.clone())
            } else {
                None
            }
        })
        .collect()
}

fn done(
    out: &[Out],
) -> (
    Option<crate::db::Message>,
    Option<super::intent::Proposal>,
    super::TurnTiming,
) {
    out.iter()
        .find_map(|o| {
            if let Out::Done {
                message,
                proposal,
                timing,
                ..
            } = o
            {
                Some((message.clone(), proposal.clone(), timing.clone()))
            } else {
                None
            }
        })
        .expect("Done が来ない")
}

fn conv_of(out: &[Out]) -> String {
    out.iter()
        .find_map(|o| {
            if let Out::Heard {
                conversation: Some(c),
                ..
            } = o
            {
                Some(c.id.clone())
            } else {
                None
            }
        })
        .unwrap()
}

#[tokio::test]
async fn 聞き取って返事を作り_区切りごとに読み上げて会話に残す() {
    let (st, f) = env().await;
    st.update_settings(|s| s.voice.speed = 1.2).unwrap();
    f.heard.lock().unwrap().push_back("今日の作業は？".into());
    f.replies
        .lock()
        .unwrap()
        .push_back("分かりました、今日の作業は三件です。テストは通っています。".into());
    let out = run(&st, None).await;
    assert!(
        matches!(&out[0], Out::Heard { text, conversation: Some(c), .. } if text == "今日の作業は？" && c.origin == "voice")
    );
    assert_eq!(
        audios(&out),
        vec![
            "分かりました、",
            "今日の作業は三件です。",
            "テストは通っています。"
        ]
    );
    let shown: String = out
        .iter()
        .filter_map(|o| {
            if let Out::Delta(t) = o {
                Some(t.as_str())
            } else {
                None
            }
        })
        .collect();
    assert_eq!(
        shown,
        "分かりました、今日の作業は三件です。テストは通っています。"
    );
    let (message, proposal, timing) = done(&out);
    assert_eq!(message.unwrap().status, "ok");
    assert!(proposal.is_none());
    assert_eq!((timing.origin.as_str(), timing.end_wait_ms), ("pc", 800));
    assert!(
        timing.first_audio_ms.unwrap() >= 800,
        "話し終わりの待ちを足す"
    );
    assert_eq!(st.voice().timings().len(), 1);
    // 速さは設定のまま、声の決まりを system に足す
    assert!(
        f.spoken
            .lock()
            .unwrap()
            .iter()
            .all(|(_, s)| (*s - 1.2).abs() < 1e-6)
    );
    assert!(f.systems.lock().unwrap()[0].contains("声の会話"));
    let id = conv_of(&out);
    let msgs = st.store.messages(&id).unwrap();
    assert_eq!(
        msgs.iter().map(|m| m.role.as_str()).collect::<Vec<_>>(),
        ["user", "assistant"]
    );
    // PC で続けて話すと同じ会話に続く
    assert_eq!(st.voice().pc_conversation().as_deref(), Some(id.as_str()));
}

#[tokio::test]
async fn 聞き取れなければそう言い_会話は作らない() {
    let (st, f) = env().await;
    f.heard
        .lock()
        .unwrap()
        .push_back("ご視聴ありがとうございました".into());
    let out = run(&st, None).await;
    assert!(matches!(&out[0], Out::Heard { text, conversation: None, .. } if text.is_empty()));
    assert_eq!(audios(&out), vec!["聞き取れませんでした。もう一度どうぞ。"]);
    assert!(st.store.conversations(10).unwrap().is_empty());
}

#[tokio::test]
async fn 知らせの読み上げは会話を作らない() {
    let (st, _f) = env().await;
    let (tx, mut rx) = mpsc::channel(256);
    flow::announce_turn(&st, "作業が終わりました。".into(), tx).await;
    let mut out = Vec::new();
    while let Ok(o) = rx.try_recv() {
        out.push(o);
    }
    // 読み上げはするが、一覧に「作業が終わりました。」の会話は増やさない（2026-12-02）
    assert!(!audios(&out).is_empty());
    assert!(out.iter().any(|o| matches!(
        o,
        Out::Heard {
            conversation: None,
            ..
        }
    )));
    assert!(st.store.conversations(10).unwrap().is_empty());
}

#[tokio::test]
async fn 知らせへのはいは会話がなければ作らない() {
    let (st, f) = env().await;
    st.voice().on_announce(|_, _| {});
    st.voice().announce(
        "計画ができました。この計画で進めてよいですか？".into(),
        Some(super::ask::Ask::Plan {
            task_id: "none".into(),
        }),
    );
    assert!(st.voice().pending_ask().is_some());
    f.heard.lock().unwrap().push_back("はい".into());
    let out = run(&st, None).await;
    assert!(!audios(&out).is_empty());
    assert!(matches!(
        &out[0],
        Out::Heard {
            conversation: None,
            ..
        }
    ));
    assert!(st.store.conversations(10).unwrap().is_empty());
    done(&out);
}

fn repo(st: &Shared, name: &str, destination: &str) -> Repo {
    st.store
        .add_repo(&Repo {
            id: String::new(),
            name: name.into(),
            path: format!(r"C:\sample\{name}"),
            default_branch: "main".into(),
            check_command: String::new(),
            allow_commands: vec![],
            push_mode: "review".into(),
            destination: destination.into(),
            show_diff: true,
            needs_release: false,
            server_paths: vec![],
            created_ms: 0,
            updated_ms: 0,
        })
        .unwrap()
}

#[tokio::test]
async fn 作業の提案は印を抜いて覚え_いいえでやめる() {
    let (st, f) = env().await;
    let r = repo(&st, "sample-app", "open");
    repo(&st, "work-site", "local");
    f.heard
        .lock()
        .unwrap()
        .extend(["説明書を短くして".to_string(), "いいえ".to_string()]);
    f.replies.lock().unwrap().push_back("説明書を短くする作業にしますか？\n[[作業|sample-app|説明書を短く|README の手順を 3 行にする]]".into());
    let out = run(&st, None).await;
    let (message, proposal, _) = done(&out);
    let p = proposal.unwrap();
    assert_eq!(
        (p.repo_id.as_deref(), p.title.as_str()),
        (Some(r.id.as_str()), "説明書を短く")
    );
    assert_eq!(message.unwrap().text, "説明書を短くする作業にしますか？");
    assert_eq!(audios(&out), vec!["説明書を短くする作業にしますか？"]);
    let id = conv_of(&out);
    assert_eq!(
        st.store.messages(&id).unwrap()[1].text,
        "説明書を短くする作業にしますか？",
        "残す文からも印を抜く"
    );
    assert!(st.voice().proposal(&id).is_some());
    let sys = f.systems.lock().unwrap()[0].clone();
    assert!(
        sys.contains("sample-app") && !sys.contains("work-site"),
        "ローカルだけのリポジトリの名前は送らない"
    );

    let out = run(&st, Some(id.clone())).await;
    assert_eq!(audios(&out), vec!["分かりました。やめておきます。"]);
    assert!(st.voice().proposal(&id).is_none());
    assert_eq!(f.systems.lock().unwrap().len(), 1, "答えはモデルに送らない");
}

#[tokio::test]
async fn はいと答えても頼めなければ理由を言い_提案は残す() {
    let (st, f) = env().await;
    repo(&st, "sample-app", "open");
    f.heard
        .lock()
        .unwrap()
        .extend(["直して".to_string(), "はい、お願い".to_string()]);
    f.replies
        .lock()
        .unwrap()
        .push_back("作業にしますか？[[作業|sample-app|直す|直す]]".into());
    let id = conv_of(&run(&st, None).await);
    // OpenCode がないので頼めない
    let out = run(&st, Some(id.clone())).await;
    let spoken = audios(&out);
    assert!(spoken[0].starts_with("頼めませんでした"), "{spoken:?}");
    assert!(st.voice().proposal(&id).is_some());
}

#[tokio::test]
async fn 中継がなければ理由を読み上げる() {
    let (st, f) = env().await;
    st.set_chat_link(None);
    f.heard.lock().unwrap().push_back("こんにちは".into());
    let out = run(&st, None).await;
    assert_eq!(
        audios(&out),
        vec!["モデルへの中継が動いていないので返事を作れません"]
    );
    assert_eq!(done(&out).0.unwrap().status, "error");
}

#[test]
fn 録った声は_16khz_モノラルに直し_短すぎ長すぎは断る() {
    let stereo48: Vec<i16> = (0..48_000 * 2).map(|i| (i % 100) as i16).collect();
    let mut wav = audio::wav_pcm16(&stereo48, 48_000);
    // チャンネル数を 2 に書き換える（ブロックの並びと 1 秒あたりのバイト数も合わせる）
    wav[22..24].copy_from_slice(&2u16.to_le_bytes());
    wav[28..32].copy_from_slice(&(48_000u32 * 4).to_le_bytes());
    wav[32..34].copy_from_slice(&4u16.to_le_bytes());
    let p = audio::read_wav(&flow::normalize(&wav).unwrap()).unwrap();
    assert_eq!((p.rate, p.channels, p.samples.len()), (16_000, 1, 16_000));
    assert!(
        flow::normalize(&audio::wav_pcm16(&[0; 1600], 16_000))
            .unwrap_err()
            .contains("短すぎ")
    );
    assert!(
        flow::normalize(&audio::wav_pcm16(&vec![0; 16_000 * 32], 16_000))
            .unwrap_err()
            .contains("長すぎ")
    );
    assert!(flow::normalize(b"OggS....").is_err());
}

#[tokio::test]
async fn キャラクターの一覧からクレジットの名前を覚える() {
    let (st, _) = env().await;
    let list = st.voice().engines.speakers().await.unwrap();
    st.voice().remember_names(&list);
    assert_eq!(st.voice().character(3).unwrap().0, "ずんだもん");
}

mod api {
    use super::*;
    use crate::server::auth::{self, CSRF_HEADER, OWNER_COOKIE, TOKEN_COOKIE, TS_LOGIN_HEADER};
    use axum::body::Body;
    use axum::extract::ConnectInfo;
    use axum::http::{Request, StatusCode, header};
    use http_body_util::BodyExt;
    use std::net::SocketAddr;
    use tower::ServiceExt;

    const LOGIN: &str = "someone@example.com";

    async fn call(
        st: &Shared,
        method: &str,
        uri: &str,
        vega: Option<&str>,
        body: Body,
        content_type: &str,
    ) -> (StatusCode, String) {
        let mut b = Request::builder()
            .method(method)
            .uri(uri)
            .header(CSRF_HEADER, "1")
            .header(header::CONTENT_TYPE, content_type);
        b = match vega {
            Some(token) => b
                .header(header::COOKIE, format!("{TOKEN_COOKIE}={token}"))
                .header(TS_LOGIN_HEADER, LOGIN),
            None => b.header(header::COOKIE, format!("{OWNER_COOKIE}=owner")),
        };
        let mut r = b.body(body).unwrap();
        r.extensions_mut()
            .insert(ConnectInfo(SocketAddr::from(([127, 0, 0, 1], 50000))));
        let res = crate::server::router(st.clone()).oneshot(r).await.unwrap();
        let status = res.status();
        (
            status,
            String::from_utf8_lossy(&res.into_body().collect().await.unwrap().to_bytes())
                .into_owned(),
        )
    }

    fn vega_token(st: &Shared) -> String {
        st.set_tailscale_login(Some(LOGIN.into()));
        let token = auth::new_secret();
        st.store
            .add_device("[端末名]", &auth::hash_secret(&token))
            .unwrap();
        token
    }

    fn js(body: Value) -> Body {
        Body::from(body.to_string())
    }

    #[tokio::test]
    async fn 録った声を送ると_聞き取り_返事_声_終わりの順に流し_vega_からは断る() {
        let (st, f) = env().await;
        let token = vega_token(&st);
        // Vega の押して話すはやめた（2026-12-02）
        let (s, _) = call(
            &st,
            "POST",
            "/api/voice/turn",
            Some(&token),
            Body::from(speech_wav()),
            "audio/wav",
        )
        .await;
        assert_eq!(s, StatusCode::FORBIDDEN);
        f.heard.lock().unwrap().push_back("こんにちは".into());
        f.replies
            .lock()
            .unwrap()
            .push_back("こんにちは。元気です。".into());
        let (s, text) = call(
            &st,
            "POST",
            "/api/voice/turn",
            None,
            Body::from(speech_wav()),
            "audio/wav",
        )
        .await;
        assert_eq!(s, StatusCode::OK, "{text}");
        let events: Vec<Value> = text
            .lines()
            .filter_map(|l| l.strip_prefix("data: "))
            .map(|d| serde_json::from_str(d).unwrap())
            .collect();
        let kinds: Vec<&str> = events.iter().map(|e| e["type"].as_str().unwrap()).collect();
        assert_eq!(kinds.first(), Some(&"heard"));
        assert_eq!(kinds.last(), Some(&"done"));
        assert_eq!(kinds.iter().filter(|k| **k == "audio").count(), 2);
        let audio = events.iter().find(|e| e["type"] == "audio").unwrap();
        use base64::Engine as _;
        let wav = base64::engine::general_purpose::STANDARD
            .decode(audio["wav"].as_str().unwrap())
            .unwrap();
        assert!(audio::read_wav(&wav).is_some());
        assert_eq!(events[0]["conversation"]["origin"], "voice");
        let done = events.last().unwrap();
        assert_eq!(
            (
                done["timing"]["origin"].as_str(),
                done["timing"]["endWaitMs"].as_i64()
            ),
            (Some("pc"), Some(0))
        );
        // 様子に測った時間が出る
        let (_, j) = call(
            &st,
            "GET",
            "/api/voice",
            Some(&token),
            Body::empty(),
            "application/json",
        )
        .await;
        let j: Value = serde_json::from_str(&j).unwrap();
        assert_eq!(j["median"]["count"], 1);
        assert!(j["median"]["pc"].is_i64());
        assert_eq!(j["owner"], false);
    }

    #[tokio::test]
    async fn 声を切っていれば断り_vega_は入れる_ホットキーを変えられない() {
        let (st, _) = env().await;
        let token = vega_token(&st);
        st.update_settings(|s| s.voice.enabled = false).unwrap();
        let (s, _) = call(
            &st,
            "POST",
            "/api/voice/turn",
            None,
            Body::from(speech_wav()),
            "audio/wav",
        )
        .await;
        assert_eq!(s, StatusCode::BAD_REQUEST);
        let (s, _) = call(
            &st,
            "PUT",
            "/api/voice/settings",
            Some(&token),
            js(json!({ "enabled": true })),
            "application/json",
        )
        .await;
        assert_eq!(s, StatusCode::FORBIDDEN);
        let (s, _) = call(
            &st,
            "PUT",
            "/api/voice/settings",
            Some(&token),
            js(json!({ "hotkey": "Ctrl+Shift+V" })),
            "application/json",
        )
        .await;
        assert_eq!(s, StatusCode::FORBIDDEN);
        let (s, j) = call(
            &st,
            "PUT",
            "/api/voice/settings",
            Some(&token),
            js(json!({ "speaker": 53, "speed": 3.0 })),
            "application/json",
        )
        .await;
        assert_eq!(s, StatusCode::OK, "{j}");
        assert_eq!(
            (st.settings().voice.speaker, st.settings().voice.speed),
            (53, 2.0)
        );
        let (s, _) = call(
            &st,
            "PUT",
            "/api/voice/settings",
            None,
            js(json!({ "enabled": true, "hotkey": "Ctrl+Shift+V" })),
            "application/json",
        )
        .await;
        assert_eq!(s, StatusCode::OK);
        assert_eq!(st.settings().voice.hotkey, "Ctrl+Shift+V");
    }

    #[tokio::test]
    async fn 窓で開いている会話に声を続ける() {
        let (st, _) = env().await;
        let token = vega_token(&st);
        let c = st.store.add_conversation("開いている会話", "pc").unwrap();
        let (s, _) = call(
            &st,
            "POST",
            "/api/voice/focus",
            Some(&token),
            js(json!({ "conversationId": c.id })),
            "application/json",
        )
        .await;
        assert_eq!(s, StatusCode::FORBIDDEN, "Vega からは変えない");
        let (s, _) = call(
            &st,
            "POST",
            "/api/voice/focus",
            None,
            js(json!({ "conversationId": "nope" })),
            "application/json",
        )
        .await;
        assert_eq!(s, StatusCode::NOT_FOUND);
        let (s, _) = call(
            &st,
            "POST",
            "/api/voice/focus",
            None,
            js(json!({ "conversationId": c.id })),
            "application/json",
        )
        .await;
        assert_eq!(s, StatusCode::NO_CONTENT);
        assert_eq!(st.voice().pc_conversation().as_deref(), Some(c.id.as_str()));
    }

    #[tokio::test]
    async fn ホットキーは空で使わないにでき_部品の起こし方は窓からだけ変えられ_付けられない理由を出す()
     {
        let (st, _) = env().await;
        let token = vega_token(&st);
        let (s, _) = call(
            &st,
            "PUT",
            "/api/voice/settings",
            Some(&token),
            js(json!({ "keepWarm": true })),
            "application/json",
        )
        .await;
        assert_eq!(s, StatusCode::FORBIDDEN);
        let (s, j) = call(
            &st,
            "PUT",
            "/api/voice/settings",
            None,
            js(json!({ "hotkey": " ", "keepWarm": true, "warmOnOpen": false, "wakeWord": true })),
            "application/json",
        )
        .await;
        assert_eq!(s, StatusCode::OK, "{j}");
        let v = st.settings().voice;
        assert_eq!(
            (v.hotkey.as_str(), v.keep_warm, v.warm_on_open, v.wake_word),
            ("", true, false, true)
        );
        let (s, _) = call(
            &st,
            "PUT",
            "/api/voice/settings",
            Some(&token),
            js(json!({ "wakeWord": false })),
            "application/json",
        )
        .await;
        assert_eq!(s, StatusCode::FORBIDDEN);
        st.voice()
            .set_hotkey_error(Some("Ctrl+Alt+Space はほかのアプリが使っています".into()));
        let (_, j) = call(
            &st,
            "GET",
            "/api/voice",
            Some(&token),
            Body::empty(),
            "application/json",
        )
        .await;
        let j: Value = serde_json::from_str(&j).unwrap();
        assert!(j["hotkeyError"].as_str().unwrap().contains("ほかのアプリ"));
        assert_eq!(j["settings"]["keepWarm"], true);
        // 先に起こす入れ口は Vega からも呼べる
        let (s, _) = call(
            &st,
            "POST",
            "/api/voice/warm",
            Some(&token),
            Body::empty(),
            "application/json",
        )
        .await;
        assert!(s.is_success(), "{s}");
    }

    #[tokio::test]
    async fn 部品がなければ入れられない() {
        let st = AppState::new(
            Store::open_in_memory().unwrap(),
            Settings::default(),
            None,
            Some("owner".into()),
        );
        let (s, j) = call(
            &st,
            "PUT",
            "/api/voice/settings",
            None,
            js(json!({ "enabled": true })),
            "application/json",
        )
        .await;
        assert_eq!(s, StatusCode::BAD_REQUEST);
        assert!(j.contains("setup-voice"));
        let (_, j) = call(
            &st,
            "GET",
            "/api/voice",
            None,
            Body::empty(),
            "application/json",
        )
        .await;
        assert_eq!(serde_json::from_str::<Value>(&j).unwrap()["ready"], false);
    }

    #[tokio::test]
    async fn pc_で話しかけるのは窓からだけで_録音の入れ口に会話を渡す() {
        let (st, _) = env().await;
        let token = vega_token(&st);
        let (s, _) = call(
            &st,
            "POST",
            "/api/voice/listen",
            None,
            js(json!({})),
            "application/json",
        )
        .await;
        assert_eq!(s, StatusCode::SERVICE_UNAVAILABLE, "窓なしでは録音できない");
        let got = Arc::new(Mutex::new(Vec::new()));
        let g = got.clone();
        st.voice().on_listen(move |c| g.lock().unwrap().push(c));
        let (s, _) = call(
            &st,
            "POST",
            "/api/voice/listen",
            None,
            js(json!({ "conversationId": "c1" })),
            "application/json",
        )
        .await;
        assert_eq!(s, StatusCode::ACCEPTED);
        let (s, _) = call(
            &st,
            "POST",
            "/api/voice/listen",
            Some(&token),
            js(json!({})),
            "application/json",
        )
        .await;
        assert_eq!(s, StatusCode::FORBIDDEN);
        assert_eq!(*got.lock().unwrap(), vec![Some("c1".to_string())]);
    }

    #[tokio::test]
    async fn 画面から提案をやめられ_会話の中身に提案が出る() {
        let (st, f) = env().await;
        let token = vega_token(&st);
        repo(&st, "sample-app", "open");
        f.heard.lock().unwrap().push_back("直して".into());
        f.replies
            .lock()
            .unwrap()
            .push_back("作業にしますか？[[作業|sample-app|直す|直す]]".into());
        let id = conv_of(&run(&st, None).await);
        let (_, j) = call(
            &st,
            "GET",
            &format!("/api/conversations/{id}"),
            Some(&token),
            Body::empty(),
            "application/json",
        )
        .await;
        assert_eq!(
            serde_json::from_str::<Value>(&j).unwrap()["proposal"]["title"],
            "直す"
        );
        let (s, _) = call(
            &st,
            "POST",
            &format!("/api/voice/proposals/{id}"),
            Some(&token),
            js(json!({ "accept": false })),
            "application/json",
        )
        .await;
        assert_eq!(s, StatusCode::OK);
        assert!(st.voice().proposal(&id).is_none());
        let (s, _) = call(
            &st,
            "POST",
            &format!("/api/voice/proposals/{id}"),
            Some(&token),
            js(json!({ "accept": false })),
            "application/json",
        )
        .await;
        assert_eq!(s, StatusCode::NOT_FOUND);
    }
}

#[test]
fn キャラクターの絵はそのスタイルのアイコンを持つフォルダーから探す() {
    let d = tempfile::tempdir().unwrap();
    let info = d.path().join("voicevox/resources/character_info");
    for (uuid, icon) in [("a", "14.png"), ("b", "53.png")] {
        std::fs::create_dir_all(info.join(uuid).join("icons")).unwrap();
        std::fs::write(info.join(uuid).join("icons").join(icon), "x").unwrap();
        std::fs::write(info.join(uuid).join("portrait.png"), uuid).unwrap();
    }
    assert_eq!(
        crate::voice::portrait_path(d.path(), 53),
        Some(info.join("b").join("portrait.png"))
    );
    assert_eq!(crate::voice::portrait_path(d.path(), 3), None);
}

#[tokio::test]
async fn 最初の返事のあと_題名を裏で付け_付けたあとは触らない() {
    let (st, f) = env().await;
    f.heard
        .lock()
        .unwrap()
        .push_back("健康アプリのアイコンを作ってみて".into());
    let out = run(&st, None).await;
    let id = conv_of(&out);
    let mut title = String::new();
    for _ in 0..50 {
        title = st.store.conversation(&id).unwrap().unwrap().title;
        if title == "試しの題名" {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
    assert_eq!(title, "試しの題名");
    // 付けたあと（持ち主が名前を変えたときも同じ）は、題名が最初のひとことの頭でないので触らない
    assert!(crate::title::prompt_for(&st, &id).is_none());
}
