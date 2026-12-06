//! OpenCode（`opencode serve`。1.19.6 に固定）を子プロセスで動かし、V1 の API と出来事の流れでつなぐ（仕様書 6・11・13 章）。
//!
//! - 起こすのは使うときだけ（[`OpenCode::ensure`]）。止まっていたら起こし直す。起こし直すと、答えを待っていた承認は答えられなくなる
//! - `127.0.0.1` の番号は OpenCode に選ばせ、起動の行（`listening on …`）から読む。パスワードは起動ごと
//! - Windows では Job に入れ、Altair が終わる（落ちる）と OpenCode とその子（bash・テストのコマンド）もまとめて止まる
//! - 窓は出さない（`CREATE_NO_WINDOW`）。OpenCode の記録は `<データ>\opencode\serve.log`（起動ごとに書き直す）
//! - 出来事は作業のフォルダーごとに購読する（[`OpenCode::watch`]）。承認の要求は `approvals` に記録し、画面から答える

pub mod check;
pub mod client;
pub mod config;
pub mod env;
#[cfg(windows)]
pub(crate) mod job;
#[cfg(windows)]
pub mod logon;

pub use client::{Client, ClientError, Event};

use crate::db::Approval;
use crate::server::{AppState, Shared};
use serde::Serialize;
use serde_json::{Value, json};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::{Arc, RwLock, Weak};
use std::time::{Duration, SystemTime};
use tokio::io::{AsyncBufReadExt, AsyncRead, AsyncWriteExt, BufReader};
use tokio::process::{Child, Command};
use tokio::sync::{Mutex, broadcast, mpsc, oneshot};
use tokio::task::JoinHandle;

/// Altair が動かす OpenCode の版。ほかの版では起こさない（API が試験的で、版ごとに変わるため。13 章）
pub const OPENCODE_VERSION: &str = "1.19.6";
/// Altair 用のエージェントの名前（設定の agent.altair）
pub const AGENT: &str = "altair";
/// 計画を書くエージェント（M2-1。読むだけ）
pub const PLAN_AGENT: &str = "altair-plan";
const START_WAIT: Duration = Duration::from_secs(60);
const CONNECT_WAIT: Duration = Duration::from_secs(15);

/// 窓を出さずに起こす（Windows の CREATE_NO_WINDOW）
#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// OpenCode の exe を Altair が置く場所（設定の `opencodePath` が空のとき）。ripgrep も同じフォルダーに置く
pub fn default_bin(data_dir: &Path) -> PathBuf {
    data_dir
        .join("opencode")
        .join("bin")
        .join(if cfg!(windows) {
            "opencode.exe"
        } else {
            "opencode"
        })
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
    /// 作業用の Windows ユーザーで起こすとき、そのユーザー名（16 章。None なら持ち主のまま）
    pub run_as: Option<String>,
    /// 作業用ユーザーで起こすとき、exe と ripgrep を写してくる元のフォルダー（持ち主のフォルダーは作業用ユーザーから読めないため）
    pub source_bin_dir: Option<PathBuf>,
    /// 作業用ユーザーの Rust の置き場（`<作業の場所>/rust`。持ち主のままなら None で、持ち主の Rust を使う）
    pub rust_home: Option<PathBuf>,
}

/// 作業用ユーザーで動かすとき（16 章）の、作業の場所（例 `C:\AltairWork`）の中の置き場
pub mod work_layout {
    use std::path::{Path, PathBuf};
    /// OpenCode の設定・データ・serve.log
    pub fn opencode_root(work: &Path) -> PathBuf {
        work.join("opencode")
    }
    /// OpenCode と ripgrep の写し
    pub fn bin_dir(work: &Path) -> PathBuf {
        work.join("bin")
    }
    /// 作業の worktree
    pub fn worktrees(work: &Path) -> PathBuf {
        work.join("wt")
    }
    /// リポジトリの写し（bare）。worktree はここから作る
    pub fn mirrors(work: &Path) -> PathBuf {
        work.join("repos")
    }
    /// 作業用ユーザーの Rust（rustup・cargo・ビルドの成果物）
    pub fn rust(work: &Path) -> PathBuf {
        work.join("rust")
    }
    /// 一時フォルダー（確認のコマンド・画面の撮影が使う）。作業用ユーザーも書ける（2026-12-05）
    pub fn temp(work: &Path) -> PathBuf {
        work.join("tmp")
    }
}

/// フォルダーを、消せなくても落ちないように消す。Windows でファイルを掴んでいても、少し待って 3 回まで試す
/// （画面の撮影の後始末が EPERM で確認のコマンドを落としていた。2026-12-05）
pub fn remove_tree_best_effort(path: &Path) {
    for attempt in 0..3 {
        match std::fs::remove_dir_all(path) {
            Ok(()) => return,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return,
            Err(e) if attempt == 2 => {
                tracing::warn!("一時フォルダーを消せません（{}）: {e}", path.display());
            }
            Err(_) => std::thread::sleep(Duration::from_millis(300)),
        }
    }
}

/// 作業の場所の一時フォルダーから、前の実行が消せずに残した古いものを消す。終わるときに消せなかった分の保険で、
/// まだ使っているかもしれない 24 時間以内のものは残す（2026-12-05）
pub fn clean_old_temp(dir: &Path) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    let Some(cutoff) = SystemTime::now().checked_sub(Duration::from_secs(24 * 60 * 60)) else {
        return;
    };
    for entry in entries.flatten() {
        let old = entry
            .metadata()
            .and_then(|m| m.modified())
            .is_ok_and(|t| t < cutoff);
        if old {
            remove_tree_best_effort(&entry.path());
        }
    }
}

impl LaunchPlan {
    /// 本番の形：exe は設定の場所か Altair が置いた場所、プロバイダーはモデルへの中継。
    /// work_user があれば、作業用ユーザーで、作業の場所（`work_root`）の中で起こす
    pub fn production(
        data_dir: &Path,
        opencode_path: &str,
        allow_net: bool,
        relay: &crate::relay::RunningRelay,
        work_user: Option<(&str, &Path)>,
    ) -> Self {
        let bin = if opencode_path.trim().is_empty() {
            default_bin(data_dir)
        } else {
            PathBuf::from(opencode_path.trim())
        };
        // ローカル（Ollama）も中継を通す。使えるモデルがなければ設定では見せない（opencode_config）
        let providers = crate::relay::default_routes()
            .into_iter()
            .chain(
                crate::relay::fallback_routes()
                    .into_iter()
                    .filter(|r| r.provider == "local"),
            )
            .map(|r| config::ProviderLink {
                base_url: relay.base_url(&r.provider),
                api_key: relay.token().to_string(),
                id: r.provider,
            })
            .collect();
        let local = Self {
            bin_dir: default_bin(data_dir).parent().map(Path::to_path_buf),
            bin,
            root: data_dir.join("opencode"),
            shell: if cfg!(windows) {
                env::git_bash_path()
            } else {
                None
            },
            providers,
            allow_net,
            webfetch: "ask".into(),
            run_as: None,
            source_bin_dir: None,
            rust_home: None,
        };
        match work_user {
            Some((user, work)) => local.as_work_user(user, work),
            None => local,
        }
    }

    /// 作業用ユーザーで起こす形にする：exe は作業の場所に写したもの、データも作業の場所
    pub fn as_work_user(mut self, user: &str, work: &Path) -> Self {
        let dir = work_layout::bin_dir(work);
        let name = self
            .bin
            .file_name()
            .map(|n| n.to_os_string())
            .unwrap_or_else(|| "opencode.exe".into());
        let mut sources = self.bin_dir.clone();
        // 設定で exe の場所を指定しているときは、その exe のフォルダーから写す
        if self.bin.parent() != sources.as_deref() {
            sources = self.bin.parent().map(Path::to_path_buf);
        }
        self.source_bin_dir = sources;
        self.bin = dir.join(name);
        self.bin_dir = Some(dir);
        self.root = work_layout::opencode_root(work);
        self.run_as = Some(user.to_string());
        self.rust_home = Some(work_layout::rust(work));
        self
    }
}

/// 作業用ユーザーのために、exe と ripgrep を作業の場所に写す（大きさか更新日時が違うものだけ）
pub fn sync_bin(from: &Path, to: &Path) -> std::io::Result<usize> {
    std::fs::create_dir_all(to)?;
    let mut copied = 0;
    for e in std::fs::read_dir(from)? {
        let e = e?;
        if !e.file_type()?.is_file() {
            continue;
        }
        let dst = to.join(e.file_name());
        let src_meta = e.metadata()?;
        let same = std::fs::metadata(&dst).is_ok_and(|m| {
            m.len() == src_meta.len() && m.modified().ok() >= src_meta.modified().ok()
        });
        if !same {
            std::fs::copy(e.path(), &dst)?;
            copied += 1;
        }
    }
    Ok(copied)
}

/// 作業用ユーザーが使えない、持ち主の場所に入った道具を作業の場所に写す（2026-12-01：pnpm は持ち主の AppData にあり、
/// 作業用ユーザーの確認のコマンドで「'pnpm' は内部コマンドまたは外部コマンド…ではありません」になった）。
/// 今は npm で入れた pnpm（それだけで動く pnpm.exe）だけ。写したら true
pub fn sync_owner_tools(to: &Path) -> std::io::Result<bool> {
    let Some(app_data) = std::env::var_os("APPDATA") else {
        return Ok(false);
    };
    let src = Path::new(&app_data)
        .join("npm")
        .join("node_modules")
        .join("pnpm")
        .join("pnpm.exe");
    let Ok(meta) = std::fs::metadata(&src) else {
        return Ok(false);
    };
    std::fs::create_dir_all(to)?;
    let dst = to.join("pnpm.exe");
    // もうあれば写さない（作業の前に、リポジトリが指定する版に入れ替えている。work/deps.rs）
    let _ = meta;
    if dst.is_file() {
        return Ok(false);
    }
    std::fs::copy(&src, &dst)?;
    Ok(true)
}

/// 今の様子（設定の画面に出す）
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "state", rename_all = "camelCase")]
pub enum Status {
    /// まだ起こしていない・止めた
    Stopped,
    Starting,
    /// pid は OpenCode のプロセスの番号
    Running {
        port: u16,
        pid: u32,
    },
    /// 起こせなかった（exe がない・版が違う・Git Bash がないなど）。message は画面にそのまま出す
    Failed {
        message: String,
    },
}

/// 承認への答え
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reply {
    Once,
    Reject,
}

/// 「今後も許す」で、リポジトリの許すコマンドに足す形（コマンドそのもの。断るもの・空・長すぎるものは足さない）
pub fn command_to_remember(body: &serde_json::Value) -> Option<String> {
    let c = body
        .get("command")
        .and_then(serde_json::Value::as_str)?
        .trim();
    config::rememberable(c).then(|| c.to_string())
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

/// 動いている OpenCode のプロセス（持ち主のまま起こしたもの・作業用ユーザーで起こしたもの）
enum Proc {
    Local(Box<Child>),
    #[cfg(windows)]
    Logon(logon::LogonChild),
}

impl Proc {
    fn alive(&mut self) -> bool {
        match self {
            Proc::Local(c) => matches!(c.try_wait(), Ok(None)),
            #[cfg(windows)]
            Proc::Logon(c) => c.alive(),
        }
    }

    fn id(&self) -> u32 {
        match self {
            Proc::Local(c) => c.id().unwrap_or(0),
            #[cfg(windows)]
            Proc::Logon(c) => c.id(),
        }
    }

    async fn kill(&mut self) {
        match self {
            Proc::Local(c) => {
                let _ = c.start_kill();
                let _ = tokio::time::timeout(Duration::from_secs(5), c.wait()).await;
            }
            #[cfg(windows)]
            Proc::Logon(c) => c.kill(),
        }
    }
}

struct Running {
    child: Proc,
    client: Client,
    #[cfg(windows)]
    _job: Option<job::Job>,
    /// 作業のフォルダー → 出来事を読む仕事
    watchers: HashMap<String, JoinHandle<()>>,
}

impl Running {
    fn alive(&mut self) -> bool {
        self.child.alive()
    }

    async fn shutdown(mut self) {
        for (_, h) in self.watchers.drain() {
            h.abort();
        }
        // Job を閉じると、OpenCode の子（bash など）もまとめて止まる
        #[cfg(windows)]
        drop(self._job.take());
        self.child.kill().await;
    }
}

/// 作業に使えると確かめたローカルのモデル（`local/` を除いた名前と窓の長さ。名前の順）
pub fn local_task_models(
    table: &std::collections::BTreeMap<String, crate::ai::capability::ModelCaps>,
) -> Vec<(String, u32)> {
    let needs = crate::ai::capability::task_needs(false);
    table
        .values()
        .filter(|m| m.location == crate::ai::capability::Location::Local)
        .filter(|m| crate::ai::capability::judge(m, &needs).is_empty())
        .filter_map(|m| {
            Some((
                m.id.strip_prefix("local/")?.to_string(),
                m.context_tokens.value?,
            ))
        })
        .collect()
}

/// OpenCode を 1 つ持つ。いくつもの作業（worktree）を 1 つの OpenCode で回す
pub struct OpenCode {
    app: Weak<AppState>,
    plan: LaunchPlan,
    running: Mutex<Option<Running>>,
    status: RwLock<Status>,
    events: broadcast::Sender<Event>,
    /// 起こしたときに見せたローカルのモデル（`local/` を除いた名前）
    local_models: RwLock<Vec<String>>,
}

impl OpenCode {
    pub fn new(app: &Shared, plan: LaunchPlan) -> Arc<Self> {
        let (events, _) = broadcast::channel(512);
        Arc::new(Self {
            app: Arc::downgrade(app),
            plan,
            running: Mutex::new(None),
            status: RwLock::new(Status::Stopped),
            events,
            local_models: RwLock::new(Vec::new()),
        })
    }

    /// 動いている OpenCode が、このローカルのモデル（`local/` を除いた名前）を知っているか。
    /// 起こしたあとで準備したモデルは知らない（設定は起こすときに渡すため）。止まっていれば、次に起こすとき入るので true
    pub fn offers_local(&self, name: &str) -> bool {
        !matches!(self.status(), Status::Running { .. })
            || self
                .local_models
                .read()
                .unwrap_or_else(|e| e.into_inner())
                .iter()
                .any(|m| m == name)
    }

    pub fn status(&self) -> Status {
        self.status
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }

    /// 作業用ユーザーで動かしているか（一時フォルダーを作業の場所の中に置くかの判断に使う。2026-12-05）
    pub fn uses_work_user(&self) -> bool {
        self.plan.run_as.is_some()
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
                let pid = r.child.id();
                *g = Some(r);
                self.set_status(Status::Running { port, pid });
                if let Some(app) = self.app.upgrade() {
                    match app.store.drop_pending_approvals() {
                        Ok(0) => {}
                        Ok(n) => tracing::info!(
                            "OpenCode を起こし直したので、答えを待っていた承認 {n} 件はもう答えられません"
                        ),
                        Err(e) => tracing::error!("承認を片づけられません: {e}"),
                    }
                }
                Ok(client)
            }
            Err(message) => {
                tracing::error!("OpenCode を起こせません: {message}");
                self.set_status(Status::Failed {
                    message: message.clone(),
                });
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
            let Some(r) = g.as_mut() else {
                return Err("OpenCode が止まりました".into());
            };
            if r.watchers.get(directory).is_some_and(|h| !h.is_finished()) {
                return Ok(());
            }
            let task = tokio::spawn(watch_loop(
                client,
                directory.to_string(),
                self.app.clone(),
                self.events.clone(),
                ready_tx,
            ));
            r.watchers.insert(directory.to_string(), task);
        }
        match tokio::time::timeout(CONNECT_WAIT, ready_rx).await {
            Ok(Ok(())) => Ok(()),
            _ => Err("OpenCode の出来事の流れにつながりません".into()),
        }
    }

    /// 承認に答える。先に DB に書いて（2 つの端末から同時に答えても 1 つだけ通す）、OpenCode に伝える
    pub async fn reply(
        &self,
        approval: &Approval,
        reply: Reply,
        message: Option<&str>,
        by: &str,
    ) -> Result<(), ReplyError> {
        let app = self.app.upgrade().ok_or(ReplyError::Gone)?;
        let status = if reply == Reply::Once {
            "once"
        } else {
            "rejected"
        };
        if !app
            .store
            .decide_approval(approval.id, status, by)
            .map_err(|e| ReplyError::Failed(e.to_string()))?
        {
            return Err(ReplyError::Decided);
        }
        if let Some(t) = &approval.task_id {
            let _ = app.store.read_task_approval_notices(t, crate::now_ms());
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
        let word = if reply == Reply::Once {
            "once"
        } else {
            "reject"
        };
        match client
            .reply_permission(&approval.request_id, directory, word, message)
            .await
        {
            Ok(()) => {
                tracing::info!("承認 {} に {by} が答えました（{status}）", approval.id);
                // 答えを渡せた時点で「承認待ち」から戻す（permission.replied を取りこぼしても画面が古いままにならない）
                if let Some(t) = &approval.task_id {
                    let _ = app.store.set_task_status(t, "running", &["approval"], None);
                }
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
        if let (Some(from), Some(to)) = (&p.source_bin_dir, &p.bin_dir)
            && p.run_as.is_some()
        {
            // 元の置き場に OpenCode がないと「パスが見つかりません」とだけ出て分からないので、先に言う
            if !from
                .join(if cfg!(windows) {
                    "opencode.exe"
                } else {
                    "opencode"
                })
                .is_file()
            {
                return Err(format!(
                    "OpenCode（{OPENCODE_VERSION}）がこの PC に置かれていません。{} に opencode.exe と rg.exe を置いてください",
                    from.display()
                ));
            }
            match sync_bin(from, to) {
                Ok(0) => {}
                Ok(n) => tracing::info!("OpenCode と ripgrep を作業の場所に写しました（{n} 個）"),
                Err(e) => {
                    return Err(format!(
                        "OpenCode を作業の場所（{}）に写せません: {e}。作業の場所の作り方は docs/work-user.md",
                        to.display()
                    ));
                }
            }
            // pnpm（持ち主の AppData にあるもの）も写す。写せなくても OpenCode は起こす
            match sync_owner_tools(to) {
                Ok(true) => tracing::info!("pnpm を作業の場所に写しました"),
                Ok(false) => {}
                Err(e) => tracing::warn!("pnpm を作業の場所に写せません: {e}"),
            }
        }
        if !p.bin.is_file() {
            return Err(format!(
                "OpenCode（{OPENCODE_VERSION}）が見つかりません。{} に置くか、設定で場所を指定してください",
                p.bin.display()
            ));
        }
        if cfg!(windows) && p.shell.is_none() {
            return Err("Git Bash（Git for Windows の bin\\bash.exe）が見つかりません。OpenCode が PowerShell を使うと、許したテストのコマンドが断られます".into());
        }
        for dir in [p.root.clone(), env::hooks_dir(&p.root)] {
            std::fs::create_dir_all(&dir)
                .map_err(|e| format!("{} を作れません: {e}", dir.display()))?;
        }
        let password = crate::server::auth::new_secret();
        // 作業に使えると確かめたローカルのモデル（能力の表から。起こすときに読むので、準備したら OpenCode を起こし直す）
        let local_models = self
            .app
            .upgrade()
            .map(|app| local_task_models(&crate::ai::models(&app)))
            .unwrap_or_default();
        *self.local_models.write().unwrap_or_else(|e| e.into_inner()) =
            local_models.iter().map(|(m, _)| m.clone()).collect();
        let config_json = config::opencode_config(
            &p.providers,
            config::DEFAULT_MODEL,
            &[],
            &p.webfetch,
            &local_models,
            p.run_as.is_some(),
        )
        .to_string();
        // 作業用ユーザーで起こすときは、一時フォルダーも作業の場所の中にする（持ち主の Temp は作業用ユーザーから書けない）。
        // 作れないときは、無理に変えずに親のままにする
        let temp_home = p
            .run_as
            .as_ref()
            .and_then(|_| p.root.parent())
            .map(work_layout::temp)
            .filter(|dir| match std::fs::create_dir_all(dir) {
                Ok(()) => true,
                Err(e) => {
                    tracing::warn!("一時フォルダーを作れません（{}）: {e}", dir.display());
                    false
                }
            });
        let env_plan = env::EnvPlan {
            root: &p.root,
            password: &password,
            config_json: &config_json,
            shell: p.shell.as_deref(),
            bin_dir: p.bin_dir.as_deref(),
            allow_net: p.allow_net,
            rust: p.rust_home.as_deref(),
            temp: temp_home.as_deref(),
        };
        let vars = env::child_env(std::env::vars_os(), &env_plan);

        // 版を確かめる（作業用ユーザーで起こすときも、写した exe を持ち主のまま確かめる）
        let out = tokio::time::timeout(
            Duration::from_secs(30),
            command(p, &vars)
                .arg("--version")
                .stdout(Stdio::piped())
                .stderr(Stdio::null())
                .output(),
        )
        .await
        .map_err(|_| "OpenCode の版を読めません（時間切れ）".to_string())?
        .map_err(|e| format!("OpenCode を動かせません: {e}"))?;
        let version = String::from_utf8_lossy(&out.stdout).trim().to_string();
        if version != OPENCODE_VERSION {
            return Err(format!(
                "OpenCode の版が {version} です。Altair は {OPENCODE_VERSION} だけで動かします（API が版ごとに変わるため）"
            ));
        }

        // 記録は起動ごとに別の名前にする（同じ名前だと、ほかの OpenCode が書いた起動の行を読んで、違う相手につなぐことがある。
        // 2026-12-01 に試しと本物の Altair が同時に動き、相手の 4096 番につないで 401 になった）。前の記録は消す（使っていれば消えない）
        for e in std::fs::read_dir(&p.root).into_iter().flatten().flatten() {
            let n = e.file_name().to_string_lossy().into_owned();
            if n.starts_with("serve") && n.ends_with(".log") {
                let _ = std::fs::remove_file(e.path());
            }
        }
        let tag: String = crate::server::auth::new_secret()
            .chars()
            .filter(char::is_ascii_alphanumeric)
            .take(8)
            .collect();
        let log_path = p.root.join(format!("serve-{tag}.log"));
        let (child, url) = match &p.run_as {
            None => self.spawn_local(&vars, &log_path).await?,
            #[cfg(windows)]
            Some(user) => self.spawn_as_user(user, &env_plan, &log_path).await?,
            #[cfg(not(windows))]
            Some(_) => return Err("作業用ユーザーで起こせるのは Windows だけです".into()),
        };
        let (mut child, job) = child;
        let port = url
            .rsplit(':')
            .next()
            .and_then(|s| s.parse().ok())
            .unwrap_or(0);
        let client = Client::new(&url, &password);
        if let Err(e) = client.health().await {
            child.kill().await;
            return Err(format!("OpenCode が答えません: {e}"));
        }
        tracing::info!(
            "OpenCode {OPENCODE_VERSION} を起こしました（127.0.0.1:{port}{}）",
            if p.run_as.is_some() {
                "・作業用ユーザー"
            } else {
                ""
            }
        );
        #[cfg(not(windows))]
        let _ = job;
        let running = Running {
            child,
            client,
            #[cfg(windows)]
            _job: job,
            watchers: HashMap::new(),
        };
        Ok((running, port))
    }

    /// 持ち主のまま起こし、出力を serve.log に写しながら起動の行を待つ
    async fn spawn_local(
        &self,
        vars: &[(std::ffi::OsString, std::ffi::OsString)],
        log_path: &Path,
    ) -> Result<((Proc, JobSlot), String), String> {
        let p = &self.plan;
        let mut child = command(p, vars)
            .args([
                "serve",
                "--port",
                "0",
                "--hostname",
                "127.0.0.1",
                "--print-logs",
                "--log-level",
                "INFO",
            ])
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true)
            .spawn()
            .map_err(|e| format!("OpenCode を起こせません: {e}"))?;
        #[cfg(windows)]
        let job =
            job::Job::kill_on_close().filter(|j| child.raw_handle().is_some_and(|h| j.assign(h)));
        #[cfg(windows)]
        if job.is_none() {
            tracing::warn!(
                "OpenCode を Job に入れられませんでした（Altair が落ちると、OpenCode が残ることがあります）"
            );
        }
        #[cfg(not(windows))]
        let job = ();
        let log = tokio::fs::File::create(log_path)
            .await
            .map_err(|e| format!("{} を作れません: {e}", log_path.display()))?;
        let log = Arc::new(Mutex::new(log));
        let (url_tx, mut url_rx) = mpsc::channel::<String>(1);
        if let Some(out) = child.stdout.take() {
            tokio::spawn(copy_lines(out, log.clone(), Some(url_tx)));
        }
        if let Some(err) = child.stderr.take() {
            tokio::spawn(copy_lines(err, log.clone(), None));
        }
        match tokio::time::timeout(START_WAIT, url_rx.recv()).await {
            Ok(Some(url)) => Ok(((Proc::Local(Box::new(child)), job), url)),
            _ => {
                let _ = child.start_kill();
                Err(format!(
                    "OpenCode が起動しません（{} を見てください）",
                    log_path.display()
                ))
            }
        }
    }

    /// 作業用ユーザーの合言葉（鍵の置き場の altair.work-user）と、そのユーザーの環境変数
    #[cfg(windows)]
    async fn logon_env(
        &self,
        user: &str,
    ) -> Result<(String, Vec<(std::ffi::OsString, std::ffi::OsString)>), String> {
        let app = self.app.upgrade().ok_or("Altair が終わるところです")?;
        let secret = app
            .keys()
            .read(&crate::keys::target("work-user"))
            .ok_or("作業用ユーザーの合言葉が入っていません（設定の画面のブラックホール＝鍵の置き場で入れてください）")?;
        let (u, pw) = (user.to_string(), secret.clone());
        let base = tokio::task::spawn_blocking(move || logon::user_env(&u, &pw))
            .await
            .map_err(|e| e.to_string())?
            .map_err(|e| format!("作業用ユーザー（{user}）でログオンできません。ユーザー名と合言葉を確かめてください（{e}）"))?;
        Ok((secret, base))
    }

    /// 作業用ユーザーで起こす（合言葉は鍵の置き場の altair.work-user）。出力は cmd のリダイレクトで serve.log に書かせ、それを読んで起動の行を待つ
    #[cfg(windows)]
    async fn spawn_as_user(
        &self,
        user: &str,
        env_plan: &env::EnvPlan<'_>,
        log_path: &Path,
    ) -> Result<((Proc, JobSlot), String), String> {
        let p = &self.plan;
        let (secret, base) = self.logon_env(user).await?;
        let mut vars = env::child_env(base, env_plan);
        // 作業用ユーザーには git の名前とメールがないので、持ち主のものをコミットの作者として渡す
        vars.extend(env::owner_identity());
        let _ = std::fs::remove_file(log_path);
        let comspec = std::env::var("SystemRoot")
            .map(|r| format!(r"{r}\System32\cmd.exe"))
            .unwrap_or_else(|_| r"C:\Windows\System32\cmd.exe".into());
        let (Some(exe), Some(log), Some(cmd)) = (
            logon::quote(&p.bin.to_string_lossy()),
            logon::quote(&log_path.to_string_lossy()),
            logon::quote(&comspec),
        ) else {
            return Err("作業の場所のパスに \" が入っています".into());
        };
        let line = format!(
            "{cmd} /d /s /c \"{exe} serve --port 0 --hostname 127.0.0.1 --print-logs --log-level INFO > {log} 2>&1\""
        );
        let job = job::Job::kill_on_close();
        let child = logon::spawn_as(user, &secret, &line, &p.root, &vars, job.as_ref())
            .map_err(|e| format!("作業用ユーザー（{user}）で OpenCode を起こせません: {e}"))?;
        let mut child = Proc::Logon(child);
        let deadline = tokio::time::Instant::now() + START_WAIT;
        loop {
            if let Ok(text) = tokio::fs::read_to_string(log_path).await
                && let Some(url) = text.lines().find_map(listening_url)
            {
                return Ok(((child, job), url));
            }
            if !child.alive() || tokio::time::Instant::now() > deadline {
                child.kill().await;
                return Err(format!(
                    "作業用ユーザーの OpenCode が起動しません（{} を見てください）",
                    log_path.display()
                ));
            }
            tokio::time::sleep(Duration::from_millis(200)).await;
        }
    }
}

#[cfg(windows)]
type JobSlot = Option<job::Job>;
#[cfg(not(windows))]
type JobSlot = ();

fn command(p: &LaunchPlan, vars: &[(std::ffi::OsString, std::ffi::OsString)]) -> Command {
    let mut c = Command::new(&p.bin);
    c.current_dir(&p.root)
        .env_clear()
        .envs(vars.iter().map(|(k, v)| (k, v)))
        .stdin(Stdio::null());
    #[cfg(windows)]
    c.creation_flags(CREATE_NO_WINDOW);
    c
}

/// 子の出力を serve.log に写す。url があれば、起動の行（`listening on http://127.0.0.1:N`）の URL を 1 度だけ送る
async fn copy_lines(
    from: impl AsyncRead + Unpin,
    log: Arc<Mutex<tokio::fs::File>>,
    mut url: Option<mpsc::Sender<String>>,
) {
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
    let end = url["http://127.0.0.1:".len()..]
        .find(|c: char| !c.is_ascii_digit())
        .map_or(url.len(), |i| i + "http://127.0.0.1:".len());
    let url = &url[..end];
    (url.len() > "http://127.0.0.1:".len()).then(|| url.to_string())
}

/// 1 つのフォルダーの出来事を読み続ける。流れが切れたらつなぎ直し、OpenCode が答えなくなったら終わる
async fn watch_loop(
    client: Client,
    directory: String,
    app: Weak<AppState>,
    events: broadcast::Sender<Event>,
    ready: oneshot::Sender<()>,
) {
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
pub(crate) fn handle_event(app: &Shared, ev: &Event) {
    let session = ev.session_id();
    let task = session
        .and_then(|s| app.store.task_by_session(s).ok().flatten())
        .map(|t| t.id);
    let result = match ev.kind.as_str() {
        "permission.asked" => {
            let p = &ev.props;
            let Some(request_id) = p["id"].as_str() else {
                return;
            };
            let kind = p["permission"].as_str().unwrap_or("unknown");
            let mut body = json!({ "directory": ev.directory, "patterns": p["patterns"] });
            for key in ["command", "filepath", "url"] {
                if let Some(v) = p["metadata"][key].as_str() {
                    body[key] = json!(cut(v, 2000));
                }
            }
            // 危ないコマンドなら、どういう処理かを添える（2026-12-04。承認のカード・知らせ・声に出す）
            if kind == "bash" {
                let text = p["metadata"]["command"].as_str().map_or_else(
                    || {
                        p["patterns"]
                            .as_array()
                            .map(|a| {
                                a.iter()
                                    .filter_map(Value::as_str)
                                    .collect::<Vec<_>>()
                                    .join(" && ")
                            })
                            .unwrap_or_default()
                    },
                    str::to_string,
                );
                if let Some(d) = config::danger_of(&text) {
                    body["danger"] = json!(d);
                }
            }
            app.store
                .add_approval(task.as_deref(), session, request_id, kind, &body)
                .and_then(|id| match (id, &task) {
                    (Some(id), Some(t)) => {
                        tracing::info!("承認を待っています（{kind}。作業 {t}）");
                        let mut ev = json!({ "approvalId": id, "kind": kind });
                        if let Some(d) = body.get("danger") {
                            ev["danger"] = d.clone();
                        }
                        app.store.add_task_event(t, "approval.asked", &ev)
                    }
                    _ => Ok(()),
                })
        }
        // 聞き返し（question の道具。2026-12-06）：承認と同じ表に残し、作業を止めて聞く（work::question）
        "question.asked" => {
            let p = &ev.props;
            let Some(request_id) = p["id"].as_str() else {
                return;
            };
            let from = task
                .as_deref()
                .and_then(|t| app.store.task(t).ok().flatten())
                .map(|t| t.status)
                .unwrap_or_default();
            let text = crate::work::question::question_text(&p["questions"]);
            let body = json!({
                "directory": ev.directory,
                "questions": p["questions"],
                "text": text,
                "source": "tool",
                "from": from,
            });
            app.store
                .add_approval(
                    task.as_deref(),
                    session,
                    request_id,
                    crate::work::question::KIND,
                    &body,
                )
                .and_then(|id| match (id, &task) {
                    (Some(id), Some(t)) => {
                        tracing::info!("エージェントが聞いています（作業 {t}）");
                        app.store.add_task_event(
                            t,
                            "question.asked",
                            &json!({ "approvalId": id, "question": text, "source": "tool" }),
                        )
                    }
                    _ => Ok(()),
                })
        }
        "question.replied" | "question.rejected" => {
            let status = if ev.kind == "question.replied" {
                "answered"
            } else {
                "rejected"
            };
            ev.props["requestID"].as_str().map_or(Ok(()), |r| {
                app.store.approval_replied(r, status).map(|_| ())
            })
        }
        "permission.replied" => {
            let status = match ev.props["reply"].as_str() {
                Some("once") => "once",
                Some("always") => "always",
                _ => "rejected",
            };
            ev.props["requestID"].as_str().map_or(Ok(()), |r| {
                app.store.approval_replied(r, status).map(|_| ())
            })
        }
        "session.error" => task.as_deref().map_or(Ok(()), |t| {
            let e = &ev.props["error"];
            let message = e["data"]["message"].as_str().unwrap_or_default();
            app.store.add_task_event(
                t,
                "session.error",
                &json!({ "name": e["name"], "message": cut(message, 300) }),
            )
        }),
        "session.idle" => task.as_deref().map_or(Ok(()), |t| {
            app.store.add_task_event(t, "session.idle", &Value::Null)
        }),
        // 文脈が上限に近づいて、OpenCode が前のやりとりを要約した（2026-12-01 から記録する。要約が本当に起きたかを見るため）
        "session.compacted" | "session.compaction.failed" => task.as_deref().map_or(Ok(()), |t| {
            let kind = if ev.kind == "session.compacted" {
                "compacted"
            } else {
                "compaction.failed"
            };
            app.store.add_task_event(t, kind, &json!({}))
        }),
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
