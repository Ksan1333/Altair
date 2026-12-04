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
use axum::http::StatusCode;
use serde::Deserialize;
use serde_json::{Value, json};
use std::path::PathBuf;

fn view(st: &AppState, t: &Task) -> Value {
    let rate = st.settings().yen_per_usd;
    let repo = t
        .repo_id
        .as_deref()
        .and_then(|id| st.store.repo(id).ok().flatten());
    let mut v = serde_json::to_value(t).unwrap_or(Value::Null);
    v["yen"] = json!((t.spent_usd * rate * 100.0).round() / 100.0);
    v["repoName"] = json!(repo.map(|r| r.name));
    // 止めて聞いているわけ（check・money・month・time）と、既定を入れた上限
    if t.status == "stuck" {
        v["stuckWhy"] = json!(work::last_why(st, &t.id).unwrap_or_else(|| "check".into()));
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
    // 規模（変えた行・使ったトークン）は git を読むので、別のスレッドで作る
    let st2 = st.clone();
    let views = tokio::task::spawn_blocking(move || {
        tasks
            .iter()
            .map(|t| {
                let mut v = view(&st2, t);
                scale(&st2, t, &mut v);
                v
            })
            .collect::<Vec<_>>()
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
        local_merged_files(st, t)
            .map(|files| json!({ "files": files.len(), "added": files.iter().filter_map(|c| c.added).sum::<u64>(), "removed": files.iter().filter_map(|c| c.removed).sum::<u64>() }))
            .or_else(|| events.iter().rev().find(|(_, k, _)| k == "stat").map(|(_, _, b)| b.clone()))
    } else {
        let live = match (&t.worktree, &t.base_commit) {
            (Some(wt), Some(base)) if PathBuf::from(wt).is_dir() => {
                worktree_of(st, t, wt).and_then(|w| git::changed_files(&w, base).ok())
            }
            _ => None,
        };
        match live {
            Some(f) => Some(json!({ "files": f.len(), "added": f.iter().filter_map(|c| c.added).sum::<u64>(), "removed": f.iter().filter_map(|c| c.removed).sum::<u64>() })),
            None => events.iter().rev().find(|(_, k, _)| k == "stat").map(|(_, _, b)| b.clone()),
        }
    };
    v["lines"] = json!(lines);
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", tag = "kind")]
pub enum NewTask {
    /// Altair に編集を頼む
    #[serde(rename = "edit", rename_all = "camelCase")]
    Edit {
        repo_id: String,
        title: String,
        goal: String,
        model: Option<String>,
        limit_yen: Option<i64>,
        limit_min: Option<i64>,
        /// now（既定）・offpeak・at（startAtMs と一緒に）
        start: Option<String>,
        start_at_ms: Option<i64>,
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
            title,
            goal,
            model,
            limit_yen,
            limit_min,
            start,
            start_at_ms,
        } => {
            tracing::info!("{} から編集を頼まれました", caller.name());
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
                    model,
                    limit_yen,
                    limit_min,
                    start,
                    after: None,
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
    // push 済みの差分は rebase 後の基点が必須。欠落時に古い base_commit を使うと上流変更が混ざる。
    let base = stat_base(&events)?;
    Some((PathBuf::from(repo.path), base, head))
}

/// push 済みの差分は、まずローカル Git の stat.base..merged.commit から取得し、欠落時だけ GitHub を使う。
fn local_merged_files(st: &AppState, t: &Task) -> Option<Vec<git::Changed>> {
    let (repo, base, head) = github_target(st, t)?;
    let output = git::run(&repo, &["diff", "--numstat", &format!("{base}..{head}")]).ok()?;
    Some(output.lines().filter_map(|line| {
        let mut fields = line.splitn(3, '\t');
        let (added, removed, path) = (fields.next()?, fields.next()?, fields.next()?);
        Some(git::Changed {
            path: path.to_string(),
            added: added.parse().ok(),
            removed: removed.parse().ok(),
            untracked: false,
        })
    }).collect())
}

fn local_merged_diff(st: &AppState, t: &Task, path: &str) -> Option<String> {
    let (repo, base, head) = github_target(st, t)?;
    git::run(&repo, &["diff", &format!("{base}..{head}"), "--", path]).ok()
}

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

/// 詳しい画面：作業・使った量とキャッシュの命中率・記録・その作業の承認待ち・変えたファイル
pub async fn detail(
    _caller: Caller,
    State(st): State<Shared>,
    Path(id): Path<String>,
) -> ApiResult<Json<Value>> {
    let t = find(&st, &id)?;
    let usage = st.store.task_usage(&id)?;
    let events: Vec<Value> = st
        .store
        .task_events(&id)?
        .into_iter()
        .map(|(at, kind, body)| json!({ "atMs": at, "kind": kind, "body": body }))
        .collect();
    let approvals: Vec<_> = st
        .store
        .pending_approvals()?
        .into_iter()
        .filter(|a| a.task_id.as_deref() == Some(id.as_str()))
        .collect();
    let task_events = st.store.task_events(&id)?;
    let already_merged = merged_commit(&task_events).is_some();
    let files = if already_merged {
        match local_merged_files(&st, &t) {
            Some(files) => Some(files),
            None => github_files(&st, &t).await.map(|f| changed_from_github(&f)),
        }
    } else {
        match (&t.worktree, &t.base_commit) {
            (Some(wt), Some(base)) if PathBuf::from(wt).is_dir() => match worktree_of(&st, &t, wt) {
                Some(w) => {
                    let base = base.clone();
                    tokio::task::spawn_blocking(move || git::changed_files(&w, &base))
                        .await
                        .ok()
                        .and_then(Result::ok)
                }
                None => None,
            },
            _ => github_files(&st, &t).await.map(|f| changed_from_github(&f)),
        }
    };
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
    Ok(Json(v))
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
    let path = q.path.clone();
    let events = st.store.task_events(&id)?;
    let already_merged = merged_commit(&events).is_some();
    let local = if already_merged {
        let st2 = st.clone();
        let task2 = t.clone();
        let path2 = path.clone();
        tokio::task::spawn_blocking(move || local_merged_diff(&st2, &task2, &path2))
            .await
            .map_err(|e| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, "internal", e.to_string()))?
    } else { None };
    let text = if let Some(text) = local {
        text
    } else if !already_merged
        && let (Some(wt), Some(base)) = (t.worktree.clone(), t.base_commit.clone())
        && PathBuf::from(&wt).is_dir()
    {
        let w = worktree_of(&st, &t, &wt)
            .ok_or_else(|| ApiError::not_found("この作業の worktree を確かめられません"))?;
        tokio::task::spawn_blocking(move || git::file_diff(&w, &base, &path))
            .await
            .map_err(|e| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, "internal", e.to_string()))?
            .map_err(|e| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, "git", e.to_string()))?
    } else {
        let files = github_files(&st, &t).await.ok_or_else(|| ApiError::not_found("ローカル Git と GitHub から差分を取得できません"))?;
        files.iter().find(|f| f.filename == path).and_then(|f| f.patch.clone()).unwrap_or_default()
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
    model: Option<String>,
    /// 作業ごとの上限（なければ設定の既定）
    limit_yen: Option<i64>,
    limit_min: Option<i64>,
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
        b.model.as_deref(),
        (b.limit_yen, b.limit_min),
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
            (
                2,
                "stat".to_string(),
                json!({ "files": 1, "base": base }),
            ),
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
        store.add_task_event(&task.id, "stat", &json!({ "base": recorded_base })).unwrap();
        store.add_task_event(&task.id, "merged", &json!({ "commit": pushed_head })).unwrap();
        let app = AppState::new(
            store,
            crate::settings::Settings::default(),
            None,
            None,
        );

        let (path, base, head) = github_target(&app, &task).unwrap();
        assert_eq!(path, repo_path);
        assert_eq!(base, recorded_base);
        assert_eq!(head, pushed_head);
    }

    #[test]
    fn push済み作業のファイル一覧と差分はローカルコミット比較で上流変更を除く() {
        let dir = tempfile::tempdir().unwrap();
        let repo_path = crate::git::tests::sample_repo(dir.path());
        let base = crate::git::run(&repo_path, &["rev-parse", "HEAD"]).unwrap().trim().to_string();
        crate::git::run(&repo_path, &["config", "user.name", "altair-test"]).unwrap();
        crate::git::run(&repo_path, &["config", "user.email", "altair-test@example.invalid"]).unwrap();

        std::fs::write(repo_path.join("upstream.txt"), "上流の変更\\n").unwrap();
        crate::git::run(&repo_path, &["add", "upstream.txt"]).unwrap();
        crate::git::run(&repo_path, &["commit", "--quiet", "-m", "upstream"]).unwrap();
        std::fs::write(repo_path.join("task.txt"), "作業の変更\\n").unwrap();
        crate::git::run(&repo_path, &["add", "task.txt"]).unwrap();
        crate::git::run(&repo_path, &["commit", "--quiet", "-m", "task"]).unwrap();
        let head = crate::git::run(&repo_path, &["rev-parse", "HEAD"]).unwrap().trim().to_string();

        let store = crate::db::Store::open_in_memory().unwrap();
        let repo = store.add_repo(&crate::db::sample_repo(&repo_path.to_string_lossy())).unwrap();
        let task = store.insert_task(&Task {
            assignee: "altair".into(), repo_id: Some(repo.id), ..Default::default()
        }).unwrap();
        store.add_task_event(&task.id, "stat", &json!({ "base": base })).unwrap();
        store.add_task_event(&task.id, "merged", &json!({ "commit": head })).unwrap();
        let app = AppState::new(store, crate::settings::Settings::default(), None, None);

        let files = local_merged_files(&app, &task).unwrap();
        assert_eq!(files.iter().map(|f| f.path.as_str()).collect::<Vec<_>>(), vec!["task.txt", "upstream.txt"]);
        let diff = local_merged_diff(&app, &task, "task.txt").unwrap();
        assert!(diff.contains("作業の変更"));
        let upstream_diff = local_merged_diff(&app, &task, "upstream.txt").unwrap();
        assert!(upstream_diff.contains("上流の変更"));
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
