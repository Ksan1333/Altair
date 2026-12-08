//! 内蔵サーバー（仕様書 10・11 章）。`127.0.0.1` だけで待ち、PC の窓と Vega（`tailscale serve` から）に
//! 同じ画面と API を出す。LAN や Tailscale の IP では待たない。

mod api;
mod approvals;
mod artifacts;
pub mod auth;
pub(crate) mod chat;
pub(crate) mod deneb;
mod kurashi;
mod miniapps;
mod routines;
mod error;
mod keys;
mod ksanhub;
mod live;
mod memories;
mod models;
mod notices;
mod repos;
pub(crate) mod spend;
pub(crate) mod steps;
mod tasks;
pub(crate) mod tools;
mod update;
mod voice;
mod web;
pub mod window;

#[cfg(test)]
mod tests;

pub use error::{ApiError, ApiResult};

use crate::Result;
use crate::db::Store;
use crate::settings::{Look, Settings};
use axum::Router;
use axum::extract::Request;
use axum::http::HeaderValue;
use axum::middleware::{self, Next};
use axum::response::Response;
use axum::routing::{any, get, post, put};
use std::net::{Ipv4Addr, SocketAddr};
use std::path::PathBuf;
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, RwLock};
use tokio::sync::oneshot;
use tower_http::compression::CompressionLayer;

/// サーバーが持つ状態。窓（src-tauri）とサーバーで分け合う
pub struct AppState {
    pub store: Store,
    settings: RwLock<Settings>,
    /// 設定のファイル。None なら書かない（テスト）
    settings_path: Option<PathBuf>,
    /// PC の窓だけに渡す、起動ごとの鍵（None なら持ち主の操作はできない）
    owner_key: Option<String>,
    /// 見た目が変わったときに呼ぶ（PC の窓のタイトルバーの色をそろえる）
    look_hook: RwLock<Option<LookHook>>,
    /// OpenCode（窓の側が中継を始めてから入れる。テストでは None）
    opencode: RwLock<Option<Arc<crate::opencode::OpenCode>>>,
    /// 作業の worktree の置き場（%USERPROFILE%\.altair-work。窓の側が入れる）
    work_root: RwLock<Option<PathBuf>>,
    /// 持ち主のホームのフォルダー（KsanHub の catalog.json を読むのに使う。窓の側が入れる。テストでは None）
    home: RwLock<Option<PathBuf>>,
    /// 窓の操作（窓の側が入れる。テストと窓なしの起動では None）
    window_hook: RwLock<Option<WindowHook>>,
    /// 会話からモデルへの中継への道（窓の側が中継を始めてから入れる）
    chat_link: RwLock<Option<crate::chat::ChatLink>>,
    /// Web 検索（Tavily）の API の頭。試験では手元の偽物に向ける
    search_base: RwLock<String>,
    /// 鍵の置き場（本物は資格情報マネージャー。テストは覚えておくだけ）
    keys: RwLock<crate::keys::SharedKeys>,
    /// 共通ルール（AgentRules の AGENTS.md）の場所。作業のとき外部のモデルにも渡す（窓の側が入れる。テストでは None）
    common_rules: RwLock<Option<PathBuf>>,
    /// 作業用ユーザーで動かすとき、リポジトリの写しの置き場（`<作業の場所>\repos`）。None なら元のリポジトリから worktree を作る
    mirror_root: RwLock<Option<PathBuf>>,
    work_user: RwLock<Option<String>>,
    /// 知らせ（PC の通知の入れ口と見張りの覚え。M2-4）
    notifier: crate::notify::Notifier,
    /// 声（M3）
    voice: crate::voice::VoiceHub,
    /// 「止める」を押された会話（返事を作っている途中で見て、止める。2026-12-02）
    chat_stops: std::sync::Mutex<std::collections::HashSet<String>>,
    /// 確認を待っている道具（確認の id → 答えを返す口。2026-12-04）
    tool_confirms: std::sync::Mutex<std::collections::HashMap<String, oneshot::Sender<bool>>>,
    /// 会話の道具 ask の答えを待つ口（T1。2026-12-06）
    tool_asks: std::sync::Mutex<std::collections::HashMap<String, oneshot::Sender<String>>>,
    /// Altair を最新にする様子（selfupdate.rs）
    update: std::sync::Mutex<crate::selfupdate::Status>,
    /// Altair を Release する様子（release.rs。2026-12-06）
    release: std::sync::Mutex<crate::release::Status>,
    /// Altair を終える（窓の側が入れる。最新にしたあと起動し直すのに使う）
    quit_hook: RwLock<Option<Arc<dyn Fn() + Send + Sync>>>,
    /// 記憶の候補作りを進めているか（1 つの Altair で 1 つだけ。試験ではそれぞれ別に持つ）
    pub(crate) memory_tick_busy: AtomicBool,
    /// 定期タスクを動かしている間（2026-12-08）
    pub(crate) routine_busy: AtomicBool,
    /// Altair 専用のブラウザは同じプロファイルを 1 つずつ（2026-12-08）
    pub(crate) browser_lock: tokio::sync::Mutex<()>,
    /// 会話ごとに、いちばん最近うまくいった予備のモデル（"提供元/モデル", 時刻）。同じ返事の中でモデルが入れ替わらないよう先に試す（2026-12-08）
    pub(crate) relay_sticky: std::sync::Mutex<std::collections::HashMap<String, (String, i64)>>,
    /// GitHub から取ったコミットの差分（worktree を消したあとの作業。コミットは変わらないので覚えておく）
    github_compares:
        std::sync::Mutex<std::collections::HashMap<String, Vec<crate::github::GhFile>>>,
    /// Deneb（完全ローカルの会話）。最初に使うときに開く（server/deneb.rs）
    pub(crate) deneb: std::sync::OnceLock<std::result::Result<deneb_host::AppHandle, String>>,
}

pub type Shared = Arc<AppState>;
type LookHook = Arc<dyn Fn(Look) + Send + Sync>;
/// 窓の操作を受ける。戻り値は操作のあと最大化しているか
pub type WindowHook = Arc<dyn Fn(window::WindowAction) -> bool + Send + Sync>;

impl AppState {
    pub fn new(
        store: Store,
        settings: Settings,
        settings_path: Option<PathBuf>,
        owner_key: Option<String>,
    ) -> Shared {
        Arc::new(Self {
            store,
            settings: RwLock::new(settings),
            settings_path,
            owner_key,
            look_hook: RwLock::new(None),
            opencode: RwLock::new(None),
            work_root: RwLock::new(None),
            home: RwLock::new(None),
            window_hook: RwLock::new(None),
            chat_link: RwLock::new(None),
            search_base: RwLock::new(crate::search::DEFAULT_BASE.to_string()),
            keys: RwLock::new(crate::keys::default_store()),
            common_rules: RwLock::new(None),
            mirror_root: RwLock::new(None),
            work_user: RwLock::new(None),
            notifier: crate::notify::Notifier::default(),
            voice: crate::voice::VoiceHub::default(),
            chat_stops: std::sync::Mutex::default(),
            tool_confirms: std::sync::Mutex::default(),
            tool_asks: std::sync::Mutex::default(),
            update: std::sync::Mutex::default(),
            release: std::sync::Mutex::default(),
            quit_hook: RwLock::new(None),
            memory_tick_busy: AtomicBool::new(false),
            routine_busy: AtomicBool::new(false),
            browser_lock: tokio::sync::Mutex::new(()),
            relay_sticky: std::sync::Mutex::new(std::collections::HashMap::new()),
            github_compares: std::sync::Mutex::default(),
            deneb: std::sync::OnceLock::new(),
        })
    }

    /// 会話の返事を止めるよう頼む（作っている途中の返事が次の切れ目で止まる）
    pub fn request_chat_stop(&self, conversation_id: &str) {
        self.chat_stops
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(conversation_id.to_string());
    }

    /// 止めるよう頼まれていたら true を返し、頼みを消す（`peek` が true なら消さない）
    pub fn chat_stop_requested(&self, conversation_id: &str, peek: bool) -> bool {
        let mut g = self.chat_stops.lock().unwrap_or_else(|e| e.into_inner());
        if peek {
            g.contains(conversation_id)
        } else {
            g.remove(conversation_id)
        }
    }

    /// 道具の確認を待つ口を開く（返事を作っている側が待つ）
    pub(crate) fn ask_confirm(&self, id: &str) -> oneshot::Receiver<bool> {
        let (tx, rx) = oneshot::channel();
        self.tool_confirms
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(id.to_string(), tx);
        rx
    }

    /// 確認に答える（画面・声から）。待っているものがなければ false
    pub fn answer_confirm(&self, id: &str, yes: bool) -> bool {
        let tx = self
            .tool_confirms
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(id);
        tx.is_some_and(|t| t.send(yes).is_ok())
    }

    /// まだ確認を待っているか（声で聞く前に、画面で答えていないかを見る）
    pub fn confirm_open(&self, id: &str) -> bool {
        self.tool_confirms
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .contains_key(id)
    }

    /// ask の答えを待つ口を開く
    pub(crate) fn ask_choice(&self, id: &str) -> oneshot::Receiver<String> {
        let (tx, rx) = oneshot::channel();
        self.tool_asks
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(id.to_string(), tx);
        rx
    }

    /// ask に答える（画面・声から）。待っているものがなければ false
    pub fn answer_choice(&self, id: &str, answer: &str) -> bool {
        let tx = self
            .tool_asks
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(id);
        tx.is_some_and(|t| t.send(answer.to_string()).is_ok())
    }

    /// まだ ask の答えを待っているか
    pub fn choice_open(&self, id: &str) -> bool {
        self.tool_asks
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .contains_key(id)
    }

    pub(crate) fn drop_choice(&self, id: &str) {
        self.tool_asks
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(id);
    }

    /// 待つのをやめる（返事を作る仕事が落ちたとき）
    pub(crate) fn drop_confirm(&self, id: &str) {
        self.tool_confirms
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(id);
    }

    pub fn voice(&self) -> &crate::voice::VoiceHub {
        &self.voice
    }

    pub fn notifier(&self) -> &crate::notify::Notifier {
        &self.notifier
    }

    /// PC の通知を出す関数を入れる（窓の側）
    pub fn on_toast(&self, f: impl Fn(&crate::notify::Notice) + Send + Sync + 'static) {
        *self
            .notifier
            .toast
            .write()
            .unwrap_or_else(|e| e.into_inner()) = Some(std::sync::Arc::new(f));
    }

    pub fn set_chat_link(&self, link: Option<crate::chat::ChatLink>) {
        *self.chat_link.write().unwrap_or_else(|e| e.into_inner()) = link;
    }

    pub fn chat_link(&self) -> Option<crate::chat::ChatLink> {
        self.chat_link
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }

    pub fn search_base(&self) -> String {
        self.search_base
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }

    pub fn set_search_base(&self, base: &str) {
        *self.search_base.write().unwrap_or_else(|e| e.into_inner()) = base.to_string();
    }

    /// 覚えておいた GitHub の差分（key は「元...先」のコミット）
    pub(crate) fn github_compare(&self, key: &str) -> Option<Vec<crate::github::GhFile>> {
        self.github_compares
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(key)
            .cloned()
    }

    /// GitHub から取った差分を覚えておく（画面は 4 秒ごとに読むので、毎回 gh を動かさない）
    pub(crate) fn remember_github_compare(&self, key: &str, files: &[crate::github::GhFile]) {
        let mut g = self
            .github_compares
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        if g.len() >= 50 {
            g.clear();
        }
        g.insert(key.to_string(), files.to_vec());
    }

    /// 見た目が変わったら呼んでもらう（PC でも Vega でも、変えたらここに来る）
    pub fn on_look_changed(&self, f: impl Fn(Look) + Send + Sync + 'static) {
        *self.look_hook.write().unwrap_or_else(|e| e.into_inner()) = Some(Arc::new(f));
    }

    /// 画面のいちばん上の帯から窓を動かすときに呼んでもらう
    pub fn on_window(&self, f: impl Fn(window::WindowAction) -> bool + Send + Sync + 'static) {
        *self.window_hook.write().unwrap_or_else(|e| e.into_inner()) = Some(Arc::new(f));
    }

    /// Altair を終えるときに呼んでもらう（最新にしたあと、手伝いの台本が入れ替えて起動し直す）
    pub fn on_quit(&self, f: impl Fn() + Send + Sync + 'static) {
        *self.quit_hook.write().unwrap_or_else(|e| e.into_inner()) = Some(Arc::new(f));
    }

    /// Altair を終える（窓がなければ何もしない）
    pub(crate) fn quit(&self) {
        let hook = self
            .quit_hook
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .clone();
        match hook {
            Some(f) => f(),
            None => tracing::warn!("終える道がないので、Altair を終えられません"),
        }
    }

    pub(crate) fn update_status(&self) -> crate::selfupdate::Status {
        self.update
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }

    pub(crate) fn update_status_mut(&self, f: impl FnOnce(&mut crate::selfupdate::Status)) {
        f(&mut self.update.lock().unwrap_or_else(|e| e.into_inner()));
    }

    pub(crate) fn release_status(&self) -> crate::release::Status {
        self.release
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }

    pub(crate) fn release_status_mut(&self, f: impl FnOnce(&mut crate::release::Status)) {
        f(&mut self.release.lock().unwrap_or_else(|e| e.into_inner()));
    }

    pub(crate) fn window_hook(&self) -> Option<WindowHook> {
        self.window_hook
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }

    pub(crate) fn notify_look(&self, look: Look) {
        let hook = self
            .look_hook
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .clone();
        if let Some(f) = hook {
            f(look);
        }
    }

    /// 今の設定（写し）
    pub fn settings(&self) -> Settings {
        self.settings
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }

    /// 設定を変えて書く。書けなければ変えない
    pub fn update_settings(&self, f: impl FnOnce(&mut Settings)) -> Result<Settings> {
        let mut guard = self.settings.write().unwrap_or_else(|e| e.into_inner());
        let mut next = guard.clone();
        f(&mut next);
        if let Some(path) = &self.settings_path {
            next.save(path)?;
        }
        *guard = next.clone();
        Ok(next)
    }

    pub fn set_opencode(&self, oc: Option<Arc<crate::opencode::OpenCode>>) {
        *self.opencode.write().unwrap_or_else(|e| e.into_inner()) = oc;
    }

    pub fn opencode(&self) -> Option<Arc<crate::opencode::OpenCode>> {
        self.opencode
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }

    pub fn set_work_root(&self, dir: PathBuf) {
        *self.work_root.write().unwrap_or_else(|e| e.into_inner()) = Some(dir);
    }

    pub fn work_root(&self) -> Option<PathBuf> {
        self.work_root
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }

    pub fn set_home(&self, dir: Option<PathBuf>) {
        *self.home.write().unwrap_or_else(|e| e.into_inner()) = dir;
    }

    /// Altair のデータの場所（settings.json の置き場。試験では None のことがある）
    pub fn data_dir(&self) -> Option<PathBuf> {
        self.settings_path
            .as_deref()
            .and_then(|p| p.parent())
            .map(std::path::Path::to_path_buf)
    }

    /// Altair を閉じるとき：Deneb を開いていれば、Deneb が起こした Ollama を止める
    pub fn deneb_shutdown(&self) {
        if let Some(Ok(app)) = self.deneb.get() {
            deneb_host::shutdown(app);
        }
    }

    /// Deneb のデータをこのフォルダーに置く（確かめ用のサーバー。本物の Deneb のデータを開かない）。最初に使う前に呼ぶ
    pub fn use_deneb_dir(&self, dir: PathBuf) {
        let _ = self
            .deneb
            .set(deneb_host::open(None, Some(dir), env!("CARGO_PKG_VERSION")));
    }

    pub fn home(&self) -> Option<PathBuf> {
        self.home.read().unwrap_or_else(|e| e.into_inner()).clone()
    }

    pub fn keys(&self) -> crate::keys::SharedKeys {
        self.keys.read().unwrap().clone()
    }

    /// 鍵の置き場を入れ替える（画面の試し撮りでは本物に触れない置き場にする）
    pub fn set_keys(&self, k: crate::keys::SharedKeys) {
        *self.keys.write().unwrap() = k;
    }

    pub fn set_common_rules(&self, path: Option<PathBuf>) {
        *self.common_rules.write().unwrap() = path;
    }

    pub fn set_mirror_root(&self, path: Option<PathBuf>) {
        *self.mirror_root.write().unwrap() = path;
    }

    pub fn mirror_root(&self) -> Option<PathBuf> {
        self.mirror_root.read().unwrap().clone()
    }

    /// 作業用ユーザーの名前（写しの権限を閉じるのに使う）
    pub fn set_work_user(&self, user: Option<String>) {
        *self.work_user.write().unwrap() = user;
    }

    pub fn work_user(&self) -> Option<String> {
        self.work_user.read().unwrap().clone()
    }

    pub fn common_rules(&self) -> Option<PathBuf> {
        self.common_rules.read().unwrap().clone()
    }

    pub(crate) fn owner_key(&self) -> Option<&str> {
        self.owner_key.as_deref()
    }
}

/// 動いているサーバー。[`RunningServer::stop`] で止める
pub struct RunningServer {
    port: u16,
    shutdown: Option<oneshot::Sender<()>>,
    task: tokio::task::JoinHandle<()>,
}

impl RunningServer {
    pub fn port(&self) -> u16 {
        self.port
    }

    pub async fn stop(mut self) {
        if let Some(tx) = self.shutdown.take() {
            let _ = tx.send(());
        }
        let _ = (&mut self.task).await;
    }
}

/// `127.0.0.1:<port>` で待ち始める（port が 0 なら空いている番号）。番号が使われていればエラー
pub async fn start(state: Shared, port: u16) -> std::io::Result<RunningServer> {
    let listener = tokio::net::TcpListener::bind((Ipv4Addr::LOCALHOST, port)).await?;
    let port = listener.local_addr()?.port();
    let app = router(state).into_make_service_with_connect_info::<SocketAddr>();
    let (tx, rx) = oneshot::channel::<()>();
    let task = tokio::spawn(async move {
        let result = axum::serve(listener, app)
            .with_graceful_shutdown(async {
                let _ = rx.await;
            })
            .await;
        if let Err(e) = result {
            tracing::error!("内蔵サーバーが止まりました: {e}");
        }
    });
    tracing::info!("内蔵サーバー: http://127.0.0.1:{port}/");
    Ok(RunningServer {
        port,
        shutdown: Some(tx),
        task,
    })
}

pub fn router(state: Shared) -> Router {
    Router::new()
        .route("/api/ping", get(api::ping))
        .route("/api/me", get(api::me))
        .route("/api/settings/look", get(api::get_look).put(api::put_look))
        .route("/api/spend", get(spend::get_spend))
        .route(
            "/api/subscriptions",
            get(spend::list_subscriptions).post(spend::add_subscription),
        )
        .route(
            "/api/subscriptions/{id}",
            put(spend::put_subscription).delete(spend::delete_subscription),
        )
        .route("/api/agent", get(approvals::agent_status))
        .route("/api/approvals", get(approvals::list))
        .route("/api/approvals/{id}", post(approvals::answer))
        .route("/api/approvals/{id}/seen", post(approvals::seen))
        .route("/api/live", get(live::stream))
        .route("/api/window", post(window::act))
        .route(
            "/api/deneb/invoke/{cmd}",
            post(deneb::invoke).layer(axum::extract::DefaultBodyLimit::max(64 * 1024 * 1024)),
        )
        .route("/api/deneb/events", get(deneb::events))
        .route("/api/deneb/dialog", post(deneb::dialog))
        .route(
            "/api/deneb/drop",
            post(deneb::drop_file).layer(axum::extract::DefaultBodyLimit::max(deneb::DROP_MAX)),
        )
        .route("/api/keys", get(keys::list))
        .route("/api/keys/{name}", put(keys::put).delete(keys::remove))
        .route("/api/work-user/setup", post(keys::setup_work_user))
        // モデルの能力の表（見るのは誰でも。Ollama を読み直す・準備するのは持ち主だけ）
        .route("/api/models", get(models::list))
        .route("/api/models/refresh", post(models::refresh))
        .route("/api/models/local", post(models::prepare))
        .route("/api/models/free-only", put(models::put_free_only))
        .route("/api/models/probe", post(models::probe))
        // 画像・PDF を付けられるので、受ける大きさを広げる（base64 で 5 つまで）
        .route(
            "/api/chat",
            post(chat::say).layer(axum::extract::DefaultBodyLimit::max(48 * 1024 * 1024)),
        )
        .route("/api/uploads/{id}", get(chat::upload))
        .route("/api/conversations", get(chat::list))
        .route(
            "/api/conversations/{id}",
            get(chat::detail).put(chat::rename).delete(chat::remove),
        )
        .route("/api/conversations/{id}/pin", put(chat::pin))
        .route("/api/conversations/search", get(chat::search))
        .route("/api/search-image", get(chat::search_image))
        .route("/api/conversations/{id}/regenerate", post(chat::regenerate))
        .route("/api/conversations/{id}/stop", post(chat::stop))
        .route("/api/conversations/{id}/ask/{ask}", post(chat::answer_ask))
        .route(
            "/api/conversations/{id}/confirm/{confirm}",
            post(chat::confirm),
        )
        .route("/api/steps", get(steps::get).put(steps::put))
        .route(
            "/api/work/ask-first",
            get(steps::get_ask_first).put(steps::put_ask_first),
        )
        .route("/api/tools", get(tools::list))
        .route("/api/tools/{name}", put(tools::put))
        .route("/api/tools-config", put(tools::put_config))
        .route("/api/browser/open", post(tools::browser_open))
        .route("/api/browser/mode", put(tools::browser_mode))
        // 自分で作る小さなアプリ（2026-12-08）
        .route("/api/miniapps", get(miniapps::list).post(miniapps::add))
        .route("/api/miniapps/{id}", axum::routing::delete(miniapps::remove))
        .route("/api/miniapps/{id}/data", get(miniapps::get_data).put(miniapps::put_data))
        .route("/api/artifacts/{id}", get(artifacts::detail))
        .route("/api/artifacts/{id}/{version}", get(artifacts::version))
        .route("/api/artifacts/{id}/{version}/view", get(artifacts::view))
        .route("/api/repos", get(repos::list).post(repos::add))
        .route("/api/repos/folders", get(repos::folders).put(repos::put_folders))
        .route("/api/repos/pick-folder", post(repos::pick_folder))
        // 定期タスク（2026-12-08）
        .route("/api/routines", get(routines::list).post(routines::add))
        .route("/api/routines/{id}", put(routines::update).delete(routines::remove))
        .route("/api/routines/{id}/run", post(routines::run_now))
        .route("/api/repos/inspect", post(repos::inspect))
        .route("/api/repos/github", get(repos::github))
        .route("/api/repos/clone", post(repos::clone))
        .route("/api/repos/{id}", put(repos::update).delete(repos::remove))
        .route("/api/ksanhub", get(ksanhub::list))
        .route("/api/ksanhub/view", get(ksanhub::view))
        .route("/api/ksanhub/icon/{id}", get(ksanhub::icon))
        .route("/api/update", get(update::status).post(update::start))
        .route(
            "/api/release",
            get(update::release_preview).post(update::release_start),
        )
        .route("/api/ksanhub/{id}/open", post(ksanhub::open))
        .route("/api/tasks", get(tasks::list).post(tasks::create))
        .route("/api/tasks/split", post(tasks::split))
        .route("/api/tasks/batch", post(tasks::batch))
        .route("/api/tasks/multi", post(tasks::multi))
        .route(
            "/api/tasks/{id}",
            get(tasks::detail).put(tasks::update).delete(tasks::remove),
        )
        .route("/api/tasks/{id}/diff", get(tasks::diff))
        .route("/api/tasks/{id}/shots/{shot}", get(tasks::shot))
        .route("/api/tasks/{id}/stop", post(tasks::stop))
        .route("/api/tasks/{id}/discard", post(tasks::discard))
        .route("/api/tasks/{id}/plan", post(tasks::answer_plan))
        .route("/api/tasks/{id}/retry", post(tasks::retry))
        .route("/api/tasks/{id}/resume", post(tasks::resume))
        .route("/api/tasks/{id}/merge", post(tasks::merge))
        .route("/api/tasks/{id}/start", post(tasks::start_now))
        .route("/api/tasks/{id}/claude", post(tasks::to_claude))
        .route("/api/tasks/{id}/agy", post(tasks::to_agy))
        .route("/api/tasks/{id}/talk", get(tasks::talk))
        .route("/api/tasks/{id}/say", post(tasks::say))
        .route("/api/tasks/{id}/model", put(tasks::put_model))
        .route("/api/tasks/{id}/answer", post(tasks::answer_question))
        .route("/api/tasks/{id}/folder/undo", post(tasks::folder_undo))
        .route("/api/folders/check", post(tasks::folder_check))
        .route("/api/folders/{repo_id}", post(tasks::folder_settle))
        .route("/api/memories", get(memories::list).post(memories::add))
        .route(
            "/api/memories/{id}",
            put(memories::update).delete(memories::remove),
        )
        .route("/api/notices", get(notices::list))
        .route("/api/notices/read", post(notices::read_all))
        .route("/api/notices/{id}/answer", post(notices::answer))
        .route("/api/notices/settings", put(notices::put_settings))
        .route("/api/notices/test", post(notices::test))
        .route("/api/voice", get(voice::status))
        .route("/api/voice/settings", put(voice::put_settings))
        .route("/api/voice/wake-learn", post(voice::wake_learn))
        .route("/api/voice/speakers", get(voice::speakers))
        .route("/api/voice/preview", post(voice::preview))
        .route("/api/voice/portrait/{speaker}", get(voice::portrait))
        // 30 秒の 16kHz・モノラルは約 1MB。少し余裕を持たせる
        .route(
            "/api/voice/turn",
            post(voice::turn).layer(axum::extract::DefaultBodyLimit::max(4 * 1024 * 1024)),
        )
        .route("/api/voice/listen", post(voice::listen))
        .route("/api/voice/focus", post(voice::focus))
        .route("/api/voice/stop", post(voice::stop))
        .route("/api/voice/warm", post(voice::warm))
        .route("/api/voice/proposals/{id}", post(voice::answer_proposal))
        // Kurashi（2026-12-07 に統合。2026-12-08 に Kurashi の画面をやめ、記録はカレンダー・ガイドは知識で Altair の画面が描く）
        .route("/api/kurashi/state", get(kurashi::state))
        .route("/api/kurashi/status", get(kurashi::status))
        .route("/api/kurashi/import", post(kurashi::import))
        .route("/api/kurashi/days/{date}", put(kurashi::put_day))
        .route("/api/kurashi/backup", post(kurashi::backup))
        .route("/api/{*rest}", any(api::not_found))
        .fallback(web::static_handler)
        .layer(middleware::from_fn(auth::csrf_guard))
        .layer(middleware::from_fn_with_state(
            state.clone(),
            auth::peer_guard,
        ))
        .layer(middleware::from_fn(security_headers))
        .layer(CompressionLayer::new())
        .with_state(state)
}

async fn security_headers(req: Request, next: Next) -> Response {
    let mut res = next.run(req).await;
    let h = res.headers_mut();
    h.insert(
        "x-content-type-options",
        HeaderValue::from_static("nosniff"),
    );
    h.insert("referrer-policy", HeaderValue::from_static("no-referrer"));
    // アーティファクトを見せる道だけは、自分で SAMEORIGIN を付ける（Altair の画面の iframe で開く）
    if !h.contains_key("x-frame-options") {
        h.insert("x-frame-options", HeaderValue::from_static("DENY"));
    }
    res
}
