//! 作業の決まった段階で、決まった手順を自動で回す（2026-12-06 持ち主の希望。設定 `steps`）。
//!
//! 段階：start（worktree を作った直後・計画の前）・after_impl（エージェントが変更を終えた直後・確認のコマンドの前）・
//! end（確認が通ったあと・取り込みの前）。手順は Altair が自分で回すもの（モデルは使わない）と、エージェントに文で頼んで終わるまで待つもの。
//!
//! - 1 つの手順は、1 回の実行（`limits::run_started` から）で 1 度だけ回す。ただし確認のコマンドは関所なので、落ちて直したら通るまで回す
//! - end の手順が worktree を変えたら（確認が通ったときの中身の印と今の印が違えば）、もう一度確認のコマンドを回してから取り込む
//! - 結果は出来事（step.done・step.failed・steps.recheck）に残し、作業の「やりとり」に Altair の注として出す（ai/events.rs）
//! - エージェントに頼む手順は作業のセッションで頼むので、かかったお金は作業の金額と上限に入る

use super::Task;
use crate::server::Shared;
use crate::settings::{Step, Steps};
use serde_json::{Value, json};
use std::path::Path;

pub const START: &str = "start";
pub const AFTER_IMPL: &str = "after_impl";
pub const END: &str = "end";
pub const STAGES: &[&str] = &[START, AFTER_IMPL, END];
pub const ALTAIR: &str = "altair";
pub const AGENT: &str = "agent";
pub const REBASE: &str = "rebase";
pub const CHECK: &str = "check";
pub const ACTIONS: &[&str] = &[REBASE, CHECK];

pub const RULES_TEXT: &str = "共通ルール（system に入れたもの）と、このリポジトリの AGENTS.md（なければ CLAUDE.md）を読み、この作業の変更がそれに反していないか確かめてください。反していれば直してください。直すものがなければ、何も変えずに最後に「矛盾なし」と書いてください。";
pub const DOCS_TEXT: &str = "仕様書・README・CHANGELOG など、このリポジトリの文書がこの作業の変更と食い違っていないか確かめ、変えた中身に合わせて文書を直してください。直すものがなければ、何も変えずに最後に「矛盾なし」と書いてください。";

fn step(id: &str, name: &str, stage: &str, kind: &str, action: &str, text: &str) -> Step {
    Step {
        id: id.into(),
        name: name.into(),
        stage: stage.into(),
        kind: kind.into(),
        action: action.into(),
        text: text.into(),
        enabled: true,
    }
}

/// 最初から入れてある手順（並び順）
pub fn builtin() -> Vec<Step> {
    vec![
        step(
            "builtin-rebase",
            "既定のブランチの最新を取り込む",
            START,
            ALTAIR,
            REBASE,
            "",
        ),
        step(
            "builtin-check",
            "テスト（確認のコマンド）を回す",
            AFTER_IMPL,
            ALTAIR,
            CHECK,
            "",
        ),
        step(
            "builtin-rules",
            "共通ルールと AGENTS.md に反していないか確かめる",
            END,
            AGENT,
            "",
            RULES_TEXT,
        ),
        step(
            "builtin-docs",
            "文書と食い違っていないか確かめる",
            END,
            AGENT,
            "",
            DOCS_TEXT,
        ),
    ]
}

/// 形の正しくない手順を捨て、id の重なりを除き、消えた最初からの手順を足し直す（外すのは enabled で）
pub fn clamp(s: &mut Steps) {
    let mut seen = Vec::new();
    s.list.retain(|st| {
        let ok = !st.id.trim().is_empty()
            && !seen.contains(&st.id)
            && STAGES.contains(&st.stage.as_str())
            && match st.kind.as_str() {
                ALTAIR => ACTIONS.contains(&st.action.as_str()),
                AGENT => !st.text.trim().is_empty(),
                _ => false,
            };
        if ok {
            seen.push(st.id.clone());
        }
        ok
    });
    for b in builtin() {
        if !s.list.iter().any(|st| st.id == b.id) {
            s.list.push(b);
        }
    }
    // 最初からの手順の中身（Altair のもの）は変えさせない。名前と頼む文は直せる
    for st in s.list.iter_mut() {
        if let Some(b) = builtin().into_iter().find(|b| b.id == st.id) {
            st.kind = b.kind;
            st.action = b.action;
            if st.kind == AGENT && st.text.trim().is_empty() {
                st.text = b.text;
            }
        }
    }
    for off in s.repo_off.values_mut() {
        off.sort();
        off.dedup();
    }
    s.repo_off.retain(|_, v| !v.is_empty());
}

/// そのリポジトリで、その段階に回す手順（並び順）
pub fn active(s: &Steps, repo_id: &str, stage: &str) -> Vec<Step> {
    let off = s.repo_off.get(repo_id);
    s.list
        .iter()
        .filter(|st| st.enabled && st.stage == stage)
        .filter(|st| off.is_none_or(|o| !o.contains(&st.id)))
        .cloned()
        .collect()
}

/// 出来事から読んだ、この実行の手順の様子
#[derive(Debug, Default, Clone, PartialEq)]
pub struct State {
    /// 終えた手順の id
    pub done: Vec<String>,
    /// 頼んで、終わりを待っているエージェントの手順（id・段階・頼む前の中身の印）
    pub open: Option<(String, String, String)>,
    /// 最後に確認のコマンドが通ったときの中身の印
    pub checked: Option<String>,
}

/// 出来事（古い順）から様子を読む。start の手順は作業ごとに 1 度なので、作業の始めから数える
pub fn state(events: &[(i64, String, Value)], since: i64) -> State {
    let mut st = State::default();
    for (at, kind, body) in events {
        let id = body["id"].as_str().unwrap_or_default().to_string();
        let stage = body["stage"].as_str().unwrap_or_default();
        let counts = *at >= since || stage == START;
        match kind.as_str() {
            "step.started" if counts => {
                st.open = Some((
                    id,
                    stage.to_string(),
                    body["snap"].as_str().unwrap_or_default().to_string(),
                ));
            }
            "step.done" | "step.failed" if counts => {
                if st.open.as_ref().is_some_and(|(o, _, _)| *o == id) {
                    st.open = None;
                }
                if !st.done.contains(&id) {
                    st.done.push(id);
                }
            }
            "steps.checked" if *at >= since => {
                st.checked = body["snap"].as_str().map(str::to_string);
            }
            _ => {}
        }
    }
    st
}

/// 頼む文（手順の名前を添え、終わりに結果を書かせる）
pub fn request_text(s: &Step) -> String {
    format!(
        "Altair の決まった手順「{}」です。\n\n{}\n\n終わったら、何をしたか（直したファイル、または「矛盾なし」）を最後に短く書いてください。",
        s.name,
        s.text.trim()
    )
}

/// エージェントの最後の返事から、結果の注（長ければ頭だけ）
pub fn note_of(reply: &str) -> String {
    let t = reply.trim();
    let n = t.chars().count();
    if n <= 300 {
        t.to_string()
    } else {
        format!("{}…", t.chars().take(300).collect::<String>())
    }
}

fn repo_of(app: &Shared, t: &Task) -> Option<super::Repo> {
    t.repo_id
        .as_deref()
        .and_then(|r| app.store.repo(r).ok().flatten())
}

fn wt_of(app: &Shared, t: &Task) -> Option<crate::git::Wt> {
    let repo = repo_of(app, t)?;
    super::worktree_of(app, &repo, Path::new(t.worktree.as_deref()?)).ok()
}

fn load(app: &Shared, t: &Task) -> State {
    let events = app.store.task_events(&t.id).unwrap_or_default();
    state(&events, super::limits::run_started(&events, t.created_ms))
}

/// Altair が回す「最新を取り込む」。start なら元のコミットも新しくする（まだ何も変えていないので）
fn run_rebase(app: &Shared, t: &Task, s: &Step) -> Value {
    let (Some(repo), Some(wt)) = (repo_of(app, t), wt_of(app, t)) else {
        return json!({ "ok": false, "note": "worktree がありません" });
    };
    match super::merge::refresh(&wt, &repo.default_branch) {
        Ok(super::merge::Refreshed::UpToDate) => json!({ "ok": true, "note": "もう最新でした" }),
        Ok(super::merge::Refreshed::NoOrigin) => {
            json!({ "ok": true, "note": "origin がないので取り込みませんでした" })
        }
        Ok(super::merge::Refreshed::Moved(base)) => {
            if let (Some(dir), Some(branch)) = (&t.worktree, &t.branch) {
                let _ = app
                    .store
                    .set_task_work(&t.id, dir, branch, &base, t.oc_session.as_deref());
            }
            let short: String = base.chars().take(8).collect();
            json!({ "ok": true, "note": format!("最新（{short}）を取り込みました") })
        }
        Ok(super::merge::Refreshed::Conflict(files)) => json!({
            "ok": true,
            "note": format!("最新と衝突したので取り込みをやめました（取り込みのときに直させます）：{}", files.join("、")),
        }),
        Err(e) => {
            tracing::warn!("作業 {} の手順「{}」が通りません: {e}", t.id, s.name);
            json!({ "ok": false, "note": e })
        }
    }
}

fn record(app: &Shared, t: &Task, s: &Step, mut body: Value) {
    body["id"] = json!(s.id);
    body["name"] = json!(s.name);
    body["stage"] = json!(s.stage);
    body["kind"] = json!(s.kind);
    let kind = if body["ok"].as_bool() == Some(false) {
        "step.failed"
    } else {
        "step.done"
    };
    let _ = app.store.add_task_event(&t.id, kind, &body);
}

/// worktree を作った直後に、start の Altair の手順を回す（計画の前。モデルは使わない）
pub fn run_start_altair(app: &Shared, task_id: &str) {
    let Ok(Some(t)) = app.store.task(task_id) else {
        return;
    };
    let Some(repo) = repo_of(app, &t) else {
        return;
    };
    for s in active(&app.settings().steps, &repo.id, START) {
        if s.kind != ALTAIR {
            continue;
        }
        let Ok(Some(t)) = app.store.task(task_id) else {
            return;
        };
        let body = if s.action == REBASE {
            run_rebase(app, &t, &s)
        } else {
            // 確認のコマンドは、まだ何も変えていない start では回さない
            json!({ "ok": true, "note": "まだ変更がないので回しませんでした", "skipped": true })
        };
        record(app, &t, &s, body);
    }
}

/// start に、まだ頼んでいないエージェントの手順があれば頼む文を返し、頼んだと記す（最初の頼みの代わりに送る）
pub fn take_start_agent(app: &Shared, task_id: &str) -> Option<String> {
    let t = app.store.task(task_id).ok()??;
    let repo = repo_of(app, &t)?;
    let st = load(app, &t);
    let s = active(&app.settings().steps, &repo.id, START)
        .into_iter()
        .find(|s| s.kind == AGENT && !st.done.contains(&s.id))?;
    mark_started(app, &t, &s);
    Some(request_text(&s))
}

fn mark_started(app: &Shared, t: &Task, s: &Step) {
    let snap = wt_of(app, t)
        .map(|wt| super::merge::snapshot(&wt))
        .unwrap_or_default();
    let _ = app.store.add_task_event(
        &t.id,
        "step.started",
        &json!({ "id": s.id, "name": s.name, "stage": s.stage, "kind": s.kind, "snap": snap }),
    );
}

/// エージェントが止まった（idle）とき、手順の終わりを待っていたなら、それを片づけて先へ進める。待っていなければ false
pub fn on_idle(app: &Shared, t: &Task) -> bool {
    if !super::limits::ACTIVE.contains(&t.status.as_str()) {
        return false;
    }
    let Some((id, stage, snap)) = load(app, t).open else {
        return false;
    };
    tokio::spawn(finish_agent(app.clone(), t.id.clone(), id, stage, snap));
    true
}

async fn finish_agent(app: Shared, task_id: String, step_id: String, stage: String, snap: String) {
    let Ok(Some(t)) = app.store.task(&task_id) else {
        return;
    };
    let reply = match (app.opencode(), &t.oc_session, &t.worktree) {
        (Some(oc), Some(session), Some(dir)) => match oc.ensure().await {
            Ok(c) => c
                .messages(session, dir)
                .await
                .map(|m| super::flow::last_assistant_text(&m))
                .unwrap_or_default(),
            Err(_) => String::new(),
        },
        _ => String::new(),
    };
    let changed = wt_of(&app, &t)
        .map(|wt| super::merge::snapshot(&wt) != snap)
        .unwrap_or(false);
    let s = app
        .settings()
        .steps
        .list
        .into_iter()
        .find(|s| s.id == step_id)
        .unwrap_or_else(|| Step {
            id: step_id.clone(),
            name: step_id.clone(),
            stage: stage.clone(),
            ..Step::default()
        });
    record(
        &app,
        &t,
        &s,
        json!({ "ok": true, "changed": changed, "note": note_of(&reply) }),
    );
    tracing::info!(
        "作業 {task_id} の手順「{}」が終わりました（{}）",
        s.name,
        if changed { "直した" } else { "変更なし" }
    );
    Box::pin(advance(app, task_id, stage)).await;
}

/// 次にすること（advance が決める。試験できるように、出来事と設定だけから決める）
#[derive(Debug, Clone, PartialEq)]
pub enum Action {
    /// Altair が最新を取り込む（終えたら続ける）
    Rebase(Step),
    /// 確認のコマンドを回す（通ったら after_check から続ける）
    Check(Step),
    /// 確認のコマンドが登録されていないので、回さずに済ませる（続ける）
    SkipCheck(Step),
    /// エージェントに頼む（終わったら on_idle から続ける）
    Ask(Step),
    /// start が済んだので、待たせていた最初の頼みを送る
    FirstPrompt,
    /// 次の段階へ
    Stage(String),
    /// 終わりの手順が中身を変えたので、もう一度確認のコマンドを回す
    Recheck,
    /// 取り込む
    Merge,
    /// 確認のコマンドがないリポジトリ：今までどおり確かめずに終わる
    DoneUnchecked,
}

/// その段階で次にすること。now は今の worktree の中身の印
pub fn next_action(
    steps: &Steps,
    repo_id: &str,
    stage: &str,
    st: &State,
    has_command: bool,
    now: Option<&str>,
) -> Action {
    if let Some(s) = active(steps, repo_id, stage)
        .into_iter()
        .find(|s| !st.done.contains(&s.id))
    {
        return match (s.kind.as_str(), s.action.as_str()) {
            (ALTAIR, REBASE) => Action::Rebase(s),
            (ALTAIR, CHECK) if !has_command => Action::SkipCheck(s),
            (ALTAIR, CHECK) => Action::Check(s),
            _ => Action::Ask(s),
        };
    }
    match stage {
        START => Action::FirstPrompt,
        AFTER_IMPL => Action::Stage(END.into()),
        _ if !has_command => Action::DoneUnchecked,
        _ => {
            let check_on = STAGES
                .iter()
                .flat_map(|g| active(steps, repo_id, g))
                .any(|s| s.kind == ALTAIR && s.action == CHECK);
            if check_on && now.is_some() && st.checked.as_deref() != now {
                Action::Recheck
            } else {
                Action::Merge
            }
        }
    }
}

/// 段階の手順を順に進める。エージェントに頼んだ・確認のコマンドを始めたらそこで戻り、終わったときにまた呼ばれる
pub async fn advance(app: Shared, task_id: String, stage: String) {
    let mut stage = stage;
    loop {
        let Ok(Some(t)) = app.store.task(&task_id) else {
            return;
        };
        let Some(repo) = repo_of(&app, &t) else {
            return;
        };
        let st = load(&app, &t);
        let now = wt_of(&app, &t).map(|wt| super::merge::snapshot(&wt));
        let has_command = !repo.check_command.trim().is_empty();
        let action = next_action(
            &app.settings().steps,
            &repo.id,
            &stage,
            &st,
            has_command,
            now.as_deref(),
        );
        match action {
            Action::Rebase(s) => {
                let body = run_rebase(&app, &t, &s);
                record(&app, &t, &s, body);
            }
            Action::SkipCheck(s) => record(
                &app,
                &t,
                &s,
                json!({ "ok": true, "skipped": true, "note": "確認のコマンドが登録されていないので回しませんでした" }),
            ),
            Action::Stage(next) => stage = next,
            Action::Check(_) | Action::Recheck => {
                if matches!(action, Action::Recheck) {
                    // 取り込みの前の手順が直した（または確認のあとに中身が変わった）ので、もう一度確かめる
                    tracing::info!(
                        "作業 {task_id} は手順で直したので、もう一度確認のコマンドを回します"
                    );
                    let _ = app
                        .store
                        .add_task_event(&task_id, "steps.recheck", &json!({}));
                }
                if to_checking(&app, &t) {
                    super::flow::check_and_next(app.clone(), task_id.clone()).await;
                }
                return;
            }
            Action::Ask(s) => {
                // エージェントに頼む。確認の中（取り込みの前）なら、作業を動いている扱いに戻す
                if t.status == "checking" {
                    let _ = app
                        .store
                        .set_task_status(&task_id, "running", &["checking"], None);
                }
                let Ok(Some(t)) = app.store.task(&task_id) else {
                    return;
                };
                mark_started(&app, &t, &s);
                if let Err(e) =
                    super::flow::prompt(&app, &t, crate::opencode::AGENT, &request_text(&s)).await
                {
                    record(&app, &t, &s, json!({ "ok": false, "note": e }));
                    tracing::warn!("作業 {task_id} の手順「{}」を頼めません", s.name);
                    super::flow::failed(&app, &task_id, &format!("手順「{}」を頼めません", s.name));
                }
                return;
            }
            Action::FirstPrompt => {
                // 待たせていた最初の頼み（計画か作業そのもの）を送る
                let (agent, text) = if t.status == "planning" {
                    (
                        crate::opencode::PLAN_AGENT,
                        super::flow::plan_request(
                            &t.goal,
                            &repo.check_command,
                            app.settings().ask_first && super::vague_goal(&t.goal),
                        ),
                    )
                } else {
                    (crate::opencode::AGENT, t.goal.clone())
                };
                if let Err(e) = super::flow::prompt(&app, &t, agent, &text).await {
                    super::flow::failed(&app, &task_id, &e);
                }
                return;
            }
            Action::DoneUnchecked => {
                let done = app
                    .store
                    .set_task_status(&task_id, "done", &["running", "approval", "checking"], Some("モデルが終わりました（確認のコマンドが登録されていないので、Altair は確かめていません）"))
                    .unwrap_or(false);
                if done {
                    let _ =
                        app.store
                            .add_task_event(&task_id, "done", &json!({ "checked": false }));
                }
                return;
            }
            Action::Merge => {
                if to_checking(&app, &t) {
                    super::merge::start(&app, &task_id).await;
                }
                return;
            }
        }
    }
}

/// 確認・取り込みに進めるよう、状態を checking にする（もう checking ならそのまま）
fn to_checking(app: &Shared, t: &Task) -> bool {
    t.status == "checking"
        || app
            .store
            .set_task_status(&t.id, "checking", &["running", "approval"], None)
            .unwrap_or(false)
}

/// 確認のコマンドが通ったとき（flow::check_and_next から）：中身の印を残し、確認の手順を終えたことにして先へ進む
pub async fn after_check(app: Shared, task_id: String) {
    let Ok(Some(t)) = app.store.task(&task_id) else {
        return;
    };
    let snap = wt_of(&app, &t).map(|wt| super::merge::snapshot(&wt));
    let _ = app
        .store
        .add_task_event(&task_id, "steps.checked", &json!({ "snap": snap }));
    let Some(repo) = repo_of(&app, &t) else {
        return super::merge::start(&app, &task_id).await;
    };
    let st = load(&app, &t);
    let steps = app.settings().steps;
    let check = STAGES
        .iter()
        .flat_map(|stage| active(&steps, &repo.id, stage))
        .find(|s| s.kind == ALTAIR && s.action == CHECK);
    let stage = match check {
        Some(s) => {
            if !st.done.contains(&s.id) {
                record(
                    &app,
                    &t,
                    &s,
                    json!({ "ok": true, "note": "確認のコマンドが通りました" }),
                );
            }
            s.stage
        }
        None => END.to_string(),
    };
    advance(app, task_id, stage).await;
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ev(at: i64, kind: &str, body: Value) -> (i64, String, Value) {
        (at, kind.into(), body)
    }

    #[test]
    fn 最初からの手順は4つで_段階どおりに並ぶ() {
        let s = Steps::default();
        let ids: Vec<(&str, &str)> = s
            .list
            .iter()
            .map(|s| (s.id.as_str(), s.stage.as_str()))
            .collect();
        assert_eq!(
            ids,
            [
                ("builtin-rebase", START),
                ("builtin-check", AFTER_IMPL),
                ("builtin-rules", END),
                ("builtin-docs", END)
            ]
        );
        assert!(s.list[2].text.contains("矛盾なし") && s.list[3].text.contains("矛盾なし"));
    }

    #[test]
    fn 外した手順は回らない_リポジトリごとにも外せる() {
        let mut s = Steps::default();
        assert_eq!(active(&s, "r1", END).len(), 2);
        s.list[3].enabled = false;
        assert_eq!(active(&s, "r1", END).len(), 1);
        s.repo_off.insert("r1".into(), vec!["builtin-rules".into()]);
        assert!(active(&s, "r1", END).is_empty());
        assert_eq!(active(&s, "r2", END).len(), 1, "ほかのリポジトリでは回る");
    }

    #[test]
    fn 形の正しくない手順を捨て_消えた最初の手順を足し直す() {
        let mut s = Steps {
            list: vec![
                step("mine", "自分の", END, AGENT, "", "見直して"),
                step("mine", "重なり", END, AGENT, "", "x"),
                step("bad", "段階が違う", "later", AGENT, "", "x"),
                step("empty", "文がない", END, AGENT, "", " "),
                step("act", "知らない動き", START, ALTAIR, "deploy", ""),
                // 最初からの手順の中身は変えさせない
                step("builtin-check", "テスト", END, ALTAIR, REBASE, ""),
            ],
            ..Steps::default()
        };
        clamp(&mut s);
        let ids: Vec<&str> = s.list.iter().map(|s| s.id.as_str()).collect();
        assert_eq!(
            ids,
            [
                "mine",
                "builtin-check",
                "builtin-rebase",
                "builtin-rules",
                "builtin-docs"
            ]
        );
        assert_eq!(s.list[1].action, CHECK);
        assert_eq!(s.list[1].stage, END, "段階は動かせる");
    }

    #[test]
    fn 出来事から様子を読む() {
        let events = vec![
            ev(
                1,
                "step.done",
                json!({ "id": "builtin-rebase", "stage": START }),
            ),
            ev(5, "started", json!({})),
            // 実行より前の after_impl・end の手順は数えない（やり直したら回し直す）
            ev(3, "step.done", json!({ "id": "old", "stage": END })),
            ev(
                10,
                "step.done",
                json!({ "id": "builtin-check", "stage": AFTER_IMPL }),
            ),
            ev(11, "steps.checked", json!({ "snap": "aaa" })),
            ev(
                12,
                "step.started",
                json!({ "id": "builtin-rules", "stage": END, "snap": "aaa" }),
            ),
        ];
        let st = state(&events, 5);
        assert_eq!(st.done, ["builtin-rebase", "builtin-check"]);
        assert_eq!(
            st.open,
            Some(("builtin-rules".into(), END.into(), "aaa".into()))
        );
        assert_eq!(st.checked.as_deref(), Some("aaa"));
        let mut more = events.clone();
        more.push(ev(
            13,
            "step.done",
            json!({ "id": "builtin-rules", "stage": END, "changed": true }),
        ));
        let st = state(&more, 5);
        assert!(st.open.is_none());
        assert!(st.done.contains(&"builtin-rules".to_string()));
    }

    /// 作業の始めから取り込みまでを、出来事を積みながらなぞる。changes の手順は中身を変える。回したことの並びを返す
    fn simulate(steps: &Steps, has_command: bool, changes: &[&str]) -> Vec<String> {
        let mut events: Vec<(i64, String, Value)> = Vec::new();
        let mut snap = 0;
        let mut stage = START.to_string();
        let mut out = Vec::new();
        for at in 0..40 {
            let st = state(&events, 0);
            let now = format!("s{snap}");
            let a = next_action(steps, "r", &stage, &st, has_command, Some(&now));
            let done = |s: &Step| ev(at, "step.done", json!({ "id": s.id, "stage": s.stage }));
            match a {
                Action::Rebase(s) | Action::SkipCheck(s) => {
                    out.push(s.id.clone());
                    events.push(done(&s));
                }
                Action::Ask(s) => {
                    out.push(s.id.clone());
                    if changes.contains(&s.id.as_str()) {
                        snap += 1;
                    }
                    events.push(done(&s));
                }
                Action::Check(s) => {
                    out.push(s.id.clone());
                    events.push(ev(at, "steps.checked", json!({ "snap": now })));
                    events.push(done(&s));
                }
                Action::Recheck => {
                    out.push("recheck".into());
                    events.push(ev(at, "steps.checked", json!({ "snap": now })));
                }
                Action::FirstPrompt => {
                    out.push("work".into());
                    // エージェントが作業をして中身を変える
                    snap += 1;
                    stage = AFTER_IMPL.into();
                }
                Action::Stage(next) => stage = next,
                Action::Merge => {
                    out.push("merge".into());
                    return out;
                }
                Action::DoneUnchecked => {
                    out.push("done-unchecked".into());
                    return out;
                }
            }
        }
        panic!("終わらない: {out:?}");
    }

    #[test]
    fn 段階どおりの順で回る() {
        let mut s = Steps::default();
        s.list.insert(
            0,
            step("mine-start", "始めに読む", START, AGENT, "", "読んで"),
        );
        s.list.push(step(
            "mine-after",
            "実装のあと",
            AFTER_IMPL,
            AGENT,
            "",
            "見直して",
        ));
        assert_eq!(
            simulate(&s, true, &[]),
            [
                "mine-start",
                "builtin-rebase",
                "work",
                "builtin-check",
                "mine-after",
                "builtin-rules",
                "builtin-docs",
                "merge"
            ]
        );
    }

    #[test]
    fn 終わりの手順で直したら_テストを回し直してから取り込む() {
        let s = Steps::default();
        assert_eq!(
            simulate(&s, true, &["builtin-docs"]),
            [
                "builtin-rebase",
                "work",
                "builtin-check",
                "builtin-rules",
                "builtin-docs",
                "recheck",
                "merge"
            ]
        );
        // 直さなければ回し直さない
        assert!(!simulate(&s, true, &[]).contains(&"recheck".to_string()));
    }

    #[test]
    fn 外した手順は流れでも回らない() {
        let mut s = Steps::default();
        s.list[3].enabled = false;
        s.repo_off.insert("r".into(), vec!["builtin-rebase".into()]);
        assert_eq!(
            simulate(&s, true, &[]),
            ["work", "builtin-check", "builtin-rules", "merge"]
        );
        // 確認のコマンドを外すと、直しても回し直さずに取り込む
        s.list[1].enabled = false;
        assert_eq!(
            simulate(&s, true, &["builtin-rules"]),
            ["work", "builtin-rules", "merge"]
        );
        // 確認のコマンドがないリポジトリは、今までどおり確かめずに終わる
        let s = Steps::default();
        assert_eq!(
            simulate(&s, false, &[]),
            [
                "builtin-rebase",
                "work",
                "builtin-check",
                "builtin-rules",
                "builtin-docs",
                "done-unchecked"
            ]
        );
    }

    #[test]
    fn 頼む文と注() {
        let s = &builtin()[3];
        let t = request_text(s);
        assert!(t.contains("文書と食い違っていないか") && t.contains("矛盾なし"));
        assert_eq!(note_of("  矛盾なし \n"), "矛盾なし");
        assert!(note_of(&"あ".repeat(400)).ends_with('…'));
    }
}
