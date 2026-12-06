//! 作業のやりとりと、作業に話しかける（2026-12-02 ユーザーの希望「作業も会話みたいにログが流れるように。話しかけられるように」）。
//!
//! - やりとり：OpenCode のセッションの発言（モデルの文・考えたこと・道具の使い方）を、画面に出す短い形にまとめる。
//!   まとめたものはセッションごとに DB に写しておく（worktree を消したあと・やり直しで新しいセッションにしたあとも読めるように）
//! - 話しかける：作業の状態で意味を変える。計画の承認待ちなら直してもらう、動いている間は追加の一言として送る、
//!   取り込みの承認待ち・止めて聞いた・失敗した・中断したものは、その一言で続きを頼む（上限は今のまま数える）

use super::{WorkError, fail};
use crate::db::Task;
use crate::opencode::{AGENT, PLAN_AGENT};
use crate::server::{AppState, Shared};
use serde_json::{Value, json};

/// 持ち主の一言を、モデルへの文の頭で見分ける印（やりとりでは「あなた」の吹き出しにする）
pub const OWNER_MARK: &str = "【持ち主からの一言】";
/// 一言の長さの上限
pub const SAY_MAX: usize = 5000;
/// やりとりの 1 つの文の長さの上限（長い出力は切る）
const TEXT_MAX: usize = 4000;
const DETAIL_MAX: usize = 1500;

/// 動いている（やりとりを OpenCode から読み直す）状態
const LIVE: &[&str] = &[
    "planning",
    "plan",
    "running",
    "approval",
    "checking",
    "merging",
    "review",
    "stuck",
    "failed",
    "interrupted",
];
/// 一言で続きを頼める状態
const CONTINUABLE: &[&str] = &["review", "stuck", "failed", "interrupted"];

fn cut(s: &str, n: usize) -> String {
    let s = s.trim();
    if s.chars().count() <= n {
        return s.to_string();
    }
    let mut out: String = s.chars().take(n).collect();
    out.push('…');
    out
}

/// worktree の中のパスを、worktree からの相対にする（区切りは / にそろえる）
fn rel(path: &str, dir: &str) -> String {
    let p = path.replace('\\', "/");
    let d = dir.replace('\\', "/");
    let d = d.trim_end_matches('/');
    if !d.is_empty() && p.len() > d.len() && p[..d.len()].eq_ignore_ascii_case(d) {
        return p[d.len()..].trim_start_matches('/').to_string();
    }
    p
}

/// 道具の使い方を 1 行にする（何をしたか・対象）
fn tool_line(tool: &str, state: &Value, dir: &str) -> (String, Option<String>) {
    let input = &state["input"];
    let s = |k: &str| input[k].as_str().unwrap_or_default().to_string();
    let path = || {
        rel(
            &[
                s("filePath"),
                s("path"),
                state["title"].as_str().unwrap_or_default().to_string(),
            ]
            .into_iter()
            .find(|x| !x.is_empty())
            .unwrap_or_default(),
            dir,
        )
    };
    let text = match tool {
        "read" => format!("読みました：{}", path()),
        "write" => format!("書きました：{}", path()),
        "edit" | "multiedit" | "patch" | "apply_patch" => format!("書き換えました：{}", path()),
        "bash" => format!("コマンドを動かしました：{}", cut(&s("command"), 300)),
        "grep" => format!("探しました：{}", cut(&s("pattern"), 200)),
        "glob" => format!("ファイルを探しました：{}", cut(&s("pattern"), 200)),
        "list" | "ls" => format!("フォルダーを見ました：{}", path()),
        "webfetch" => format!("ページを取りに行きました：{}", cut(&s("url"), 300)),
        "todowrite" | "todoread" => "やることを整理しました".to_string(),
        "task" => format!("手分けしました：{}", cut(&s("description"), 200)),
        other => {
            let title = state["title"].as_str().unwrap_or_default();
            if title.is_empty() {
                other.to_string()
            } else {
                format!("{other}：{}", cut(title, 200))
            }
        }
    };
    // 落ちたときだけ、出力の終わりを添える
    let detail = (state["status"] == "error")
        .then(|| {
            state["error"]
                .as_str()
                .or(state["output"].as_str())
                .unwrap_or_default()
        })
        .filter(|d| !d.trim().is_empty())
        .map(|d| {
            let n = d.chars().count();
            d.chars()
                .skip(n.saturating_sub(DETAIL_MAX))
                .collect::<String>()
        });
    (text, detail)
}

/// OpenCode のセッションの発言（`GET /session/{id}/message` の答え）を、画面に出す形にまとめる
pub fn entries(messages: &Value, dir: &str) -> Vec<Value> {
    let mut out = Vec::new();
    for m in messages.as_array().into_iter().flatten() {
        let info = &m["info"];
        let role = info["role"].as_str().unwrap_or_default();
        let msg_at = info["time"]["created"].as_i64().unwrap_or_default();
        for p in m["parts"].as_array().into_iter().flatten() {
            let at = p["time"]["start"].as_i64().unwrap_or(msg_at);
            match (role, p["type"].as_str().unwrap_or_default()) {
                ("user", "text") => {
                    if p["synthetic"] == true {
                        continue;
                    }
                    let text = p["text"].as_str().unwrap_or_default();
                    match text.strip_prefix(OWNER_MARK) {
                        Some(rest) => out.push(json!({ "at": at, "who": "owner", "kind": "text", "text": cut(rest.split_once("\n\n").map_or(rest, |(_, b)| b), TEXT_MAX) })),
                        None => out.push(json!({ "at": at, "who": "altair", "kind": "text", "text": cut(text, TEXT_MAX) })),
                    }
                }
                ("assistant", "text") => {
                    let text = p["text"].as_str().unwrap_or_default();
                    if !text.trim().is_empty() {
                        out.push(json!({ "at": at, "who": "model", "kind": "text", "text": cut(text, TEXT_MAX) }));
                    }
                }
                ("assistant", "reasoning") => {
                    let text = p["text"].as_str().unwrap_or_default();
                    if !text.trim().is_empty() {
                        out.push(json!({ "at": at, "who": "model", "kind": "think", "text": cut(text, DETAIL_MAX) }));
                    }
                }
                ("assistant", "tool") => {
                    let tool = p["tool"].as_str().unwrap_or_default();
                    let state = &p["state"];
                    let (text, detail) = tool_line(tool, state, dir);
                    let mut e = json!({ "at": at, "who": "model", "kind": "tool", "tool": tool, "status": state["status"].as_str().unwrap_or("pending"), "text": text });
                    if let Some(d) = detail {
                        e["detail"] = json!(d);
                    }
                    out.push(e);
                }
                (_, "compaction") => out.push(json!({ "at": at, "who": "altair", "kind": "note", "text": "やりとりが長くなったので、前の分を要約しました" })),
                _ => {}
            }
        }
    }
    out
}

/// 承認（コマンドの許可など）を、作業のやりとりの行にする（答えたものも残す）
fn approval_entries(approvals: Vec<crate::db::Approval>) -> Vec<Value> {
    approvals
        .into_iter()
        .map(|a| {
            let text = match a.body.get("command").and_then(Value::as_str) {
                Some(cmd) => cut(cmd, 300),
                None => String::new(),
            };
            json!({ "at": a.created_ms, "who": "altair", "kind": "approval", "text": text, "approval": a })
        })
        .collect()
}

/// セッションのやりとりを OpenCode から読み、DB に写す（読めなければ何もしない）
async fn refresh(app: &AppState, t: &Task) -> bool {
    let (Some(session), Some(dir)) = (&t.oc_session, &t.worktree) else {
        return false;
    };
    if !std::path::Path::new(dir).is_dir() {
        return false;
    }
    let Some(oc) = app.opencode() else {
        return false;
    };
    let Ok(client) = oc.ensure().await else {
        return false;
    };
    let Ok(messages) = client.messages(session, dir).await else {
        return false;
    };
    let list = entries(&messages, dir);
    app.store
        .save_transcript(&t.id, session, &Value::Array(list).to_string())
        .is_ok()
}

/// worktree を消す前・新しいセッションに替える前に、今のやりとりを写しておく
pub(super) async fn snapshot(app: &AppState, t: &Task) {
    if !refresh(app, t).await {
        tracing::debug!("作業 {} のやりとりを写せませんでした", t.id);
    }
}

/// 作業のやりとり（セッションの古い順。セッションが替わったところに印を入れる）と、OpenCode から読み直せたか
pub async fn transcript(app: &AppState, task_id: &str) -> Result<(Vec<Value>, bool), WorkError> {
    let t = app
        .store
        .task(task_id)
        .map_err(fail)?
        .ok_or_else(|| WorkError::NotFound("その作業はありません".into()))?;
    let live = LIVE.contains(&t.status.as_str()) && refresh(app, &t).await;
    let mut out = Vec::new();
    for (i, (_, body)) in app
        .store
        .transcripts(task_id)
        .map_err(fail)?
        .into_iter()
        .enumerate()
    {
        let list: Vec<Value> = serde_json::from_str(&body).unwrap_or_default();
        if i > 0 {
            let at = list
                .first()
                .and_then(|e| e["at"].as_i64())
                .unwrap_or_default();
            out.push(json!({ "at": at, "who": "altair", "kind": "note", "text": "ここから新しいセッションで続けました（前のやりとりは引き継ぎの文にまとめて渡しています）" }));
        }
        out.extend(list);
    }
    // 承認（「このコマンドを実行してよいですか？」）も、作業のやりとりに並べる
    out.extend(approval_entries(
        app.store.task_approvals(task_id).map_err(fail)?,
    ));
    // モデルの出来事（選んだ・使えなかった・予備に切り替えた・能力で外した・格上げ。G-7）も Altair の注として並べる
    out.extend(
        app.store
            .task_events(task_id)
            .map_err(fail)?
            .into_iter()
            .filter_map(|(at, kind, body)| {
                crate::ai::events::text(&kind, &body)
                    .map(|text| json!({ "at": at, "who": "altair", "kind": "note", "text": text }))
            }),
    );
    out.sort_by_key(|e| e["at"].as_i64().unwrap_or_default());
    Ok((out, live))
}

/// 持ち主の一言を、モデルに渡す文にする
pub fn owner_text(text: &str, continuing: bool) -> String {
    let how = if continuing {
        "作業はいったん止まっていましたが、この一言で続きを頼まれました。worktree の今の状態を見て、一言に沿って直し、確認のコマンドを流して git commit までしてください。"
    } else {
        "作業の途中で届きました。いまの作業に取り入れて続けてください（作業の決まりはそのままです）。"
    };
    format!("{OWNER_MARK}{how}\n\n{}", text.trim())
}

/// 作業に話しかける
pub async fn say(app: &Shared, id: &str, text: &str) -> Result<Task, WorkError> {
    let text = text.trim();
    if text.is_empty() || text.chars().count() > SAY_MAX {
        return Err(WorkError::Refused(format!(
            "一言は 1〜{SAY_MAX} 文字で入れてください"
        )));
    }
    let t = app
        .store
        .task(id)
        .map_err(fail)?
        .ok_or_else(|| WorkError::NotFound("その作業はありません".into()))?;
    if t.assignee != "altair" {
        return Err(WorkError::Refused(
            "話しかけられるのは Altair の作業だけです".into(),
        ));
    }
    let status = t.status.as_str();
    // エージェントの問いを待っているなら、その答えにする（2026-12-06。question.rs）
    if status == "stuck" && super::question::pending(app, id).is_some() {
        return Box::pin(super::question::answer(app, id, text, "持ち主")).await;
    }
    if status == "plan" {
        // 計画の承認待ち：直してもらう
        return super::flow::answer_plan(app, id, false, Some(text)).await;
    }
    if matches!(status, "planning" | "running" | "approval") {
        let agent = if status == "planning" {
            PLAN_AGENT
        } else {
            AGENT
        };
        super::flow::prompt(app, &t, agent, &owner_text(text, false))
            .await
            .map_err(WorkError::Failed)?;
        let _ = app
            .store
            .add_task_event(id, "said", &json!({ "text": text, "status": status }));
        return Ok(t);
    }
    if !CONTINUABLE.contains(&status) {
        return Err(WorkError::Refused(match status {
            "checking" | "merging" => {
                "確認・取り込みの途中です。終わってから話しかけてください".into()
            }
            "queued" => {
                "まだ始まっていない作業です。「今すぐ始める」で始めてから話しかけてください".into()
            }
            _ => "終わった作業には話しかけられません。続きは新しい作業として頼んでください".into(),
        }));
    }
    if t.worktree
        .as_deref()
        .is_none_or(|d| !std::path::Path::new(d).is_dir())
        || t.oc_session.is_none()
    {
        return Err(WorkError::Refused("この作業には worktree とセッションがないので、続けられません。新しい作業として頼んでください".into()));
    }
    // 上限は今のまま数える（使い切っていたら、上限を上げる「続ける」から）
    let (yen_limit, _) = super::limits(app, &t);
    if super::spent_yen(app, &t) >= yen_limit as f64 {
        return Err(WorkError::Refused(format!(
            "使った金額が上限（{yen_limit} 円）に達しています。上限を上げて「続ける」を押してください"
        )));
    }
    if super::limits::money_why(app, &t, crate::now_ms()) == Some(super::Why::Month) {
        return Err(WorkError::Refused(
            "月の上限に達しています。設定の予算を上げてから続けてください".into(),
        ));
    }
    // 計画がまだできていない（計画の途中で止まった）なら計画から、そうでなければ実行から続ける
    let events = app.store.task_events(id).map_err(fail)?;
    let planned = !t.plan.trim().is_empty() || events.iter().any(|(_, k, _)| k == "plan.approved");
    // 計画もふだんのモデルで書く（2026-12-04）ので、モデルではなく、始めたときに計画から入ったか（出来事 started）で見る。
    // 前の版の記録（planning がない）は、計画の段を置く頼みかで見る
    let was_planning = !planned
        && events
            .iter()
            .rev()
            .find(|(_, k, _)| k == "started")
            .is_some_and(|(_, _, b)| {
                b["planning"].as_bool().unwrap_or_else(|| {
                    super::needs_plan(app.settings().plan_first, &t.goal, &t.model)
                })
            });
    let (to, agent) = if was_planning {
        ("planning", PLAN_AGENT)
    } else {
        ("running", AGENT)
    };
    if !app
        .store
        .set_task_status(id, to, CONTINUABLE, Some(""))
        .map_err(fail)?
    {
        return Err(WorkError::Refused(
            "続けられる状態ではなくなりました".into(),
        ));
    }
    app.store.set_check_fails(id, 0).map_err(fail)?;
    let _ = app.store.add_task_event(
        id,
        "said",
        &json!({ "text": text, "status": status, "to": to }),
    );
    let message = if to == "planning" {
        format!(
            "{OWNER_MARK}計画の途中で止まっていました。この一言も踏まえて、計画の続きを書いてください。まだファイルは変えません。\n\n{text}"
        )
    } else {
        owner_text(text, true)
    };
    if let Err(e) = super::flow::prompt(app, &t, agent, &message).await {
        let _ = app.store.set_task_status(id, status, &[to], Some(&e));
        return Err(WorkError::Failed(e));
    }
    app.store
        .task(id)
        .map_err(fail)?
        .ok_or_else(|| WorkError::NotFound("その作業はありません".into()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn セッションの発言を画面の形にまとめる() {
        let dir = r"C:\AltairWork\wt\Sample-1";
        let messages = json!([
            { "info": { "role": "user", "time": { "created": 1 } }, "parts": [
                { "type": "text", "text": "README を直してください" },
                { "type": "text", "text": "（内部の文）", "synthetic": true } ] },
            { "info": { "role": "assistant", "time": { "created": 2 } }, "parts": [
                { "type": "step-start" },
                { "type": "reasoning", "text": "まず読む", "time": { "start": 3 } },
                { "type": "tool", "tool": "read", "state": { "status": "completed", "input": { "filePath": r"C:\AltairWork\wt\Sample-1\README.md" }, "title": "README.md" } },
                { "type": "tool", "tool": "bash", "state": { "status": "error", "input": { "command": "npm run check" }, "output": "落ちました" } },
                { "type": "tool", "tool": "edit", "state": { "status": "completed", "input": { "filePath": "C:/AltairWork/wt/Sample-1/src/a.rs" } } },
                { "type": "text", "text": "直しました" },
                { "type": "step-finish" } ] },
            { "info": { "role": "user", "time": { "created": 9 } }, "parts": [
                { "type": "text", "text": owner_text("テストも足して", false) } ] },
            { "info": { "role": "assistant", "time": { "created": 10 } }, "parts": [ { "type": "compaction", "auto": true } ] }
        ]);
        let e = entries(&messages, dir);
        let kinds: Vec<(&str, &str)> = e
            .iter()
            .map(|x| (x["who"].as_str().unwrap(), x["kind"].as_str().unwrap()))
            .collect();
        assert_eq!(
            kinds,
            vec![
                ("altair", "text"),
                ("model", "think"),
                ("model", "tool"),
                ("model", "tool"),
                ("model", "tool"),
                ("model", "text"),
                ("owner", "text"),
                ("altair", "note")
            ]
        );
        assert_eq!(e[2]["text"], "読みました：README.md");
        assert_eq!(e[3]["text"], "コマンドを動かしました：npm run check");
        assert_eq!(e[3]["status"], "error");
        assert_eq!(e[3]["detail"], "落ちました");
        assert_eq!(e[4]["text"], "書き換えました：src/a.rs");
        assert!(e[2].get("detail").is_none());
        assert_eq!(e[6]["text"], "テストも足して");
        assert_eq!(e[1]["at"], 3);
    }

    #[test]
    fn 長い文は切る() {
        let long = "あ".repeat(TEXT_MAX + 10);
        let e = entries(
            &json!([{ "info": { "role": "assistant" }, "parts": [{ "type": "text", "text": long }] }]),
            "",
        );
        assert_eq!(e[0]["text"].as_str().unwrap().chars().count(), TEXT_MAX + 1);
    }

    #[test]
    fn 承認もやりとりの行にする() {
        let a = crate::db::Approval {
            id: 7,
            task_id: Some("t1".into()),
            oc_session: Some("ses".into()),
            request_id: "per".into(),
            kind: "bash".into(),
            body: json!({ "command": "corepack pnpm install" }),
            status: "pending".into(),
            created_ms: 123,
            decided_ms: None,
            decided_by: None,
            rememberable: false,
        };
        let e = approval_entries(vec![a]);
        assert_eq!(e[0]["at"], 123);
        assert_eq!(e[0]["kind"], "approval");
        assert_eq!(e[0]["text"], "corepack pnpm install");
        assert_eq!(e[0]["approval"]["id"], 7);
        assert_eq!(e[0]["approval"]["status"], "pending");
    }
}
