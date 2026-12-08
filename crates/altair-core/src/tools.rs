//! 会話の道具の一覧（2026-12-04）。どの道具をモデルに見せるか・使ってよいかを 1 か所で決める。
//!
//! - [`catalog`]：道具の定義（名前・外へ出るか・確認が要るか・どの場面で渡すか）
//! - [`specs`]：いまの会話に渡す仕様（外へ出さない会話・ローカルのモデル・能力・設定の「使わない」で絞る）
//! - [`run`]：呼び出しを実行する。確認が要る道具は、持ち主が画面か声で答えるまで待つ
//!
//! 本文・引数は `tool_events` に残さない（名前・所要・結果の大きさ・成否だけ）。

use crate::chat::Event;
use crate::server::Shared;
use serde_json::{Value, json};
use std::time::Duration;
use tokio::sync::mpsc;

/// 確認を待つ長さ（これを過ぎたら実行しない）
pub const CONFIRM_MS: u64 = 120_000;

pub const MEMORY_ADD: &str = "memory_add";
pub const TASKS: &str = "tasks";
pub const SPEND: &str = "spend";
pub const APPS: &str = "apps";
pub const APP_OPEN: &str = "app_open";
/// KsanHub のアプリの最新の版と最後のバックアップを見る・1 つのアプリのバックアップを取る（2026-12-07）
pub const APP_STATUS: &str = "app_status";
pub const APP_BACKUP: &str = "app_backup";
/// バックアップを待つ長さ
const BACKUP_MS: u64 = 15 * 60 * 1000;
pub const REMIND: &str = "remind";
/// 選択肢つきで持ち主に聞く（T1。2026-12-06）
pub const ASK: &str = "ask";
/// その場で書くスクリプト（T5）。声だけでは承認しない
pub const SCRIPT_TOOL: &str = crate::pctools::PC_SCRIPT;
/// 聞いた答えを待つ長さ（返事を止めて待つ。過ぎたら「答えなし」でモデルに返す）
pub const ASK_MS: u64 = 300_000;

/// 道具の定義
pub struct ToolDef {
    pub name: &'static str,
    /// 設定の画面に出す 1 行
    pub summary: &'static str,
    /// 外へ出る（外のモデル・外の検索へ情報が渡る）か
    pub outbound: bool,
    /// 実行前に持ち主の確認を取るか
    pub confirm: bool,
    /// リサーチのときは渡さない
    pub no_research: bool,
    /// ローカルのモデルには渡さない
    pub no_local_model: bool,
    /// Web 検索の鍵が要る
    pub needs_search_key: bool,
    /// OpenAI 互換の仕様
    pub spec: Value,
}

/// 道具の一覧（既存の道具は、それぞれの場所が作った仕様をそのまま使う）
pub fn catalog() -> Vec<ToolDef> {
    let mut out = vec![
        ToolDef {
            name: crate::search::TOOL,
            summary: "Web を検索する（Tavily の鍵が要る）",
            outbound: true,
            confirm: false,
            no_research: false,
            no_local_model: true,
            needs_search_key: true,
            spec: crate::search::tool_spec(),
        },
        ToolDef {
            name: crate::memory::TOOL,
            summary: "持ち主について覚えていることを探す",
            outbound: true,
            confirm: false,
            no_research: true,
            no_local_model: false,
            needs_search_key: false,
            spec: crate::memory::tool_spec(),
        },
        ToolDef {
            name: MEMORY_ADD,
            summary: "持ち主について覚えておくことを足す（確認が要る）",
            outbound: true,
            confirm: true,
            no_research: true,
            no_local_model: false,
            needs_search_key: false,
            spec: memory_add_spec(),
        },
        ToolDef {
            name: TASKS,
            summary: "タスクと作業の一覧を見る",
            outbound: true,
            confirm: false,
            no_research: true,
            no_local_model: false,
            needs_search_key: false,
            spec: tasks_spec(),
        },
        ToolDef {
            name: SPEND,
            summary: "今月の支出と残りの予算を見る",
            outbound: true,
            confirm: false,
            no_research: true,
            no_local_model: false,
            needs_search_key: false,
            spec: spend_spec(),
        },
        ToolDef {
            name: APPS,
            summary: "KsanHub のアプリの一覧を見る",
            outbound: true,
            confirm: false,
            no_research: true,
            no_local_model: false,
            needs_search_key: false,
            spec: apps_spec(),
        },
        ToolDef {
            name: APP_OPEN,
            summary: "KsanHub のアプリを開く（確認が要る）",
            outbound: true,
            confirm: true,
            no_research: true,
            no_local_model: false,
            needs_search_key: false,
            spec: app_open_spec(),
        },
        ToolDef {
            name: APP_STATUS,
            summary: "KsanHub のアプリの最新の版と最後のバックアップを見る",
            outbound: true,
            confirm: false,
            no_research: true,
            no_local_model: false,
            needs_search_key: false,
            spec: app_status_spec(),
        },
        ToolDef {
            name: APP_BACKUP,
            summary: "KsanHub で 1 つのアプリのバックアップを取る（確認が要る）",
            outbound: true,
            confirm: true,
            no_research: true,
            no_local_model: false,
            needs_search_key: false,
            spec: app_backup_spec(),
        },
        ToolDef {
            name: REMIND,
            summary: "指定した分だけ後に知らせる",
            outbound: true,
            confirm: false,
            no_research: true,
            no_local_model: false,
            needs_search_key: false,
            spec: remind_spec(),
        },
        ToolDef {
            name: ASK,
            summary: "選択肢（2〜4 個）をつけて持ち主に聞き、答えを待つ",
            outbound: false,
            confirm: false,
            no_research: true,
            no_local_model: false,
            needs_search_key: false,
            spec: ask_spec(),
        },
    ];
    // PC・ファイル・GitHub・天気・予定の道具（T5）。どれも個人に触れ、結果がモデルに渡るので「外へ出る」
    // PC・ファイル・GitHub・天気・予定の道具（T5）と、ほかのアプリとやりとりする道具（links。2026-12-07）
    for (name, summary, confirm, spec) in crate::pctools::specs().into_iter().chain(crate::links::specs()).chain(crate::browser::specs()) {
        out.push(ToolDef {
            name,
            summary,
            outbound: true,
            confirm,
            no_research: true,
            no_local_model: false,
            needs_search_key: false,
            spec,
        });
    }
    // 数字をグラフのアーティファクトにする（2026-12-07）。外へは何も出さない
    out.push(ToolDef {
        name: crate::links::chart::NAME,
        summary: "数字をグラフにして会話に置く",
        outbound: false,
        confirm: false,
        no_research: true,
        no_local_model: false,
        needs_search_key: false,
        spec: crate::links::chart::spec(),
    });
    // 作業の道具（work::assist）は、まとめて作った仕様から名前で選ぶ
    let assist = crate::work::assist::tool_specs();
    for (name, summary) in [
        (crate::work::assist::LIST, "作業の一覧を見る"),
        (crate::work::assist::SAY, "作業に一言を伝える"),
        (crate::work::assist::ACT, "作業を進める・止める"),
        (crate::work::assist::START, "新しい作業を始める"),
        (crate::work::assist::REPOS, "読めるリポジトリの一覧を見る"),
        (crate::work::assist::READ, "リポジトリのファイルを読む"),
        (crate::work::assist::FIND, "リポジトリの中を名前で探す"),
    ] {
        let spec = assist
            .iter()
            .find(|s| s["function"]["name"] == name)
            .cloned()
            .unwrap_or(Value::Null);
        out.push(ToolDef {
            name,
            summary,
            outbound: false,
            // 作業を始めるのは確認つき（有料のモデルを使うかを出す。2026-12-07）
            confirm: name == crate::work::assist::START,
            no_research: true,
            no_local_model: false,
            needs_search_key: false,
            spec,
        });
    }
    out
}

fn ask_spec() -> Value {
    json!({ "type": "function", "function": {
        "name": ASK,
        "description": "持ち主に選択肢つきで 1 問だけ聞き、答えが来るまで待つ。頼みがあいまいで、決めつけると外れそうなときだけ使う（聞かなくても分かることは聞かない）。答えは画面のボタン・Vega・声で返ってくる。",
        "parameters": { "type": "object", "properties": {
            "question": { "type": "string", "description": "聞くこと（1 文。短く）" },
            "options": { "type": "array", "items": { "type": "string" }, "minItems": 2, "maxItems": 4, "description": "選択肢（2〜4 個。それぞれ 20 文字くらいまで）" }
        }, "required": ["question", "options"] }
    } })
}

/// ask の引数を読む（問い・選択肢 2〜4 個。空・重なり・長すぎるものは断る）
pub fn parse_ask(arguments: &str) -> Result<(String, Vec<String>), String> {
    let v: Value =
        serde_json::from_str(arguments).map_err(|_| "引数が JSON ではありません".to_string())?;
    let question = v["question"]
        .as_str()
        .unwrap_or_default()
        .trim()
        .to_string();
    if question.is_empty() {
        return Err("question が空です".into());
    }
    let mut options: Vec<String> = Vec::new();
    for o in v["options"].as_array().into_iter().flatten() {
        let o = o.as_str().unwrap_or_default().trim();
        if o.is_empty() || options.iter().any(|x| x == o) {
            continue;
        }
        options.push(o.chars().take(40).collect());
    }
    if !(2..=4).contains(&options.len()) {
        return Err("options は 2〜4 個にしてください".into());
    }
    Ok((question.chars().take(200).collect(), options))
}

/// 持ち主に聞いて、答えを待つ（画面・Vega・声）。待つ長さを過ぎたら「答えなし」
async fn ask(app: &Shared, arguments: &str, tx: &mpsc::Sender<Event>) -> String {
    let (question, options) = match parse_ask(arguments) {
        Ok(x) => x,
        Err(e) => return json!({ "error": e }).to_string(),
    };
    let id = crate::new_id();
    let rx = app.ask_choice(&id);
    if tx
        .send(Event::Ask {
            id: id.clone(),
            question,
            options,
        })
        .await
        .is_err()
    {
        app.drop_choice(&id);
        return json!({ "error": "画面に問いを出せませんでした" }).to_string();
    }
    match tokio::time::timeout(Duration::from_millis(ASK_MS), rx).await {
        Ok(Ok(answer)) => json!({ "answer": answer }).to_string(),
        _ => {
            app.drop_choice(&id);
            json!({ "answered": false, "note": "時間内に答えがありませんでした。決めつけずに、分かっている範囲で答えてください" }).to_string()
        }
    }
}

fn memory_add_spec() -> Value {
    json!({ "type": "function", "function": {
        "name": MEMORY_ADD,
        "description": "持ち主について長く覚えておくことを 1 件足す（持ち主の確認が要る）。「覚えて」と頼まれたときや、好み・決めたこと・事実・プロジェクトの事情で長く効くものだけに使う。鍵・パスワード・トークン・他人の個人情報は覚えない。",
        "parameters": { "type": "object", "properties": {
            "text": { "type": "string", "description": "覚えること（1 文。60 文字くらいまで）" }
        }, "required": ["text"] }
    } })
}

fn tasks_spec() -> Value {
    json!({ "type": "function", "function": {
        "name": TASKS,
        "description": "タスクと作業の一覧を新しい順に見る（読み取り専用）。id・題名・担当・状態・期限が分かる。作業の詳しい様子は work_list を使う。",
        "parameters": { "type": "object", "properties": {
            "assignee": { "type": "string", "enum": ["me", "altair"], "description": "担当で絞るときだけ指定する（me＝自分の TODO、altair＝頼んだ作業）" },
            "status": { "type": "string", "description": "状態で絞るときだけ指定する（running・plan・done など）" },
            "limit": { "type": "integer", "description": "何件見るか（1〜20。既定 8）" }
        } }
    } })
}

fn spend_spec() -> Value {
    json!({ "type": "function", "function": {
        "name": SPEND,
        "description": "今月の支出（円）と、残りの予算を見る（読み取り専用）。モデル別・作業別の内訳も分かる。",
        "parameters": { "type": "object", "properties": {} }
    } })
}

fn apps_spec() -> Value {
    json!({ "type": "function", "function": {
        "name": APPS,
        "description": "この PC の KsanHub のアプリの一覧を見る（読み取り専用）。id・名前・説明・入っているかが分かる。開くときは app_open を使う。",
        "parameters": { "type": "object", "properties": {} }
    } })
}

fn app_status_spec() -> Value {
    json!({ "type": "function", "function": {
        "name": APP_STATUS,
        "description": "KsanHub のアプリの最新の版（KsanHub が最後に確かめたもの）と、最後のバックアップの時刻・結果を見る（読み取り専用）。id を省くと全部。",
        "parameters": { "type": "object", "properties": {
            "id": { "type": "string", "description": "apps の一覧の id（省くと全部）" }
        } }
    } })
}

fn app_backup_spec() -> Value {
    json!({ "type": "function", "function": {
        "name": APP_BACKUP,
        "description": "KsanHub で 1 つのアプリのバックアップを取る（持ち主の確認が要る。全部を一度には取らない）。id は apps の一覧の id。終わるまで数分かかることがある。入れる・更新するは app_install を使う。アンインストール・AWS への配置は道具ではできないので、KsanHub を app_open で開いて持ち主に頼む。",
        "parameters": { "type": "object", "properties": {
            "id": { "type": "string", "description": "apps の一覧の id" }
        }, "required": ["id"] }
    } })
}

fn app_open_spec() -> Value {
    json!({ "type": "function", "function": {
        "name": APP_OPEN,
        "description": "KsanHub のアプリを開く（持ち主の確認が要る）。id は apps の一覧にあったものだけを使う。Altair 自身は開かない。",
        "parameters": { "type": "object", "properties": {
            "id": { "type": "string", "description": "apps の一覧の id" }
        }, "required": ["id"] }
    } })
}

fn remind_spec() -> Value {
    json!({ "type": "function", "function": {
        "name": REMIND,
        "description": "指定した分だけ後に、画面と声で知らせる。タイマーや「あとで教えて」に使う。",
        "parameters": { "type": "object", "properties": {
            "minutes": { "type": "integer", "description": "何分後か（1〜1440）" },
            "text": { "type": "string", "description": "知らせる文（短く）" }
        }, "required": ["minutes", "text"] }
    } })
}

/// いまの会話に渡す仕様。外へ出さない会話・ローカルのモデル・能力・設定の「使わない」で絞り、
/// `kits` があれば基本とそのキットの道具だけにして、ほかのキットを足す `use_kit` を添える（toolkit.rs。2026-12-07）
pub fn specs(
    app: &Shared,
    conversation_id: &str,
    research: bool,
    model: &str,
    search_key: bool,
    kits: Option<&[&str]>,
) -> Vec<Value> {
    let all = allowed(app, conversation_id, research, model, search_key);
    let Some(kits) = kits else {
        return all.into_iter().map(|(_, s)| s).collect();
    };
    let keep = |n: &str| {
        let k = crate::toolkit::kit_of(n);
        k == crate::toolkit::CORE || kits.contains(&k)
    };
    let mut missing: Vec<&str> = Vec::new();
    for (n, _) in &all {
        let k = crate::toolkit::kit_of(n);
        if !keep(n) && !missing.contains(&k) {
            missing.push(k);
        }
    }
    let mut out: Vec<Value> = all.into_iter().filter(|(n, _)| keep(n)).map(|(_, s)| s).collect();
    if !missing.is_empty() && !out.is_empty() {
        out.push(crate::toolkit::use_kit_spec(&missing));
    }
    out
}

/// 1 つのキットの道具だけの仕様（use_kit で足すとき）
pub fn kit_specs(app: &Shared, conversation_id: &str, model: &str, search_key: bool, kit: &str) -> Vec<Value> {
    allowed(app, conversation_id, false, model, search_key)
        .into_iter()
        .filter(|(n, _)| crate::toolkit::kit_of(n) == kit)
        .map(|(_, s)| s)
        .collect()
}

/// 決まりで使ってよい道具（名前, 仕様）
fn allowed(
    app: &Shared,
    conversation_id: &str,
    research: bool,
    model: &str,
    search_key: bool,
) -> Vec<(&'static str, Value)> {
    let settings = app.settings();
    let local_chat = crate::memory::local_only(app, conversation_id);
    let local_model = model.starts_with("local/");
    // 入力を学習に使うモデルには、個人に触れる道具を渡さない（T2）
    let trains = crate::ai::trains(app, model);
    let model_tools = crate::ai::judge_in(
        &crate::ai::models(app),
        model,
        &crate::ai::capability::Needs {
            tools: true,
            ..Default::default()
        },
    )
    .is_empty();
    if !model_tools && !research {
        return Vec::new();
    }
    catalog()
        .into_iter()
        .filter(|d| {
            !settings.tools.disabled.iter().any(|n| n == d.name)
                && !(research && d.no_research)
                && !(local_model && d.no_local_model)
                && !(local_chat && d.outbound && !local_model)
                && !(d.needs_search_key && !search_key)
                && !(trains && !crate::ai::OPEN_TOOLS.contains(&d.name))
        })
        .filter(|d| !d.spec.is_null())
        .map(|d| (d.name, d.spec))
        .collect()
}

/// 道具を動かす。知らない名前なら None。確認が要る道具は、持ち主の答えを待つ
pub async fn run(
    app: &Shared,
    name: &str,
    arguments: &str,
    local_chat: bool,
    conversation_id: &str,
    tx: &mpsc::Sender<Event>,
) -> Option<String> {
    let def = catalog().into_iter().find(|d| d.name == name)?;
    // スクリプトは、決まりで止めているものを確認の前に断る（断るものを持ち主に聞かない）
    if name == crate::pctools::PC_SCRIPT {
        let v: Value = serde_json::from_str(arguments).unwrap_or(Value::Null);
        if let Some(why) = crate::pctools::script_denied(v["script"].as_str().unwrap_or_default()) {
            return Some(json!({ "error": why }).to_string());
        }
    }
    // ブラウザの操作は持ち主の設定で確認する（2026-12-08）
    let must_confirm = def.confirm || (name == crate::browser::ACT && crate::browser::write_mode(app) == "confirm");
    if must_confirm && !confirm(app, name, arguments, tx).await {
        return Some(
            json!({ "cancelled": true, "note": "持ち主が確認しませんでした" }).to_string(),
        );
    }
    let started = crate::now_ms();
    let result = if name == ASK {
        ask(app, arguments, tx).await
    } else {
        execute(app, name, arguments, local_chat, conversation_id).await
    };
    let elapsed = (crate::now_ms() - started).max(0);
    let ok = !result.trim_start().starts_with("{\"error\"");
    let _ = app
        .store
        .record_tool_event(conversation_id, name, started, elapsed, result.len(), ok);
    Some(result)
}

/// 確認を取る。画面へ送り、持ち主が「はい」と答えたら true
async fn confirm(app: &Shared, name: &str, arguments: &str, tx: &mpsc::Sender<Event>) -> bool {
    let summary = if name == crate::work::assist::START {
        crate::work::assist::start_summary(app, arguments)
    } else {
        confirm_summary(name, arguments)
    };
    let id = crate::new_id();
    let rx = app.ask_confirm(&id);
    if tx
        .send(Event::Confirm {
            id: id.clone(),
            tool: name.to_string(),
            summary,
        })
        .await
        .is_err()
    {
        app.drop_confirm(&id);
        return false;
    }
    match tokio::time::timeout(Duration::from_millis(CONFIRM_MS), rx).await {
        Ok(Ok(yes)) => yes,
        _ => {
            app.drop_confirm(&id);
            false
        }
    }
}

fn confirm_summary(name: &str, arguments: &str) -> String {
    let v: Value = serde_json::from_str(arguments).unwrap_or(Value::Null);
    match name {
        MEMORY_ADD => format!(
            "覚える：{}",
            v["text"]
                .as_str()
                .unwrap_or_default()
                .chars()
                .take(80)
                .collect::<String>()
        ),
        APP_OPEN => format!("アプリを開く：{}", v["id"].as_str().unwrap_or_default()),
        APP_BACKUP => format!("KsanHub でバックアップを取る：{}", v["id"].as_str().unwrap_or_default()),
        _ => crate::pctools::confirm_summary(name, &v)
            .or_else(|| crate::links::confirm_summary(name, &v))
            .unwrap_or_else(|| format!("{name} を実行します")),
    }
}

async fn execute(
    app: &Shared,
    name: &str,
    arguments: &str,
    local_chat: bool,
    conversation_id: &str,
) -> String {
    let v: Value = serde_json::from_str(arguments).unwrap_or(Value::Null);
    match name {
        MEMORY_ADD => {
            let text = v["text"].as_str().unwrap_or_default().trim();
            if text.is_empty() {
                return json!({ "error": "覚えることを入れてください" }).to_string();
            }
            match crate::memory::remember_now(app, conversation_id, text) {
                Ok((said, _)) => json!({ "saved": true, "said": said }).to_string(),
                Err(e) => json!({ "error": e.to_string() }).to_string(),
            }
        }
        TASKS => {
            let assignee = v["assignee"]
                .as_str()
                .map(str::trim)
                .filter(|s| *s == "me" || *s == "altair");
            let status = v["status"]
                .as_str()
                .map(str::trim)
                .filter(|s| !s.is_empty());
            let limit = v["limit"].as_u64().unwrap_or(8).clamp(1, 20) as usize;
            let list = app.store.tasks(assignee, status).unwrap_or_default();
            let out: Vec<Value> = list
                .into_iter()
                .take(limit)
                .map(|t| {
                    json!({
                        "id": t.id,
                        "title": t.title,
                        "assignee": t.assignee,
                        "status": t.status,
                        "dueMs": t.due_ms,
                    })
                })
                .collect();
            json!({ "tasks": out }).to_string()
        }
        SPEND => {
            let (year, month) = crate::clock::month_jst(crate::now_ms());
            match crate::server::spend::spend_report(app, year, month) {
                Ok(report) => report.to_string(),
                Err(e) => json!({ "error": e.to_string() }).to_string(),
            }
        }
        APPS => {
            let Some(home) = app.home() else {
                return json!({ "error": "ホームのフォルダーが分かりません" }).to_string();
            };
            let vars = env_vars();
            let (apps, reason) = crate::ksanhub::list(&home, &vars);
            json!({ "apps": apps, "reason": reason }).to_string()
        }
        APP_STATUS => {
            let Some(home) = app.home() else {
                return json!({ "error": "ホームのフォルダーが分かりません" }).to_string();
            };
            let id = v["id"].as_str().unwrap_or_default().trim();
            crate::ksanhub::status(&crate::home::ksan_home(&home), id).to_string()
        }
        crate::links::chart::NAME => match crate::links::chart::build(&v) {
            Ok((title, html)) => match app.store.save_artifact(conversation_id, &title, "html", &html, true) {
                Ok((a, ver)) => json!({ "artifact": crate::artifact::marker(&a.id, ver), "note": "この印を返事の文にそのまま 1 行で書くと、グラフが出ます" }).to_string(),
                Err(e) => json!({ "error": e.to_string() }).to_string(),
            },
            Err(e) => json!({ "error": e }).to_string(),
        },
        APP_BACKUP => {
            let id = v["id"].as_str().unwrap_or_default().trim().to_string();
            if id.is_empty() || !id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_') {
                return json!({ "error": "バックアップするアプリの id を入れてください" }).to_string();
            }
            let Some(home) = app.home() else {
                return json!({ "error": "ホームのフォルダーが分かりません" }).to_string();
            };
            let Some(exe) = crate::ksanhub::hub_exe(&home, &env_vars()) else {
                return json!({ "error": "KsanHub が入っていません" }).to_string();
            };
            let mut cmd = tokio::process::Command::new(exe);
            cmd.args(["--backup", "--only", &id]).kill_on_drop(true);
            #[cfg(windows)]
            cmd.creation_flags(0x0800_0000);
            tracing::info!("会話から KsanHub でバックアップを取ります: {id}");
            match tokio::time::timeout(Duration::from_millis(BACKUP_MS), cmd.output()).await {
                Ok(Ok(out)) => {
                    let after = crate::ksanhub::status(&crate::home::ksan_home(&home), &id);
                    let msg: String = String::from_utf8_lossy(&out.stderr).chars().take(300).collect();
                    json!({ "ok": out.status.success(), "exitCode": out.status.code(), "message": msg, "status": after }).to_string()
                }
                Ok(Err(e)) => json!({ "error": format!("KsanHub を動かせません: {e}") }).to_string(),
                Err(_) => json!({ "error": "15 分たっても終わりませんでした" }).to_string(),
            }
        }
        APP_OPEN => {
            let id = v["id"].as_str().unwrap_or_default().trim();
            if id.is_empty() {
                return json!({ "error": "開くアプリの id を入れてください" }).to_string();
            }
            if id == "altair" {
                return json!({ "error": "Altair 自身は Altair からは開けません" }).to_string();
            }
            let Some(home) = app.home() else {
                return json!({ "error": "ホームのフォルダーが分かりません" }).to_string();
            };
            let vars = env_vars();
            let Some(target) = crate::ksanhub::launch_target(&home, &vars, id) else {
                return json!({ "error": "そのアプリは見つからないか、入っていません" })
                    .to_string();
            };
            match crate::ksanhub::open_target(&target) {
                Ok(()) => json!({ "opened": id }).to_string(),
                Err(e) => json!({ "error": format!("アプリを開けませんでした: {e}") }).to_string(),
            }
        }
        REMIND => {
            let minutes = v["minutes"].as_i64().unwrap_or(0).clamp(1, 1_440);
            let text = v["text"].as_str().unwrap_or_default().trim().to_string();
            if text.is_empty() {
                return json!({ "error": "知らせる文を入れてください" }).to_string();
            }
            let app2 = app.clone();
            tokio::spawn(async move {
                tokio::time::sleep(Duration::from_secs(minutes as u64 * 60)).await;
                let n = crate::notify::Notice::new(
                    "reminder",
                    "リマインダー",
                    text,
                    format!("reminder:{}", crate::new_id()),
                );
                crate::notify::send(&app2, n, crate::now_ms()).await;
            });
            json!({ "scheduled": true, "minutes": minutes }).to_string()
        }
        _ if crate::links::specs().iter().any(|(n, ..)| *n == name) => {
            crate::links::run(app, name, &v)
                .await
                .unwrap_or(Value::Null)
                .to_string()
        }
        _ if name == crate::browser::READ || name == crate::browser::ACT => {
            crate::browser::run(app, name, &v)
                .await
                .unwrap_or(Value::Null)
                .to_string()
        }
        _ if crate::pctools::specs().iter().any(|(n, ..)| *n == name) => {
            crate::pctools::run(app, name, &v)
                .await
                .unwrap_or(Value::Null)
                .to_string()
        }
        _ => {
            match crate::work::assist::run(app, name, arguments, local_chat, Some(conversation_id))
                .await
            {
                Some(r) => r,
                None => json!({ "error": "その道具はありません" }).to_string(),
            }
        }
    }
}

/// 本物の環境変数（KsanHub の `%名前%` の展開に渡す）
fn env_vars() -> std::collections::BTreeMap<String, String> {
    std::env::vars_os()
        .filter_map(|(k, v)| Some((k.into_string().ok()?, v.into_string().ok()?)))
        .collect()
}
