//! タスクと作業（仕様書 6 章「タスク管理」・10 章「作業」）。作業（Altair に頼んだ編集）は PC と Vega から頼める。
//! 金額は円にして返す（ドル × 今の設定のレート）。

use super::auth::Caller;
use super::{ApiError, ApiResult, AppState, Shared};
use crate::db::Task;
use crate::git;
use crate::github;
use crate::work::{self, EditRequest, WorkError};
use axum::Json;
use axum::extract::{Path, Query, State};
use axum::http::{StatusCode, header};
use axum::response::{IntoResponse, Response};
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{LazyLock, Mutex};
use std::time::{Duration, Instant};

pub(super) fn view(st: &AppState, t: &Task) -> Value {
    let rate = st.settings().yen_per_usd;
    let repo = t
        .repo_id
        .as_deref()
        .and_then(|id| st.store.repo(id).ok().flatten());
    let mut v = serde_json::to_value(t).unwrap_or(Value::Null);
    v["yen"] = json!((t.spent_usd * rate * 100.0).round() / 100.0);
    v["repoDestination"] = json!(repo.as_ref().map(|r| r.destination.clone()));
    v["repoName"] = json!(repo.map(|r| r.name));
    // 複数のリポジトリにまたがる作業（まとめた作業なら中の作業の並びと様子。2026-12-06）
    if let Some(g) = work::multi::view(st, &t.id) {
        v["group"] = g;
    }
    // フォルダーを選んで頼んだ作業（仮の登録・写し・反映した記録。2026-12-06）
    if let Some(tr) = t.repo_id.as_deref().and_then(|r| work::folder::temp(st, r)) {
        v["folder"] = json!({
            "kind": tr.kind,
            "source": tr.source,
            "record": work::folder::record(st, &t.id),
        });
    }
    // 止めて聞いているわけ（check・money・month・time）と、既定を入れた上限
    if t.status == "stuck" {
        v["stuckWhy"] = json!(work::last_why(st, &t.id).unwrap_or_else(|| "check".into()));
        // 上のモデルでのやり直しを勧めているか（3+2。画面のボタンはこれで出す）
        v["upgradeOffered"] = json!(work::escalation_offered(st, &t.id));
    }
    // 分けた作業の順番（何番目か・前の作業）
    if let Ok(Some(c)) = st.store.task_chain(&t.id) {
        v["chain"] = json!(c);
    }
    // 計画の 1 行目の「解釈：」（依頼をどう受け取ったか）
    if let Some(i) = work::interpretation_of(&t.plan) {
        v["interpretation"] = json!(i);
    }
    let b = st.settings().budget;
    v["limitMin"] = json!(t.limit_min.unwrap_or(i64::from(b.task_min)));
    // 未完了の作業が始まった時刻（早見盤で開始から今までを弧で示す）
    if t.assignee == "altair" {
        let events = st.store.task_events(&t.id).unwrap_or_default();
        v["startedMs"] = json!(work::run_started(&events, t.created_ms));
    }
    v
}

#[derive(Deserialize)]
pub struct ListQuery {
    assignee: Option<String>,
    status: Option<String>,
}

pub async fn list(
    _caller: Caller,
    State(st): State<Shared>,
    Query(q): Query<ListQuery>,
) -> ApiResult<Json<Value>> {
    let tasks = st.store.tasks(q.assignee.as_deref(), q.status.as_deref())?;
    // 規模（変えた行・使ったトークン）は git を読むので、別のスレッドで作る。
    // git は 1 つの worktree で 0.3〜0.6 秒かかるので、数え直すものは並べて同時に数える（覚えた分は数えない）
    let st2 = st.clone();
    let views = tokio::task::spawn_blocking(move || {
        let per = tasks.len().div_ceil(LIST_THREADS).max(1);
        std::thread::scope(|s| {
            let handles: Vec<_> = tasks
                .chunks(per)
                .map(|chunk| {
                    let st = &st2;
                    s.spawn(move || {
                        chunk
                            .iter()
                            .map(|t| {
                                let mut v = view(st, t);
                                scale(st, t, &mut v);
                                v
                            })
                            .collect::<Vec<_>>()
                    })
                })
                .collect();
            handles
                .into_iter()
                .flat_map(|h| h.join().unwrap_or_default())
                .collect::<Vec<_>>()
        })
    })
    .await
    .map_err(ApiError::internal)?;
    Ok(Json(json!({ "tasks": views })))
}

/// 作業の規模（2026-12-03 ユーザーの希望「規模感を把握したいので、変更したコードの量とトークン量も見たい」）：
/// tokens＝使ったトークンの合計（入力＋書いたキャッシュ＋出力）、lines＝変えたファイルの数と足した・消した行。
/// 未取り込みは worktree から数え、push 済みは rebase 後の取り込み時に残した記録（stat）を使う
fn scale(st: &AppState, t: &Task, v: &mut Value) {
    if t.assignee != "altair" {
        return;
    }
    if let Ok(u) = st.store.task_usage(&t.id) {
        v["tokens"] = json!(u.hit + u.miss + u.cache_write + u.output);
    }
    let events = st.store.task_events(&t.id).unwrap_or_default();
    // push 済みなら rebase 後に記録した stat を使い、上流側の変更を成果に混ぜない。
    let lines = if merged_commit(&events).is_some() {
        events
            .iter()
            .rev()
            .find(|(_, k, _)| k == "stat")
            .map(|(_, _, b)| b.clone())
    } else {
        let live = match (&t.worktree, &t.base_commit) {
            (Some(wt), Some(base)) if PathBuf::from(wt).is_dir() => live_lines(t, || {
                worktree_of(st, t, wt)
                        .and_then(|w| git::changed_files(&w, base).ok())
                        .map(|f| json!({ "files": f.len(), "added": f.iter().filter_map(|c| c.added).sum::<u64>(), "removed": f.iter().filter_map(|c| c.removed).sum::<u64>() }))
            }),
            _ => None,
        };
        match live {
            Some(f) => Some(f),
            None => events
                .iter()
                .rev()
                .find(|(_, k, _)| k == "stat")
                .map(|(_, _, b)| b.clone()),
        }
    };
    v["lines"] = json!(lines);
}

/// 数えた行数を覚える（作業 → (状態, 更新の時刻, 数えた時, 行数)）。
/// 画面は 4 秒ごとに一覧を読むので、毎回 git で数えると、残した worktree が多いと 1 回に何秒もかかる（2026-12-04）
type LinesMemo = HashMap<String, (String, i64, Instant, Option<Value>)>;
static LINES: LazyLock<Mutex<LinesMemo>> = LazyLock::new(Mutex::default);
/// 一覧を作るときに同時に使うスレッドの数（git を同時に動かす数）
const LIST_THREADS: usize = 8;
/// 動いている作業（中身が変わる）の行数を数え直す間
const LIVE_LINES_TTL: Duration = Duration::from_secs(20);
/// 中身が変わる状態（モデルか確認が動いている）。ほかの状態（失敗・中断・止めて聞いているなど）は状態が変わるまで数え直さない
const MOVING: &[&str] = &["planning", "running", "approval", "checking", "merging"];

fn live_lines(t: &Task, count: impl FnOnce() -> Option<Value>) -> Option<Value> {
    let fresh = |(status, updated, at, _): &(String, i64, Instant, Option<Value>)| {
        *status == t.status
            && *updated == t.updated_ms
            && (!MOVING.contains(&t.status.as_str()) || at.elapsed() < LIVE_LINES_TTL)
    };
    if let Some(hit) = LINES
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .get(&t.id)
        .filter(|e| fresh(e))
    {
        return hit.3.clone();
    }
    let v = count();
    let mut memo = LINES.lock().unwrap_or_else(|e| e.into_inner());
    if memo.len() > 500 {
        memo.clear();
    }
    memo.insert(
        t.id.clone(),
        (t.status.clone(), t.updated_ms, Instant::now(), v.clone()),
    );
    v
}

/// 作業を頼む画面で選んだフォルダー（2026-12-06。work/folder.rs）
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FolderPick {
    pub path: String,
    /// open（制限なし）・local（ローカルだけ。既定）
    #[serde(default)]
    pub destination: String,
    /// 大きいフォルダーでも写してよいと確かめた
    #[serde(default)]
    pub confirm_large: bool,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", tag = "kind")]
pub enum NewTask {
    /// Altair に編集を頼む。モデルは受け取らない（Altair が決める。2026-12-04。前の画面が `model` を送っても使わない）
    #[serde(rename = "edit", rename_all = "camelCase")]
    Edit {
        /// 登録したリポジトリ（folder を渡したときは空でよい）
        #[serde(default)]
        repo_id: String,
        /// リポジトリの代わりに選んだフォルダー（PC の窓だけ。2026-12-06）
        folder: Option<FolderPick>,
        title: String,
        goal: String,
        limit_yen: Option<i64>,
        limit_min: Option<i64>,
        /// now（既定）・offpeak・at（startAtMs と一緒に）
        start: Option<String>,
        start_at_ms: Option<i64>,
        /// この作業を頼んだ会話（会話から頼んだとき。2026-12-04）
        conversation_id: Option<String>,
        /// 持ち主が選んだモデル（準備したローカルのモデルだけ。なければ Altair が決める。2026-12-06）
        model: Option<String>,
    },
    /// 自分の TODO
    #[serde(rename = "todo", rename_all = "camelCase")]
    Todo {
        title: String,
        #[serde(default)]
        priority: i64,
        due_ms: Option<i64>,
    },
}

fn work_error(e: WorkError) -> ApiError {
    match e {
        WorkError::Refused(m) => ApiError::bad_request(m),
        WorkError::NotFound(m) => ApiError::not_found(m),
        WorkError::Failed(m) => ApiError::new(StatusCode::BAD_GATEWAY, "work_failed", m),
    }
}

pub async fn create(
    caller: Caller,
    State(st): State<Shared>,
    Json(n): Json<NewTask>,
) -> ApiResult<(StatusCode, Json<Value>)> {
    let task = match n {
        NewTask::Edit {
            repo_id,
            folder,
            title,
            goal,
            limit_yen,
            limit_min,
            start,
            start_at_ms,
            conversation_id,
            model,
        } => {
            tracing::info!("{} から編集を頼まれました", caller.name());
            // フォルダーを選んだときは、仮に登録する（git でなければ写しを作る）。PC の窓だけ
            let repo_id = match folder {
                Some(f) => {
                    if !caller.is_owner() {
                        return Err(ApiError::new(
                            StatusCode::FORBIDDEN,
                            "owner_only",
                            "フォルダーを選んで頼めるのは PC の窓からだけです",
                        ));
                    }
                    let st2 = st.clone();
                    tokio::task::spawn_blocking(move || {
                        work::folder::prepare(
                            &st2,
                            &work::folder::clean_path(&f.path),
                            &f.destination,
                            f.confirm_large,
                        )
                    })
                    .await
                    .map_err(|e| ApiError::internal(e.to_string()))?
                    .map_err(work_error)?
                    .id
                }
                None => repo_id,
            };
            let start = match (start.as_deref().unwrap_or("now"), start_at_ms) {
                ("now", _) => work::Start::Now,
                ("offpeak", _) => work::Start::OffPeak,
                ("at", Some(t)) => work::Start::At(t),
                _ => return Err(ApiError::bad_request("始める時刻が正しくありません")),
            };
            work::start_edit(
                &st,
                EditRequest {
                    repo_id,
                    title,
                    goal,
                    limit_yen,
                    limit_min,
                    start,
                    after: None,
                    conversation_id,
                    model,
                },
            )
            .await
            .map_err(work_error)?
        }
        NewTask::Todo {
            title,
            priority,
            due_ms,
        } => {
            let title = checked_title(&title)?;
            st.store.insert_task(&Task {
                title,
                assignee: "me".into(),
                status: "todo".into(),
                priority,
                due_ms,
                ..Default::default()
            })?
        }
    };
    Ok((StatusCode::CREATED, Json(view(&st, &task))))
}

fn checked_title(title: &str) -> ApiResult<String> {
    let t = title.trim();
    if t.is_empty() || t.chars().count() > 100 {
        return Err(ApiError::bad_request("題名は 1〜100 文字で入れてください"));
    }
    Ok(t.to_string())
}

fn find(st: &AppState, id: &str) -> ApiResult<Task> {
    st.store
        .task(id)?
        .ok_or_else(|| ApiError::not_found("その作業はありません"))
}

/// 作業の worktree を、Altair が決めた git のフォルダーで扱う（.git ファイルは読まない）
fn worktree_of(st: &AppState, t: &Task, wt: &str) -> Option<git::Wt> {
    let repo = t
        .repo_id
        .as_deref()
        .and_then(|r| st.store.repo(r).ok().flatten())?;
    crate::work::worktree_of(st, &repo, &PathBuf::from(wt))
        .map_err(|e| tracing::warn!("作業 {} の worktree: {e}", t.id))
        .ok()
}

/// 取り込みの記録（merged）の、いちばん新しいコミット
fn merged_commit(events: &[(i64, String, Value)]) -> Option<String> {
    events
        .iter()
        .rev()
        .find(|(_, k, _)| k == "merged")
        .and_then(|(_, _, b)| b.get("commit").and_then(Value::as_str))
        .filter(|s| github::valid_sha(s))
        .map(str::to_string)
}

/// 取り込みの記録（stat）の、GitHub で差分を見る元のコミット（rebase したあとの正しい元）
fn stat_base(events: &[(i64, String, Value)]) -> Option<String> {
    events
        .iter()
        .rev()
        .filter(|(_, k, _)| k == "stat")
        .find_map(|(_, _, b)| b.get("base").and_then(Value::as_str))
        .filter(|s| github::valid_sha(s))
        .map(str::to_string)
}

/// push 済み作業の差分を正しく見るための、元の clone・rebase 後の元コミット・取り込んだコミット
fn github_target(st: &AppState, t: &Task) -> Option<(PathBuf, String, String)> {
    let repo = t
        .repo_id
        .as_deref()
        .and_then(|id| st.store.repo(id).ok().flatten())?;
    let events = st.store.task_events(&t.id).ok()?;
    let head = merged_commit(&events)?;
    let base =
        stat_base(&events).or_else(|| t.base_commit.clone().filter(|s| github::valid_sha(s)))?;
    Some((PathBuf::from(repo.path), base, head))
}

/// push 済みの差分は、取り込みの記録（stat.base と merged.commit）から取得する
async fn github_files(st: &AppState, t: &Task) -> Option<Vec<github::GhFile>> {
    let (repo, base, head) = github_target(st, t)?;
    let key = format!("{base}...{head}");
    if let Some(f) = st.github_compare(&key) {
        return Some(f);
    }
    match github::compare(&repo, &base, &head).await {
        Ok(f) => {
            st.remember_github_compare(&key, &f);
            Some(f)
        }
        Err(e) => {
            tracing::warn!("作業 {} の GitHub の差分: {e}", t.id);
            None
        }
    }
}

/// まだ取り込んでいない作業を、worktree で見るときの worktree と元のコミット（作業の元 base_commit）
fn local_target(
    st: &AppState,
    t: &Task,
    events: &[(i64, String, Value)],
) -> Option<(git::Wt, String)> {
    if merged_commit(events).is_some() {
        return None;
    }
    let wt = t
        .worktree
        .as_deref()
        .filter(|w| PathBuf::from(w).is_dir())?;
    let w = worktree_of(st, t, wt)?;
    Some((w, t.base_commit.clone()?))
}

/// push 済みの作業を手元の git で見るときの、git のフォルダー・元（rebase 後の元）・取り込んだコミット（2026-12-04）。
/// push のあと worktree とブランチを消しても、コミットはリポジトリ（写し）に残る。
/// どちらかのコミットが見つからなければ None（GitHub の比較に回す）
fn commit_target(
    st: &AppState,
    t: &Task,
    events: &[(i64, String, Value)],
) -> Option<(PathBuf, String, String)> {
    let head = merged_commit(events)?;
    let base =
        stat_base(events).or_else(|| t.base_commit.clone().filter(|s| github::valid_sha(s)))?;
    let repo = t
        .repo_id
        .as_deref()
        .and_then(|id| st.store.repo(id).ok().flatten())?;
    let dir = crate::work::git_dir_of(st, &repo)
        .map_err(|e| tracing::warn!("作業 {} の git のフォルダー: {e}", t.id))
        .ok()?;
    (git::has_commit(&dir, &base) && git::has_commit(&dir, &head)).then_some((dir, base, head))
}

/// GitHub のファイルを、画面が使う「変えたファイル」の形にする
fn changed_from_github(files: &[github::GhFile]) -> Vec<git::Changed> {
    files
        .iter()
        .map(|f| git::Changed {
            path: f.filename.clone(),
            added: Some(f.additions),
            removed: Some(f.deletions),
            untracked: false,
        })
        .collect()
}

/// 変えたファイル：まだ取り込んでいなければ worktree から。push 済みなら手元の git（コミットの間）から、
/// 見つからなければ GitHub の比較から
async fn changed_of(
    st: &AppState,
    t: &Task,
    events: &[(i64, String, Value)],
) -> Option<Vec<git::Changed>> {
    if let Some((dir, base, head)) = commit_target(st, t, events) {
        let local =
            tokio::task::spawn_blocking(move || git::commit_changed_files(&dir, &base, &head))
                .await
                .ok()
                .and_then(Result::ok);
        if local.is_some() {
            return local;
        }
    }
    if merged_commit(events).is_some() {
        return github_files(st, t).await.map(|f| changed_from_github(&f));
    }
    let (w, base) = local_target(st, t, events)?;
    tokio::task::spawn_blocking(move || git::changed_files(&w, &base))
        .await
        .ok()
        .and_then(Result::ok)
}

/// 詳しい画面：作業・使った量とキャッシュの命中率・記録・その作業の承認待ち・変えたファイル・GitHub の比較のページ
pub async fn detail(
    _caller: Caller,
    State(st): State<Shared>,
    Path(id): Path<String>,
) -> ApiResult<Json<Value>> {
    let t = find(&st, &id)?;
    let usage = st.store.task_usage(&id)?;
    let task_events = st.store.task_events(&id)?;
    let events: Vec<Value> = task_events
        .iter()
        .map(|(at, kind, body)| json!({ "atMs": at, "kind": kind, "body": body }))
        .collect();
    let approvals: Vec<_> = st
        .store
        .pending_approvals()?
        .into_iter()
        .filter(|a| a.task_id.as_deref() == Some(id.as_str()))
        .collect();
    let files = changed_of(&st, &t, &task_events).await;
    let mut v = view(&st, &t);
    // 分けた作業の元の文章（分ける前の頼み）
    if let Ok(Some(c)) = st.store.task_chain(&id)
        && let Ok(Some(o)) = st.store.batch_original(&c.batch_id)
    {
        v["original"] = json!(o);
    }
    v["usage"] = json!(usage);
    v["hitRate"] = json!(crate::pricing::hit_rate(
        usage.hit,
        usage.miss,
        usage.cache_write
    ));
    v["events"] = json!(events);
    v["approvals"] = json!(approvals);
    v["files"] = json!(files);
    v["shots"] = json!(
        st.store
            .task_shots(&id)?
            .into_iter()
            .map(|s| json!({
                "id": s.id,
                "name": s.name,
                "screen": s.screen,
                "surface": s.surface,
                "createdMs": s.created_ms,
            }))
            .collect::<Vec<_>>()
    );
    // push 済みなら GitHub の比較のページ（GitHub でない origin なら出さない）
    v["compareUrl"] = json!(
        github_target(&st, &t)
            .and_then(|(repo, base, head)| github::compare_page(&repo, &base, &head))
    );
    Ok(Json(v))
}

/// 取り込みの前に撮った画面（鍵のある人だけ。その作業の画像かを確かめる）
pub async fn shot(
    _caller: Caller,
    State(st): State<Shared>,
    Path((id, shot)): Path<(String, String)>,
) -> ApiResult<Response> {
    let _ = find(&st, &id)?;
    let (mime, data) = st
        .store
        .task_shot(&id, &shot)?
        .ok_or_else(|| ApiError::not_found("その画面はありません"))?;
    Ok((
        [
            (header::CONTENT_TYPE, mime),
            (
                header::CACHE_CONTROL,
                "private, max-age=31536000, immutable".to_string(),
            ),
            (
                header::CONTENT_SECURITY_POLICY,
                "default-src 'none'; sandbox".to_string(),
            ),
            (header::X_CONTENT_TYPE_OPTIONS, "nosniff".to_string()),
        ],
        data,
    )
        .into_response())
}

#[derive(Deserialize)]
pub struct DiffQuery {
    path: String,
}

/// 1 つのファイルの差分
pub async fn diff(
    _caller: Caller,
    State(st): State<Shared>,
    Path(id): Path<String>,
    Query(q): Query<DiffQuery>,
) -> ApiResult<Json<Value>> {
    let t = find(&st, &id)?;
    if !git::safe_rel_path(&q.path) {
        return Err(ApiError::bad_request("ファイルの場所が正しくありません"));
    }
    if let Some(repo) = t
        .repo_id
        .as_deref()
        .and_then(|r| st.store.repo(r).ok().flatten())
        && !repo.show_diff
    {
        return Err(ApiError::forbidden(
            "このリポジトリは差分を画面に出さない設定です",
        ));
    }
    let events = st.store.task_events(&id)?;
    let internal = |e: String| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, "internal", e);
    let gitty =
        |e: git::GitError| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, "git", e.to_string());
    let path = q.path.clone();
    let text = if let Some((dir, base, head)) = commit_target(&st, &t, &events) {
        tokio::task::spawn_blocking(move || git::commit_file_diff(&dir, &base, &head, &path))
            .await
            .map_err(|e| internal(e.to_string()))?
            .map_err(gitty)?
    } else if merged_commit(&events).is_some() {
        let files = github_files(&st, &t).await.ok_or_else(|| {
            ApiError::not_found("この作業のコミットが手元になく、GitHub からも差分を取れません")
        })?;
        files
            .iter()
            .find(|f| f.filename == q.path)
            .and_then(|f| f.patch.clone())
            .unwrap_or_default()
    } else if let Some((w, base)) = local_target(&st, &t, &events) {
        tokio::task::spawn_blocking(move || git::file_diff(&w, &base, &path))
            .await
            .map_err(|e| internal(e.to_string()))?
            .map_err(gitty)?
    } else {
        return Err(ApiError::not_found("この作業の worktree がありません"));
    };
    // 大きすぎる差分は切る（画面とスマホの通信のため）
    let cut: String = text.chars().take(200_000).collect();
    Ok(Json(
        json!({ "path": q.path, "diff": cut, "truncated": cut.len() < text.len() }),
    ))
}

pub async fn stop(
    _caller: Caller,
    State(st): State<Shared>,
    Path(id): Path<String>,
) -> ApiResult<Json<Value>> {
    let t = work::interrupt(&st, &id).await.map_err(work_error)?;
    Ok(Json(view(&st, &t)))
}

pub async fn discard(
    _caller: Caller,
    State(st): State<Shared>,
    Path(id): Path<String>,
) -> ApiResult<Json<Value>> {
    let t = work::discard(&st, &id).await.map_err(work_error)?;
    Ok(Json(view(&st, &t)))
}

#[derive(Deserialize)]
pub struct PlanAnswer {
    /// true なら承認して実行へ。false なら note で作り直させる
    approve: bool,
    note: Option<String>,
}

/// 計画に答える（PC と Vega から）
pub async fn answer_plan(
    caller: Caller,
    State(st): State<Shared>,
    Path(id): Path<String>,
    Json(a): Json<PlanAnswer>,
) -> ApiResult<Json<Value>> {
    tracing::info!(
        "{} が作業の計画に答えました（{}）",
        caller.name(),
        if a.approve { "承認" } else { "直す" }
    );
    let t = work::answer_plan(&st, &id, a.approve, a.note.as_deref())
        .await
        .map_err(work_error)?;
    Ok(Json(view(&st, &t)))
}

/// 順番待ちの作業を、待たずに今すぐ始める（M2-5）
pub async fn start_now(
    caller: Caller,
    State(st): State<Shared>,
    Path(id): Path<String>,
) -> ApiResult<Json<Value>> {
    tracing::info!("{} が予約した作業を今すぐ始めました", caller.name());
    let t = work::start_now(&st, &id).await.map_err(work_error)?;
    Ok(Json(view(&st, &t)))
}

/// 取り込む（「見てから」の承認・取り込みで止めて聞いている作業のやり直し）
pub async fn merge(
    caller: Caller,
    State(st): State<Shared>,
    Path(id): Path<String>,
) -> ApiResult<Json<Value>> {
    tracing::info!("{} が作業の取り込みを選びました", caller.name());
    let t = work::approve_merge(&st, &id).await.map_err(work_error)?;
    Ok(Json(view(&st, &t)))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ResumeBody {
    limit_yen: Option<i64>,
    limit_min: Option<i64>,
}

/// 中断した作業か、上限で止めた作業を続ける（上限を上げるときは新しい上限）
pub async fn resume(
    caller: Caller,
    State(st): State<Shared>,
    Path(id): Path<String>,
    Json(b): Json<ResumeBody>,
) -> ApiResult<Json<Value>> {
    tracing::info!("{} が作業を再開しました", caller.name());
    let t = work::resume(&st, &id, b.limit_yen, b.limit_min)
        .await
        .map_err(work_error)?;
    Ok(Json(view(&st, &t)))
}

#[derive(Deserialize)]
pub struct RetryBody {
    /// 「プロバイダー/モデル」。なければ今のモデル
    model: Option<String>,
}

/// 止めて聞いている作業をやり直す
pub async fn retry(
    caller: Caller,
    State(st): State<Shared>,
    Path(id): Path<String>,
    Json(b): Json<RetryBody>,
) -> ApiResult<Json<Value>> {
    tracing::info!("{} が作業のやり直しを選びました", caller.name());
    let t = work::retry(&st, &id, b.model.as_deref())
        .await
        .map_err(work_error)?;
    Ok(Json(view(&st, &t)))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EditTodo {
    title: String,
    #[serde(default)]
    priority: i64,
    due_ms: Option<i64>,
    /// todo・done
    status: String,
}

/// 自分のタスクを変える（作業は止める・捨てるで変える）
pub async fn update(
    _caller: Caller,
    State(st): State<Shared>,
    Path(id): Path<String>,
    Json(e): Json<EditTodo>,
) -> ApiResult<Json<Value>> {
    let t = find(&st, &id)?;
    if t.assignee != "me" {
        return Err(ApiError::bad_request(
            "Altair の作業は、止める・捨てるで変えてください",
        ));
    }
    if !matches!(e.status.as_str(), "todo" | "done") {
        return Err(ApiError::bad_request("状態は todo か done にしてください"));
    }
    st.store
        .edit_task(&id, &checked_title(&e.title)?, e.priority, e.due_ms)?;
    st.store.set_task_status(&id, &e.status, &[], None)?;
    Ok(Json(view(&st, &find(&st, &id)?)))
}

/// 自分のタスクを消す（作業は使った金額の記録のために残す）
pub async fn remove(
    _caller: Caller,
    State(st): State<Shared>,
    Path(id): Path<String>,
) -> ApiResult<StatusCode> {
    let t = find(&st, &id)?;
    if t.assignee != "me" {
        return Err(ApiError::bad_request(
            "Altair の作業は消せません（捨てると worktree だけを消します）",
        ));
    }
    st.store.remove_task(&id)?;
    Ok(StatusCode::NO_CONTENT)
}

/// 止めた作業を Claude に回す（AUTO-08）：その worktree で `claude remote-control` を開く。Vega から押しても PC に開く
pub async fn to_claude(
    caller: Caller,
    State(st): State<Shared>,
    Path(id): Path<String>,
) -> ApiResult<Json<Value>> {
    let t = work::hand_to_claude(&st, &id, caller.name())
        .await
        .map_err(work_error)?;
    Ok(Json(view(&st, &t)))
}

/// 止めた作業を Antigravity CLI に回す（T6）：その worktree で `agy` を新しいコンソールに開く。Vega から押しても PC に開く
pub async fn to_agy(
    caller: Caller,
    State(st): State<Shared>,
    Path(id): Path<String>,
) -> ApiResult<Json<Value>> {
    let t = work::hand_to(&st, &id, caller.name(), work::Helper::Agy)
        .await
        .map_err(work_error)?;
    Ok(Json(view(&st, &t)))
}

/// 作業のやりとり（モデルの文・考えたこと・道具の使い方・持ち主の一言）。動いている作業は OpenCode から読み直す
pub async fn talk(
    _caller: Caller,
    State(st): State<Shared>,
    Path(id): Path<String>,
) -> ApiResult<Json<Value>> {
    let (entries, live) = work::transcript(&st, &id).await.map_err(work_error)?;
    Ok(Json(json!({ "entries": entries, "live": live })))
}

#[derive(Deserialize)]
pub struct SayBody {
    text: String,
}

/// 作業に話しかける（計画の承認待ちなら直してもらう・動いていれば一言を送る・止まっていれば続きを頼む）
pub async fn say(
    caller: Caller,
    State(st): State<Shared>,
    Path(id): Path<String>,
    Json(b): Json<SayBody>,
) -> ApiResult<Json<Value>> {
    tracing::info!("{} が作業に話しかけました", caller.name());
    let t = work::say(&st, &id, &b.text).await.map_err(work_error)?;
    Ok(Json(view(&st, &t)))
}

#[derive(Deserialize)]
pub struct AnswerBody {
    text: String,
}

/// エージェントの聞き返しに答える（2026-12-06）。道具の問いは OpenCode に返し、文の問いは一言として続ける
pub async fn answer_question(
    caller: Caller,
    State(st): State<Shared>,
    Path(id): Path<String>,
    Json(b): Json<AnswerBody>,
) -> ApiResult<Json<Value>> {
    tracing::info!("{} がエージェントの質問に答えました", caller.name());
    let t = work::question::answer(&st, &id, &b.text, caller.name())
        .await
        .map_err(work_error)?;
    Ok(Json(view(&st, &t)))
}

#[derive(Deserialize)]
pub struct ModelBody {
    /// 準備したローカルのモデル（`local/…`）。なし・空なら「自動」（Altair が決め直す）
    model: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MultiBody {
    repo_ids: Vec<String>,
    primary_id: String,
    #[serde(default)]
    title: String,
    goal: String,
    limit_yen: Option<i64>,
    limit_min: Option<i64>,
    conversation_id: Option<String>,
    model: Option<String>,
}

/// 複数のリポジトリにまたがる作業を頼む（2026-12-06。まず主のリポジトリで計画を書かせる）
pub async fn multi(
    caller: Caller,
    State(st): State<Shared>,
    Json(b): Json<MultiBody>,
) -> ApiResult<(StatusCode, Json<Value>)> {
    tracing::info!(
        "{} から複数のリポジトリにまたがる作業を頼まれました",
        caller.name()
    );
    let title = if b.title.trim().is_empty() {
        b.goal
            .lines()
            .next()
            .unwrap_or_default()
            .chars()
            .take(30)
            .collect()
    } else {
        b.title
    };
    let t = work::multi::start(
        &st,
        work::multi::MultiRequest {
            repos: b.repo_ids,
            primary: b.primary_id,
            title,
            goal: b.goal,
            limit_yen: b.limit_yen,
            limit_min: b.limit_min,
            conversation_id: b.conversation_id,
            model: b.model,
        },
    )
    .await
    .map_err(work_error)?;
    Ok((StatusCode::CREATED, Json(view(&st, &t))))
}

#[derive(Deserialize)]
pub struct FolderPath {
    path: String,
}

/// 選んだフォルダーを確かめる（選べるか・git か・大きさ。2026-12-06。PC の窓だけ）
pub async fn folder_check(
    _owner: super::auth::Owner,
    State(st): State<Shared>,
    Json(b): Json<FolderPath>,
) -> ApiResult<Json<Value>> {
    let st2 = st.clone();
    let c = tokio::task::spawn_blocking(move || {
        work::folder::check(&st2, &work::folder::clean_path(&b.path))
    })
    .await
    .map_err(|e| ApiError::internal(e.to_string()))?
    .map_err(work_error)?;
    Ok(Json(json!({
        "folder": c,
        "sizeText": work::folder::size_text(c.scan.bytes),
        "maxFiles": crate::folder::MAX_FILES,
    })))
}

/// 写しの作業の反映を、控えから元に戻す（PC の窓だけ）
pub async fn folder_undo(
    _owner: super::auth::Owner,
    State(st): State<Shared>,
    Path(id): Path<String>,
) -> ApiResult<Json<Value>> {
    let n = work::folder::undo(&st, &id).map_err(work_error)?;
    let t = st
        .store
        .task(&id)?
        .ok_or_else(|| ApiError::not_found("その作業はありません"))?;
    Ok(Json(json!({ "files": n, "task": view(&st, &t) })))
}

#[derive(Deserialize)]
pub struct KeepBody {
    keep: bool,
}

/// フォルダーの仮の登録を残すか消すか（PC の窓だけ）
pub async fn folder_settle(
    _owner: super::auth::Owner,
    State(st): State<Shared>,
    Path(repo_id): Path<String>,
    Json(b): Json<KeepBody>,
) -> ApiResult<Json<Value>> {
    work::folder::settle(&st, &repo_id, b.keep).map_err(work_error)?;
    Ok(Json(json!({ "ok": true })))
}

/// 作業のモデルを替える（2026-12-06）。動いている作業は止めてから、新しいモデルで続きを頼む
pub async fn put_model(
    caller: Caller,
    State(st): State<Shared>,
    Path(id): Path<String>,
    Json(b): Json<ModelBody>,
) -> ApiResult<Json<Value>> {
    tracing::info!("{} が作業のモデルを替えます", caller.name());
    let t = work::model::change(&st, &id, b.model.as_deref())
        .await
        .map_err(work_error)?;
    Ok(Json(view(&st, &t)))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SplitBody {
    repo_id: String,
    goal: String,
}

/// 大きな頼みを作業に分ける案を作る（まだ頼まない。画面で見て直してから batch で頼む）
pub async fn split(
    caller: Caller,
    State(st): State<Shared>,
    Json(b): Json<SplitBody>,
) -> ApiResult<Json<Value>> {
    let repo = st
        .store
        .repo(&b.repo_id)?
        .ok_or_else(|| ApiError::not_found("そのリポジトリは登録されていません"))?;
    tracing::info!("{} から頼みの分け方を頼まれました", caller.name());
    let (parts, notes) = work::split(&st, &repo, &b.goal).await.map_err(work_error)?;
    Ok(Json(json!({ "parts": parts, "notes": notes })))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BatchBody {
    repo_id: String,
    parts: Vec<work::Part>,
    /// 分ける前の頼み（作業の詳しい画面で見せる。なければ残さない）
    #[serde(default)]
    original: Option<String>,
    /// 作業ごとの上限（なければ設定の既定）
    limit_yen: Option<i64>,
    limit_min: Option<i64>,
    /// この作業を頼んだ会話（会話から頼んだとき。2026-12-04）
    conversation_id: Option<String>,
    /// 持ち主が選んだモデル（準備したローカルのモデルだけ。なければ Altair が決める。2026-12-06）
    model: Option<String>,
}

/// 分けた作業を順に頼む
pub async fn batch(
    caller: Caller,
    State(st): State<Shared>,
    Json(b): Json<BatchBody>,
) -> ApiResult<(StatusCode, Json<Value>)> {
    tracing::info!(
        "{} から分けた作業（{} 個）を頼まれました",
        caller.name(),
        b.parts.len()
    );
    let tasks = work::start_batch(
        &st,
        &b.repo_id,
        &b.parts,
        b.original.as_deref(),
        (b.limit_yen, b.limit_min),
        b.conversation_id.as_deref(),
        b.model.as_deref(),
    )
    .await
    .map_err(work_error)?;
    Ok((
        StatusCode::CREATED,
        Json(json!({ "tasks": tasks.iter().map(|t| view(&st, t)).collect::<Vec<_>>() })),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn 取り込みの記録から最後のコミットを読む() {
        let head = "0123456789abcdef0123456789abcdef01234567";
        let base = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";
        let events = vec![
            (1, "merged".to_string(), json!({ "commit": "aaaaaaaaaaa" })),
            (2, "stat".to_string(), json!({ "files": 1, "base": base })),
            (3, "merged".to_string(), json!({ "commit": head })),
        ];
        assert_eq!(merged_commit(&events).as_deref(), Some(head));
        assert_eq!(stat_base(&events).as_deref(), Some(base));
        assert_eq!(merged_commit(&[]), None);
        assert_eq!(stat_base(&[]), None);
        assert_eq!(
            merged_commit(&[(1, "merged".into(), json!({ "commit": "HEAD" }))]),
            None
        );
        assert_eq!(
            stat_base(&[(1, "stat".into(), json!({ "base": "../x" }))]),
            None
        );
    }

    #[test]
    fn push済み作業の差分対象はstatの基点とmergedのコミットを使う() {
        let dir = tempfile::tempdir().unwrap();
        let repo_path = crate::git::tests::sample_repo(dir.path());
        let store = crate::db::Store::open_in_memory().unwrap();
        let repo = store
            .add_repo(&crate::db::sample_repo(&repo_path.to_string_lossy()))
            .unwrap();
        let task = store
            .insert_task(&Task {
                assignee: "altair".into(),
                repo_id: Some(repo.id),
                base_commit: Some("aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa".into()),
                ..Default::default()
            })
            .unwrap();
        let recorded_base = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";
        let pushed_head = "cccccccccccccccccccccccccccccccccccccccc";
        store
            .add_task_event(&task.id, "stat", &json!({ "base": recorded_base }))
            .unwrap();
        store
            .add_task_event(&task.id, "merged", &json!({ "commit": pushed_head }))
            .unwrap();
        let app = AppState::new(store, crate::settings::Settings::default(), None, None);

        let (path, base, head) = github_target(&app, &task).unwrap();
        assert_eq!(path, repo_path);
        assert_eq!(base, recorded_base);
        assert_eq!(head, pushed_head);
    }

    #[test]
    fn push済みの差分はworktreeを消したあとも手元のgitのコミットの間から取る() {
        let dir = tempfile::tempdir().unwrap();
        let repo_path = crate::git::tests::sample_repo(dir.path());
        let wt = dir.path().join("work").join("t1");
        let base = crate::git::add_worktree(&repo_path, "main", &wt, "altair/t1").unwrap();
        std::fs::write(wt.join("mine.txt"), "a\n").unwrap();
        crate::git::run(&wt, &["add", "mine.txt"]).unwrap();
        crate::git::run(&wt, &["commit", "-q", "-m", "足す"]).unwrap();
        let head = crate::git::run(&wt, &["rev-parse", "HEAD"])
            .unwrap()
            .trim()
            .to_string();
        // push のあとの後片付け：worktree とブランチを消す（コミットはリポジトリに残る）
        crate::git::remove_worktree(&repo_path, &wt, "altair/t1").unwrap();
        assert!(!wt.exists());
        let store = crate::db::Store::open_in_memory().unwrap();
        let repo = store
            .add_repo(&crate::db::sample_repo(&repo_path.to_string_lossy()))
            .unwrap();
        let task = store
            .insert_task(&Task {
                assignee: "altair".into(),
                status: "done".into(),
                repo_id: Some(repo.id),
                base_commit: Some(base.clone()),
                ..Default::default()
            })
            .unwrap();
        store
            .add_task_event(&task.id, "stat", &json!({ "base": base }))
            .unwrap();
        store
            .add_task_event(&task.id, "merged", &json!({ "commit": head }))
            .unwrap();
        let app = AppState::new(store, crate::settings::Settings::default(), None, None);
        let events = app.store.task_events(&task.id).unwrap();
        // まだ取り込んでいない作業の道（worktree）は使わない
        assert!(local_target(&app, &task, &events).is_none());
        let (git_dir, from, to) = commit_target(&app, &task, &events).expect("手元の git から取る");
        assert_eq!((from.as_str(), to.as_str()), (base.as_str(), head.as_str()));
        let files = git::commit_changed_files(&git_dir, &from, &to).unwrap();
        assert_eq!(
            files.iter().map(|c| c.path.as_str()).collect::<Vec<_>>(),
            vec!["mine.txt"]
        );
        let d = git::commit_file_diff(&git_dir, &from, &to, "mine.txt").unwrap();
        assert!(d.contains("+a"), "{d}");
        // オプションに見える場所・正しくないコミットは git に渡さない
        assert!(git::commit_file_diff(&git_dir, &from, &to, "--output=x").is_err());
        assert!(git::commit_changed_files(&git_dir, "--all", &to).is_err());
        // 手元にないコミットなら手元からは取らない（GitHub の比較に回す）
        let app2 = {
            let s = crate::db::Store::open_in_memory().unwrap();
            let r = s
                .add_repo(&crate::db::sample_repo(&repo_path.to_string_lossy()))
                .unwrap();
            let t = s
                .insert_task(&Task {
                    assignee: "altair".into(),
                    status: "done".into(),
                    repo_id: Some(r.id),
                    ..Default::default()
                })
                .unwrap();
            s.add_task_event(&t.id, "stat", &json!({ "base": base }))
                .unwrap();
            s.add_task_event(
                &t.id,
                "merged",
                &json!({ "commit": "0123456789abcdef0123456789abcdef01234567" }),
            )
            .unwrap();
            (
                AppState::new(s, crate::settings::Settings::default(), None, None),
                t,
            )
        };
        let ev2 = app2.0.store.task_events(&app2.1.id).unwrap();
        assert!(commit_target(&app2.0, &app2.1, &ev2).is_none());
    }

    #[test]
    fn 前の画面が作業のモデルを送っても受け付けて使わない() {
        // 2026-12-04 から作業のモデルは Altair が決める。送られた model は読み捨てる（断ると前の画面から頼めなくなる）
        let n: NewTask = serde_json::from_value(json!({
            "kind": "edit", "repoId": "r", "title": "t", "goal": "g",
            "model": "moonshotai/kimi-k3.1-pro"
        }))
        .unwrap();
        assert!(matches!(n, NewTask::Edit { .. }));
        let b: BatchBody = serde_json::from_value(json!({
            "repoId": "r", "parts": [], "model": "deepseek/deepseek-v4-pro"
        }))
        .unwrap();
        assert!(b.parts.is_empty());
    }

    #[test]
    fn githubのファイルを画面の形に直す() {
        let f = changed_from_github(&[
            github::GhFile {
                filename: "src/a.rs".into(),
                additions: 2,
                deletions: 1,
                patch: Some("@@".into()),
            },
            github::GhFile {
                filename: "img.png".into(),
                additions: 0,
                deletions: 0,
                patch: None,
            },
        ]);
        assert_eq!(
            f[0],
            git::Changed {
                path: "src/a.rs".into(),
                added: Some(2),
                removed: Some(1),
                untracked: false
            }
        );
        assert_eq!((f[1].added, f[1].removed), (Some(0), Some(0)));
    }
}

#[cfg(test)]
mod lines_tests {
    use super::*;

    #[test]
    fn 終わった作業の行数は状態が変わるまで数え直さない() {
        let mut t = Task {
            id: format!("lines-{}", crate::now_ms()),
            status: "failed".into(),
            updated_ms: 1,
            ..Default::default()
        };
        let n = std::cell::Cell::new(0);
        let count = || {
            n.set(n.get() + 1);
            Some(json!({ "files": n.get() }))
        };
        assert_eq!(live_lines(&t, count), Some(json!({ "files": 1 })));
        assert_eq!(live_lines(&t, count), Some(json!({ "files": 1 })));
        assert_eq!(n.get(), 1, "失敗した作業は数え直さない");
        // 再開して動き出したら数え直す（20 秒の間は覚えた分）
        t.status = "running".into();
        t.updated_ms = 2;
        assert_eq!(live_lines(&t, count), Some(json!({ "files": 2 })));
        assert_eq!(live_lines(&t, count), Some(json!({ "files": 2 })));
        assert_eq!(n.get(), 2);
    }
}
