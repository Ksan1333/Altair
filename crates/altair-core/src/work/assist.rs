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
pub const START: &str = "work_start";
pub const REPOS: &str = "repo_list";
pub const READ: &str = "repo_read";
pub const FIND: &str = "repo_find";

/// 会話の指示に足す文
pub const SYSTEM_LINE: &str = "- 作業（Altair がコーディングのエージェントに任せている仕事）の様子を聞かれたら、道具 work_list で確かめてから答えます。\
作業に一言伝える（work_say）・計画を承認する／取り込む／止める（work_act）は、持ち主がこの会話ではっきり頼んだときだけ使い、使ったら何をしたかを短く言います。\
この会話から頼んだ作業について「ここも直して」のように言われたら、その作業が動いていれば work_say で一言として渡します。\
work_say の task_id を省くと、この会話から頼んだ作業が 1 つに絞れるときはそれに送ります。いくつもあるときは、どれか聞き返します。\
どの作業か分からないときは、work_list で探してから聞き返します。\n\
- Altair は持ち主の PC で動いています。登録したリポジトリと KsanHub（リポジトリ名 scoop-bucket。アプリの一覧は catalog.json）のファイルは、\
道具 repo_list・repo_find・repo_read で自分で読めます。ファイルやフォルダーのことを聞かれたら、まず自分で探して読んでから答えます。\
持ち主に「PowerShell で探して」「パスを教えて」と頼みません（見つからないときだけ、何を探したかを言って聞きます）。\
読めるのは読むことだけで、直すのは作業です。\n\
- コードを直す・作る頼みで、持ち主が「作業にして」「直して」「やって」などと実行をはっきり頼んだら、道具 work_start で作業を始め（どのリポジトリか分からなければ repo_list を見て、道具 ask で選択肢つきで 1 回だけ聞く。題名は自分で付ける。有料かどうかの確認は Altair が画面で出す）、\
何を頼んだか（リポジトリ・題名）を短く言います。頼む文（goal）には、この会話で分かったこと（読んだファイルのパス・やってほしいこと・やらないこと）を具体的に書きます。\
持ち主が相談しているだけのときは始めずに、「作業にしましょうか」と聞きます。\n\
- 画面のキャプチャ（スクリーンショット）は撮れません。画面のことは、作っているコードのファイルを読んで答えます。";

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
            "description": "作業に持ち主の一言を伝える。計画の承認待ちなら計画を直してもらい、動いている作業には追加の指示として送り、止まった・失敗した・取り込みの承認待ちの作業にはその一言で続きを頼む。task_id を省くと、この会話から頼んだ作業が 1 つに絞れるときはそれに送る。",
            "parameters": { "type": "object", "properties": {
                "task_id": { "type": "string", "description": "work_list の id（頭の 8 文字でもよい）。省くとこの会話の作業から選ぶ" },
                "text": { "type": "string", "description": "伝える一言（持ち主の言葉をなるべくそのまま）" }
            }, "required": ["text"] }
        } }),
        json!({ "type": "function", "function": {
            "name": ACT,
            "description": "作業を進める・止める。approve_plan は計画の承認待ちの計画で進める。merge は取り込みの承認待ちの作業を取り込む（push する）。stop は動いている作業を止める。",
            "parameters": { "type": "object", "properties": {
                "task_id": { "type": "string", "description": "work_list の id（頭の 8 文字でもよい）" },
                "action": { "type": "string", "enum": ["approve_plan", "merge", "stop"] }
            }, "required": ["task_id", "action"] }
        } }),
        json!({ "type": "function", "function": {
            "name": START,
            "description": "新しい作業（コーディングのエージェントにリポジトリのコードを直させる仕事）を始める。持ち主が実行をはっきり頼んだときだけ使う。設定によっては先に計画を書き、持ち主の承認を待つ。",
            "parameters": { "type": "object", "properties": {
                "repo": { "type": "string", "description": "repo_list の name か id" },
                "title": { "type": "string", "description": "作業の題名（40 文字くらいまで）" },
                "goal": { "type": "string", "description": "エージェントへの頼み。やってほしいこと・関係するファイルのパス・やらないことを具体的に" }
            }, "required": ["repo", "title", "goal"] }
        } }),
        json!({ "type": "function", "function": {
            "name": REPOS,
            "description": "ファイルを読めるリポジトリ（登録したリポジトリと KsanHub の clone）の一覧。name・id・既定のブランチが分かる。",
            "parameters": { "type": "object", "properties": {} }
        } }),
        json!({ "type": "function", "function": {
            "name": FIND,
            "description": "リポジトリの中で、名前に言葉を含むファイル・フォルダーを探す（node_modules・target などは除く）。",
            "parameters": { "type": "object", "properties": {
                "repo": { "type": "string", "description": "repo_list の name か id" },
                "word": { "type": "string", "description": "名前に含む言葉（例：catalog）" }
            }, "required": ["repo", "word"] }
        } }),
        json!({ "type": "function", "function": {
            "name": READ,
            "description": "リポジトリの中のファイルを読む（大きいものは頭だけ）。フォルダーを指すと中身の一覧を返す。path を空にすると一番上の一覧。",
            "parameters": { "type": "object", "properties": {
                "repo": { "type": "string", "description": "repo_list の name か id" },
                "path": { "type": "string", "description": "リポジトリの中の相対パス（例：catalog.json、docs/）" }
            }, "required": ["repo"] }
        } }),
    ]
}

/// ファイルを読めるリポジトリ（名前・id・場所・既定のブランチ）。送り先が「制限なし」の登録したリポジトリと、
/// KsanHub の clone（`Documents\Claude\KsanHub`。登録していなくても読む。持ち主のアプリの一覧で、仕事のコードではない）
struct Root {
    name: String,
    id: String,
    path: std::path::PathBuf,
    branch: String,
}

fn roots(app: &Shared) -> Vec<Root> {
    let mut out: Vec<Root> = app
        .store
        .repos()
        .unwrap_or_default()
        .into_iter()
        .filter(|r| r.destination == "open")
        .map(|r| Root {
            name: r.name,
            id: r.id,
            path: r.path.into(),
            branch: r.default_branch,
        })
        .collect();
    if let Some(home) = app.home() {
        let hub = home.join("Documents").join("Claude").join("KsanHub");
        let same = |p: &std::path::Path| p.canonicalize().ok() == hub.canonicalize().ok();
        // 登録したリポジトリと同じ場所なら足さない。送り先を「制限なし」以外にして登録してあるなら、その決まりに従って足さない
        let registered = app
            .store
            .repos()
            .unwrap_or_default()
            .iter()
            .any(|r| same(std::path::Path::new(&r.path)));
        if hub.is_dir() && !registered {
            out.push(Root {
                name: "KsanHub".into(),
                id: "ksanhub".into(),
                path: hub,
                branch: "main".into(),
            });
        }
    }
    out
}

fn root_of(app: &Shared, key: &str) -> Result<Root, String> {
    let key = key.trim();
    let k = key.to_lowercase();
    // scoop-bucket は KsanHub の clone のリポジトリ名
    let k = if k == "scoop-bucket" {
        "ksanhub".to_string()
    } else {
        k
    };
    roots(app)
        .into_iter()
        .find(|r| r.id == key || r.name.to_lowercase() == k || r.id == k)
        .ok_or_else(|| format!("{key} は読めるリポジトリにありません。repo_list で確かめてください（送り先が「制限なし」でないリポジトリは読めません）"))
}

/// 作業を始めるリポジトリ（登録したものだけ。KsanHub の clone も登録していれば頼める）
/// 会話から作業を始める前の確認の文（2026-12-07 ユーザーの希望「有料のモデルを使うなら確認を取ってほしい」）。
/// リポジトリ・題名と、有料のモデルで進むか（送り先が「ローカルだけ」でなければ有料）・上限を 1 行で出す
pub fn start_summary(app: &Shared, arguments: &str) -> String {
    let v: Value = serde_json::from_str(arguments).unwrap_or(Value::Null);
    let title: String = v["title"].as_str().unwrap_or_default().chars().take(60).collect();
    let key = v["repo"].as_str().unwrap_or_default();
    let b = app.settings().budget;
    match repo_for_work(app, key) {
        Ok(r) if r.destination == "local" => {
            format!("作業を頼む：{}「{title}」（この PC のモデルで進めます。0 円）", r.name)
        }
        Ok(r) => format!(
            "作業を頼む：{}「{title}」（有料のモデル（ふだんは DeepSeek）で進めます。1 つの作業の上限は {} 円・{} 分）",
            r.name, b.task_yen, b.task_min
        ),
        Err(_) => format!("作業を頼む：{key}「{title}」"),
    }
}

fn repo_for_work(app: &Shared, key: &str) -> Result<crate::db::Repo, String> {
    let key = key.trim();
    let k = key.to_lowercase();
    let repos = app.store.repos().map_err(|e| e.to_string())?;
    let hit = repos.into_iter().find(|r| {
        r.id == key
            || r.name.to_lowercase() == k
            || (k == "scoop-bucket" && r.name.eq_ignore_ascii_case("KsanHub"))
    });
    hit.ok_or_else(|| format!("{key} は登録したリポジトリにないので、作業にできません。設定のリポジトリで登録してから頼んでください"))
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
    t.assignee == "altair"
        && (local_chat
            || t.repo_id
                .as_deref()
                .and_then(|r| app.store.repo(r).ok().flatten())
                .is_none_or(|r| r.destination != "local"))
}

fn find(app: &Shared, id: &str, local_chat: bool) -> Result<Task, String> {
    let id = id.trim();
    if id.len() < 4 {
        return Err("作業の id が短すぎます。work_list で確かめてください".into());
    }
    let tasks = app
        .store
        .tasks(Some("altair"), None)
        .map_err(|e| e.to_string())?;
    let found: Vec<Task> = tasks
        .into_iter()
        .filter(|t| t.id == id || t.id.starts_with(id) || t.id.ends_with(id))
        .filter(|t| visible(app, t, local_chat))
        .collect();
    // そのままの id が来ていれば、ほかの作業の頭や尻に当たってもそれを選ぶ
    if let Some(exact) = found.iter().find(|t| t.id == id) {
        return Ok(exact.clone());
    }
    match found.len() {
        1 => Ok(found.into_iter().next().unwrap_or_default()),
        0 => Err("その作業は見つかりません。work_list で確かめてください".into()),
        _ => Err("いくつもの作業に当たりました。id をもっと長く書いてください".into()),
    }
}

/// 一言を送れる状態（話しかけると、計画の直し・追加の指示・続きのどれかになる。2026-12-04）
const SAYABLE: &[&str] = &[
    "plan",
    "planning",
    "running",
    "approval",
    "review",
    "stuck",
    "failed",
    "interrupted",
];

/// 一言を送る作業を決める。task_id があればそれを、無ければこの会話の作業から 1 つに絞る
/// （いくつもあるときは、どれか聞き返せるように候補を返す。2026-12-04）
pub(super) fn say_target(
    app: &Shared,
    task_id: &str,
    conversation_id: Option<&str>,
    local_chat: bool,
) -> Result<Task, String> {
    let key = task_id.trim();
    if !key.is_empty() {
        return find(app, key, local_chat);
    }
    let Some(cid) = conversation_id else {
        return Err("どの作業に伝えるか教えてください。work_list で確かめられます".into());
    };
    let mut live: Vec<Task> = app
        .store
        .tasks_for_conversation(cid, 20)
        .map_err(|e| e.to_string())?
        .into_iter()
        .filter(|t| visible(app, t, local_chat))
        .filter(|t| SAYABLE.contains(&t.status.as_str()))
        .collect();
    match live.len() {
        0 => Err("この会話で動いている作業はありません。どの作業か教えてください".into()),
        1 => Ok(live.remove(0)),
        _ => {
            let names = live
                .iter()
                .map(|t| format!("「{}」（{}）", t.title, &t.id[..8.min(t.id.len())]))
                .collect::<Vec<_>>()
                .join("、");
            Err(format!(
                "この会話には動いている作業がいくつかあります。どれに伝えますか：{names}"
            ))
        }
    }
}

fn summary(app: &Shared, t: &Task) -> Value {
    let repo = t
        .repo_id
        .as_deref()
        .and_then(|r| app.store.repo(r).ok().flatten())
        .map(|r| r.name)
        .unwrap_or_default();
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
pub async fn run(
    app: &Shared,
    name: &str,
    arguments: &str,
    local_chat: bool,
    conversation_id: Option<&str>,
) -> Option<String> {
    if ![LIST, SAY, ACT, START, REPOS, READ, FIND].contains(&name) {
        return None;
    }
    let args: Value = serde_json::from_str(arguments).unwrap_or(Value::Null);
    let out = match name {
        REPOS => {
            let list: Vec<Value> = roots(app)
                .iter()
                .map(|r| json!({ "name": r.name, "id": r.id, "branch": r.branch }))
                .collect();
            json!({ "repos": list })
        }
        FIND => match root_of(app, args["repo"].as_str().unwrap_or_default()) {
            Ok(root) => {
                let word = args["word"].as_str().unwrap_or_default().to_string();
                let path = root.path.clone();
                let found = tokio::task::spawn_blocking(move || crate::repofs::find(&path, &word))
                    .await
                    .unwrap_or_default();
                tracing::info!(
                    "会話: {} の中を名前で探しました（{} 件）",
                    root.name,
                    found.len()
                );
                json!({ "repo": root.name, "found": found, "more": found.len() >= crate::repofs::FIND_MAX })
            }
            Err(e) => json!({ "error": e }),
        },
        READ => match root_of(app, args["repo"].as_str().unwrap_or_default()) {
            Ok(root) => {
                let rel = args["path"].as_str().unwrap_or_default().to_string();
                let path = root.path.clone();
                let rel2 = rel.clone();
                let r = tokio::task::spawn_blocking(move || -> Result<Value, String> {
                    let real = crate::repofs::resolve(&path, &rel2)?;
                    if real.is_dir() {
                        let (entries, more) = crate::repofs::list_dir(&real)?;
                        Ok(json!({ "dir": rel2, "entries": entries, "more": more }))
                    } else {
                        let (text, cut) = crate::repofs::read_text(&real)?;
                        Ok(json!({ "file": rel2, "text": text, "cut": cut }))
                    }
                })
                .await
                .unwrap_or_else(|_| Err("読めませんでした".into()));
                tracing::info!("会話: {} のファイルを読みました", root.name);
                match r {
                    Ok(mut v) => {
                        v["repo"] = json!(root.name);
                        v
                    }
                    Err(e) => json!({ "error": e }),
                }
            }
            Err(e) => json!({ "error": e }),
        },
        START => match repo_for_work(app, args["repo"].as_str().unwrap_or_default()) {
            Ok(repo) if repo.destination == "local" && !local_chat => {
                json!({ "error": "このリポジトリの送り先は「ローカルだけ」なので、この会話からは作業にできません" })
            }
            Ok(repo) => {
                let req = super::EditRequest {
                    repo_id: repo.id.clone(),
                    title: args["title"]
                        .as_str()
                        .unwrap_or_default()
                        .chars()
                        .take(100)
                        .collect(),
                    goal: args["goal"].as_str().unwrap_or_default().to_string(),
                    limit_yen: None,
                    limit_min: None,
                    start: super::Start::Now,
                    after: None,
                    conversation_id: conversation_id.map(str::to_string),
                    model: None,
                };
                match super::start_edit(app, req).await {
                    Ok(t) => {
                        tracing::info!("会話から作業 {} を始めました", t.id);
                        json!({ "ok": true, "task": summary(app, &t) })
                    }
                    Err(e) => json!({ "error": refused(e) }),
                }
            }
            Err(e) => json!({ "error": e }),
        },
        LIST => {
            let limit = args["limit"].as_u64().unwrap_or(8).clamp(1, 20) as usize;
            match app.store.tasks(Some("altair"), None) {
                Ok(mut list) => {
                    list.sort_by_key(|t| std::cmp::Reverse(t.updated_ms));
                    let shown: Vec<Value> = list
                        .iter()
                        .filter(|t| visible(app, t, local_chat))
                        .take(limit)
                        .map(|t| summary(app, t))
                        .collect();
                    json!({ "tasks": shown })
                }
                Err(e) => json!({ "error": e.to_string() }),
            }
        }
        SAY => {
            let text = args["text"].as_str().unwrap_or_default();
            match say_target(
                app,
                args["task_id"].as_str().unwrap_or_default(),
                conversation_id,
                local_chat,
            ) {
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
            match find(
                app,
                args["task_id"].as_str().unwrap_or_default(),
                local_chat,
            ) {
                Ok(t) => {
                    let r = match action {
                        "approve_plan" => super::answer_plan(app, &t.id, true, None).await,
                        "merge" => super::approve_merge(app, &t.id).await,
                        "stop" => super::stop(app, &t.id).await,
                        _ => Err(WorkError::Refused(
                            "action は approve_plan・merge・stop のどれかです".into(),
                        )),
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
