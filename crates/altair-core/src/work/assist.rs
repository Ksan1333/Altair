//! ふだんの会話から作業を扱う道具（2026-12-02 ユーザーの希望「作業も会話みたいに。話しかけられるように」）。
//! 会話のモデルに、作業の様子を見る・作業に話しかける・計画を承認する／取り込む／止める道具を渡す。
//! 送り先が「ローカルだけ」のリポジトリの作業は、ローカルだけの会話でなければ見せない（仕事のコードの話を外のモデルに出さない）

use super::WorkError;
use crate::db::Task;
use crate::server::Shared;
use serde_json::{Value, json};

pub const LIST: &str = "work_list";
pub const SAY: &str = "work_say";
pub const ACT: &str = "work_act";

/// 会話の指示に足す文
pub const SYSTEM_LINE: &str = "- 作業（Altair がコーディングのエージェントに任せている仕事）の様子を聞かれたら、道具 work_list で確かめてから答えます。\
作業に一言伝える（work_say）・計画を承認する／取り込む／止める（work_act）は、持ち主がこの会話ではっきり頼んだときだけ使い、使ったら何をしたかを短く言います。\
どの作業か分からないときは、work_list で探してから聞き返します。";

pub fn tool_specs() -> Vec<Value> {
    vec![
        json!({ "type": "function", "function": {
            "name": LIST,
            "description": "Altair の作業（コードの仕事）の一覧を、新しい順に見る。id・題名・リポジトリ・状態・使った金額・結果の文が分かる。",
            "parameters": { "type": "object", "properties": {
                "limit": { "type": "integer", "description": "何件見るか（1〜20。既定 8）" }
            } }
        } }),
        json!({ "type": "function", "function": {
            "name": SAY,
            "description": "作業に持ち主の一言を伝える。計画の承認待ちなら計画を直してもらい、動いている作業には追加の指示として送り、止まった・失敗した・取り込みの承認待ちの作業にはその一言で続きを頼む。",
            "parameters": { "type": "object", "properties": {
                "task_id": { "type": "string", "description": "work_list の id（頭の 8 文字でもよい）" },
                "text": { "type": "string", "description": "伝える一言（持ち主の言葉をなるべくそのまま）" }
            }, "required": ["task_id", "text"] }
        } }),
        json!({ "type": "function", "function": {
            "name": ACT,
            "description": "作業を進める・止める。approve_plan は計画の承認待ちの計画で進める。merge は取り込みの承認待ちの作業を取り込む（push する）。stop は動いている作業を止める。",
            "parameters": { "type": "object", "properties": {
                "task_id": { "type": "string", "description": "work_list の id（頭の 8 文字でもよい）" },
                "action": { "type": "string", "enum": ["approve_plan", "merge", "stop"] }
            }, "required": ["task_id", "action"] }
        } }),
    ]
}

/// 状態の名前（画面の言い方にそろえる）
fn status_name(s: &str) -> &str {
    match s {
        "queued" => "順番待ち",
        "planning" => "計画中",
        "plan" => "計画の承認待ち",
        "running" => "実行中",
        "approval" => "コマンドの承認待ち",
        "checking" => "確認中",
        "merging" => "取り込み中",
        "review" => "取り込みの承認待ち",
        "stuck" => "止めて聞いています",
        "interrupted" => "中断",
        "done" => "終わり",
        "failed" => "失敗",
        "canceled" => "やめた",
        other => other,
    }
}

/// 会話から見てよい作業か（ローカルだけのリポジトリの作業は、ローカルだけの会話からだけ）
fn visible(app: &Shared, t: &Task, local_chat: bool) -> bool {
    t.assignee == "altair" && (local_chat || t.repo_id.as_deref().and_then(|r| app.store.repo(r).ok().flatten()).is_none_or(|r| r.destination != "local"))
}

fn find(app: &Shared, id: &str, local_chat: bool) -> Result<Task, String> {
    let id = id.trim();
    if id.len() < 4 {
        return Err("作業の id が短すぎます。work_list で確かめてください".into());
    }
    let tasks = app.store.tasks(Some("altair"), None).map_err(|e| e.to_string())?;
    let found: Vec<Task> = tasks.into_iter().filter(|t| t.id == id || t.id.starts_with(id) || t.id.ends_with(id)).filter(|t| visible(app, t, local_chat)).collect();
    match found.len() {
        1 => Ok(found.into_iter().next().unwrap_or_default()),
        0 => Err("その作業は見つかりません。work_list で確かめてください".into()),
        _ => Err("いくつもの作業に当たりました。id をもっと長く書いてください".into()),
    }
}

fn summary(app: &Shared, t: &Task) -> Value {
    let repo = t.repo_id.as_deref().and_then(|r| app.store.repo(r).ok().flatten()).map(|r| r.name).unwrap_or_default();
    let yen = super::spent_yen(app, t);
    json!({
        "id": t.id,
        "title": t.title,
        "repo": repo,
        "status": status_name(&t.status),
        "yen": (yen * 10.0).round() / 10.0,
        "result": t.result.chars().take(300).collect::<String>(),
        "minutesAgo": (crate::now_ms() - t.updated_ms).max(0) / 60_000,
    })
}

fn refused(e: WorkError) -> String {
    match e {
        WorkError::Refused(m) | WorkError::Failed(m) | WorkError::NotFound(m) => m,
    }
}

/// 道具を動かす。作業の道具でなければ None
pub async fn run(app: &Shared, name: &str, arguments: &str, local_chat: bool) -> Option<String> {
    if ![LIST, SAY, ACT].contains(&name) {
        return None;
    }
    let args: Value = serde_json::from_str(arguments).unwrap_or(Value::Null);
    let out = match name {
        LIST => {
            let limit = args["limit"].as_u64().unwrap_or(8).clamp(1, 20) as usize;
            match app.store.tasks(Some("altair"), None) {
                Ok(mut list) => {
                    list.sort_by_key(|t| std::cmp::Reverse(t.updated_ms));
                    let shown: Vec<Value> = list.iter().filter(|t| visible(app, t, local_chat)).take(limit).map(|t| summary(app, t)).collect();
                    json!({ "tasks": shown })
                }
                Err(e) => json!({ "error": e.to_string() }),
            }
        }
        SAY => {
            let text = args["text"].as_str().unwrap_or_default();
            match find(app, args["task_id"].as_str().unwrap_or_default(), local_chat) {
                Ok(t) => match super::say(app, &t.id, text).await {
                    Ok(t) => {
                        tracing::info!("会話から作業 {} に話しかけました", t.id);
                        json!({ "ok": true, "task": summary(app, &app.store.task(&t.id).ok().flatten().unwrap_or(t)) })
                    }
                    Err(e) => json!({ "error": refused(e) }),
                },
                Err(e) => json!({ "error": e }),
            }
        }
        _ => {
            let action = args["action"].as_str().unwrap_or_default();
            match find(app, args["task_id"].as_str().unwrap_or_default(), local_chat) {
                Ok(t) => {
                    let r = match action {
                        "approve_plan" => super::answer_plan(app, &t.id, true, None).await,
                        "merge" => super::approve_merge(app, &t.id).await,
                        "stop" => super::stop(app, &t.id).await,
                        _ => Err(WorkError::Refused("action は approve_plan・merge・stop のどれかです".into())),
                    };
                    match r {
                        Ok(t) => {
                            tracing::info!("会話から作業 {} を {action} しました", t.id);
                            json!({ "ok": true, "task": summary(app, &app.store.task(&t.id).ok().flatten().unwrap_or(t)) })
                        }
                        Err(e) => json!({ "error": refused(e) }),
                    }
                }
                Err(e) => json!({ "error": e }),
            }
        }
    };
    Some(out.to_string())
}
