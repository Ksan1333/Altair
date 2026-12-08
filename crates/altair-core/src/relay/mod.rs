//! モデルへの中継（仕様書 11 章）。OpenCode → 中継（`127.0.0.1` の空いている番号）→ DeepSeek・Moonshot。
//! M0 の `tools/m0/lib/usage-relay.mjs` を移したもの。内蔵サーバー（8790）とは別の番号で待つので、`tailscale serve` からは届かない。
//!
//! - 道は `/<プロバイダー>/chat/completions` と `/<プロバイダー>/models` だけ。OpenCode の設定では、プロバイダーの
//!   `baseURL` を [`RunningRelay::base_url`]、`apiKey` を [`RunningRelay::token`]（起動ごとの合言葉）にする
//! - 本物の鍵は、呼び出しごとに資格情報マネージャー（`altair.deepseek` など）から読んで付ける。OpenCode には渡さない
//!   （環境変数で渡すと、エージェントが動かすコマンドから読める。M0）
//! - 合言葉のない頼みは断る（同じ PC のほかのアプリやブラウザーのページに、鍵とお金を使わせない）。合言葉は OpenCode の
//!   設定に入るので、エージェントが動かすコマンドからは読める。そこから来た呼び出しも、数えて月の上限で止める
//! - 呼び出しを作業に結びつけるのは、OpenCode 1.19.6 がプロバイダーへの頼みに付けるヘッダー `x-opencode-session-id`
//!   （作業の `oc_session`）。上流には送らない
//! - 記録するのは使った量・金額・時刻・モデル・状態だけ。頼みと答えの中身と、上流の失敗の文（アカウントの番号が入る）は書かない
//! - 作業の上限・月の上限に達していたら 402 で断る（達する 1 回の分は越える）。支出の記録が読めないときも断る
//! - 料金表にないモデルは、使った額を数えられないので、上流に送らず 400 で断る
//! - 上流の残高切れ・鍵の誤り・1 日の上限と、鍵が登録されていないときは 402 で返す（429 のままだと OpenCode がやり直し続ける）
//! - OpenCode 1.19.6 は、402 でも本文に `500` などの数字の並びや `rate limit` などの語があるとやり直す。
//!   なので中継が作る断りの文には、数字と英字を入れない（テストで確かめる）

/// 0 円のモデルが答え始めるまで待つ長さ（次の候補があるときだけ）
const FREE_HEAD_WAIT: std::time::Duration = std::time::Duration::from_secs(40);

/// 予備のモデルを続けて使う長さ（15 分）
const STICKY_MS: i64 = 15 * 60_000;

/// id を先頭に動かす（並びになければ足さない）
pub fn sticky_first(mut order: Vec<String>, id: &str) -> Vec<String> {
    if let Some(i) = order.iter().position(|m| m == id) {
        let m = order.remove(i);
        order.insert(0, m);
    }
    order
}

/// Gemini（3 系）は、会話の中の道具の呼び出しに thought_signature がないと 400 で断る。ほかのモデルが呼んだものや、
/// Altair が残さなかったものには、Google の文書にある「確かめない」印を付ける（2026-12-08）
pub fn gemini_signatures(body: &mut Value) {
    const SKIP: &str = "skip_thought_signature_validator";
    let Some(msgs) = body["messages"].as_array_mut() else { return };
    for m in msgs.iter_mut().filter(|m| m["role"] == "assistant") {
        let Some(calls) = m["tool_calls"].as_array_mut() else { continue };
        for c in calls {
            if c["extra_content"]["google"]["thought_signature"].as_str().is_none() {
                c["extra_content"] = json!({ "google": { "thought_signature": SKIP } });
            }
        }
    }
}

/// 予備を試す順：予備の順のうちクラウドのもの → 0 円のクラウドの一覧（重なりは除く）→ 予備の順のうちローカルのもの
pub fn fallback_order(chain: &[String], free_cloud: &[String]) -> Vec<String> {
    let is_local = |m: &String| m.starts_with("local/");
    let mut out: Vec<String> = chain.iter().filter(|m| !is_local(m)).cloned().collect();
    for m in free_cloud {
        if !is_local(m) && !out.contains(m) {
            out.push(m.clone());
        }
    }
    out.extend(chain.iter().filter(|m| is_local(m)).cloned());
    out
}

#[cfg(test)]
mod tests;

use crate::clock;
use crate::db::{TaskBudget, UsageRecord};
use crate::pricing::{self, Price, Usage};
use crate::server::auth::{ct_eq, new_secret};
use crate::server::{AppState, Shared};
use crate::settings::Settings;
use axum::body::{Body, Bytes};
use axum::extract::{DefaultBodyLimit, Path, Request, State};
use axum::http::{HeaderMap, HeaderName, HeaderValue, Method, StatusCode, header};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use axum::routing::any;
use axum::{Json, Router};
use futures_util::stream::BoxStream;
use futures_util::{Stream, StreamExt};
use serde_json::{Value, json};
use std::net::Ipv4Addr;
use std::pin::Pin;
use std::sync::Arc;
use std::task::{Context, Poll};
use std::time::{Duration, Instant};
use tokio::sync::oneshot;

/// OpenCode 1.19.6 がプロバイダーへの頼みに付ける、セッションの ID
pub const SESSION_HEADER: &str = "x-opencode-session-id";
/// Altair の会話（内蔵サーバーの会話の API）が付ける、会話の ID。上流には送らない
pub const CONVERSATION_HEADER: &str = "x-altair-conversation";
/// Altair が作業の前にリポジトリのことで頼むとき（長い頼みを分ける）の、リポジトリの ID。送り先を見るのに使う
pub const REPO_HEADER: &str = "x-altair-repo";
/// 頼みの本文の上限（長い会話でも収まる大きさ）
const BODY_LIMIT: usize = 32 * 1024 * 1024;
/// 流す答えは、使った量のある最後の部分だけを残す
const SSE_TAIL: usize = 64 * 1024;
/// 流さない答えは、この大きさまで読んで使った量を探す
const JSON_MAX: usize = 8 * 1024 * 1024;
/// 上流の失敗の本文を読む上限
const ERROR_MAX: usize = 64 * 1024;
/// 止めるときに、流している途中の答えを待つ長さ
const STOP_WAIT: Duration = Duration::from_secs(3);

// 中継が作る断りの文。数字と英字を入れない（上の説明）
const MSG_TOKEN: &str = "中継の合言葉が違うので通しません";
const MSG_PATH: &str = "この道は中継が通しません";
const MSG_UNREADABLE: &str = "頼みの本文が読めないので通しません";
const MSG_UNPRICED: &str = "料金表にないモデルなので通しません。使った額を数えられないためです。設定の料金表に足すと使えます";
const MSG_TASK_CAP: &str =
    "この作業に使ってよい額の上限に達したので止めました。続けるかは画面で決めてください";
const MSG_MONTH_CAP: &str =
    "今月使ってよい額の上限に達したので、外部のモデルへの呼び出しを止めました";
const MSG_BAD_RATE: &str =
    "設定の円のレートが正しくないので、使った額を上限と比べられず、呼び出しを止めました";
const MSG_LEDGER: &str = "支出の記録が読めないので、呼び出しを止めました";
/// ローカルの道に、この PC から出ないと確かめていないモデルが来たときの断り
const MSG_NOT_LOCAL: &str = "このモデルはこの PC のモデルとして確かめていないので送りません。設定のモデルで読み直してください";
/// 外へ出さない作業・会話を、外のモデルに送らないときの断り（数字と英語の語は入れない。OpenCode がやり直さないように）
const MSG_TRAINS: &str = "この会話は個人の話を含むので、入力を学習に使う無料枠のモデルには送りません。ほかのモデルを選んでください";
const MSG_LOCAL_ONLY: &str = "このリポジトリは外へ出さない設定なので、外のモデルには送りません。ローカルのモデルを使ってください";
const MSG_NO_KEY: &str =
    "このプロバイダーの鍵が登録されていないので送れません。資格情報マネージャーに登録してください";
const MSG_NETWORK: &str = "上流につながりません";

/// 待っても直らない上流の失敗（と鍵がないとき）の文
fn fatal_message(kind: &str) -> &'static str {
    match kind {
        "balance" => "上流が断りました（残高切れ）。待っても直らないので止めます",
        "auth" => "上流が断りました（鍵が通らない）。待っても直らないので止めます",
        "daily_limit" => "上流が断りました（一日の上限）。待っても直らないので止めます",
        _ => MSG_NO_KEY,
    }
}

/// 上流（プロバイダー）への道
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Route {
    /// OpenCode のプロバイダーの名前で、料金表の名前の前半（"deepseek"・"moonshotai"）
    pub provider: String,
    /// 送り先の頭（例 "https://api.deepseek.com"）。これに `/chat/completions` を足す
    pub upstream: String,
    /// 鍵の資格情報の名前（例 "altair.deepseek"）
    pub credential: String,
}

/// 既定の道（仕様書 13 章）
pub fn default_routes() -> Vec<Route> {
    vec![
        Route {
            provider: "deepseek".into(),
            upstream: "https://api.deepseek.com".into(),
            credential: "altair.deepseek".into(),
        },
        // 中国本土向けの platform.kimi.com の鍵は、api.moonshot.ai では通らない（M0）
        Route {
            provider: "moonshotai".into(),
            upstream: "https://api.moonshot.ai/v1".into(),
            credential: "altair.moonshot".into(),
        },
        // Claude（T3）。Messages API（`/messages`）をそのまま通す。OpenCode は @ai-sdk/anthropic で話す
        Route {
            provider: ANTHROPIC.into(),
            upstream: "https://api.anthropic.com/v1".into(),
            credential: "altair.anthropic".into(),
        },
    ]
}

/// Claude のプロバイダーの名前（この道だけ OpenAI 互換ではなく Messages API の形で話す）
pub const ANTHROPIC: &str = "anthropic";

/// Claude の Messages API に付ける版（`anthropic-version`）
const ANTHROPIC_VERSION: &str = "2023-06-01";

/// 0 円のモデルの道（Issue #3）。OpenCode のプロバイダーには見せず、中継だけが使う。
/// OpenRouter の無料モデルは鍵（`altair.openrouter`）が要る。ローカルの llama.cpp は鍵を付けない
pub fn fallback_routes() -> Vec<Route> {
    vec![
        Route {
            provider: "openrouter".into(),
            upstream: "https://openrouter.ai/api/v1".into(),
            credential: "altair.openrouter".into(),
        },
        Route {
            provider: "local".into(),
            upstream: "http://127.0.0.1:11434/v1".into(),
            credential: String::new(),
        },
        // 無料枠のクラウド（T2。2026-12-06）。どちらも OpenAI 互換の窓口。入力が学習に使われるとして扱う（capability::trains_rule）
        Route {
            provider: "gemini".into(),
            upstream: "https://generativelanguage.googleapis.com/v1beta/openai".into(),
            credential: "altair.gemini".into(),
        },
        Route {
            provider: "cerebras".into(),
            upstream: "https://api.cerebras.ai/v1".into(),
            credential: "altair.cerebras".into(),
        },
        Route {
            provider: "groq".into(),
            upstream: "https://api.groq.com/openai/v1".into(),
            credential: "altair.groq".into(),
        },
    ]
}

/// 資格情報の名前から鍵を読む
pub type KeySource = Arc<dyn Fn(&str) -> Option<String> + Send + Sync>;

pub struct RelayConfig {
    pub routes: Vec<Route>,
    pub keys: KeySource,
}

impl RelayConfig {
    /// 本番：既定の道と、資格情報マネージャーの鍵
    pub fn production() -> Self {
        let mut routes = default_routes();
        routes.extend(fallback_routes());
        Self {
            routes,
            keys: Arc::new(crate::credential::read),
        }
    }
}

struct Ctx {
    app: Shared,
    routes: Vec<Route>,
    keys: KeySource,
    token: String,
    client: reqwest::Client,
}

/// 動いている中継。合言葉を持つので Debug は付けない
pub struct RunningRelay {
    port: u16,
    token: String,
    shutdown: Option<oneshot::Sender<()>>,
    task: tokio::task::JoinHandle<()>,
}

impl RunningRelay {
    pub fn port(&self) -> u16 {
        self.port
    }

    /// OpenCode のプロバイダーの `apiKey` に入れる合言葉（起動ごとに変わる。記録に書かない）
    pub fn token(&self) -> &str {
        &self.token
    }

    /// OpenCode のプロバイダーの `baseURL`
    pub fn base_url(&self, provider: &str) -> String {
        format!("http://127.0.0.1:{}/{provider}", self.port)
    }

    /// 会話（内蔵サーバー）から中継へ頼むための道
    pub fn chat_link(&self) -> crate::chat::ChatLink {
        crate::chat::ChatLink {
            base: format!("http://127.0.0.1:{}", self.port),
            token: self.token.clone(),
        }
    }

    /// 止める。流している途中の答えは少しだけ待ち、終わらなければ切る
    pub async fn stop(mut self) {
        if let Some(tx) = self.shutdown.take() {
            let _ = tx.send(());
        }
        if tokio::time::timeout(STOP_WAIT, &mut self.task)
            .await
            .is_err()
        {
            self.task.abort();
        }
    }
}

/// `127.0.0.1` の空いている番号で待ち始める
pub async fn start(app: Shared, config: RelayConfig) -> std::io::Result<RunningRelay> {
    let listener = tokio::net::TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await?;
    let port = listener.local_addr()?.port();
    let token = new_secret();
    // 上流へはプロキシーを通さずに出る。答えを流すので全体の時間は区切らず、黙っている長さだけを区切る
    let client = reqwest::Client::builder()
        .no_proxy()
        .connect_timeout(Duration::from_secs(20))
        .read_timeout(Duration::from_secs(600))
        .build()
        .map_err(std::io::Error::other)?;
    let ctx = Arc::new(Ctx {
        app,
        routes: config.routes,
        keys: config.keys,
        token: token.clone(),
        client,
    });
    let router = Router::new()
        .route("/{provider}/{*rest}", any(handle))
        .fallback(|| async { refuse(StatusCode::NOT_FOUND, "altair_path", MSG_PATH) })
        .layer(DefaultBodyLimit::max(BODY_LIMIT))
        .layer(middleware::from_fn_with_state(ctx.clone(), token_guard))
        .with_state(ctx);
    let (tx, rx) = oneshot::channel::<()>();
    let task = tokio::spawn(async move {
        let result = axum::serve(listener, router)
            .with_graceful_shutdown(async {
                let _ = rx.await;
            })
            .await;
        if let Err(e) = result {
            tracing::error!("モデルへの中継が止まりました: {e}");
        }
    });
    tracing::info!("モデルへの中継: http://127.0.0.1:{port}/");
    Ok(RunningRelay {
        port,
        token,
        shutdown: Some(tx),
        task,
    })
}

/// 合言葉（`Authorization: Bearer`）がなければ、本文を読む前に断る
async fn token_guard(State(ctx): State<Arc<Ctx>>, req: Request, next: Next) -> Response {
    let given = req
        .headers()
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.strip_prefix("Bearer "))
        .map(str::trim)
        // Claude の道（@ai-sdk/anthropic）は合言葉を x-api-key で送る
        .or_else(|| {
            req.headers()
                .get("x-api-key")
                .and_then(|v| v.to_str().ok())
                .map(str::trim)
        });
    if !given.is_some_and(|t| ct_eq(t, &ctx.token)) {
        tracing::warn!("中継: 合言葉のない頼みを断りました");
        return refuse(StatusCode::UNAUTHORIZED, "altair_token", MSG_TOKEN);
    }
    next.run(req).await
}

async fn handle(
    State(ctx): State<Arc<Ctx>>,
    Path((provider, rest)): Path<(String, String)>,
    method: Method,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    let Some(route) = ctx.routes.iter().find(|r| r.provider == provider).cloned() else {
        return refuse(StatusCode::NOT_FOUND, "altair_path", MSG_PATH);
    };
    match (method, rest.as_str()) {
        (Method::POST, "chat/completions") if route.provider != ANTHROPIC => {
            chat(&ctx, &route, &headers, body).await
        }
        (Method::POST, "messages") if route.provider == ANTHROPIC => {
            chat(&ctx, &route, &headers, body).await
        }
        (Method::GET, "models") => models(&ctx, &route).await,
        _ => refuse(StatusCode::NOT_FOUND, "altair_path", MSG_PATH),
    }
}

async fn chat(ctx: &Arc<Ctx>, route: &Route, headers: &HeaderMap, body: Bytes) -> Response {
    let at_ms = crate::now_ms();
    let settings = ctx.app.settings();
    let session = headers
        .get(SESSION_HEADER)
        .and_then(|v| v.to_str().ok())
        .map(|s| s.chars().take(128).collect::<String>());
    let parsed = serde_json::from_slice::<Value>(&body)
        .ok()
        .filter(Value::is_object);
    let model: String = parsed
        .as_ref()
        .and_then(|v| v["model"].as_str())
        .unwrap_or_default()
        .chars()
        .take(100)
        .collect();
    let task = match session
        .as_deref()
        .map(|s| ctx.app.store.task_by_session(s))
        .transpose()
    {
        Ok(t) => t.flatten(),
        Err(e) => {
            tracing::error!("中継: 作業を探せません: {e}");
            return refuse(StatusCode::PAYMENT_REQUIRED, "altair_stop", MSG_LEDGER);
        }
    };
    let conversation = headers
        .get(CONVERSATION_HEADER)
        .and_then(|v| v.to_str().ok())
        .map(|s| s.chars().take(64).collect::<String>());
    let rec_for = |provider: &str, model: &str| UsageRecord {
        at_ms,
        provider: provider.to_string(),
        model: model.to_string(),
        task_id: task.as_ref().map(|t| t.id.clone()),
        conversation_id: conversation.clone(),
        oc_session: session.clone(),
        status: "ok",
        ..Default::default()
    };

    // 読めない本文と料金表にないモデルは、使った額を数えられないので通さない
    let Some(mut json) = parsed else {
        let mut rec = rec_for(&route.provider, &model);
        rec.status = "unpriced";
        rec.note = Some("unreadable".into());
        record(&ctx.app, &rec);
        return refuse(StatusCode::BAD_REQUEST, "altair_unreadable", MSG_UNREADABLE);
    };
    // 外へ出さない作業・会話（送り先が「制限なし」でないリポジトリ）は、外のモデルへ送らない（境目で止める。2026-12-04）。
    // 作業がローカルのモデルで動いているなら、OpenCode が題名などのために外のモデル（small_model）を呼んでも、そのローカルのモデルに回す。
    // 本物の Ollama での確かめで、ローカルだけの作業の中身（約 8,000 トークン）が DeepSeek に送られていた
    let repo_header = headers
        .get(REPO_HEADER)
        .and_then(|v| v.to_str().ok())
        .map(|s| s.chars().take(64).collect::<String>());
    let external_ok = allow_external_fallback(
        &ctx.app,
        task.as_ref(),
        conversation.as_deref(),
        repo_header.as_deref(),
    );
    let local_route;
    let anthropic = route.provider == ANTHROPIC;
    if anthropic && !external_ok {
        let mut rec = rec_for(&route.provider, &model);
        rec.status = "refused";
        rec.note = Some("local_only".into());
        record(&ctx.app, &rec);
        return refuse(StatusCode::PAYMENT_REQUIRED, "altair_stop", MSG_LOCAL_ONLY);
    }
    let (route, model) = if !external_ok && route.provider != "local" {
        let local_model = task
            .as_ref()
            .and_then(|t| ctx.app.store.task(&t.id).ok().flatten())
            .and_then(|t| t.model.strip_prefix("local/").map(str::to_string));
        match (
            local_model,
            ctx.routes.iter().find(|r| r.provider == "local").cloned(),
        ) {
            (Some(m), Some(r)) => {
                tracing::info!(
                    "中継: 外へ出さない作業の {}/{model} を、ローカルの {m} に回します",
                    route.provider
                );
                local_route = r;
                (&local_route, m)
            }
            _ => {
                let mut rec = rec_for(&route.provider, &model);
                rec.status = "refused";
                rec.note = Some("local_only".into());
                record(&ctx.app, &rec);
                return refuse(StatusCode::PAYMENT_REQUIRED, "altair_stop", MSG_LOCAL_ONLY);
            }
        }
    } else {
        (route, model)
    };
    let table = crate::ai::models(&ctx.app);
    // ローカルの道に送ってよいのは、能力の表で「この PC から出ない」と確かめたモデルだけ
    // （Ollama のクラウドのモデルは ollama.com へ中継する。0 円扱いで予算もすり抜けるので通さない。2026-12-04 の見直し）
    let local_primary = route.provider == "local";
    if local_primary && !is_local_model(&table, &model) {
        let mut rec = rec_for(&route.provider, &model);
        rec.status = "refused";
        rec.note = Some("not_local".into());
        record(&ctx.app, &rec);
        return refuse(
            StatusCode::BAD_REQUEST,
            "altair_unknown_local",
            MSG_NOT_LOCAL,
        );
    }
    // ローカルのモデルで話している・作業しているなら、外の予備のモデルへは切り替えない（2026-12-04 の見直し）
    let external_ok = external_ok && !local_primary;
    let prices = pricing::price_table(&settings.prices);
    let primary_id_for_price = format!("{}/{model}", route.provider);
    let Some(price) = (if local_primary {
        Some(ZERO_PRICE)
    } else {
        prices
            .get(&primary_id_for_price)
            .copied()
            .or_else(|| pricing::free_by_rule(&primary_id_for_price).then_some(ZERO_PRICE))
    }) else {
        let mut rec = rec_for(&route.provider, &model);
        rec.status = "unpriced";
        record(&ctx.app, &rec);
        return refuse(StatusCode::BAD_REQUEST, "altair_unpriced", MSG_UNPRICED);
    };
    let primary_id = format!("{}/{model}", route.provider);
    // 個人の話の会話は、入力を学習に使うモデル（無料枠のクラウド）へ送らない（T2。ルーターと二重にする）
    let personal = conversation
        .as_deref()
        .is_some_and(|c| crate::ai::personal_chat(&ctx.app, c));
    let trains_of = |id: &str| {
        table.get(id).map_or_else(
            || crate::ai::capability::trains_rule(id),
            |m| m.trains_on_input,
        )
    };
    if personal && trains_of(&primary_id) {
        let mut rec = rec_for(&route.provider, &model);
        rec.status = "refused";
        rec.note = Some("trains".into());
        record(&ctx.app, &rec);
        return refuse(StatusCode::PAYMENT_REQUIRED, "altair_stop", MSG_TRAINS);
    }
    // Claude 財布（T4）：使い道（計画・格上げ・ほか）を決め、財布が空・1 回の上限に達していたら断る（帳簿の上の数字だけ）
    let claude_use = if !anthropic {
        None
    } else {
        let task_row = task
            .as_ref()
            .and_then(|t| ctx.app.store.task(&t.id).ok().flatten());
        let use_ = match task_row.as_ref() {
            Some(t) if t.status == "planning" => crate::wallet::PLAN,
            Some(_) => crate::wallet::UPGRADE,
            None => crate::wallet::OTHER,
        };
        crate::wallet::mark_started(&ctx.app, at_ms);
        let gate = crate::wallet::status(&ctx.app, at_ms).map(|st| {
            let spent = task_row.as_ref().map_or(Ok(0.0), |t| {
                ctx.app
                    .store
                    .claude_usd(0, i64::MAX, Some(use_), Some(&t.id))
                    .map(|usd| usd * settings.yen_per_usd)
            });
            spent.map(|y| crate::wallet::call_gate(&st, use_, y))
        });
        match gate {
            Ok(Ok(Ok(()))) => Some(use_),
            Ok(Ok(Err(reason))) => {
                let mut rec = rec_for(&route.provider, &model);
                rec.status = "refused";
                rec.note = Some(reason.into());
                record(&ctx.app, &rec);
                tracing::info!("中継: Claude 財布の決まりで断りました（{reason}）");
                return refuse(
                    StatusCode::PAYMENT_REQUIRED,
                    "altair_cap",
                    crate::wallet::reason_text(reason),
                );
            }
            Ok(Err(e)) | Err(e) => {
                tracing::error!("中継: Claude 財布を読めません: {e}");
                return refuse(StatusCode::PAYMENT_REQUIRED, "altair_stop", MSG_LEDGER);
            }
        }
    };
    // 作業の出来事（G-7）：モデルが使えなかった・予備に切り替えた・能力で外した
    let task_event = |kind: &str, body: Value| {
        if let Some(t) = task.as_ref() {
            crate::ai::events::record(&ctx.app, &t.id, kind, body, at_ms);
        }
    };
    let mut first_reason: Option<String> = None;
    // 能力で外した予備の候補（いつものモデルが使えなかったときに記録する）
    let mut pending_rejects: Vec<Value> = Vec::new();

    // いつものモデルが使えないときは、0 円のモデルを順に試す（Issue #3。設定の fallback）。
    // 送り先が「ローカルだけ」のリポジトリでは、外のモデルへは切り替えない
    let mut candidates: Vec<Candidate> = Vec::new();
    let mut first_fail: Option<Fail> = None;
    // 0 円のモデルは予算の上限に数えない（月・作業の上限で断らない）
    let budget = if local_primary || price == ZERO_PRICE {
        Ok(None)
    } else {
        over_budget(&ctx.app, &settings, task.as_ref(), at_ms)
    };
    let primary_key = if route.credential.trim().is_empty() {
        Some(String::new())
    } else {
        (ctx.keys)(&route.credential)
    };
    match budget {
        Ok(None) => match primary_key {
            Some(key) => candidates.push(Candidate {
                route: route.clone(),
                model: model.clone(),
                price,
                key,
            }),
            None => {
                let mut rec = rec_for(&route.provider, &model);
                rec.status = "error";
                rec.note = Some("nokey".into());
                record(&ctx.app, &rec);
                tracing::warn!(
                    "中継: 資格情報マネージャーに {} がありません",
                    route.credential
                );
                first_reason = Some("nokey".into());
                first_fail = Some(Fail::Refuse(
                    StatusCode::PAYMENT_REQUIRED,
                    "altair_stop",
                    MSG_NO_KEY,
                ));
            }
        },
        Ok(Some(reason)) => {
            let mut rec = rec_for(&route.provider, &model);
            rec.status = "refused";
            rec.note = Some(reason.into());
            record(&ctx.app, &rec);
            tracing::info!("中継: 上限に達したので断りました（{reason}）");
            first_reason = Some(reason.into());
            let message = match reason {
                "task_cap" => MSG_TASK_CAP,
                "month_cap" => MSG_MONTH_CAP,
                _ => MSG_BAD_RATE,
            };
            first_fail = Some(Fail::Refuse(
                StatusCode::PAYMENT_REQUIRED,
                "altair_cap",
                message,
            ));
        }
        Err(e) => {
            tracing::error!("中継: 支出の記録を読めません: {e}");
            return refuse(StatusCode::PAYMENT_REQUIRED, "altair_stop", MSG_LEDGER);
        }
    }
    // Claude の道は Messages API の形なので、OpenAI 互換の 0 円のモデルへは切り替えない
    if !anthropic && settings.fallback.enabled && settings.fallback.max_attempts > 0 {
        // 試す順：予備の順のうちクラウドのもの → 0 円のクラウド（Gemini など。予備の順になくても）→ ローカル（2026-12-08 持ち主
        // 「色んなモデルを使う対応を入れたんだから、ローカルではなく先にそっちが使われるのでは？」。DeepSeek の残高切れで、Gemini を試さずに qwen3 8B が答えていた）
        let mut ordered = fallback_order(&settings.fallback.chain, if settings.free_cloud.enabled { &settings.free_cloud.models[..] } else { &[] });
        // この会話で 15 分以内にうまくいった予備のモデルを先に試す（頼みのたびに Gemini・Groq・ローカルと入れ替わっていた。2026-12-08）
        if let Some(c) = conversation.as_deref() {
            let now = crate::now_ms();
            let last = ctx.app.relay_sticky.lock().ok().and_then(|m| m.get(c).filter(|(_, t)| now - t < STICKY_MS).map(|(id, _)| id.clone()));
            if let Some(id) = last {
                ordered = sticky_first(ordered, &id);
            }
        }
        let extra = ordered.len().saturating_sub(settings.fallback.chain.len());
        let max = (usize::from(settings.fallback.max_attempts.min(5)) + extra).min(8);
        let mut needs = needs_of(&json, body.len());
        needs.no_training = personal;
        // 作業（OpenCode）のやりとりは長くなっていくので、この 1 回が小さくても、作業に要る道具と窓（32k）を求める
        if task.is_some() {
            // 予備（0 円モデル）には、作業が要る分だけを要求する。会話 1 往復の見積りで小さく見積って、
            // 長くなってた作業を 32k のローカルモデルが入れられずに外していた（2026-12-05）
            let t = crate::ai::capability::task_needs(false);
            needs.tools = t.tools;
            needs.context_tokens = t.context_tokens;
        }
        let mut added = 0;
        for entry in &ordered {
            if added >= max {
                break;
            }
            let Some((provider, fallback_model)) = entry.split_once('/') else {
                continue;
            };
            // ローカルの元のモデル（`local/qwen3:8b`）は、準備した派生モデル（窓 32k）があればそちらを使う
            let derived;
            let fallback_model = if provider == "local"
                && !fallback_model.starts_with(crate::ai::ollama::PREFIX)
                && table.contains_key(&format!(
                    "local/{}",
                    crate::ai::ollama::derived_name(fallback_model)
                )) {
                derived = crate::ai::ollama::derived_name(fallback_model);
                derived.as_str()
            } else {
                fallback_model
            };
            if provider == route.provider && fallback_model == model {
                continue;
            }
            if !external_ok && provider != "local" {
                continue;
            }
            if provider == "local" && !is_local_model(&table, fallback_model) {
                continue;
            }
            // 能力の表で、この頼みに要るもの（道具・窓の長さ）を満たすモデルだけに切り替える（G-6）。
            // 2026-12-03：DeepSeek の残高切れで作業が qwen2.5-coder:7b（Ollama の既定の窓 4096）に回り、
            // OpenCode の指示とツールの一覧が入りきらず、ツールを呼べないまま「何も変えずに終わった」
            let id = format!("{provider}/{fallback_model}");
            let rejected = crate::ai::judge_in(&table, &id, &needs);
            if !rejected.is_empty() {
                // 残すのは、いつものモデルが使えず予備が要ったときだけ（いつものモデルで答えたなら記録しない）
                pending_rejects.push(
                    json!({ "model": id, "reasons": crate::ai::reasons(&rejected), "detail": rejected }),
                );
                continue;
            }
            // 0 円と確認できないモデルは 0 円として扱わず、フォールバックに使わない（G-5）。
            // 有料モデルを chain に書いても、支出に数えず上限も無視して使ってしまうのを防ぐ
            if !is_free_model(provider, fallback_model, &prices) {
                tracing::warn!(
                    "中継: 0 円と確認できないモデル（{entry}）はフォールバックに使いません"
                );
                continue;
            }
            let Some(fallback_route) = ctx.routes.iter().find(|r| r.provider == provider).cloned()
            else {
                continue;
            };
            let key = if fallback_route.credential.trim().is_empty() {
                String::new()
            } else {
                let Some(key) = (ctx.keys)(&fallback_route.credential) else {
                    continue;
                };
                key
            };
            candidates.push(Candidate {
                route: fallback_route,
                model: fallback_model.to_string(),
                price: ZERO_PRICE,
                key,
            });
            added += 1;
        }
    }
    // いつものモデルを試す前に断った（鍵がない・上限）
    if let Some(r) = first_reason.as_deref() {
        task_event(
            crate::ai::events::UNAVAILABLE,
            json!({ "model": primary_id, "reason": r }),
        );
        for b in pending_rejects.drain(..) {
            task_event(crate::ai::events::CAPABILITY_REJECTED, b);
        }
    }
    if candidates.is_empty() {
        return fail_response(first_fail.unwrap_or(Fail::Refuse(
            StatusCode::PAYMENT_REQUIRED,
            "altair_stop",
            MSG_NO_KEY,
        )));
    }

    // 流す答えの最後に、使った量を入れてもらう（OpenCode 1.19.6 は自分で付けるので、ふつうは本文を変えない）
    let stream = json["stream"].as_bool() == Some(true);
    if anthropic {
        // Sonnet 5.5・Haiku 5.5 は既定でない temperature などを 400 で断る（Opus 5.5 は受けない）。OpenCode が付けても外す
        if let Some(o) = json.as_object_mut() {
            for k in ["temperature", "top_p", "top_k"] {
                o.remove(k);
            }
        }
    } else if stream && json["stream_options"]["include_usage"].as_bool() != Some(true) {
        if !json["stream_options"].is_object() {
            json["stream_options"] = json!({});
        }
        json["stream_options"]["include_usage"] = Value::Bool(true);
    }

    let accept = headers
        .get(header::ACCEPT)
        .cloned()
        .unwrap_or_else(|| HeaderValue::from_static("*/*"));
    let total = candidates.len();
    for (i, cand) in candidates.into_iter().enumerate() {
        let more = i + 1 < total;
        let started = Instant::now();
        let cand_id = format!("{}/{}", cand.route.provider, cand.model);
        let is_primary = cand_id == primary_id;
        let mut note_fail = |reason: &str| {
            if first_reason.is_none() {
                first_reason = Some(reason.to_string());
            }
            if is_primary {
                task_event(
                    crate::ai::events::UNAVAILABLE,
                    json!({ "model": cand_id, "reason": reason }),
                );
                for b in pending_rejects.drain(..) {
                    task_event(crate::ai::events::CAPABILITY_REJECTED, b);
                }
            }
        };
        let mut body_json = json.clone();
        body_json["model"] = Value::String(cand.model.clone());
        if cand.route.provider == "gemini" {
            gemini_signatures(&mut body_json);
        }
        let body = serde_json::to_vec(&body_json)
            .map(Bytes::from)
            .unwrap_or_else(|_| body.clone());
        let mut rec = rec_for(&cand.route.provider, &cand.model);
        if let Some(u) = claude_use {
            rec.note = Some(u.into());
        }
        rec.peak = cand.route.provider == "deepseek"
            && pricing::is_deepseek_peak(at_ms, &settings.cn_holidays);
        let mut req = ctx
            .client
            .post(format!(
                "{}/{}",
                cand.route.upstream.trim_end_matches('/'),
                if anthropic {
                    "messages"
                } else {
                    "chat/completions"
                }
            ))
            .header(header::CONTENT_TYPE, "application/json")
            .header(header::ACCEPT, accept.clone())
            .body(body);
        if !cand.key.is_empty() {
            req = req.pipe_auth(&cand.route, &cand.key);
        }
        if anthropic && let Some(beta) = headers.get("anthropic-beta") {
            req = req.header("anthropic-beta", beta.clone());
        }
        if let Some(ua) = headers.get(header::USER_AGENT) {
            req = req.header(header::USER_AGENT, ua.clone());
        }
        // ここから先は、どこで終わっても（頼んだ側が切っても）1 行を記録する
        let call = Call {
            app: ctx.app.clone(),
            rec,
            price: cand.price,
            started,
            done: false,
        };
        // 0 円のモデルは、次の候補があれば答え始め（応答の頭）を待つ長さを切る。Gemini が 5 分黙ったまま、
        // 会話が「中継につながりませんでした」で終わっていた（2026-12-08）
        let sent = if more && cand.price.miss == 0.0 && cand.price.output == 0.0 {
            match tokio::time::timeout(FREE_HEAD_WAIT, req.send()).await {
                Ok(r) => r,
                Err(_) => {
                    tracing::warn!("中継: {} が {} 秒答え始めないので次を試します", cand.route.provider, FREE_HEAD_WAIT.as_secs());
                    call.fail("timeout");
                    note_fail("timeout");
                    if first_fail.is_none() {
                        first_fail = Some(Fail::Refuse(StatusCode::GATEWAY_TIMEOUT, "altair_network", MSG_NETWORK));
                    }
                    continue;
                }
            }
        } else {
            req.send().await
        };
        let resp = match sent {
            Ok(r) => r,
            Err(e) => {
                tracing::warn!("中継: {} につながりません: {e}", cand.route.provider);
                call.fail("network");
                note_fail("network");
                if first_fail.is_none() {
                    first_fail = Some(Fail::Refuse(
                        StatusCode::BAD_GATEWAY,
                        "altair_network",
                        MSG_NETWORK,
                    ));
                }
                continue;
            }
        };
        let status = resp.status();
        let pass = pass_headers(resp.headers());
        if !status.is_success() {
            let text = read_capped(resp, ERROR_MAX).await;
            let kind = classify_upstream_error(status.as_u16(), &text);
            tracing::warn!(
                "中継: {} が {} を返しました（{}）: {}",
                cand.route.provider,
                status.as_u16(),
                kind.unwrap_or("待てば直る"),
                error_summary(&text)
            );
            if let Some(kind) = kind {
                call.fail(kind);
                note_fail(kind);
                if kind == "balance" && cand.route.provider == "deepseek" {
                    let app = ctx.app.clone();
                    tokio::spawn(async move {
                        crate::notify::balance_empty(&app, crate::now_ms()).await;
                    });
                }
                // 残高・鍵・一日の上限は、OpenCode がやり直し続けないよう 402 にする。
                // 0 円のモデルがあれば先にそちらを試す
                if first_fail.is_none() {
                    first_fail = Some(Fail::Refuse(
                        StatusCode::PAYMENT_REQUIRED,
                        "altair_stop",
                        fatal_message(kind),
                    ));
                }
                if more {
                    continue;
                }
                return fail_response(first_fail.take().unwrap());
            }
            call.fail(&format!("http_{}", status.as_u16()));
            note_fail(&format!("http_{}", status.as_u16()));
            // 待てば直る失敗（429・混雑）と、残高・鍵・一日の上限は、次の 0 円のモデルを試す。
            // 頼みの誤り（400 など）は、モデルを替えても直らないのでそのまま返す
            if retryable_status(status) {
                if first_fail.is_none() {
                    first_fail = Some(Fail::Response(status, pass, text));
                }
                if more {
                    continue;
                }
                return fail_response(first_fail.take().unwrap());
            }
            // 0 円のモデルの失敗（モデルが入っていない 404 など）では、いつものモデルが使えなかった理由を隠さないよう、
            // 最初の失敗を返す（2026-12-03：残高切れなのに「model not found」と出ていた）
            if i > 0
                && let Some(fail) = first_fail.take()
            {
                if more {
                    first_fail = Some(fail);
                    continue;
                }
                return fail_response(fail);
            }
            return (status, pass, Body::from(text)).into_response();
        }
        // 予備のモデルが答えた（いつものモデルは使えなかった）
        if !is_primary {
            if let (Some(c), Ok(mut m)) = (conversation.as_deref(), ctx.app.relay_sticky.lock()) {
                m.insert(c.to_string(), (cand_id.clone(), crate::now_ms()));
            }
            task_event(
                crate::ai::events::FALLBACK,
                crate::ai::events::fallback_body(
                    &primary_id,
                    &cand_id,
                    first_reason.as_deref().unwrap_or(""),
                ),
            );
        }
        let tap = Tap {
            inner: resp.bytes_stream().boxed(),
            anthropic,
            head: Vec::new(),
            buf: Vec::new(),
            stream,
            overflow: false,
            call: Some(call),
        };
        return (status, pass, Body::from_stream(tap)).into_response();
    }
    fail_response(first_fail.unwrap_or(Fail::Refuse(
        StatusCode::BAD_GATEWAY,
        "altair_network",
        MSG_NETWORK,
    )))
}

/// 0 円のモデルの料金（ローカルと、0 円と確かめた予備のモデル）
const ZERO_PRICE: Price = Price {
    hit: 0.0,
    miss: 0.0,
    output: 0.0,
    cache_write: 0.0,
    peak_multiplier: 1.0,
    long_from: 0,
    long_multiplier: 1.0,
};

/// この頼みに要るもの：道具（tools があれば）と窓の長さ（本文の長さからの見積り＋書く長さ）。
/// トークンは本文のバイト数の 1/3 と見る（日本語は 1 文字 3 バイトでほぼ 1 トークン、英語では多めに出る＝安全側）。
/// 書く長さを決めていない頼みは 1,024 と見る（会話の 1 回の答え）
pub(crate) fn needs_of(json: &Value, body_len: usize) -> crate::ai::capability::Needs {
    let tools = json["tools"].as_array().is_some_and(|t| !t.is_empty());
    let out = json["max_tokens"]
        .as_u64()
        .or_else(|| json["max_completion_tokens"].as_u64())
        .unwrap_or(1024)
        .min(32_768) as u32;
    let input = u32::try_from(body_len / 3).unwrap_or(u32::MAX);
    crate::ai::capability::Needs {
        tools,
        context_tokens: Some(input.saturating_add(out)),
        ..Default::default()
    }
}

/// 0 円のモデルへ切り替える 1 つの候補
struct Candidate {
    route: Route,
    model: String,
    price: Price,
    key: String,
}

enum Fail {
    Refuse(StatusCode, &'static str, &'static str),
    Response(StatusCode, HeaderMap, Vec<u8>),
}

fn fail_response(fail: Fail) -> Response {
    match fail {
        Fail::Refuse(status, kind, message) => refuse(status, kind, message),
        Fail::Response(status, headers, body) => {
            (status, headers, Body::from(body)).into_response()
        }
    }
}

/// 待てば直る（ほかのモデルを試す価値がある）状態か
fn retryable_status(status: StatusCode) -> bool {
    status == StatusCode::TOO_MANY_REQUESTS
        || status == StatusCode::REQUEST_TIMEOUT
        || status.is_server_error()
}

/// 能力の表で「この PC から出ない」と確かめたローカルのモデルか（`model` は `local/` を除いた名前）
fn is_local_model(
    table: &std::collections::BTreeMap<String, crate::ai::capability::ModelCaps>,
    model: &str,
) -> bool {
    // 名前だけで Ollama のクラウドのモデルと分かるものは、古い記録が「ローカル」でも送らない
    if crate::ai::capability::ollama_remote(model, &serde_json::Value::Null) {
        return false;
    }
    table.get(&format!("local/{model}")).is_some_and(|m| {
        m.location == crate::ai::capability::Location::Local
            && m.data == crate::ai::capability::DataPolicy::Local
    })
}

/// 外のモデル（いつものモデル・外の 0 円モデル）に送ってよいか。送り先が「制限なし」のときだけ。
/// 作業はそのリポジトリ、会話は結びついたリポジトリ（あれば）、Altair の作業の前の頼み（分ける）はヘッダーのリポジトリで決める。
/// どれでもない頼み（OpenCode がセッションを付けなかったなど）は、外へ出さない作業が動いている間は外へ送らない（2026-12-04 の見直し）
fn allow_external_fallback(
    app: &AppState,
    task: Option<&TaskBudget>,
    conversation: Option<&str>,
    repo_header: Option<&str>,
) -> bool {
    let repo_id = match (task, conversation, repo_header) {
        (Some(task), _, _) => app
            .store
            .task(&task.id)
            .ok()
            .flatten()
            .and_then(|t| t.repo_id),
        (None, Some(id), _) => app
            .store
            .conversation(id)
            .ok()
            .flatten()
            .and_then(|c| c.repo_id),
        // ヘッダーのリポジトリが見つからなければ外へ出さない（印の付け間違いで漏らさない）
        (None, None, Some(r)) => {
            return app
                .store
                .repo(r)
                .ok()
                .flatten()
                .is_some_and(|repo| repo.destination == "open");
        }
        (None, None, None) => return !local_only_task_running(app),
    };
    match repo_id.and_then(|id| app.store.repo(&id).ok().flatten()) {
        Some(repo) => repo.destination == "open",
        None => true,
    }
}

/// 外へ出さない設定のリポジトリの作業が終わっていないか（計画の承認待ち・止めて聞いている・取り込み中なども。
/// その間も OpenCode がセッションを付けずに題名づけなどを頼むことがある）
fn local_only_task_running(app: &AppState) -> bool {
    app.store
        .tasks(Some("altair"), None)
        .unwrap_or_default()
        .iter()
        .filter(|t| crate::work::UNFINISHED.contains(&t.status.as_str()))
        .filter_map(|t| t.repo_id.as_deref())
        .filter_map(|r| app.store.repo(r).ok().flatten())
        .any(|r| r.destination != "open")
}

/// フォールバックに使ってよい 0 円のモデルか（G-5）。
/// ローカル、OpenRouter の無料（`:free`）、または設定の料金表で 0 円と分かっているものだけ。
/// 有料・分からないものは 0 円として扱わない
fn is_free_model(
    provider: &str,
    model: &str,
    prices: &std::collections::BTreeMap<String, Price>,
) -> bool {
    if provider == "local" || model.ends_with(":free") {
        return true;
    }
    let id = format!("{provider}/{model}");
    // 料金表に値があればそれに従う（無料枠のプロバイダーでも、請求を有効にした鍵の値を書いたら有料）。なければ無料枠の決まり
    match prices.get(&id) {
        Some(p) => p.hit == 0.0 && p.miss == 0.0 && p.output == 0.0 && p.cache_write == 0.0,
        None => pricing::free_by_rule(&id),
    }
}

/// 上限に達しているか。作業の上限（なければ設定の既定）と、月の上限（日本時間の月。API の分だけで、月額の契約は入れない）
fn over_budget(
    app: &AppState,
    s: &Settings,
    task: Option<&TaskBudget>,
    at_ms: i64,
) -> crate::Result<Option<&'static str>> {
    let rate = s.yen_per_usd;
    // レートが 0・負・数でないと、円にした額がどの上限にも達しなくなるので、止める側に倒す
    if !(rate.is_finite() && rate > 0.0) {
        return Ok(Some("bad_rate"));
    }
    if let Some(t) = task {
        let limit = t.limit_yen.unwrap_or(i64::from(s.budget.task_yen));
        if t.spent_usd * rate >= limit as f64 {
            return Ok(Some("task_cap"));
        }
    }
    let (y, m) = clock::month_jst(at_ms);
    let (from, to) = clock::month_range_jst(y, m);
    if app.store.api_usd_between(from, to)? * rate >= f64::from(s.budget.monthly_yen) {
        return Ok(Some("month_cap"));
    }
    Ok(None)
}

async fn models(ctx: &Ctx, route: &Route) -> Response {
    let Some(key) = (ctx.keys)(&route.credential) else {
        return refuse(StatusCode::PAYMENT_REQUIRED, "altair_stop", MSG_NO_KEY);
    };
    match ctx
        .client
        .get(format!("{}/models", route.upstream.trim_end_matches('/')))
        .pipe_auth(route, &key)
        .send()
        .await
    {
        Ok(resp) => {
            let status = resp.status();
            let pass = pass_headers(resp.headers());
            let body = read_capped(resp, JSON_MAX).await;
            (status, pass, Body::from(body)).into_response()
        }
        Err(e) => {
            tracing::warn!("中継: {} につながりません: {e}", route.provider);
            refuse(StatusCode::BAD_GATEWAY, "altair_network", MSG_NETWORK)
        }
    }
}

/// 上流の鍵の付け方。Claude は x-api-key と版のヘッダー、ほかは Bearer
trait PipeAuth {
    fn pipe_auth(self, route: &Route, key: &str) -> Self;
}

impl PipeAuth for reqwest::RequestBuilder {
    fn pipe_auth(self, route: &Route, key: &str) -> Self {
        if route.provider == ANTHROPIC {
            self.header("x-api-key", key)
                .header("anthropic-version", ANTHROPIC_VERSION)
        } else {
            self.bearer_auth(key)
        }
    }
}

/// 中継が作る断り（OpenAI 形式の `{"error": {"message", "type"}}`）
fn refuse(status: StatusCode, kind: &'static str, message: &'static str) -> Response {
    (
        status,
        Json(json!({ "error": { "message": message, "type": kind } })),
    )
        .into_response()
}

/// 上流の答えのヘッダーのうち、OpenCode に返すもの
fn pass_headers(from: &HeaderMap) -> HeaderMap {
    let mut out = HeaderMap::new();
    for name in [
        header::CONTENT_TYPE,
        header::RETRY_AFTER,
        HeaderName::from_static("retry-after-ms"),
    ] {
        if let Some(v) = from.get(&name) {
            out.insert(name, v.clone());
        }
    }
    out
}

async fn read_capped(mut resp: reqwest::Response, max: usize) -> Vec<u8> {
    let mut out = Vec::new();
    while let Ok(Some(chunk)) = resp.chunk().await {
        let room = max - out.len();
        if chunk.len() >= room {
            out.extend_from_slice(&chunk[..room]);
            break;
        }
        out.extend_from_slice(&chunk);
    }
    out
}

/// 動作の記録に書く、上流の失敗の文（短くする。記録は鍵らしい文字を伏せて書く）
fn error_summary(body: &[u8]) -> String {
    let text = String::from_utf8_lossy(body);
    let message = serde_json::from_str::<Value>(&text)
        .ok()
        .and_then(|v| v["error"]["message"].as_str().map(String::from));
    message
        .unwrap_or_else(|| text.into_owned())
        .chars()
        .take(160)
        .collect()
}

/// 上流の失敗のうち、待っても直らないもの（作業の出来とは関係ない）を見分ける。
/// DeepSeek の残高切れは 402。Moonshot の残高切れは 429 などで、type が exceeded_current_quota_error になる
pub fn classify_upstream_error(status: u16, body: &[u8]) -> Option<&'static str> {
    let text = String::from_utf8_lossy(body);
    let (kind, message) = match serde_json::from_str::<Value>(&text) {
        Ok(v) => {
            let e = &v["error"];
            let kind = e["type"]
                .as_str()
                .or_else(|| e["code"].as_str())
                .unwrap_or_default()
                .to_lowercase();
            (
                kind,
                e["message"]
                    .as_str()
                    .map_or_else(|| text.to_lowercase(), str::to_lowercase),
            )
        }
        Err(_) => (String::new(), text.to_lowercase()),
    };
    match status {
        401 => return Some("auth"),
        402 => return Some("balance"),
        _ => {}
    }
    // Claude はクレジットが尽きると 400 で「credit balance is too low」と返す
    if status == 400 && message.contains("credit balance") {
        return Some("balance");
    }
    const MONEY: [&str; 6] = [
        "quota",
        "suspend",
        "balance",
        "billing",
        "insufficient",
        "recharge",
    ];
    if (status == 429 || status == 403)
        && (kind.contains("quota") || MONEY.iter().any(|w| message.contains(w)))
    {
        return Some("balance");
    }
    let tpd = message
        .split(|c: char| !c.is_ascii_alphanumeric())
        .any(|w| w == "tpd");
    if status == 429 && (tpd || message.contains("per day") || message.contains("daily")) {
        return Some("daily_limit");
    }
    None
}

/// 流す答え（SSE）から、最後に出てきた使った量を探す。途中で切れた行は読まない
pub fn last_usage_from_sse(buf: &[u8]) -> Option<Value> {
    let text = String::from_utf8_lossy(buf);
    text.lines().rev().find_map(|line| {
        let data = line.strip_prefix("data:")?.trim();
        let v = serde_json::from_str::<Value>(data).ok()?;
        v.get("usage").filter(|u| u.is_object()).cloned()
    })
}

fn record(app: &AppState, rec: &UsageRecord) {
    if let Err(e) = app.store.record_usage(rec) {
        tracing::error!("中継: 支出の記録を書けません: {e}");
    }
}

/// 上流へ送った 1 回の呼び出し。どう終わっても 1 行だけ記録する（落としたら「途中で切れた」）
struct Call {
    app: Shared,
    rec: UsageRecord,
    price: Price,
    started: Instant,
    done: bool,
}

impl Call {
    fn finish(mut self, usage: Option<Usage>, aborted: bool) {
        match usage {
            Some(u) => {
                self.rec.usd = pricing::call_cost_usd(&self.price, &u, self.rec.peak);
                self.rec.usage = u;
                self.rec.status = "ok";
            }
            // 使った量が返らなかった（上流では払っているかもしれない。残高と突き合わせる）
            None => {
                self.rec.status = "uncounted";
                self.rec.note = Some(if aborted { "aborted" } else { "no_usage" }.into());
            }
        }
        self.write();
    }

    fn fail(mut self, note: &str) {
        self.rec.status = "error";
        self.rec.note = Some(note.to_string());
        self.write();
    }

    fn write(&mut self) {
        self.done = true;
        self.rec.ms = self.started.elapsed().as_millis() as i64;
        record(&self.app, &self.rec);
    }
}

impl Drop for Call {
    fn drop(&mut self) {
        if !self.done {
            self.rec.status = "uncounted";
            self.rec.note = Some("aborted".into());
            self.write();
        }
    }
}

/// 上流の答えをそのまま流しながら、使った量を読むために後ろを残す
struct Tap {
    inner: BoxStream<'static, reqwest::Result<Bytes>>,
    /// Claude の答え（使った入力の数は最初の message_start に来るので、頭も残す）
    anthropic: bool,
    head: Vec<u8>,
    buf: Vec<u8>,
    stream: bool,
    overflow: bool,
    call: Option<Call>,
}

impl Tap {
    fn keep(&mut self, chunk: &[u8]) {
        if self.stream && self.anthropic && self.head.len() < SSE_TAIL {
            let room = SSE_TAIL - self.head.len();
            self.head.extend_from_slice(&chunk[..chunk.len().min(room)]);
        }
        if self.stream {
            self.buf.extend_from_slice(chunk);
            if self.buf.len() > 2 * SSE_TAIL {
                let cut = self.buf.len() - SSE_TAIL;
                self.buf.drain(..cut);
            }
        } else if !self.overflow {
            if self.buf.len() + chunk.len() > JSON_MAX {
                self.overflow = true;
                self.buf = Vec::new();
            } else {
                self.buf.extend_from_slice(chunk);
            }
        }
    }

    fn finish(&mut self, aborted: bool) {
        let Some(call) = self.call.take() else { return };
        let usage = if self.stream && self.anthropic {
            let mut all = self.head.clone();
            all.push(b'\n');
            all.extend_from_slice(&self.buf);
            pricing::anthropic_usage_from_sse(&all)
        } else if self.stream {
            last_usage_from_sse(&self.buf)
        } else if self.overflow {
            None
        } else {
            serde_json::from_slice::<Value>(&self.buf)
                .ok()
                .and_then(|v| v.get("usage").filter(|u| u.is_object()).cloned())
        };
        let split = if self.anthropic {
            pricing::split_anthropic_usage
        } else {
            pricing::split_usage
        };
        call.finish(usage.as_ref().and_then(split), aborted);
    }
}

impl Stream for Tap {
    type Item = std::io::Result<Bytes>;

    fn poll_next(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Option<Self::Item>> {
        match self.inner.poll_next_unpin(cx) {
            Poll::Pending => Poll::Pending,
            Poll::Ready(Some(Ok(chunk))) => {
                self.keep(&chunk);
                Poll::Ready(Some(Ok(chunk)))
            }
            Poll::Ready(Some(Err(e))) => {
                self.finish(true);
                Poll::Ready(Some(Err(std::io::Error::other(e))))
            }
            // 記録してから終わりを返す（頼んだ側が終わりを受け取る前に、記録は済んでいる）
            Poll::Ready(None) => {
                self.finish(false);
                Poll::Ready(None)
            }
        }
    }
}

impl Drop for Tap {
    /// 頼んだ側が途中で切ると、ここに来る。上流への接続も、inner を落とすことで切れる
    fn drop(&mut self) {
        self.finish(true);
    }
}
