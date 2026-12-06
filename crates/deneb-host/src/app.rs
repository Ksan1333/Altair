//! Deneb のアプリ本体（Deneb の src-tauri/src/lib.rs を写したもの。2026-12-07 に Altair へ統合）。画面（React）から呼ばれるコマンドを定義する。
//! Tauri の代わりに `crate::tauri` の薄い型で動き、`#[tauri::command]` の付け外し以外はできるだけ元のまま。窓の見た目の処理と起動（run）は外し、起動は [`open`] が行う。
//! 処理の中身は `deneb-core` にあり、ここでは受け渡しと実行の管理だけを行う。

use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
};

use crate::tauri::{self, AppHandle, State, ipc::Channel};
use crate::{gpu, tool_install};
use deneb_core::{
    agent::{self, Approver},
    autostart::{self, AutostartResult},
    bench::{self, BenchEvent, Suite},
    chat::{self, ChatStart, HandoffEvent, SharedStore, lock},
    compare::{self, RunMode},
    db::{
        AttachmentData, BenchRun, BenchRunDetail, CompareRun, CompareStart, ConvFilter,
        ConvOptions, ConvPatch, Conversation, ConversationDetail, Memory, NewAttachment, Preset,
        PresetInput, SearchHit, Store,
    },
    engine::{
        ChatEvent, EngineInfo, LlmEngine, LoadedModel, ModelDetail, ModelInfo, PullProgress,
        make_engine,
    },
    export,
    hf::{self, HfFile, HfModel},
    kiln,
    models_dir::{self, ModelsDirStore},
    settings::{EngineKind, Settings},
    vram::{self, KvMeta, VramEstimate},
};
use serde::{Deserialize, Serialize};
use tokio_util::sync::CancellationToken;

type CmdResult<T> = Result<T, String>;

fn err<E: ToString>(e: E) -> String {
    e.to_string()
}

pub struct AppState {
    store: SharedStore,
    /// 一時チャットの置き場。アプリの中だけの DB で、ファイルには書かず、閉じると消える
    temp: SharedStore,
    data_dir: PathBuf,
    /// 起動時に DB を開けなかった理由。あるときは画面にそれだけを出す
    startup_error: Option<String>,
    /// 生成中の応答（message_id → 停止用のトークン）
    active: Mutex<HashMap<String, CancellationToken>>,
    /// 取得中のモデル（名前 → 停止用のトークン）
    pulls: Mutex<HashMap<String, CancellationToken>>,
    bench: Mutex<Option<CancellationToken>>,
    /// Ollama を二重に起動しないように
    engine_start: tauri::async_runtime::Mutex<()>,
    /// 作ったエンジン（HTTP クライアント）。種類と宛先が変わったときだけ作り直す
    engine_cache: Mutex<Option<(EngineKind, String, Arc<dyn LlmEngine>)>>,
    /// Deneb が起動した Ollama。閉じるときに止める
    started_engines: Mutex<Vec<std::process::Child>>,
    models_store: ModelsDirStore,
    /// モデルの保存先を移している最中か（閉じる前に確かめる）
    moving: std::sync::atomic::AtomicBool,
    /// エージェントモードで許可を待っている道具（道具の記録 ID → 答えの送り口）
    approvals: Approvals,
}

type Approvals = Arc<Mutex<HashMap<String, tokio::sync::oneshot::Sender<bool>>>>;

/// 画面の「許可」「拒否」を待つ。答えは agent_approve で届く
struct ScreenApprover(Approvals);

/// 待つのをやめたら（停止など）、受け付けを外す
struct ApprovalGuard(Approvals, String);

impl Drop for ApprovalGuard {
    fn drop(&mut self) {
        self.0
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(&self.1);
    }
}

impl Approver for ScreenApprover {
    fn ask(
        &self,
        step_id: &str,
    ) -> std::pin::Pin<Box<dyn std::future::Future<Output = bool> + Send>> {
        let (tx, rx) = tokio::sync::oneshot::channel();
        self.0
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(step_id.to_string(), tx);
        let guard = ApprovalGuard(self.0.clone(), step_id.to_string());
        Box::pin(async move {
            let answer = rx.await.unwrap_or(false);
            drop(guard);
            answer
        })
    }
}

/// 移動中の印。処理がどこで終わっても外れるように
struct MovingGuard<'a>(&'a std::sync::atomic::AtomicBool);

impl Drop for MovingGuard<'_> {
    fn drop(&mut self) {
        self.0.store(false, std::sync::atomic::Ordering::SeqCst);
    }
}

impl AppState {
    fn settings(&self) -> CmdResult<Settings> {
        lock(&self.store).settings().map_err(err)
    }

    fn engine(&self) -> CmdResult<Arc<dyn LlmEngine>> {
        let settings = self.settings()?;
        let mut cache = self.engine_cache.lock().unwrap_or_else(|e| e.into_inner());
        if let Some((kind, url, engine)) = cache.as_ref()
            && *kind == settings.engine_kind
            && *url == settings.engine_url
        {
            return Ok(engine.clone());
        }
        let engine = make_engine(&settings).map_err(err)?;
        *cache = Some((settings.engine_kind, settings.engine_url, engine.clone()));
        Ok(engine)
    }

    fn keep_alive(&self) -> CmdResult<Option<String>> {
        let s = self.settings()?;
        Ok(
            (s.engine_kind == EngineKind::Ollama && !s.keep_alive.trim().is_empty())
                .then_some(s.keep_alive),
        )
    }

    /// `ollama serve` を起動して、閉じるときに止める対象として覚える
    fn spawn_serve(&self, host: &str, models_dir: Option<&str>) -> Option<std::io::Result<()>> {
        autostart::start_ollama(host, models_dir).map(|spawned| {
            spawned.map(|child| {
                self.started_engines
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .push(child)
            })
        })
    }

    fn register(&self, message_id: &str) -> CancellationToken {
        let token = CancellationToken::new();
        self.active
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(message_id.to_string(), token.clone());
        token
    }

    fn is_temp_conv(&self, id: &str) -> bool {
        lock(&self.temp).has_conversation(id).unwrap_or(false)
    }

    /// 会話の入っている保存先（一時チャットならアプリの中の DB）
    fn store_of_conv(&self, id: &str) -> &SharedStore {
        if self.is_temp_conv(id) {
            &self.temp
        } else {
            &self.store
        }
    }

    fn store_of_message(&self, id: &str) -> &SharedStore {
        if lock(&self.temp).has_message(id).unwrap_or(false) {
            &self.temp
        } else {
            &self.store
        }
    }

    /// 一時チャットの DB に、会話が使うプリセットを写す（プリセットはふだんの DB にしかないため）。
    /// 送るたびに写すので、プリセットを直せば次の応答から効く
    fn sync_temp_preset(&self, preset_id: Option<&str>) -> CmdResult<()> {
        let Some(id) = preset_id else { return Ok(()) };
        let preset = lock(&self.store).preset(id).map_err(err)?;
        if let Some(p) = preset {
            lock(&self.temp).put_preset_copy(&p).map_err(err)?;
        }
        Ok(())
    }

    fn sync_temp_preset_of(&self, conversation_id: &str) -> CmdResult<()> {
        let preset_id = lock(&self.temp)
            .conversation(conversation_id)
            .map_err(err)?
            .preset_id;
        self.sync_temp_preset(preset_id.as_deref())
    }

    fn stop_messages(&self, ids: &[String]) {
        let active = self.active.lock().unwrap_or_else(|e| e.into_inner());
        for id in ids {
            if let Some(t) = active.get(id) {
                t.cancel();
            }
        }
    }

    fn vram_total(&self) -> CmdResult<Option<u64>> {
        if let Some(g) = gpu::read() {
            return Ok(Some(g.vram_total));
        }
        let manual = self.settings()?.vram_gb_manual;
        Ok((manual > 0.0).then(|| (manual * 1024.0 * 1024.0 * 1024.0) as u64))
    }
}

/// 応答のあとに行うこと
#[derive(Clone, Copy)]
struct AfterReply {
    /// 最初の応答ならタイトルを付ける
    title: bool,
    /// この発言から覚えることを探す（送信のときだけ。再生成では同じ発言なので探さない）
    memory_from: bool,
}

#[derive(Serialize, Clone)]
#[serde(rename_all = "camelCase")]
struct MemoryUpdated {
    conversation_id: String,
    added: Vec<String>,
}

/// 応答の生成を裏で走らせる。終わったらタイトルを付け、覚えることを探し、会話一覧の更新を知らせる。
/// 一時チャット（`temp`）ではタイトルも付けず、覚えもしない
fn spawn_generation(
    app: AppHandle,
    message_id: String,
    conversation_id: String,
    channel: Channel<ChatEvent>,
    after: AfterReply,
) {
    // 画面がすぐ停止を押しても効くよう、コマンドが戻る前に登録する
    let token = app.state::<AppState>().register(&message_id);
    tauri::async_runtime::spawn(async move {
        let state = app.state::<AppState>();
        let temp = state.is_temp_conv(&conversation_id);
        let store = if temp {
            state.temp.clone()
        } else {
            state.store.clone()
        };
        let setup = state
            .engine()
            .and_then(|e| state.keep_alive().map(|k| (e, k)));
        let mut completed = false;
        match setup {
            Ok((engine, keep_alive)) => {
                let mut sink = |ev: ChatEvent| {
                    if matches!(ev, ChatEvent::Done { .. }) {
                        completed = true;
                    }
                    let _ = channel.send(ev);
                };
                let workspace = lock(&store)
                    .conversation(&conversation_id)
                    .ok()
                    .and_then(|c| c.workspace);
                let result = if workspace.is_some() {
                    let approver = ScreenApprover(state.approvals.clone());
                    agent::run(
                        &store,
                        engine.clone(),
                        &message_id,
                        keep_alive.clone(),
                        &approver,
                        &mut sink,
                        &token,
                    )
                    .await
                } else {
                    chat::generate(
                        &store,
                        engine.clone(),
                        &message_id,
                        keep_alive.clone(),
                        &mut sink,
                        &token,
                    )
                    .await
                };
                if let Err(e) = result {
                    let _ = channel.send(ChatEvent::Error {
                        message: e.to_string(),
                    });
                }
                let _ = app.emit("conv-updated", &conversation_id);
                if completed && !temp {
                    if after.title
                        && let Ok(true) = chat::auto_title(
                            &store,
                            engine.clone(),
                            &conversation_id,
                            keep_alive.clone(),
                        )
                        .await
                    {
                        let _ = app.emit("conv-updated", &conversation_id);
                    }
                    let user_message = lock(&store)
                        .message(&message_id)
                        .ok()
                        .and_then(|m| m.parent_id);
                    if after.memory_from
                        && let Some(user_message) = user_message
                    {
                        match chat::extract_memories(&store, engine, &user_message, keep_alive)
                            .await
                        {
                            Ok(added) if !added.is_empty() => {
                                let added = added.into_iter().map(|m| m.content).collect();
                                let _ = app.emit(
                                    "memory-updated",
                                    MemoryUpdated {
                                        conversation_id: conversation_id.clone(),
                                        added,
                                    },
                                );
                            }
                            // 覚えるのに失敗しても、応答はできているので知らせない
                            _ => {}
                        }
                    }
                }
            }
            Err(message) => {
                let _ = lock(&store).discard_empty_assistant(&message_id);
                let _ = channel.send(ChatEvent::Error { message });
                let _ = app.emit("conv-updated", &conversation_id);
            }
        }
        state
            .active
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(&message_id);
    });
}

// ---- 起動・状態 ----

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct AppStatus {
    startup_error: Option<String>,
    locked: bool,
    db_path: Option<String>,
    version: String,
}

fn app_status(app: AppHandle, state: State<AppState>) -> CmdResult<AppStatus> {
    let s = lock(&state.store);
    Ok(AppStatus {
        startup_error: state.startup_error.clone(),
        locked: s.lock_enabled().unwrap_or(false),
        db_path: s.path().map(|p| p.display().to_string()),
        version: app.package_info().version.to_string(),
    })
}

async fn engine_health(state: State<'_, AppState>) -> CmdResult<EngineInfo> {
    state.engine()?.health().await.map_err(err)
}

/// Ollama が動いていなければ起動する。画面が最初にエンジンを使うとき（送信・モデル一覧の画面）と「再試行」から呼ぶ
async fn engine_start(state: State<'_, AppState>) -> CmdResult<AutostartResult> {
    let _one_at_a_time = state.engine_start.lock().await;
    let settings = state.settings()?;
    let engine = state.engine()?;
    let models_dir = state.models_store.get();
    if settings.engine_kind == EngineKind::Ollama
        && let Some(dir) = models_dir.as_deref()
        && !Path::new(dir).is_dir()
    {
        return Ok(AutostartResult::ModelsDirMissing {
            path: dir.to_string(),
        });
    }
    let health = || {
        let engine = engine.clone();
        async move { engine.health().await.is_ok() }
    };
    let start = |host: &str| state.spawn_serve(host, models_dir.as_deref());
    Ok(
        autostart::ensure_running(&settings, health, start, std::time::Duration::from_secs(20))
            .await,
    )
}

// ---- モデルの保存先 ----

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ModelsDirInfo {
    path: String,
    is_default: bool,
    exists: bool,
    used_bytes: u64,
    free_bytes: Option<u64>,
}

fn models_dir_get(state: State<AppState>) -> CmdResult<ModelsDirInfo> {
    let configured = state.models_store.get();
    let home = models_dir::home_dir().ok_or("ホームフォルダが分かりません")?;
    let path = models_dir::resolve(configured.as_deref(), &home);
    let exists = path.is_dir();
    let used_bytes = if exists {
        models_dir::list_files(&path)
            .map(|f| models_dir::total_size(&f))
            .unwrap_or(0)
    } else {
        0
    };
    Ok(ModelsDirInfo {
        free_bytes: gpu::disk_free(&path),
        path: path.display().to_string(),
        is_default: configured.is_none(),
        exists,
        used_bytes,
    })
}

#[derive(Serialize, Clone)]
#[serde(tag = "phase", rename_all = "camelCase")]
enum MoveProgress {
    Stopping,
    Copying { done: u64, total: u64 },
    Starting,
    Cleaning,
}

/// Ollama を保存先 `dir` で動かし、応答を待つ
async fn restart_ollama(
    state: &AppState,
    engine: &Arc<dyn LlmEngine>,
    tray: Option<&Path>,
    host: &str,
    dir: Option<&str>,
) -> CmdResult<()> {
    match tray {
        Some(exe) => models_dir::start_tray(exe, dir).map_err(err)?,
        None => match state.spawn_serve(host, dir) {
            Some(result) => result.map_err(err)?,
            None => return Err("Ollama の実行ファイルが見つかりません".into()),
        },
    }
    for _ in 0..100 {
        if engine.health().await.is_ok() {
            return Ok(());
        }
        tokio::time::sleep(std::time::Duration::from_millis(300)).await;
    }
    Err("Ollama が新しい保存先で起動しませんでした".into())
}

/// 待ち受けが消えるまで待つ（すぐ起動し直すとポートが空いていないことがある）
async fn wait_stopped(engine: &Arc<dyn LlmEngine>) {
    for _ in 0..50 {
        if engine.health().await.is_err() {
            return;
        }
        tokio::time::sleep(std::time::Duration::from_millis(200)).await;
    }
}

#[derive(Serialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
enum MoveOutcome {
    Done,
    /// Ollama（トレイのアプリ）が自分の設定で別の場所を読んでいる。元のモデルは消さずに残した
    NeedsAppSetting {
        path: String,
        kept: Option<String>,
    },
}

/// 保存先を変える。`path` が None なら既定に戻す。
/// 移動はコピー → 起動して、移動先を本当に読んでいるか・モデルが揃っているかを確認 → 元を削除の順。
/// 途中で失敗したら設定とコピーした分を戻し、元の保存先で起動し直す
async fn models_dir_change(
    state: State<'_, AppState>,
    path: Option<String>,
    move_existing: bool,
    channel: Channel<MoveProgress>,
) -> CmdResult<MoveOutcome> {
    let _one_at_a_time = state.engine_start.lock().await;
    state
        .moving
        .store(true, std::sync::atomic::Ordering::SeqCst);
    let _moving = MovingGuard(&state.moving);
    if !state
        .active
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .is_empty()
        || !state
            .pulls
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .is_empty()
        || state
            .bench
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .is_some()
    {
        return Err("生成・取得・ベンチマークの実行中は変更できません".into());
    }
    let settings = state.settings()?;
    if settings.engine_kind != EngineKind::Ollama {
        return Err("モデルの保存先は Ollama でのみ変更できます".into());
    }
    let engine = state.engine()?;
    let host = autostart::serve_host(&settings.engine_url).map_err(err)?;
    let port: u16 = host
        .rsplit(':')
        .next()
        .and_then(|p| p.parse().ok())
        .ok_or("ポートが分かりません")?;

    let old_cfg = state.models_store.get();
    let new_cfg = path.map(|p| p.trim().to_string()).filter(|p| !p.is_empty());
    let home = models_dir::home_dir().ok_or("ホームフォルダが分かりません")?;
    let current = models_dir::resolve(old_cfg.as_deref(), &home);
    let dest = models_dir::resolve(new_cfg.as_deref(), &home);
    models_dir::validate_destination(&dest, &current).map_err(err)?;

    let files = if move_existing && current.is_dir() {
        models_dir::list_files(&current).map_err(err)?
    } else {
        Vec::new()
    };
    let total = models_dir::total_size(&files);
    if let Some(free) = gpu::disk_free(&dest)
        && free < total
    {
        return Err(format!(
            "保存先の空きが足りません（必要 {:.1} GB、空き {:.1} GB）",
            total as f64 / 1e9,
            free as f64 / 1e9
        ));
    }
    // 移動のあとで揃っているか確かめるために控える
    let before: Vec<String> = if move_existing {
        engine
            .list_models()
            .await
            .map(|l| l.into_iter().map(|m| m.name).collect())
            .unwrap_or_default()
    } else {
        Vec::new()
    };

    let _ = channel.send(MoveProgress::Stopping);
    let owner = models_dir::find_port_owner(port).map_err(err)?;
    let tray = match &owner {
        Some(o) => models_dir::stop_running(o).map_err(err)?,
        None => None,
    };
    wait_stopped(&engine).await;

    let copied = {
        let (current, dest, files, channel) = (
            current.clone(),
            dest.clone(),
            files.clone(),
            channel.clone(),
        );
        tauri::async_runtime::spawn_blocking(move || {
            models_dir::copy_models(&current, &dest, &files, &mut |done, total| {
                let _ = channel.send(MoveProgress::Copying { done, total });
            })
        })
        .await
        .map_err(err)
        .and_then(|r| r.map_err(err))
    };
    let created = match copied {
        Ok(c) => c,
        Err(e) => {
            let back =
                restart_ollama(&state, &engine, tray.as_deref(), &host, old_cfg.as_deref()).await;
            return Err(match back {
                Ok(()) => format!("コピーに失敗したので元の保存先に戻しました（{e}）"),
                Err(b) => format!(
                    "コピーに失敗しました（{e}）。元の保存先での再起動にも失敗しました（{b}）"
                ),
            });
        }
    };

    let _ = channel.send(MoveProgress::Starting);
    let mut probe = None;
    let switched = async {
        probe = models_dir::write_probe(&dest, &files, &deneb_core::now_ms().to_string())
            .map_err(err)?;
        state.models_store.set(new_cfg.as_deref()).map_err(err)?;
        restart_ollama(&state, &engine, tray.as_deref(), &host, new_cfg.as_deref()).await?;
        let after = engine.list_models().await.map_err(err)?;
        let uses_dest = match &probe {
            Some(p) => after.iter().any(|m| p.matches(&m.name)),
            // 目印を置けない（モデルが無い）ときは、トレイのログで確かめる。Deneb が起動したものは環境変数どおり
            None => {
                tray.is_none()
                    || models_dir::tray_models_dir().is_none_or(|d| models_dir::same_dir(&d, &dest))
            }
        };
        if uses_dest
            && let Some(lost) = before
                .iter()
                .find(|name| !after.iter().any(|m| &m.name == *name))
        {
            return Err(format!("移動先で「{lost}」が見つかりません"));
        }
        Ok(uses_dest)
    }
    .await;
    if let Some(p) = &probe {
        models_dir::remove_probe(&dest, p);
    }
    let uses_dest = match switched {
        Ok(u) => u,
        Err(e) => {
            // 設定を戻し、移動先で動いている Ollama を止めて元の保存先で起動し直す
            let _ = state.models_store.set(old_cfg.as_deref());
            if let Ok(Some(o)) = models_dir::find_port_owner(port) {
                let _ = models_dir::stop_running(&o);
                wait_stopped(&engine).await;
            }
            models_dir::remove_files(&dest, &created);
            let back =
                restart_ollama(&state, &engine, tray.as_deref(), &host, old_cfg.as_deref()).await;
            return Err(match back {
                Ok(()) => format!("{e}。元の保存先に戻しました"),
                Err(b) => format!("{e}。元の保存先での再起動にも失敗しました（{b}）"),
            });
        }
    };
    if !uses_dest {
        // 設定とコピーはそのままにして、元も消さない。Ollama アプリ側で保存先を合わせてもらう
        return Ok(MoveOutcome::NeedsAppSetting {
            path: dest.display().to_string(),
            kept: (move_existing && !files.is_empty()).then(|| current.display().to_string()),
        });
    }

    if move_existing {
        let _ = channel.send(MoveProgress::Cleaning);
        let rels: Vec<PathBuf> = files.iter().map(|(p, _)| p.clone()).collect();
        let failed = models_dir::remove_files(&current, &rels);
        if failed > 0 {
            return Err(format!(
                "移動しましたが、元のファイルを {failed} 個消せませんでした（{}）",
                current.display()
            ));
        }
    }
    Ok(MoveOutcome::Done)
}

/// 移動中に閉じようとしたとき、画面で確かめたうえで閉じる
fn app_force_quit(app: AppHandle) {
    app.exit(0);
}

// ---- チャット ----

#[allow(clippy::too_many_arguments)]
fn chat_send(
    app: AppHandle,
    state: State<AppState>,
    conversation_id: String,
    content: String,
    parent_id: Option<String>,
    attachments: Option<Vec<NewAttachment>>,
    attachments_from: Option<String>,
    channel: Channel<ChatEvent>,
) -> CmdResult<ChatStart> {
    if state.is_temp_conv(&conversation_id) {
        state.sync_temp_preset_of(&conversation_id)?;
    }
    let start = chat::prepare_send_with(
        &lock(state.store_of_conv(&conversation_id)),
        &conversation_id,
        &content,
        parent_id.as_deref(),
        attachments.as_deref().unwrap_or_default(),
        attachments_from.as_deref(),
    )
    .map_err(err)?;
    spawn_generation(
        app,
        start.message_id.clone(),
        conversation_id,
        channel,
        AfterReply {
            title: true,
            memory_from: true,
        },
    );
    Ok(start)
}

fn chat_regenerate(
    app: AppHandle,
    state: State<AppState>,
    message_id: String,
    channel: Channel<ChatEvent>,
) -> CmdResult<String> {
    let store = state.store_of_message(&message_id).clone();
    let conv = lock(&store)
        .message(&message_id)
        .map_err(err)?
        .conversation_id;
    if state.is_temp_conv(&conv) {
        state.sync_temp_preset_of(&conv)?;
    }
    let new_id = chat::prepare_regenerate(&lock(&store), &message_id).map_err(err)?;
    spawn_generation(
        app,
        new_id.clone(),
        conv,
        channel,
        AfterReply {
            title: false,
            memory_from: false,
        },
    );
    Ok(new_id)
}

/// 長い会話を要約して、続きの会話を作る。止めたら None
async fn chat_handoff(
    state: State<'_, AppState>,
    conversation_id: String,
    channel: Channel<HandoffEvent>,
) -> CmdResult<Option<Conversation>> {
    let store = state.store_of_conv(&conversation_id).clone();
    let engine = state.engine()?;
    let keep_alive = state.keep_alive()?;
    let key = format!("handoff:{conversation_id}");
    let token = state.register(&key);
    let result = chat::handoff(
        &store,
        engine,
        &conversation_id,
        keep_alive,
        &mut |ev| {
            let _ = channel.send(ev);
        },
        &token,
    )
    .await;
    state
        .active
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .remove(&key);
    result.map_err(err)
}

fn chat_handoff_cancel(state: State<AppState>, conversation_id: String) {
    state.stop_messages(&[format!("handoff:{conversation_id}")]);
}

// ---- 添付 ----

/// 添付として読めるファイルの大きさ
const MAX_READ_BYTES: u64 = 64 * 1024 * 1024;

/// 添付するファイルの中身を読む。画像の縮小と、文字・PDF の取り出しは画面で行う
fn file_read(path: String) -> CmdResult<tauri::ipc::Response> {
    let meta = std::fs::metadata(&path).map_err(err)?;
    if !meta.is_file() {
        return Err("ファイルではありません".into());
    }
    if meta.len() > MAX_READ_BYTES {
        return Err(format!(
            "ファイルが大きすぎます（{} MB まで）",
            MAX_READ_BYTES / 1024 / 1024
        ));
    }
    std::fs::read(&path)
        .map(tauri::ipc::Response::new)
        .map_err(err)
}

/// 添付の中身（大きな画像を見るとき・ファイルから取り出した文字を見るとき）
fn attachment_get(state: State<AppState>, id: String) -> CmdResult<AttachmentData> {
    let store = if lock(&state.temp).has_attachment(&id).unwrap_or(false) {
        &state.temp
    } else {
        &state.store
    };
    lock(store).attachment_data(&id).map_err(err)
}

// ---- メモリ ----

fn memory_list(state: State<AppState>) -> CmdResult<Vec<Memory>> {
    lock(&state.store).list_memories().map_err(err)
}

fn memory_add(state: State<AppState>, content: String) -> CmdResult<Memory> {
    lock(&state.store).add_memory(&content).map_err(err)
}

fn memory_update(state: State<AppState>, id: String, content: String) -> CmdResult<Memory> {
    lock(&state.store).update_memory(&id, &content).map_err(err)
}

fn memory_delete(state: State<AppState>, id: String) -> CmdResult<()> {
    lock(&state.store).delete_memory(&id).map_err(err)
}

fn memory_clear(state: State<AppState>) -> CmdResult<usize> {
    lock(&state.store).clear_memories().map_err(err)
}

/// エージェントモードの書き換え・コマンドを許可するか、拒否する
fn agent_approve(state: State<AppState>, step_id: String, allow: bool) -> CmdResult<()> {
    let tx = state
        .approvals
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .remove(&step_id);
    match tx {
        Some(tx) => {
            let _ = tx.send(allow);
            Ok(())
        }
        None => Err("この操作はもう待っていません（応答が止まったか、終わっています）".into()),
    }
}

fn chat_stop(state: State<AppState>, message_id: String) {
    if let Some(t) = state
        .active
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .get(&message_id)
    {
        t.cancel();
    }
}

// ---- 会話 ----

/// 会話を作る。一時チャット（`temporary`）はアプリの中の DB に作り、メモリを使わない
fn conv_create(
    state: State<AppState>,
    model: String,
    preset_id: Option<String>,
    temporary: Option<bool>,
    use_memory: Option<bool>,
    workspace: Option<String>,
    agent_auto: Option<bool>,
) -> CmdResult<Conversation> {
    let temporary = temporary.unwrap_or(false);
    let workspace = workspace
        .map(|w| w.trim().to_string())
        .filter(|w| !w.is_empty());
    if let Some(w) = &workspace {
        // ここで開けるか確かめる（送るたびにも確かめる）
        agent::path::Workspace::open(w).map_err(err)?;
    }
    {
        let s = lock(&state.store);
        if !model.is_empty() {
            let mut cfg = s.settings().map_err(err)?;
            cfg.last_model = model.clone();
            s.save_settings(&cfg).map_err(err)?;
        }
    }
    let opts = ConvOptions {
        use_memory: use_memory.unwrap_or(true) && !temporary,
        temporary,
        workspace,
        agent_auto: agent_auto.unwrap_or(false),
    };
    if temporary {
        state.sync_temp_preset(preset_id.as_deref())?;
        return lock(&state.temp)
            .create_conversation_with(&model, preset_id.as_deref(), &opts)
            .map_err(err);
    }
    lock(&state.store)
        .create_conversation_with(&model, preset_id.as_deref(), &opts)
        .map_err(err)
}

fn conv_list(state: State<AppState>, filter: ConvFilter) -> CmdResult<Vec<Conversation>> {
    lock(&state.store).list_conversations(&filter).map_err(err)
}

fn conv_get(state: State<AppState>, id: String) -> CmdResult<ConversationDetail> {
    lock(state.store_of_conv(&id))
        .conversation_detail(&id)
        .map_err(err)
}

fn conv_search(state: State<AppState>, query: String) -> CmdResult<Vec<SearchHit>> {
    lock(&state.store).search(&query).map_err(err)
}

fn conv_update(state: State<AppState>, id: String, patch: ConvPatch) -> CmdResult<()> {
    if let Some(model) = patch.model.as_ref().filter(|m| !m.is_empty()) {
        let s = lock(&state.store);
        let mut cfg = s.settings().map_err(err)?;
        cfg.last_model = model.clone();
        s.save_settings(&cfg).map_err(err)?;
    }
    if state.is_temp_conv(&id) {
        if let Some(preset) = &patch.preset_id {
            state.sync_temp_preset(preset.as_deref())?;
        }
        // 一時チャットはメモリを使わないまま
        let patch = ConvPatch {
            use_memory: None,
            ..patch
        };
        return lock(&state.temp)
            .update_conversation(&id, &patch)
            .map_err(err);
    }
    lock(&state.store)
        .update_conversation(&id, &patch)
        .map_err(err)
}

/// ゴミ箱へ移す。一時チャットは生成を止めて、すぐに消す
fn conv_delete(state: State<AppState>, id: String) -> CmdResult<()> {
    if state.is_temp_conv(&id) {
        let ids = lock(&state.temp).message_ids_of(&id).map_err(err)?;
        state.stop_messages(&ids);
        return lock(&state.temp)
            .delete_conversation_forever(&id)
            .map_err(err);
    }
    lock(&state.store).trash_conversation(&id).map_err(err)
}

fn conv_restore(state: State<AppState>, id: String) -> CmdResult<()> {
    lock(&state.store).restore_conversation(&id).map_err(err)
}

fn conv_delete_forever(state: State<AppState>, id: String) -> CmdResult<()> {
    lock(&state.store)
        .delete_conversation_forever(&id)
        .map_err(err)
}

fn conv_switch_branch(state: State<AppState>, message_id: String) -> CmdResult<()> {
    lock(state.store_of_message(&message_id))
        .switch_branch(&message_id)
        .map_err(err)
}

fn conv_tags(state: State<AppState>) -> CmdResult<Vec<String>> {
    lock(&state.store).list_tags().map_err(err)
}

fn conv_export(state: State<AppState>, id: String, format: String, path: String) -> CmdResult<()> {
    let text = {
        let s = lock(state.store_of_conv(&id));
        match format.as_str() {
            "json" => export::to_json(&s, &id),
            _ => export::to_markdown(&s, &id),
        }
        .map_err(err)?
    };
    std::fs::write(path, text).map_err(err)
}

// ---- モデル ----

async fn model_list(state: State<'_, AppState>) -> CmdResult<Vec<ModelEntry>> {
    let engine = state.engine()?;
    let models = engine.list_models().await.map_err(err)?;
    let (vram_total, ram_free) = (state.vram_total()?, Some(gpu::ram_free()));
    let mut out = Vec::with_capacity(models.len());
    for info in models {
        // 詳細が取れなくても一覧は出す（llama.cpp など）
        let detail = engine.show(&info.name).await.ok();
        let fit = (info.size > 0).then(|| {
            vram::estimate(
                info.size,
                detail.as_ref().and_then(|d| d.kv_meta),
                deneb_core::engine::DEFAULT_NUM_CTX as u64,
                vram_total,
                ram_free,
            )
            .fit
        });
        out.push(ModelEntry {
            experts: detail.and_then(|d| d.experts),
            fit,
            info,
        });
    }
    Ok(out)
}

/// 一覧の 1 件。選ぶときに分かるよう、MoE かどうかと、既定のコンテキスト長で GPU に載るかを添える
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ModelEntry {
    #[serde(flatten)]
    info: ModelInfo,
    experts: Option<deneb_core::engine::Experts>,
    fit: Option<vram::Fit>,
}

async fn model_show(state: State<'_, AppState>, name: String) -> CmdResult<ModelDetail> {
    state.engine()?.show(&name).await.map_err(err)
}

async fn model_ps(state: State<'_, AppState>) -> CmdResult<Vec<LoadedModel>> {
    state.engine()?.loaded().await.map_err(err)
}

async fn model_pull(
    app: AppHandle,
    state: State<'_, AppState>,
    name: String,
    channel: Channel<PullProgress>,
) -> CmdResult<()> {
    let engine = state.engine()?;
    // 取るのは Ollama だが、取っている間は外と通信しているので状態の帯に出す
    let _net = NetGuard::begin(&app, "model-pull");
    let token = CancellationToken::new();
    state
        .pulls
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .insert(name.clone(), token.clone());
    let result = engine
        .pull(
            &name,
            &mut |p| {
                let _ = channel.send(p);
            },
            &token,
        )
        .await;
    state
        .pulls
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .remove(&name);
    result.map_err(err)
}

fn model_pull_cancel(state: State<AppState>, name: String) {
    if let Some(t) = state
        .pulls
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .get(&name)
    {
        t.cancel();
    }
}

async fn model_delete(state: State<'_, AppState>, name: String) -> CmdResult<()> {
    state.engine()?.delete(&name).await.map_err(err)
}

async fn hf_search(app: AppHandle, query: String) -> CmdResult<Vec<HfModel>> {
    let _net = NetGuard::begin(&app, "huggingface");
    hf::search(&query).await.map_err(err)
}

async fn hf_files(app: AppHandle, repo: String) -> CmdResult<Vec<HfFile>> {
    let _net = NetGuard::begin(&app, "huggingface");
    hf::files(&repo).await.map_err(err)
}

// ---- 外との通信（状態の帯） ----

/// 外と通信している処理の数（種類ごと）。0 の間は、状態の帯に「外部とつながっていません」と出す。
/// 種類: huggingface（モデルを探す）・github（Ollama を入れる）・model-pull（Ollama がモデルを取る）
#[derive(Default)]
struct NetActivity(Mutex<HashMap<&'static str, usize>>);

/// 通信している間だけ持つ札。落とすと数を減らし、画面に知らせる（失敗・中止でも必ず減る）
struct NetGuard {
    app: AppHandle,
    kind: &'static str,
}

impl NetGuard {
    fn begin(app: &AppHandle, kind: &'static str) -> Self {
        if let Some(n) = app.try_state::<NetActivity>() {
            *n.0.lock()
                .unwrap_or_else(|e| e.into_inner())
                .entry(kind)
                .or_default() += 1;
        }
        emit_net(app);
        Self {
            app: app.clone(),
            kind,
        }
    }
}

impl Drop for NetGuard {
    fn drop(&mut self) {
        if let Some(n) = self.app.try_state::<NetActivity>() {
            let mut map = n.0.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(c) = map.get_mut(self.kind) {
                *c = c.saturating_sub(1);
                if *c == 0 {
                    map.remove(self.kind);
                }
            }
        }
        emit_net(&self.app);
    }
}

fn net_kinds(app: &AppHandle) -> Vec<&'static str> {
    let mut kinds: Vec<_> = app
        .try_state::<NetActivity>()
        .map(|n| {
            n.0.lock()
                .unwrap_or_else(|e| e.into_inner())
                .keys()
                .copied()
                .collect()
        })
        .unwrap_or_default();
    kinds.sort_unstable();
    kinds
}

fn emit_net(app: &AppHandle) {
    let _ = app.emit("net-activity", net_kinds(app));
}

/// 今、外と通信している処理の種類（画面を開いたときに読む。あとは net-activity で届く）
fn net_activity(app: AppHandle) -> Vec<&'static str> {
    net_kinds(&app)
}

/// Ollama の最新版を公式の配布元（GitHub Releases）に問い合わせる。中身は tool_install（ほかのアプリと同じファイル）で、
/// ここでは通信している間を状態の帯に出すためだけに包む。画面の部品 OllamaSetup.tsx（これもほかのアプリと同じ）が
/// 呼ぶ名前のままにするため、コマンドの名前を付け替える
async fn ollama_setup_latest_tracked(app: AppHandle) -> Result<tool_install::Latest, String> {
    let _net = NetGuard::begin(&app, "github");
    tool_install::ollama_setup_latest().await
}

/// Ollama を取って入れる（tool_install と同じ。取ってから入れ終わるまでを「通信している」として出す）
async fn ollama_setup_install_tracked(app: AppHandle) -> Result<String, String> {
    let _net = NetGuard::begin(&app, "github");
    tool_install::ollama_setup_install(app.clone()).await
}

// ---- 窓の見た目（設定の「見た目」） ----

// ---- VRAM ----

#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
enum ModelRef {
    /// 導入済みのモデル（`/api/show` のメタデータを使う）
    Local { name: String },
    /// 未取得のファイル（ファイルサイズからの概算）
    File {
        #[serde(rename = "sizeBytes")]
        size_bytes: u64,
    },
}

async fn local_size_and_meta(
    engine: &Arc<dyn LlmEngine>,
    name: &str,
) -> CmdResult<(u64, Option<KvMeta>)> {
    let size = engine
        .list_models()
        .await
        .map_err(err)?
        .into_iter()
        .find(|m| m.name == name)
        .map(|m| m.size)
        .unwrap_or(0);
    let meta = engine.show(name).await.ok().and_then(|d| d.kv_meta);
    Ok((size, meta))
}

async fn vram_estimate(
    state: State<'_, AppState>,
    model_ref: ModelRef,
    n_ctx: u64,
) -> CmdResult<VramEstimate> {
    let (size, meta) = match model_ref {
        ModelRef::Local { name } => local_size_and_meta(&state.engine()?, &name).await?,
        ModelRef::File { size_bytes } => (size_bytes, None),
    };
    Ok(vram::estimate(
        size,
        meta,
        n_ctx,
        state.vram_total()?,
        Some(gpu::ram_free()),
    ))
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct GpuStatus {
    detected: Option<gpu::GpuInfo>,
    vram_bytes: Option<u64>,
    ram_free_bytes: u64,
}

fn gpu_info(state: State<AppState>) -> CmdResult<GpuStatus> {
    Ok(GpuStatus {
        detected: gpu::read(),
        vram_bytes: state.vram_total()?,
        ram_free_bytes: gpu::ram_free(),
    })
}

// ---- プリセット ----

fn preset_list(state: State<AppState>) -> CmdResult<Vec<Preset>> {
    lock(&state.store).list_presets().map_err(err)
}

fn preset_save(
    state: State<AppState>,
    id: Option<String>,
    input: PresetInput,
) -> CmdResult<Preset> {
    lock(&state.store)
        .save_preset(id.as_deref(), &input)
        .map_err(err)
}

fn preset_delete(state: State<AppState>, id: String) -> CmdResult<()> {
    lock(&state.store).delete_preset(&id).map_err(err)
}

fn preset_for_model(state: State<AppState>, model: String) -> CmdResult<Option<Preset>> {
    lock(&state.store).preset_for_model(&model).map_err(err)
}

fn preset_export(state: State<AppState>, path: String) -> CmdResult<()> {
    let text = lock(&state.store).export_presets().map_err(err)?;
    std::fs::write(path, text).map_err(err)
}

fn preset_import(state: State<AppState>, path: String) -> CmdResult<usize> {
    let text = std::fs::read_to_string(path).map_err(err)?;
    lock(&state.store).import_presets(&text).map_err(err)
}

// ---- 設定 ----

fn settings_get(state: State<AppState>) -> CmdResult<Settings> {
    state.settings()
}

fn settings_set(app: AppHandle, state: State<AppState>, settings: Settings) -> CmdResult<()> {
    // 外部の宛先を保存させない（§3.3）
    deneb_core::net::ensure_local(&settings.engine_url).map_err(err)?;
    let before = state.settings()?;
    lock(&state.store).save_settings(&settings).map_err(err)?;
    let _ = (&app, before);
    Ok(())
}

// ---- 比較 ----

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct CompareStartInfo {
    #[serde(flatten)]
    start: CompareStart,
    mode: RunMode,
}

const COMPARE_DEFAULT_CTX: u64 = deneb_core::engine::DEFAULT_NUM_CTX as u64;

/// いま使える VRAM（空き + Ollama がすでに載せている分）。分からなければ容量そのもの
async fn available_vram(state: &AppState, engine: &Arc<dyn LlmEngine>) -> CmdResult<Option<u64>> {
    if let Some(g) = gpu::read() {
        let loaded: u64 = engine
            .loaded()
            .await
            .map(|l| l.iter().map(|m| m.size_vram).sum())
            .unwrap_or(0);
        return Ok(Some(g.vram_free.saturating_add(loaded).min(g.vram_total)));
    }
    state.vram_total()
}

async fn compare_start(
    app: AppHandle,
    state: State<'_, AppState>,
    prompt: String,
    left_model: String,
    right_model: String,
    preset_id: Option<String>,
    left: Channel<ChatEvent>,
    right: Channel<ChatEvent>,
) -> CmdResult<CompareStartInfo> {
    if prompt.trim().is_empty() {
        return Err("メッセージが空です".into());
    }
    let engine = state.engine()?;
    let n_ctx = {
        let s = lock(&state.store);
        let preset = preset_id
            .as_deref()
            .map(|id| s.preset(id))
            .transpose()
            .map_err(err)?
            .flatten();
        preset
            .and_then(|p| p.params.num_ctx)
            .map(u64::from)
            .unwrap_or(COMPARE_DEFAULT_CTX)
    };
    let need = |(size, meta): (u64, Option<KvMeta>)| vram::required_bytes(size, meta, n_ctx).0;
    let left_need = need(local_size_and_meta(&engine, &left_model).await?);
    let right_need = need(local_size_and_meta(&engine, &right_model).await?);
    let mode = compare::plan(
        left_need,
        right_need,
        available_vram(&state, &engine).await?,
    );
    let start = lock(&state.store)
        .start_compare(&prompt, &left_model, &right_model, preset_id.as_deref())
        .map_err(err)?;
    let keep_alive = state.keep_alive()?;
    let (l_token, r_token) = (
        state.register(&start.left_message_id),
        state.register(&start.right_message_id),
    );
    let (l_id, r_id) = (
        start.left_message_id.clone(),
        start.right_message_id.clone(),
    );

    tauri::async_runtime::spawn(async move {
        let state = app.state::<AppState>();
        let store = state.store.clone();
        let run_side = |id: String, ch: Channel<ChatEvent>, token: CancellationToken| {
            let (store, engine, keep_alive) = (store.clone(), engine.clone(), keep_alive.clone());
            async move {
                let mut sink = |ev: ChatEvent| {
                    let _ = ch.send(ev);
                };
                if let Err(e) =
                    chat::generate(&store, engine, &id, keep_alive, &mut sink, &token).await
                {
                    let _ = ch.send(ChatEvent::Error {
                        message: e.to_string(),
                    });
                }
            }
        };
        match mode {
            RunMode::Parallel => {
                tokio::join!(
                    run_side(l_id.clone(), left, l_token),
                    run_side(r_id.clone(), right, r_token)
                );
            }
            RunMode::Sequential => {
                run_side(l_id.clone(), left, l_token).await;
                run_side(r_id.clone(), right, r_token).await;
            }
        }
        let mut active = state.active.lock().unwrap_or_else(|e| e.into_inner());
        active.remove(&l_id);
        active.remove(&r_id);
    });
    Ok(CompareStartInfo { start, mode })
}

fn compare_list(state: State<AppState>) -> CmdResult<Vec<CompareRun>> {
    lock(&state.store).list_compare_runs(50).map_err(err)
}

fn compare_verdict(
    state: State<AppState>,
    run_id: String,
    verdict: Option<String>,
    note: Option<String>,
) -> CmdResult<()> {
    lock(&state.store)
        .set_compare_verdict(&run_id, verdict.as_deref(), note.as_deref())
        .map_err(err)
}

fn compare_delete(state: State<AppState>, run_id: String) -> CmdResult<()> {
    lock(&state.store).delete_compare_run(&run_id).map_err(err)
}

// ---- ベンチマーク ----

fn suites_of(state: &AppState) -> CmdResult<Vec<Suite>> {
    bench::load_suites(Some(&state.data_dir.join("bench").join("suites"))).map_err(err)
}

fn bench_suites(state: State<AppState>) -> CmdResult<Vec<Suite>> {
    suites_of(&state)
}

fn bench_start(
    app: AppHandle,
    state: State<AppState>,
    suite_id: String,
    model: String,
    channel: Channel<BenchEvent>,
) -> CmdResult<()> {
    let suite = suites_of(&state)?
        .into_iter()
        .find(|s| s.id == suite_id)
        .ok_or_else(|| format!("問題セットが見つかりません: {suite_id}"))?;
    let engine = state.engine()?;
    let keep_alive = state.keep_alive()?;
    let token = CancellationToken::new();
    {
        let mut slot = state.bench.lock().unwrap_or_else(|e| e.into_inner());
        if slot.is_some() {
            return Err("ベンチマークを実行中です".into());
        }
        *slot = Some(token.clone());
    }
    tauri::async_runtime::spawn(async move {
        let state = app.state::<AppState>();
        let mut sink = |ev: BenchEvent| {
            let _ = channel.send(ev);
        };
        if let Err(e) = bench::run(
            &state.store,
            engine,
            &suite,
            &model,
            keep_alive,
            &mut sink,
            &token,
        )
        .await
        {
            let _ = channel.send(BenchEvent::Error {
                message: e.to_string(),
            });
        }
        *state.bench.lock().unwrap_or_else(|e| e.into_inner()) = None;
    });
    Ok(())
}

fn bench_stop(state: State<AppState>) {
    if let Some(t) = state
        .bench
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .as_ref()
    {
        t.cancel();
    }
}

fn bench_list(state: State<AppState>) -> CmdResult<Vec<BenchRun>> {
    lock(&state.store).list_bench_runs().map_err(err)
}

fn bench_detail(state: State<AppState>, run_id: String) -> CmdResult<BenchRunDetail> {
    lock(&state.store).bench_run_detail(&run_id).map_err(err)
}

fn bench_score(state: State<AppState>, result_id: String, score: Option<i64>) -> CmdResult<()> {
    lock(&state.store)
        .set_manual_score(&result_id, score)
        .map_err(err)
}

fn bench_delete(state: State<AppState>, run_id: String) -> CmdResult<()> {
    lock(&state.store).delete_bench_run(&run_id).map_err(err)
}

// ---- Kiln 連携 ----

fn kiln_dir(state: &AppState) -> CmdResult<PathBuf> {
    let configured = state.settings()?.kiln_outbox;
    Ok(if configured.trim().is_empty() {
        state.data_dir.join("kiln-outbox")
    } else {
        PathBuf::from(configured)
    })
}

fn kiln_send(
    state: State<AppState>,
    prompt: String,
    model: Option<String>,
    conversation_id: Option<String>,
) -> CmdResult<String> {
    let dir = kiln_dir(&state)?;
    let path =
        kiln::send(&dir, &prompt, model.as_deref(), conversation_id.as_deref()).map_err(err)?;
    Ok(path.display().to_string())
}

fn kiln_outbox(state: State<AppState>) -> CmdResult<String> {
    Ok(kiln_dir(&state)?.display().to_string())
}

// ---- データの保存先 ----

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Location {
    db_path: String,
}

fn location_file(data_dir: &Path) -> PathBuf {
    data_dir.join("location.json")
}

fn data_backup(state: State<AppState>, path: String) -> CmdResult<()> {
    lock(&state.store).backup_to(Path::new(&path)).map_err(err)
}

/// KsanHub のバックアップの保存先。KsanHub の設定（`%USERPROFILE%\.ksanhub\KsanHub\settings.json` の `backupDir`）、
/// なければ KsanHub の既定の `%USERPROFILE%\.ksanhub\KsanHub\backups`。
fn ksanhub_backup_root(home: &Path) -> PathBuf {
    let hub = ksan_home(home).join("KsanHub");
    let configured = std::fs::read_to_string(hub.join("settings.json"))
        .ok()
        .and_then(|t| {
            serde_json::from_str::<serde_json::Value>(t.trim_start_matches('\u{feff}')).ok()
        })
        .and_then(|v| {
            v.get("backupDir")
                .and_then(|d| d.as_str())
                .map(|d| d.trim().to_string())
        })
        .filter(|d| !d.is_empty());
    configured
        .map(PathBuf::from)
        .unwrap_or_else(|| hub.join("backups"))
}

/// 「バックアップを作成」: KsanHub のバックアップの保存先の `iori\app-backups\deneb-backup-<日時>.db` に写し、そのパスを返す
/// （KsanHub の世代と一緒に保存先のドライブへ置かれ、KsanHub で保存先を変えると一緒に移る）。
/// `iori` は KsanHub の一覧（catalog.json）の id。改名しても id は変えない（KsanHub のバックアップのフォルダと設定がこの id で並ぶため）
fn data_backup_to_hub(app: AppHandle, state: State<AppState>, stamp: String) -> CmdResult<String> {
    if stamp.is_empty()
        || stamp.len() > 32
        || !stamp.chars().all(|c| c.is_ascii_digit() || c == '-')
    {
        return Err("日時の形式が正しくありません".into());
    }
    let home = app.path().home_dir().map_err(err)?;
    let root = ksanhub_backup_root(&home);
    let dir = root.join(CATALOG_ID).join("app-backups");
    std::fs::create_dir_all(&dir).map_err(|e| {
        format!(
            "KsanHub のバックアップの保存先（{}）に書けません: {e}",
            root.display()
        )
    })?;
    let mut dest = dir.join(format!("deneb-backup-{stamp}.db"));
    let mut n = 2;
    while dest.exists() {
        dest = dir.join(format!("deneb-backup-{stamp}-{n}.db"));
        n += 1;
    }
    lock(&state.store).backup_to(&dest).map_err(err)?;
    Ok(dest.display().to_string())
}

/// DB を別の場所へ移す（F-SET-04）。元のファイルは消さず残す
fn data_move(state: State<AppState>, path: String) -> CmdResult<()> {
    if !state
        .active
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .is_empty()
    {
        return Err("生成中は保存先を変更できません".into());
    }
    let dest = PathBuf::from(&path);
    if dest.exists() {
        return Err("そのファイルはすでにあります。別の名前を指定してください".into());
    }
    let mut guard = lock(&state.store);
    guard.backup_to(&dest).map_err(err)?;
    let moved = Store::open(&dest).map_err(err)?;
    std::fs::write(
        location_file(&state.data_dir),
        serde_json::to_vec(&Location { db_path: path }).map_err(err)?,
    )
    .map_err(err)?;
    let old = guard.path().map(PathBuf::from);
    *guard = moved;
    // 元の名前のまま残すと、KsanHub のバックアップが古いデータを取り続けて気づけない。
    // 名前を変えておけば「データがない」と知らせる（念のため中身は残す）
    if let Some(old) = old {
        let mut renamed = old.into_os_string();
        let from = PathBuf::from(&renamed);
        renamed.push(".old");
        let _ = std::fs::rename(&from, PathBuf::from(renamed));
    }
    Ok(())
}

// ---- 起動ロック ----

fn lock_unlock(state: State<AppState>, code: String) -> CmdResult<bool> {
    lock(&state.store).lock_verify(&code).map_err(err)
}

fn lock_set(state: State<AppState>, current: Option<String>, code: String) -> CmdResult<()> {
    lock(&state.store)
        .lock_set(current.as_deref(), &code)
        .map_err(err)
}

fn lock_clear(state: State<AppState>, current: String) -> CmdResult<()> {
    lock(&state.store).lock_clear(&current).map_err(err)
}

// ---- 起動 ----

/// 自作アプリのデータをまとめる場所。KsanHub の「場所を変更」で移していれば環境変数 KSANHUB_HOME、なければ `<ホーム>\.ksanhub`。
/// （移した場合も `<ホーム>\.ksanhub` は新しい場所へのジャンクションになっている。テストでは環境変数を見ない）
pub(crate) fn ksan_home(home: &Path) -> PathBuf {
    #[cfg(not(test))]
    if let Some(v) = std::env::var_os("KSANHUB_HOME").filter(|v| !v.is_empty()) {
        return PathBuf::from(v);
    }
    home.join(".ksanhub")
}

/// データの置き場の名前（`%USERPROFILE%\.ksanhub\Deneb`）
const DATA_NAME: &str = "Deneb";
/// 改名する前（1.2.0 までの Iori）の置き場の名前
const OLD_DATA_NAME: &str = "Iori";
/// KsanHub の一覧（scoop-bucket の catalog.json）の id。バックアップの置き場 `<id>\app-backups` に使う。改名しても変えない
const CATALOG_ID: &str = "iori";
/// DB のファイル名。改名しても変えない（KsanHub のバックアップがこの名前で取る。前の版の location.json もこの名前を指す）
const DB_FILE: &str = "iori.db";

/// データの置き場: `%USERPROFILE%\.ksanhub\Deneb`（自作アプリのデータをまとめる場所。[`ksan_home`]）。
/// 前の場所にあれば、フォルダーごと移す（同じドライブなら名前を変えるだけ）。前の場所は新しい順に
/// `.ksanhub\Iori`（1.2.0 まで。改名する前の名前）と `%APPDATA%\Iori`（0.1.3 まで）。
/// location.json が前の場所の中の DB を指していれば、移した先に付け替える。
/// 使用中などで移せなければ、今回は前の場所を使い、次に開いたときにまた試す。
fn resolve_data_dir(home: Option<PathBuf>, appdata_legacy: PathBuf) -> PathBuf {
    let Some(home) = home else {
        return appdata_legacy;
    };
    let hub = ksan_home(&home);
    let dir = hub.join(DATA_NAME);
    if dir.exists() {
        return dir;
    }
    for old in old_data_dirs(&home, appdata_legacy) {
        if !old.exists() {
            continue;
        }
        let moved = std::fs::create_dir_all(&hub).is_ok() && std::fs::rename(&old, &dir).is_ok();
        if !moved {
            return old;
        }
        rebase_location(&dir, &old);
        return dir;
    }
    dir
}

/// 前の置き場（新しい順）: 1.2.0 までの `.ksanhub\Iori` と、0.1.3 までの `%APPDATA%\Iori`
fn old_data_dirs(home: &Path, appdata_legacy: PathBuf) -> [PathBuf; 2] {
    [ksan_home(home).join(OLD_DATA_NAME), appdata_legacy]
}

/// location.json が移した元（`old`）の中の DB を指していれば、移した先（`dir`）に付け替える
fn rebase_location(dir: &Path, old: &Path) {
    let loc = location_file(dir);
    if let Some(l) = std::fs::read(&loc)
        .ok()
        .and_then(|b| serde_json::from_slice::<Location>(&b).ok())
        && let Ok(rest) = Path::new(&l.db_path).strip_prefix(old)
    {
        let db_path = dir.join(rest).display().to_string();
        if let Ok(b) = serde_json::to_vec(&Location { db_path }) {
            let _ = std::fs::write(&loc, b);
        }
    }
}

/// 設定の中の、前の置き場（`olds`）の中を指す絶対パス（Kiln への受け渡しフォルダ）を、今の置き場（`to`）に付け替える。
/// 移したあとに DB を開けなかった回があっても付け替わるよう、起動のたびに確かめる。
/// 前の置き場が残っている（移せずにそちらを使っている）ときは触れない
fn rebase_settings(store: &Store, olds: &[PathBuf], to: &Path) {
    let Ok(mut s) = store.settings() else { return };
    for from in olds.iter().filter(|o| o.as_path() != to && !o.exists()) {
        if let Ok(rest) = Path::new(&s.kiln_outbox).strip_prefix(from) {
            s.kiln_outbox = to.join(rest).display().to_string();
            let _ = store.save_settings(&s);
            return;
        }
    }
}

/// 既定の保存先は `%USERPROFILE%/.ksanhub/Deneb/iori.db`（SPEC §6.3）。移していれば location.json に従う
fn resolve_db_path(data_dir: &Path) -> PathBuf {
    std::fs::read(location_file(data_dir))
        .ok()
        .and_then(|b| serde_json::from_slice::<Location>(&b).ok())
        .map(|l| PathBuf::from(l.db_path))
        .unwrap_or_else(|| data_dir.join(DB_FILE))
}

#[cfg(test)]
mod data_dir_tests {
    use super::{
        Location, Store, ksanhub_backup_root, location_file, rebase_settings, resolve_data_dir,
        resolve_db_path,
    };

    fn tmp(name: &str) -> std::path::PathBuf {
        let d = std::env::temp_dir().join(format!("deneb-datadir-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn ksanhub_backup_root_follows_the_hub_setting() {
        let home = tmp("hubroot");
        let hub = home.join(".ksanhub").join("KsanHub");
        // 設定がなければ KsanHub の既定の場所
        assert_eq!(ksanhub_backup_root(&home), hub.join("backups"));
        std::fs::create_dir_all(&hub).unwrap();
        // PowerShell 時代の KsanHub が書いた BOM つきの設定も読む
        std::fs::write(
            hub.join("settings.json"),
            "\u{feff}{\"backupDir\": \"D:\\\\KsanBackup\"}",
        )
        .unwrap();
        assert_eq!(
            ksanhub_backup_root(&home),
            std::path::PathBuf::from(r"D:\KsanBackup")
        );
        std::fs::write(hub.join("settings.json"), "{\"backupDir\": \"  \"}").unwrap();
        assert_eq!(ksanhub_backup_root(&home), hub.join("backups"));
    }

    #[test]
    fn moves_the_iori_folder_to_deneb_once() {
        let root = tmp("rename");
        let home = root.join("home");
        let old = home.join(".ksanhub").join("Iori");
        std::fs::create_dir_all(old.join("webview").join("EBWebView")).unwrap();
        std::fs::write(old.join("iori.db"), b"db").unwrap();
        let loc = Location {
            db_path: old.join("iori.db").display().to_string(),
        };
        std::fs::write(location_file(&old), serde_json::to_vec(&loc).unwrap()).unwrap();
        let dir = resolve_data_dir(Some(home.clone()), root.join("roaming").join("Iori"));
        assert_eq!(dir, home.join(".ksanhub").join("Deneb"));
        assert!(!old.exists());
        // 中身（DB の名前は iori.db のまま・表示用データ）ごと移り、location.json は移した先を指す
        assert!(dir.join("webview").join("EBWebView").exists());
        assert_eq!(resolve_db_path(&dir), dir.join("iori.db"));
        // 2 回目は何もしない
        assert_eq!(
            resolve_data_dir(Some(home), root.join("roaming").join("Iori")),
            dir
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn moves_the_appdata_folder_and_rebases_location() {
        let root = tmp("move");
        let legacy = root.join("roaming").join("Iori");
        std::fs::create_dir_all(legacy.join("sub")).unwrap();
        std::fs::write(legacy.join("sub").join("iori.db"), b"db").unwrap();
        let loc = Location {
            db_path: legacy.join("sub").join("iori.db").display().to_string(),
        };
        std::fs::write(location_file(&legacy), serde_json::to_vec(&loc).unwrap()).unwrap();
        let home = root.join("home");
        let dir = resolve_data_dir(Some(home.clone()), legacy.clone());
        assert_eq!(dir, home.join(".ksanhub").join("Deneb"));
        assert!(!legacy.exists());
        assert_eq!(resolve_db_path(&dir), dir.join("sub").join("iori.db"));
        assert_eq!(resolve_data_dir(Some(home), legacy), dir);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn prefers_the_newer_old_folder() {
        // 0.1.3 までの %APPDATA%\Iori が残っていても、1.2.0 までの .ksanhub\Iori を移す
        let root = tmp("both");
        let home = root.join("home");
        let newer = home.join(".ksanhub").join("Iori");
        let older = root.join("roaming").join("Iori");
        std::fs::create_dir_all(&newer).unwrap();
        std::fs::create_dir_all(&older).unwrap();
        std::fs::write(newer.join("iori.db"), b"new").unwrap();
        std::fs::write(older.join("iori.db"), b"old").unwrap();
        let dir = resolve_data_dir(Some(home), older.clone());
        assert_eq!(std::fs::read(dir.join("iori.db")).unwrap(), b"new");
        assert!(older.exists(), "古いほうには触れない");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn keeps_a_location_outside_the_old_folder() {
        let root = tmp("outside");
        let legacy = root.join("old");
        std::fs::create_dir_all(&legacy).unwrap();
        let elsewhere = root.join("D").join("iori.db").display().to_string();
        std::fs::write(
            location_file(&legacy),
            serde_json::to_vec(&Location {
                db_path: elsewhere.clone(),
            })
            .unwrap(),
        )
        .unwrap();
        let dir = resolve_data_dir(Some(root.join("home")), legacy);
        assert_eq!(resolve_db_path(&dir).display().to_string(), elsewhere);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn new_install_uses_the_new_place() {
        let root = tmp("new");
        let dir = resolve_data_dir(Some(root.join("home")), root.join("none"));
        assert_eq!(dir, root.join("home").join(".ksanhub").join("Deneb"));
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn rebases_the_kiln_outbox_inside_the_moved_folder() {
        let root = tmp("rebase");
        let (from, to) = (root.join("Iori"), root.join("Deneb"));
        std::fs::create_dir_all(&to).unwrap();
        let store = Store::open_in_memory().unwrap();
        let set = |v: &str| {
            let mut s = store.settings().unwrap();
            s.kiln_outbox = v.into();
            store.save_settings(&s).unwrap();
        };
        let get = || store.settings().unwrap().kiln_outbox;
        // 移したあと（前の置き場がない）は付け替える。2 回目は何もしない
        set(&from.join("kiln-outbox").display().to_string());
        rebase_settings(&store, &[from.clone()], &to);
        assert_eq!(get(), to.join("kiln-outbox").display().to_string());
        rebase_settings(&store, &[from.clone()], &to);
        assert_eq!(get(), to.join("kiln-outbox").display().to_string());
        // 外を指していれば・空（既定の場所）ならそのまま
        for keep in ["", "D:\\share\\kiln"] {
            set(keep);
            rebase_settings(&store, &[from.clone()], &to);
            assert_eq!(get(), keep);
        }
        // 移せずに前の置き場を使っているとき（前の置き場が残っている）は触れない
        std::fs::create_dir_all(&from).unwrap();
        set(&from.join("kiln-outbox").display().to_string());
        rebase_settings(&store, &[from.clone()], &from);
        rebase_settings(&store, &[from.clone()], &to);
        assert_eq!(get(), from.join("kiln-outbox").display().to_string());
        let _ = std::fs::remove_dir_all(&root);
    }
}

/// Deneb を開く（Deneb の run の setup から、窓・アイコン・明るさの処理を抜いたもの）。
/// データの置き場と DB・前の場所からの移し方・版を上げる前の複製は、単独の Deneb と同じ。`data_dir` を渡すと、そこを使う（試験用）
pub fn open(
    home: Option<PathBuf>,
    data_dir: Option<PathBuf>,
    version: &str,
) -> Result<AppHandle, String> {
    let app = AppHandle::new(home.clone(), version);
    app.manage(NetActivity::default());
    let testing = data_dir.is_some();
    let appdata_legacy = app.path().data_dir().unwrap_or_default().join("Iori");
    let data_dir = match data_dir {
        Some(dir) => dir,
        None => resolve_data_dir(home.clone(), appdata_legacy.clone()),
    };
    std::fs::create_dir_all(&data_dir).map_err(err)?;
    // 版を上げる前の複製は KsanHub のバックアップの保存先の iori\app-backups に（試験のときと、保存先のドライブがないときは DB の横）
    let bak_dir = if testing {
        None
    } else {
        home.as_deref()
            .map(ksanhub_backup_root)
            .filter(|root| root.ancestors().last().is_some_and(|d| d.exists()))
            .map(|root| root.join(CATALOG_ID).join("app-backups"))
    };
    let (store, startup_error) =
        match Store::open_backing_up_to(&resolve_db_path(&data_dir), bak_dir.as_deref()) {
            Ok(s) => (s, None),
            // 開けなくても画面は出して理由を伝える。この間は何も保存させない
            Err(e) => (Store::open_in_memory().map_err(err)?, Some(e.to_string())),
        };
    let _ = store.purge_trash(deneb_core::now_ms());
    // 前の場所から移したら、設定の中の絶対パスも付け替える（試験のときは触れない）
    if !testing
        && startup_error.is_none()
        && let Some(home) = home.as_deref()
    {
        let mut olds = old_data_dirs(home, appdata_legacy).to_vec();
        olds.push(home.join(".ksanhub").join(OLD_DATA_NAME));
        rebase_settings(&store, &olds, &data_dir);
    }
    // 試験のときはユーザー環境変数に触れない
    let models_store = if testing {
        ModelsDirStore::File(data_dir.join("ollama-models-dir.txt"))
    } else {
        ModelsDirStore::UserEnv
    };
    app.manage(AppState {
        models_store,
        store: Arc::new(Mutex::new(store)),
        temp: Arc::new(Mutex::new(Store::open_in_memory().map_err(err)?)),
        data_dir,
        startup_error,
        active: Mutex::new(HashMap::new()),
        pulls: Mutex::new(HashMap::new()),
        bench: Mutex::new(None),
        engine_start: Default::default(),
        engine_cache: Default::default(),
        started_engines: Default::default(),
        moving: Default::default(),
        approvals: Default::default(),
    });
    Ok(app)
}

/// Altair を閉じるとき：Deneb が起動した Ollama を止める
pub fn shutdown(app: &AppHandle) {
    if let Some(state) = app.try_state::<AppState>() {
        for child in state
            .started_engines
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .iter_mut()
        {
            autostart::stop_ollama(child);
        }
    }
}

/// モデルの保存先を移している最中か（Altair を閉じる前に確かめる）
pub fn moving(app: &AppHandle) -> bool {
    app.try_state::<AppState>()
        .is_some_and(|s| s.moving.load(std::sync::atomic::Ordering::SeqCst))
}

pub(crate) mod dispatch;
