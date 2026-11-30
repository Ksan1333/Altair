//! OpenCode（`opencode serve`。1.19.6 に固定）を子プロセスで動かし、V1 の API と出来事の流れでつなぐ（仕様書 6・11・13 章）。
//!
//! - 起こすのは使うときだけ（[`OpenCode::ensure`]）。止まっていたら起こし直す。起こし直すと、答えを待っていた承認は答えられなくなる
//! - `127.0.0.1` の番号は OpenCode に選ばせ、起動の行（`listening on …`）から読む。パスワードは起動ごと
//! - Windows では Job に入れ、Altair が終わる（落ちる）と OpenCode とその子（bash・テストのコマンド）もまとめて止まる
//! - 窓は出さない（`CREATE_NO_WINDOW`）。OpenCode の記録は `<データ>\opencode\serve.log`（起動ごとに書き直す）
//! - 出来事は作業のフォルダーごとに購読する（[`OpenCode::watch`]）。承認の要求は `approvals` に記録し、画面から答える

pub mod client;
pub mod config;
pub mod env;
#[cfg(windows)]
mod job;

pub use client::{Client, ClientError, Event};

use crate::db::Approval;
use crate::server::{AppState, Shared};
use serde::Serialize;
use serde_json::{Value, json};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::{Arc, RwLock, Weak};
use std::time::Duration;
use tokio::io::{AsyncBufReadExt, AsyncRead, AsyncWriteExt, BufReader};
use tokio::process::{Child, Command};
use tokio::sync::{Mutex, broadcast, mpsc, oneshot};
use tokio::task::JoinHandle;

/// Altair が動かす OpenCode の版。ほかの版では起こさない（API が試験的で、版ごとに変わるため。13 章）
pub const OPENCODE_VERSION: &str = "1.19.6";
/// Altair 用のエージェントの名前（設定の agent.altair）
pub const AGENT: &str = "altair";
const START_WAIT: Duration = Duration::from_secs(60);
const CONNECT_WAIT: Duration = Duration::from_secs(15);

/// 窓を出さずに起こす（Windows の CREATE_NO_WINDOW）
#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// OpenCode の exe を Altair が置く場所（設定の `opencodePath` が空のとき）。ripgrep も同じフォルダーに置く
pub fn default_bin(data_dir: &Path) -> PathBuf {
    data_dir.join("opencode").join("bin").join(if cfg!(windows) { "opencode.exe" } else { "opencode" })
}

/// 起こし方
#[derive(Debug, Clone)]
pub struct LaunchPlan {
    pub bin: PathBuf,
    /// OpenCode のデータの場所（`<データ>\opencode`。設定・データ・キャッシュ・フックを止める空のフォルダー・serve.log）
    pub root: PathBuf,
    /// Git Bash。Windows で None なら起こさない
    pub shell: Option<PathBuf>,
    /// PATH の前に足すフォルダー（ripgrep）
    pub bin_dir: Option<PathBuf>,
    /// プロバイダー（宛先はモデルへの中継）
    pub providers: Vec<config::ProviderLink>,
    /// 外へ出してよいか（16 章で決めるまでは false）
    pub allow_net: bool,
    /// Web の取得：ask・allow・deny
    pub webfetch: String,
}

impl LaunchPlan {
    /// 本番の形：exe は設定の場所か Altair が置いた場所、プロバイダーはモデルへの中継
    pub fn production(data_dir: &Path, opencode_path: &str, allow_net: bool, relay: &crate::relay::RunningRelay) -> Self {
        let bin = if opencode_path.trim().is_empty() { default_bin(data_dir) } else { PathBuf::from(opencode_path.trim()) };
        let providers = crate::relay::default_routes()
            .into_iter()
            .map(|r| config::ProviderLink { base_url: relay.base_url(&r.provider), api_key: relay.token().to_string(), id: r.provider })
            .collect();
        Self {
            bin_dir: default_bin(data_dir).parent().map(Path::to_path_buf),
            bin,
            root: data_dir.join("opencode"),
            shell: if cfg!(windows) { env::git_bash_path() } else { None },
            providers,
            allow_net,
            webfetch: "ask".into(),
        }
    }
}

/// 今の様子（設定の画面に出す）
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "state", rename_all = "camelCase")]
pub enum Status {
    /// まだ起こしていない・止めた
    Stopped,
    Starting,
    /// pid は OpenCode のプロセスの番号
    Running { port: u16, pid: u32 },
    /// 起こせなかった（exe がない・版が違う・Git Bash がないなど）。message は画面にそのまま出す
    Failed { message: String },
}

/// 承認への答え
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reply {
    Once,
    Reject,
}

#[derive(Debug, PartialEq, Eq)]
pub enum ReplyError {
    /// もう答えてある（ほかの端末か OpenCode で）
    Decided,
    /// OpenCode が起動し直したか止まっていて、もう答えられない
    Gone,
    /// OpenCode につながらない（待つ形に戻した）
    Failed(String),
}

struct Running {
    child: Child,
    client: Client,
    #[cfg(windows)]
    _job: Option<job::Job>,
    /// 作業のフォルダー → 出来事を読む仕事
    watchers: HashMap<String, JoinHandle<()>>,
}

impl Running {
    fn alive(&mut self) -> bool {
        matches!(self.child.try_wait(), Ok(None))
    }

    async fn shutdown(mut self) {
        for (_, h) in self.watchers.drain() {
            h.abort();
        }
        // Job を閉じると、OpenCode の子（bash など）もまとめて止まる
        #[cfg(windows)]
        drop(self._job.take());
        let _ = self.child.start_kill();
        let _ = tokio::time::timeout(Duration::from_secs(5), self.child.wait()).await;
    }
}

/// OpenCode を 1 つ持つ。いくつもの作業（worktree）を 1 つの OpenCode で回す
pub struct OpenCode {
    app: Weak<AppState>,
    plan: LaunchPlan,
    running: Mutex<Option<Running>>,
    status: RwLock<Status>,
    events: broadcast::Sender<Event>,
}

impl OpenCode {
    pub fn new(app: &Shared, plan: LaunchPlan) -> Arc<Self> {
        let (events, _) = broadcast::channel(512);
        Arc::new(Self { app: Arc::downgrade(app), plan, running: Mutex::new(None), status: RwLock::new(Status::Stopped), events })
    }

    pub fn status(&self) -> Status {
        self.status.read().unwrap_or_else(|e| e.into_inner()).clone()
    }

    fn set_status(&self, s: Status) {
        *self.status.write().unwrap_or_else(|e| e.into_inner()) = s;
    }

    /// 出来事を受け取る（画面に流すなど）。購読したフォルダーの出来事だけが来る
    pub fn subscribe(&self) -> broadcast::Receiver<Event> {
        self.events.subscribe()
    }

    /// 動いていればその API を、止まっていれば起こしてから返す。起こせなければ画面に出す文
    pub async fn ensure(&self) -> Result<Client, String> {
        let mut g = self.running.lock().await;
        if let Some(r) = g.as_mut() {
            if r.alive() {
                return Ok(r.client.clone());
            }
            tracing::warn!("OpenCode が止まっていたので起こし直します");
            if let Some(r) = g.take() {
                r.shutdown().await;
            }
        }
        self.set_status(Status::Starting);
        match self.launch().await {
            Ok((r, port)) => {
                let client = r.client.clone();
                let pid = r.child.id().unwrap_or(0);
                *g = Some(r);
                self.set_status(Status::Running { port, pid });
                if let Some(app) = self.app.upgrade() {
                    match app.store.drop_pending_approvals() {
                        Ok(0) => {}
                        Ok(n) => tracing::info!("OpenCode を起こし直したので、答えを待っていた承認 {n} 件はもう答えられません"),
                        Err(e) => tracing::error!("承認を片づけられません: {e}"),
                    }
                }
                Ok(client)
            }
            Err(message) => {
                tracing::error!("OpenCode を起こせません: {message}");
                self.set_status(Status::Failed { message: message.clone() });
                Err(message)
            }
        }
    }

    /// 止める（Altair が終わるときなど）
    pub async fn stop(&self) {
        if let Some(r) = self.running.lock().await.take() {
            r.shutdown().await;
            tracing::info!("OpenCode を止めました");
        }
        self.set_status(Status::Stopped);
    }

    /// 作業のフォルダーの出来事を読み始める（もう読んでいれば何もしない）。つながるまで待つので、
    /// このあとに頼めば出来事を取りこぼさない
    pub async fn watch(&self, directory: &str) -> Result<(), String> {
        let client = self.ensure().await?;
        let (ready_tx, ready_rx) = oneshot::channel();
        {
            let mut g = self.running.lock().await;
            let Some(r) = g.as_mut() else { return Err("OpenCode が止まりました".into()) };
            if r.watchers.get(directory).is_some_and(|h| !h.is_finished()) {
                return Ok(());
            }
            let task = tokio::spawn(watch_loop(client, directory.to_string(), self.app.clone(), self.events.clone(), ready_tx));
            r.watchers.insert(directory.to_string(), task);
        }
        match tokio::time::timeout(CONNECT_WAIT, ready_rx).await {
            Ok(Ok(())) => Ok(()),
            _ => Err("OpenCode の出来事の流れにつながりません".into()),
        }
    }

    /// 承認に答える。先に DB に書いて（2 つの端末から同時に答えても 1 つだけ通す）、OpenCode に伝える
    pub async fn reply(&self, approval: &Approval, reply: Reply, message: Option<&str>, by: &str) -> Result<(), ReplyError> {
        let app = self.app.upgrade().ok_or(ReplyError::Gone)?;
        let status = if reply == Reply::Once { "once" } else { "rejected" };
        if !app.store.decide_approval(approval.id, status, by).map_err(|e| ReplyError::Failed(e.to_string()))? {
            return Err(ReplyError::Decided);
        }
        let client = {
            let mut g = self.running.lock().await;
            match g.as_mut() {
                Some(r) => r.alive().then(|| r.client.clone()),
                None => None,
            }
        };
        let Some(client) = client else {
            let _ = app.store.drop_approval(approval.id);
            return Err(ReplyError::Gone);
        };
        let directory = approval.body["directory"].as_str().unwrap_or_default();
        let word = if reply == Reply::Once { "once" } else { "reject" };
        match client.reply_permission(&approval.request_id, directory, word, message).await {
            Ok(()) => {
                tracing::info!("承認 {} に {by} が答えました（{status}）", approval.id);
                Ok(())
            }
            Err(ClientError::Status { status: 404, .. }) => {
                let _ = app.store.drop_approval(approval.id);
                Err(ReplyError::Gone)
            }
            Err(e) => {
                let _ = app.store.reopen_approval(approval.id);
                Err(ReplyError::Failed(e.to_string()))
            }
        }
    }

    async fn launch(&self) -> Result<(Running, u16), String> {
        let p = &self.plan;
        if !p.bin.is_file() {
            return Err(format!("OpenCode（{OPENCODE_VERSION}）が見つかりません。{} に置くか、設定で場所を指定してください", p.bin.display()));
        }
        if cfg!(windows) && p.shell.is_none() {
            return Err("Git Bash（Git for Windows の bin\\bash.exe）が見つかりません。OpenCode が PowerShell を使うと、許したテストのコマンドが断られます".into());
        }
        for dir in [p.root.clone(), env::hooks_dir(&p.root)] {
            std::fs::create_dir_all(&dir).map_err(|e| format!("{} を作れません: {e}", dir.display()))?;
        }
        let password = crate::server::auth::new_secret();
        let config_json = config::opencode_config(&p.providers, config::DEFAULT_MODEL, &[], &p.webfetch).to_string();
        let vars = env::child_env(
            std::env::vars_os(),
            &env::EnvPlan {
                root: &p.root,
                password: &password,
                config_json: &config_json,
                shell: p.shell.as_deref(),
                bin_dir: p.bin_dir.as_deref(),
                allow_net: p.allow_net,
            },
        );

        // 版を確かめる
        let out = tokio::time::timeout(Duration::from_secs(30), command(p, &vars).arg("--version").stdout(Stdio::piped()).stderr(Stdio::null()).output())
            .await
            .map_err(|_| "OpenCode の版を読めません（時間切れ）".to_string())?
            .map_err(|e| format!("OpenCode を動かせません: {e}"))?;
        let version = String::from_utf8_lossy(&out.stdout).trim().to_string();
        if version != OPENCODE_VERSION {
            return Err(format!("OpenCode の版が {version} です。Altair は {OPENCODE_VERSION} だけで動かします（API が版ごとに変わるため）"));
        }

        let mut child = command(p, &vars)
            .args(["serve", "--port", "0", "--hostname", "127.0.0.1", "--print-logs", "--log-level", "INFO"])
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true)
            .spawn()
            .map_err(|e| format!("OpenCode を起こせません: {e}"))?;
        #[cfg(windows)]
        let job = job::Job::kill_on_close().filter(|j| child.raw_handle().is_some_and(|h| j.assign(h)));
        #[cfg(windows)]
        if job.is_none() {
            tracing::warn!("OpenCode を Job に入れられませんでした（Altair が落ちると、OpenCode が残ることがあります）");
        }

        let log_path = p.root.join("serve.log");
        let log = tokio::fs::File::create(&log_path).await.map_err(|e| format!("{} を作れません: {e}", log_path.display()))?;
        let log = Arc::new(Mutex::new(log));
        let (url_tx, mut url_rx) = mpsc::channel::<String>(1);
        if let Some(out) = child.stdout.take() {
            tokio::spawn(copy_lines(out, log.clone(), Some(url_tx)));
        }
        if let Some(err) = child.stderr.take() {
            tokio::spawn(copy_lines(err, log.clone(), None));
        }
        let url = match tokio::time::timeout(START_WAIT, url_rx.recv()).await {
            Ok(Some(url)) => url,
            _ => {
                let _ = child.start_kill();
                return Err(format!("OpenCode が起動しません（{} を見てください）", log_path.display()));
            }
        };
        let port = url.rsplit(':').next().and_then(|s| s.parse().ok()).unwrap_or(0);
        let client = Client::new(&url, &password);
        client.health().await.map_err(|e| format!("OpenCode が答えません: {e}"))?;
        tracing::info!("OpenCode {OPENCODE_VERSION} を起こしました（127.0.0.1:{port}）");
        let running = Running {
            child,
            client,
            #[cfg(windows)]
            _job: job,
            watchers: HashMap::new(),
        };
        Ok((running, port))
    }
}

fn command(p: &LaunchPlan, vars: &[(std::ffi::OsString, std::ffi::OsString)]) -> Command {
    let mut c = Command::new(&p.bin);
    c.current_dir(&p.root).env_clear().envs(vars.iter().map(|(k, v)| (k, v))).stdin(Stdio::null());
    #[cfg(windows)]
    c.creation_flags(CREATE_NO_WINDOW);
    c
}

/// 子の出力を serve.log に写す。url があれば、起動の行（`listening on http://127.0.0.1:N`）の URL を 1 度だけ送る
async fn copy_lines(from: impl AsyncRead + Unpin, log: Arc<Mutex<tokio::fs::File>>, mut url: Option<mpsc::Sender<String>>) {
    let mut lines = BufReader::new(from).lines();
    while let Ok(Some(line)) = lines.next_line().await {
        if let Some(tx) = url.take() {
            match listening_url(&line) {
                Some(u) => {
                    let _ = tx.send(u).await;
                }
                None => url = Some(tx),
            }
        }
        let mut f = log.lock().await;
        let _ = f.write_all(line.as_bytes()).await;
        let _ = f.write_all(b"\n").await;
    }
}

/// 起動の行から URL を読む（127.0.0.1 のものだけ）
pub fn listening_url(line: &str) -> Option<String> {
    let at = line.find("listening on http://127.0.0.1:")?;
    let url = &line[at + "listening on ".len()..];
    let end = url["http://127.0.0.1:".len()..].find(|c: char| !c.is_ascii_digit()).map_or(url.len(), |i| i + "http://127.0.0.1:".len());
    let url = &url[..end];
    (url.len() > "http://127.0.0.1:".len()).then(|| url.to_string())
}

/// 1 つのフォルダーの出来事を読み続ける。流れが切れたらつなぎ直し、OpenCode が答えなくなったら終わる
async fn watch_loop(client: Client, directory: String, app: Weak<AppState>, events: broadcast::Sender<Event>, ready: oneshot::Sender<()>) {
    let mut ready = Some(ready);
    loop {
        let (tx, mut rx) = mpsc::channel::<Event>(256);
        let reader = {
            let (client, directory) = (client.clone(), directory.clone());
            tokio::spawn(async move { client.stream_events(&directory, &tx).await })
        };
        while let Some(ev) = rx.recv().await {
            if ev.kind == "server.connected"
                && let Some(r) = ready.take()
            {
                let _ = r.send(());
            }
            if let Some(app) = app.upgrade() {
                handle_event(&app, &ev);
            }
            let _ = events.send(ev);
        }
        if let Ok(Err(e)) = reader.await {
            tracing::warn!("OpenCode の出来事の流れが切れました: {e}");
        }
        tokio::time::sleep(Duration::from_secs(1)).await;
        if client.health().await.is_err() {
            return;
        }
    }
}

/// 出来事を DB に写す（承認の要求と答え、作業の終わりと失敗）
pub(crate) fn handle_event(app: &AppState, ev: &Event) {
    let session = ev.session_id();
    let task = session.and_then(|s| app.store.task_by_session(s).ok().flatten()).map(|t| t.id);
    let result = match ev.kind.as_str() {
        "permission.asked" => {
            let p = &ev.props;
            let Some(request_id) = p["id"].as_str() else { return };
            let kind = p["permission"].as_str().unwrap_or("unknown");
            let mut body = json!({ "directory": ev.directory, "patterns": p["patterns"] });
            for key in ["command", "filepath", "url"] {
                if let Some(v) = p["metadata"][key].as_str() {
                    body[key] = json!(cut(v, 2000));
                }
            }
            app.store.add_approval(task.as_deref(), session, request_id, kind, &body).and_then(|id| match (id, &task) {
                (Some(id), Some(t)) => {
                    tracing::info!("承認を待っています（{kind}。作業 {t}）");
                    app.store.add_task_event(t, "approval.asked", &json!({ "approvalId": id, "kind": kind }))
                }
                _ => Ok(()),
            })
        }
        "permission.replied" => {
            let status = match ev.props["reply"].as_str() {
                Some("once") => "once",
                Some("always") => "always",
                _ => "rejected",
            };
            ev.props["requestID"].as_str().map_or(Ok(()), |r| app.store.approval_replied(r, status).map(|_| ()))
        }
        "session.error" => task.as_deref().map_or(Ok(()), |t| {
            let e = &ev.props["error"];
            let message = e["data"]["message"].as_str().unwrap_or_default();
            app.store.add_task_event(t, "session.error", &json!({ "name": e["name"], "message": cut(message, 300) }))
        }),
        "session.idle" => task.as_deref().map_or(Ok(()), |t| app.store.add_task_event(t, "session.idle", &Value::Null)),
        _ => Ok(()),
    };
    if let Err(e) = result {
        tracing::error!("OpenCode の出来事（{}）を記録できません: {e}", ev.kind);
    }
    if let Some(t) = &task {
        crate::work::on_event(app, t, ev);
    }
}

fn cut(s: &str, n: usize) -> String {
    s.chars().take(n).collect()
}

#[cfg(test)]
mod tests;
