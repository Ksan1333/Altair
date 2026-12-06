//! 作業のモデルを持ち主が選ぶ・途中で替える（2026-12-06 持ち主の希望「無料モデル（ローカル）を選んで使えるように、モデルのレベルも選べるように、
//! 作業の途中でモデルを変えられるように」）。
//!
//! - 選べるのは「自動」（Altair が決める。今までどおり）と、作業用に準備したローカルのモデル（窓 32k の派生モデル `altair-<元>:32k` など。0 円）だけ。
//!   有料のモデルは今までどおり持ち主が選ばない（2026-12-04 の決定は有料のモデルについてのまま）。
//! - 途中で替えると、DB の作業のモデルを替え、動いている頼み（計画中・実行中・承認待ち）は止めてから、新しいモデルで同じセッションに続きを頼む。
//!   止めたことで出る `session.idle`・`session.error` を「終わった」「失敗した」と取り違えないよう、短いあいだ印を付ける。
//!   ほかの状態（止めて聞いている・中断など）は、次に頼むとき（再開・一言・直すループ）から新しいモデルが効く。

use super::{WorkError, fail};
use crate::db::Task;
use crate::opencode::{AGENT, PLAN_AGENT};
use crate::server::{AppState, Shared};
use serde_json::json;
use std::collections::HashMap;
use std::sync::Mutex;

/// 替えられる状態
pub const SWITCHABLE: &[&str] = &[
    "queued",
    "planning",
    "plan",
    "running",
    "approval",
    "review",
    "stuck",
    "failed",
    "interrupted",
];
/// 止めてから新しいモデルで続きを頼む状態
const LIVE: &[&str] = &["planning", "running", "approval"];
/// 止めたことで出る出来事を見過ごす長さ
const SWITCH_GRACE_MS: i64 = 15_000;

/// 止めたばかりの作業（作業の ID → 止めた時刻）
static SWITCHING: Mutex<Option<HashMap<String, i64>>> = Mutex::new(None);

fn mark(id: &str, now_ms: i64) {
    let mut g = SWITCHING.lock().unwrap_or_else(|e| e.into_inner());
    g.get_or_insert_with(HashMap::new)
        .insert(id.to_string(), now_ms);
}

fn unmark(id: &str) {
    let mut g = SWITCHING.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(m) = g.as_mut() {
        m.remove(id);
    }
}

/// モデルを替えるために止めたばかりの作業か（印は時間で消える）。`session.idle`・`session.error` を見過ごすのに使う
pub(crate) fn switching(id: &str, now_ms: i64) -> bool {
    let mut g = SWITCHING.lock().unwrap_or_else(|e| e.into_inner());
    let Some(m) = g.as_mut() else { return false };
    m.retain(|_, at| now_ms - *at < SWITCH_GRACE_MS);
    m.contains_key(id)
}

/// 持ち主が選んだモデルを確かめる。選べるのは準備したローカルのモデルだけ（0 円・この PC から出ない）
pub(crate) fn check_owner_model(
    app: &AppState,
    repo: &crate::db::Repo,
    model: &str,
) -> Result<String, WorkError> {
    let model = model.trim();
    if !model.starts_with("local/") {
        return Err(WorkError::Refused(
            "選べるのは「自動」と、作業用に準備したローカルのモデル（0 円）だけです。有料のモデルは Altair が決めます".into(),
        ));
    }
    super::check_model(app, repo, model)
}

/// 作業を始めるとき、持ち主が選んだモデルの「選んだわけ」
pub(crate) fn owner_decision(model: &str) -> crate::ai::router::Decision {
    crate::ai::router::Decision {
        kind: crate::ai::router::Kind::Task,
        chosen: Some(model.to_string()),
        why: format!("持ち主が選んだモデル（{model}。ローカルなので 0 円）"),
        candidates: Vec::new(),
    }
}

/// 作業のモデルを替える。model が None なら「自動」（Altair が決め直す）
pub async fn change(app: &Shared, id: &str, model: Option<&str>) -> Result<Task, WorkError> {
    let t = app
        .store
        .task(id)
        .map_err(fail)?
        .ok_or_else(|| WorkError::NotFound("その作業はありません".into()))?;
    if t.assignee != "altair" {
        return Err(WorkError::Refused(
            "モデルを替えられるのは Altair の作業だけです".into(),
        ));
    }
    if !SWITCHABLE.contains(&t.status.as_str()) {
        return Err(WorkError::Refused(match t.status.as_str() {
            "checking" | "merging" => {
                "確認・取り込みの途中です。終わってからモデルを替えてください".into()
            }
            _ => "終わった作業のモデルは替えられません".into(),
        }));
    }
    let repo = t
        .repo_id
        .as_deref()
        .and_then(|r| app.store.repo(r).ok().flatten())
        .ok_or_else(|| WorkError::NotFound("リポジトリが登録されていません".into()))?;
    let (new_model, why) = match model.map(str::trim).filter(|m| !m.is_empty()) {
        Some(m) => {
            let m = check_owner_model(app, &repo, m)?;
            let why = owner_decision(&m).why;
            (m, why)
        }
        None => {
            let (m, d) = super::task_model(app, &repo, crate::ai::router::Kind::Task)?;
            crate::ai::record(app, &d, Some(id), None);
            (m, format!("自動（{}）", d.why))
        }
    };
    if new_model == t.model {
        return Ok(t);
    }
    // 動いている OpenCode が、起こしたあとで準備したローカルのモデルを知らなければ、動いている作業には効かせられない
    let live = LIVE.contains(&t.status.as_str()) && t.oc_session.is_some();
    if live
        && let (Some(name), Some(oc)) = (new_model.strip_prefix("local/"), app.opencode())
        && !oc.offers_local(name)
    {
        return Err(WorkError::Refused(format!(
            "ローカルのモデル {name} は OpenCode を起こしたあとに準備したので、動いている作業には使えません。作業を止めてから替えるか、ほかの作業が終わってから替えてください"
        )));
    }
    app.store.set_task_model(id, &new_model).map_err(fail)?;
    crate::ai::events::record(
        app,
        id,
        crate::ai::events::SELECTED,
        json!({ "model": new_model, "from": t.model, "why": why, "switched": true }),
        crate::now_ms(),
    );
    tracing::info!(
        "作業 {id} のモデルを {} から {new_model} に替えました",
        t.model
    );
    if live {
        let t = app.store.task(id).map_err(fail)?.unwrap_or(t);
        resume_with_new_model(app, &t).await?;
    }
    app.store
        .task(id)
        .map_err(fail)?
        .ok_or_else(|| WorkError::NotFound("その作業はありません".into()))
}

/// 動いている頼みを止め、新しいモデルで同じセッションに続きを頼む
async fn resume_with_new_model(app: &Shared, t: &Task) -> Result<(), WorkError> {
    let planning = t.status == "planning";
    mark(&t.id, crate::now_ms());
    if let (Some(oc), Some(session), Some(dir)) = (app.opencode(), &t.oc_session, &t.worktree)
        && let Ok(client) = oc.ensure().await
        && let Err(e) = client.abort(session, dir).await
    {
        tracing::warn!("作業 {} のセッションを止められません: {e}", t.id);
    }
    if t.status == "approval" {
        let _ = app
            .store
            .set_task_status(&t.id, "running", &["approval"], None);
    }
    let text = switch_text(&t.model, planning);
    let agent = if planning { PLAN_AGENT } else { AGENT };
    let r = super::flow::prompt(app, t, agent, &text).await;
    if let Err(e) = r {
        unmark(&t.id);
        return Err(WorkError::Failed(e));
    }
    Ok(())
}

/// 新しいモデルに続きを頼む文
pub fn switch_text(model: &str, planning: bool) -> String {
    format!(
        "【Altair の注】持ち主が作業のモデルを {model} に替えました。前のモデルの途中の返事は止めました。\
         ここまでのやりとりと worktree の今の様子を確かめてから、{}",
        if planning {
            "計画の続きを書いてください。"
        } else {
            "頼まれている作業の続きを進めてください。終わったら今までどおり git add と git commit をしてください。"
        }
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn 止めたばかりの印は時間で消える() {
        mark("t-switch", 1_000);
        assert!(switching("t-switch", 1_000 + SWITCH_GRACE_MS - 1));
        assert!(!switching("t-switch", 1_000 + SWITCH_GRACE_MS));
        assert!(!switching("t-other", 1_000));
    }

    #[test]
    fn 続きを頼む文は計画と実行で分ける() {
        assert!(switch_text("local/altair-q:32k", true).contains("計画の続き"));
        let run = switch_text("local/altair-q:32k", false);
        assert!(run.contains("local/altair-q:32k") && run.contains("git commit"));
    }
}
