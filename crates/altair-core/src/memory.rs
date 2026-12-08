//! 覚えている（仕様書 9 章。M4-1）。
//! - 書く：会話が 5 分止まったら、安いモデルで覚える候補を作る（MEM-01）。「覚えて」「忘れて」はすぐ覚える・消す（MEM-02）
//! - 使う：頼みごとのたびに、固定した記憶と、全文検索で関係しそうな記憶を最大 8 件、指示に添える（MEM-03）
//! - 覚えない：鍵・パスワード・トークンらしい文字列と、送り先が「ローカルだけ」のリポジトリの会話（MEM-05）

use crate::db::{Memory, NewMemory};
use crate::server::AppState;
use serde_json::{Value, json};
use std::time::Duration;

/// 会話が止まってから候補を作るまで
pub const IDLE_MS: i64 = 5 * 60_000;
/// 指示に添える、検索で見つけた記憶の数
pub const RELATED_MAX: i64 = 8;
/// 会話のモデルが道具で探したときに返す記憶の数（MEM-03）
pub const TOOL_MAX: i64 = 10;
/// 1 件の長さ
pub const TEXT_MAX: usize = 200;
/// 1 回の候補作りで覚える数
const CANDIDATES_MAX: usize = 3;

pub const KINDS: [&str; 4] = ["preference", "decision", "fact", "project"];

/// 会話のモデルに見せる、記憶を探す道具の名前
pub const TOOL: &str = "memory_search";

/// 鍵・パスワード・トークンらしい文字列を含むか（形で見分ける）
pub fn is_secret(text: &str) -> bool {
    let lower = text.to_lowercase();
    // 「パスワードは〜」「token: 〜」のように値を書いているもの
    for w in [
        "パスワード",
        "password",
        "passwd",
        "暗証番号",
        "api key",
        "apikey",
        "api_key",
        "secret",
        "トークン",
        "token",
        "合言葉",
    ] {
        if let Some(i) = lower.find(w) {
            let rest = &lower[i + w.len()..];
            let rest = rest.trim_start_matches([' ', '：', ':', '=', 'は', '「', '"', '\'']);
            if rest.chars().take_while(|c| c.is_ascii_graphic()).count() >= 6 {
                return true;
            }
        }
    }
    text.split(|c: char| c.is_whitespace() || "「」『』（）()、。,\"'`".contains(c))
        .any(|w| {
            let w = w.trim_matches(|c: char| !c.is_ascii_alphanumeric() && !"-_+/=.".contains(c));
            // よく知られた形
            let known = [
                "sk-",
                "sk_",
                "ghp_",
                "gho_",
                "github_pat_",
                "xox",
                "AKIA",
                "AIza",
                "eyJ",
                "glpat-",
                "-----BEGIN",
            ]
            .iter()
            .any(|p| w.starts_with(p) && w.len() >= 16);
            // 長くて英字と数字が混ざった文字列（ハッシュ・鍵らしいもの）
            let long = w.len() >= 24
                && w.chars()
                    .all(|c| c.is_ascii_alphanumeric() || "-_+/=".contains(c))
                && w.chars().any(|c| c.is_ascii_digit())
                && w.chars().any(|c| c.is_ascii_alphabetic());
            known || long
        })
}

/// 「覚えて」「忘れて」
#[derive(Debug, Clone, PartialEq)]
pub enum Command {
    Remember(String),
    Forget(String),
}

/// 持ち主のひとことが「〜を覚えて」「〜を忘れて」なら、その中身を取り出す
pub fn command_of(text: &str) -> Option<Command> {
    let t = text
        .trim()
        .trim_end_matches(['。', '！', '!', '．', '.', ' ', '　']);
    for (verbs, make) in [
        (
            &[
                "を覚えておいて",
                "って覚えておいて",
                "と覚えておいて",
                "を覚えて",
                "って覚えて",
                "と覚えて",
                "覚えておいて",
                "覚えて",
            ][..],
            Command::Remember as fn(String) -> Command,
        ),
        (
            &[
                "を忘れて",
                "って忘れて",
                "のことは忘れて",
                "は忘れて",
                "忘れて",
            ][..],
            Command::Forget as fn(String) -> Command,
        ),
    ] {
        for v in verbs {
            for tail in ["", "ください", "くれる？", "くれる", "ね", "おいてね"] {
                let suffix = format!("{v}{tail}");
                if let Some(body) = t.strip_suffix(&suffix) {
                    let body = body.trim().trim_end_matches(['、', ',', ' ']).trim();
                    return Some(make(body.to_string()));
                }
            }
        }
        // 「覚えて：〜」「忘れて、〜」
        for v in verbs.iter().filter(|v| v.starts_with(['覚', '忘'])) {
            // 区切り（：・、）があるときだけ（「覚えていますか」を覚える頼みにしない）
            if let Some(body) = t
                .strip_prefix(v)
                .filter(|b| b.starts_with(['：', ':', '、', ',']))
            {
                let body = body
                    .trim_start_matches(['：', ':', '、', ',', ' ', '　'])
                    .trim();
                if !body.is_empty() {
                    return Some(make(body.to_string()));
                }
            }
        }
    }
    None
}

/// 中身から種類を見当で決める（「覚えて」で直接覚えるとき）
pub fn guess_kind(text: &str) -> &'static str {
    if [
        "好き",
        "嫌い",
        "苦手",
        "がいい",
        "ほうがいい",
        "してほしい",
        "しないで",
        "にして",
    ]
    .iter()
    .any(|w| text.contains(w))
    {
        "preference"
    } else if [
        "決めた",
        "ことにする",
        "ことにした",
        "にする",
        "使わない",
        "使う",
    ]
    .iter()
    .any(|w| text.contains(w))
    {
        "decision"
    } else if [
        "リポジトリ",
        "プロジェクト",
        "アプリ",
        "サーバー",
        "Release",
        "配置",
    ]
    .iter()
    .any(|w| text.contains(w))
    {
        "project"
    } else {
        "fact"
    }
}

/// 覚える文として整える（前後の空白・括弧を取り、長さを切る）
pub fn tidy(text: &str) -> String {
    let t = text.trim().trim_matches(['「', '」', '"', '\'']).trim();
    t.chars().take(TEXT_MAX).collect()
}

/// 全文検索（trigram）の式：言葉の 3 文字ずつを OR でつなぐ（短すぎる・記号だけなら None）
pub fn fts_query(text: &str) -> Option<String> {
    let chars: Vec<char> = text
        .chars()
        .filter(|c| !c.is_whitespace() && !"、。，．,.!?！？「」『』（）()\"'`*:：;；".contains(*c))
        .collect();
    if chars.len() < 3 {
        return None;
    }
    let mut seen = std::collections::BTreeSet::new();
    for w in chars.windows(3) {
        let s: String = w.iter().collect();
        // ひらがなだけの 3 文字（「ている」「します」など）はどこにでもあるので使わない
        if s.chars().all(|c| ('\u{3041}'..='\u{309F}').contains(&c)) {
            continue;
        }
        seen.insert(s);
        if seen.len() >= 60 {
            break;
        }
    }
    (!seen.is_empty()).then(|| {
        seen.into_iter()
            .map(|s| format!("\"{}\"", s.replace('"', "")))
            .collect::<Vec<_>>()
            .join(" OR ")
    })
}

/// 頼みごとに添える記憶：固定したものと、関係しそうなもの（重ねない）
pub fn related(app: &AppState, ask: &str) -> Vec<Memory> {
    let mut out = app.store.pinned_memories().unwrap_or_default();
    let pinned = out.len();
    let mut found = Vec::new();
    if let Some(q) = fts_query(ask) {
        found.extend(
            app.store
                .search_memories(&q, RELATED_MAX)
                .unwrap_or_default(),
        );
    }
    // 「紅茶」「東京」のような 2 文字の言葉は trigram で当たらないので、文字の一部で探す
    for w in short_words(ask) {
        found.extend(
            app.store
                .find_memories_like(&w, RELATED_MAX)
                .unwrap_or_default(),
        );
    }
    for m in found {
        if out.len() - pinned >= RELATED_MAX as usize {
            break;
        }
        if !out.iter().any(|o| o.id == m.id) {
            out.push(m);
        }
    }
    out
}

/// 作業（コーディングのエージェント）に添える記憶（2026-12-02）。会話と同じ選び方だと、「アプリ」のような
/// ありふれた言葉で、別のアプリの話（健康アプリの試作など）まで外のモデルに送っていた。作業には、
/// 固定したもの・リポジトリの名前が出てくるもの・持ち主の決めたことと好み（全文検索で当たったもの）だけを添える
pub fn related_to_work(app: &AppState, repo_name: &str, ask: &str) -> Vec<Memory> {
    let mut out = app.store.pinned_memories().unwrap_or_default();
    let pinned = out.len();
    let mut found = Vec::new();
    if repo_name.chars().count() >= 2 {
        found.extend(
            app.store
                .find_memories_like(repo_name, RELATED_MAX)
                .unwrap_or_default(),
        );
    }
    if let Some(q) = fts_query(ask) {
        found.extend(
            app.store
                .search_memories(&q, RELATED_MAX)
                .unwrap_or_default()
                .into_iter()
                .filter(|m| matches!(m.kind.as_str(), "decision" | "preference")),
        );
    }
    for m in found {
        if out.len() - pinned >= RELATED_MAX as usize {
            break;
        }
        if !out.iter().any(|o| o.id == m.id) {
            out.push(m);
        }
    }
    out
}

/// ひらがなと記号で区切った、ちょうど 2 文字の言葉（漢字・カタカナ・英数字。10 個まで）
pub fn short_words(text: &str) -> Vec<String> {
    let mut words = Vec::new();
    for run in text.split(|c: char| {
        c.is_whitespace()
            || ('\u{3041}'..='\u{309F}').contains(&c)
            || (c.is_ascii_punctuation())
            || "、。，．！？「」『』（）・：；〜".contains(c)
    }) {
        if run.chars().count() == 2 && !words.iter().any(|w: &String| w == run) {
            words.push(run.to_string());
        }
        if words.len() >= 10 {
            break;
        }
    }
    words
}

/// 指示に足す文
pub fn system_block(list: &[Memory]) -> Option<String> {
    if list.is_empty() {
        return None;
    }
    let mut s = String::from(
        "- 持ち主について覚えていること（必要なときだけ使い、関係なければ触れません）：\n",
    );
    for m in list {
        s.push_str(&format!("  - {}\n", m.text));
    }
    Some(s.trim_end().to_string())
}

/// 会話のリポジトリが外へ出さない設定（「ローカルだけ」「記録を残さない経路だけ」）なら、外部のモデルで候補を作らない・記憶を添えない
/// （2026-12-04 の見直しで「記録を残さない経路だけ」も入れた）
pub fn local_only(app: &AppState, conversation_id: &str) -> bool {
    app.store
        .conversation(conversation_id)
        .ok()
        .flatten()
        .and_then(|c| c.repo_id)
        .and_then(|r| app.store.repo(&r).ok().flatten())
        .is_some_and(|r| r.destination != "open")
}

/// モデルに見せる道具の説明（OpenAI 互換の tools）
pub fn tool_spec() -> Value {
    json!({
        "type": "function",
        "function": {
            "name": TOOL,
            "description": "持ち主について覚えていることを、言葉で探す（読み取り専用）。指示に添えられた記憶で足りないときや、「覚えていない」と言う前に使う。",
            "parameters": {
                "type": "object",
                "properties": {
                    "query": { "type": "string", "description": "探す言葉（日本語でよい。好み・決めたこと・アプリ名・人名など）" },
                    "kind": { "type": "string", "enum": KINDS, "description": "種類を絞るときだけ指定する" }
                },
                "required": ["query"]
            }
        }
    })
}

/// 言葉で記憶を探す（3 文字以上は全文検索、2 文字の言葉は文字の一部で探す）
pub fn find(app: &AppState, query: &str, kind: Option<&str>, limit: i64) -> Vec<Memory> {
    let kind = kind.filter(|k| KINDS.contains(k));
    let mut out: Vec<Memory> = Vec::new();
    let mut seen = std::collections::BTreeSet::new();
    if let Some(q) = fts_query(query) {
        for m in app.store.search_memories(&q, limit * 2).unwrap_or_default() {
            take(&mut out, &mut seen, m, kind, limit);
        }
    }
    for w in short_words(query) {
        for m in app
            .store
            .find_memories_like(&w, limit * 2)
            .unwrap_or_default()
        {
            take(&mut out, &mut seen, m, kind, limit);
        }
    }
    // 3 文字に満たない言葉だけのとき（漢字 2 文字など）も探す
    if out.is_empty() {
        let q = query.trim();
        if !q.is_empty() {
            for m in app.store.find_memories_like(q, limit).unwrap_or_default() {
                take(&mut out, &mut seen, m, kind, limit);
            }
        }
    }
    out
}

fn take(
    out: &mut Vec<Memory>,
    seen: &mut std::collections::BTreeSet<i64>,
    m: Memory,
    kind: Option<&str>,
    limit: i64,
) {
    if out.len() as i64 >= limit || kind.is_some_and(|k| m.kind != k) || is_secret(&m.text) {
        return;
    }
    if seen.insert(m.id) {
        out.push(m);
    }
}

/// 道具の呼び出し（引数の JSON）を実行し、モデルへ返す文と、使った記憶を返す（MEM-03）
pub fn tool_run(app: &AppState, arguments: &str) -> (String, Vec<Memory>) {
    let v: Value = serde_json::from_str(arguments).unwrap_or(Value::Null);
    let query = v["query"].as_str().unwrap_or_default().trim();
    let kind = v["kind"].as_str().map(str::trim).filter(|k| !k.is_empty());
    if query.is_empty() {
        return (
            json!({ "error": "探す言葉を入れてください" }).to_string(),
            Vec::new(),
        );
    }
    let found = find(app, query, kind, TOOL_MAX);
    if found.is_empty() {
        return (
            json!({ "memories": [], "note": "その言葉に当たる記憶はありません" }).to_string(),
            Vec::new(),
        );
    }
    let list: Vec<Value> = found
        .iter()
        .map(|m| {
            json!({
                "id": m.id,
                "kind": m.kind,
                "text": m.text,
                "date": crate::clock::ymd(m.created_ms, crate::clock::JST_MS),
            })
        })
        .collect();
    (json!({ "memories": list }).to_string(), found)
}

/// 「覚えて」：覚えて、返事の文を返す（返事の id は呼ぶ側が付ける）
pub fn remember_now(
    app: &AppState,
    conversation_id: &str,
    body: &str,
) -> Result<(String, Option<Memory>), crate::Error> {
    let text = tidy(body);
    if text.is_empty() {
        return Ok((
            "何を覚えればよいですか？「〜を覚えて」と言ってください。".into(),
            None,
        ));
    }
    if is_secret(&text) {
        return Ok(("鍵やパスワードらしいものは覚えません。".into(), None));
    }
    if let Some(same) = app.store.memories()?.into_iter().find(|m| m.text == text) {
        return Ok((format!("もう覚えています：「{}」", same.text), None));
    }
    let m = app.store.add_memory(NewMemory {
        kind: guess_kind(&text),
        text: &text,
        source: "manual",
        conversation_id: Some(conversation_id),
        message_id: None,
    })?;
    Ok((format!("覚えました：「{}」", m.text), Some(m)))
}

/// 「忘れて」：いちばん当たる記憶を消して、返事の文を返す
pub fn forget_now(app: &AppState, body: &str) -> Result<String, crate::Error> {
    let body = tidy(body);
    // 「もう忘れて」「それ忘れて」のように、ひらがなだけの短い言葉では違う記憶を消しかねないので聞き返す
    let hiragana_only = body
        .chars()
        .all(|c| ('\u{3041}'..='\u{309F}').contains(&c) || c.is_whitespace());
    if body.is_empty() || (hiragana_only && body.chars().count() < 6) {
        return Ok(
            "何を忘れればよいですか？「〜を忘れて」と、中身の言葉を入れて言ってください。".into(),
        );
    }
    let hit = match fts_query(&body) {
        Some(q) => app.store.search_memories(&q, 1)?.into_iter().next(),
        None => app.store.find_memories_like(&body, 1)?.into_iter().next(),
    };
    match hit {
        Some(m) => {
            app.store.delete_memory(m.id)?;
            Ok(format!("忘れました：「{}」", m.text))
        }
        None => Ok(format!("「{body}」に当たる記憶は見つかりませんでした。")),
    }
}

const EXTRACT_SYSTEM: &str = "あなたは会話から、持ち主について長く覚えておく価値のあることを選ぶ係です。\n\
次の 4 種類だけを、1 件 1 文（60 文字まで）の日本語で書き出します：\n\
- preference：好み（例：返事は短いほうがいい）\n\
- decision：決めたこと（例：Basho のデータは東京に置く）\n\
- fact：持ち主についての事実（例：平日は SES の現場で働いている）\n\
- project：プロジェクトの事情（例：Altair は Iori と同じ構成にする）\n\
覚えてよいのは、1 か月後も変わらず役に立つことだけです。迷ったら書きません。\n\
書かないもの：\n\
- その日かぎりの記録や出来事（例：今日の体重は 85kg、記録を保存した、天気を聞いた）\n\
- 作業の進み具合や済んだこと（例：〇〇を取り込み済み、〇〇を設定する、〇〇を直した）\n\
- その場かぎりの頼みや質問、Altair がしたこと・言ったこと\n\
- 天気やニュースなど一般の情報、鍵・パスワード・URL・トークン、ほかの人の個人情報\n\
- すでに覚えていることと同じ意味のもの（言い換えも書かない）\n\
答えは JSON だけにします：{\"memories\":[{\"kind\":\"preference\",\"text\":\"…\"}]}。なければ {\"memories\":[]}。多くても 3 件です。";

/// 言い換えただけの同じ記憶か（空白・記号を除いた文字の 2 つ組が 6 割以上重なる）。2026-12-08
pub fn similar(a: &str, b: &str) -> bool {
    fn grams(s: &str) -> std::collections::HashSet<(char, char)> {
        let c: Vec<char> = s
            .chars()
            .filter(|c| c.is_alphanumeric())
            .flat_map(char::to_lowercase)
            .collect();
        c.windows(2).map(|w| (w[0], w[1])).collect()
    }
    let (x, y) = (grams(a), grams(b));
    if x.is_empty() || y.is_empty() {
        return a == b;
    }
    let both = x.intersection(&y).count() as f64;
    // 短いほうに対しての重なり（短い言い換えが長いほうに含まれるときも同じとみる）
    both / x.len().min(y.len()) as f64 >= 0.6
}

/// モデルの答えから候補を取り出す（種類が違う・空・長すぎるものは捨てる）
pub fn parse_candidates(answer: &str) -> Vec<(String, String)> {
    let start = answer.find('{');
    let end = answer.rfind('}');
    let Some((s, e)) = start.zip(end).filter(|(s, e)| s < e) else {
        return Vec::new();
    };
    let Ok(v) = serde_json::from_str::<Value>(&answer[s..=e]) else {
        return Vec::new();
    };
    v["memories"]
        .as_array()
        .map(|list| {
            list.iter()
                .filter_map(|m| {
                    let kind = m["kind"].as_str()?.trim();
                    let text = tidy(m["text"].as_str()?);
                    (KINDS.contains(&kind) && !text.is_empty() && text.chars().count() <= 80)
                        .then(|| (kind.to_string(), text))
                })
                .take(CANDIDATES_MAX)
                .collect()
        })
        .unwrap_or_default()
}

/// 見張り（30 秒ごと）：止まった会話から覚える候補を作る。1 回に 1 つだけ
pub async fn tick(app: &AppState, now: i64) {
    if app
        .memory_tick_busy
        .swap(true, std::sync::atomic::Ordering::AcqRel)
    {
        return;
    }
    let list = app
        .store
        .conversations_to_remember(now, IDLE_MS, 1)
        .unwrap_or_default();
    for id in list {
        // 先に印を付ける（失敗しても同じ会話で何度も呼ばない）
        let _ = app.store.set_conversation_remembered(&id, now);
        if local_only(app, &id) {
            continue;
        }
        match extract(app, &id).await {
            Ok(n) if n > 0 => tracing::info!("記憶: 会話から {n} 件覚えました"),
            Ok(_) => {}
            Err(e) => tracing::warn!("記憶: 候補を作れませんでした: {e}"),
        }
    }
    app.memory_tick_busy
        .store(false, std::sync::atomic::Ordering::Release);
}

/// 会話から候補を作って覚える。覚えた数を返す
pub async fn extract(app: &AppState, conversation_id: &str) -> Result<usize, String> {
    let Some(link) = app.chat_link() else {
        return Err("モデルへの中継が動いていません".into());
    };
    let history = app
        .store
        .messages(conversation_id)
        .map_err(|e| e.to_string())?;
    // 持ち主のひとことと Altair の返事（作業の知らせ・失敗は除く）。長すぎないよう後ろの 20 件
    let lines: Vec<String> = history
        .iter()
        .filter(|m| m.status == "ok")
        .map(|m| {
            format!(
                "{}：{}",
                if m.role == "user" {
                    "持ち主"
                } else {
                    "Altair"
                },
                m.text.chars().take(600).collect::<String>()
            )
        })
        .collect();
    if lines.is_empty() {
        return Ok(0);
    }
    let tail = lines[lines.len().saturating_sub(20)..].join("\n");
    let known: Vec<String> = app
        .store
        .memories()
        .unwrap_or_default()
        .into_iter()
        .take(60)
        .map(|m| format!("- {}", m.text))
        .collect();
    let user = format!(
        "# すでに覚えていること\n{}\n\n# 会話\n{tail}",
        if known.is_empty() {
            "（なし）".to_string()
        } else {
            known.join("\n")
        }
    );
    // ローカルのモデルで話した会話は、記憶の候補もローカルのモデルで作る（外へ出さない）
    let side = crate::ai::side_model(app, conversation_id, true);
    // 外へ出さない会話で使えるローカルのモデルがなければ、候補は作らない（外のモデルには送らない）
    let Some((provider, model)) = side.split_once('/') else {
        return Ok(0);
    };
    let body = json!({ "model": model, "stream": false, "messages": [{ "role": "system", "content": EXTRACT_SYSTEM }, { "role": "user", "content": user }], "response_format": { "type": "json_object" } });
    let client = reqwest::Client::builder()
        .no_proxy()
        .timeout(Duration::from_secs(90))
        .build()
        .map_err(|e| e.to_string())?;
    let resp = client
        .post(format!("{}/{provider}/chat/completions", link.base))
        .bearer_auth(&link.token)
        .header(crate::relay::CONVERSATION_HEADER, conversation_id)
        .header(reqwest::header::CONTENT_TYPE, "application/json")
        .body(body.to_string())
        .send()
        .await
        .map_err(|e| e.to_string())?;
    if !resp.status().is_success() {
        return Err(format!("{} が返りました", resp.status()));
    }
    let v: Value = resp.json().await.map_err(|e| e.to_string())?;
    let answer = v["choices"][0]["message"]["content"]
        .as_str()
        .unwrap_or_default();
    // 覚えたことを出す返事：会話の最後の Altair の返事
    let last_reply = history
        .iter()
        .rev()
        .find(|m| m.role == "assistant" && m.status == "ok")
        .map(|m| m.id);
    let existing = app.store.memories().unwrap_or_default();
    let mut taken: Vec<String> = Vec::new();
    let mut n = 0;
    for (kind, text) in parse_candidates(answer) {
        if is_secret(&text)
            || app.store.memory_rejected(&text).unwrap_or(false)
            || existing.iter().any(|m| similar(&m.text, &text))
            || taken.iter().any(|t| similar(t, &text))
        {
            continue;
        }
        taken.push(text.clone());
        let added = app.store.add_memory(NewMemory {
            kind: &kind,
            text: &text,
            source: "auto",
            conversation_id: Some(conversation_id),
            message_id: last_reply,
        });
        if added.is_ok() {
            n += 1;
        }
    }
    Ok(n)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn 鍵やパスワードらしいものは見分ける() {
        assert!(is_secret("DeepSeek の鍵は sk-0123456789abcdef0123"));
        assert!(is_secret("パスワードは hunter2hunter"));
        assert!(is_secret("token: abcdef123456"));
        assert!(is_secret("ghp_ABCDEFGHIJKLMNOPQRSTUV"));
        assert!(is_secret("これ a1b2c3d4e5f6a7b8c9d0e1f2a3b4 を使う"));
        assert!(!is_secret("朝は紅茶が好き"));
        assert!(!is_secret("Basho のデータは東京に置く"));
        assert!(!is_secret("パスワードの管理は資格情報マネージャーでする"));
        assert!(!is_secret("commit 3f2a9c1 を見て"));
    }

    #[test]
    fn 覚えて_忘れての中身を取り出す() {
        assert_eq!(
            command_of("朝は紅茶が好きって覚えておいて"),
            Some(Command::Remember("朝は紅茶が好き".into()))
        );
        assert_eq!(
            command_of("返事は短めにすることを覚えて。"),
            Some(Command::Remember("返事は短めにすること".into()))
        );
        assert_eq!(
            command_of("覚えて：Basho は東京に置く"),
            Some(Command::Remember("Basho は東京に置く".into()))
        );
        assert_eq!(
            command_of("紅茶のことは忘れて"),
            Some(Command::Forget("紅茶".into()))
        );
        assert_eq!(
            command_of("さっきの紅茶の話を忘れてください"),
            Some(Command::Forget("さっきの紅茶の話".into()))
        );
        assert_eq!(command_of("覚えて"), Some(Command::Remember(String::new())));
        assert_eq!(command_of("覚えていますか？"), None);
        assert_eq!(command_of("忘れていた件を教えて"), None);
    }

    #[test]
    fn 種類を見当で決める() {
        assert_eq!(guess_kind("朝は紅茶が好き"), "preference");
        assert_eq!(guess_kind("Basho は東京に置くことにした"), "decision");
        assert_eq!(guess_kind("平日は現場で働いている"), "fact");
    }

    #[test]
    fn 検索の式は_ひらがなだけの_3_文字を除いた_3_文字ずつ() {
        let q = fts_query("紅茶が好き").unwrap();
        assert!(q.contains("\"紅茶が\""));
        assert!(q.contains("\"が好き\""));
        assert!(fts_query("はい").is_none());
        assert!(fts_query("しています").is_none());
    }

    #[test]
    fn 二文字の言葉を取り出す() {
        assert_eq!(
            short_words("おすすめの紅茶を教えて"),
            vec!["紅茶".to_string()]
        );
        assert_eq!(
            short_words("東京の天気、サーバーは？"),
            vec!["東京".to_string(), "天気".to_string()]
        );
        assert!(short_words("ありがとう").is_empty());
    }

    #[test]
    fn 候補の答えから種類と文を取り出す() {
        let a = "```json\n{\"memories\":[{\"kind\":\"preference\",\"text\":\"返事は短いほうがいい\"},{\"kind\":\"weather\",\"text\":\"晴れ\"},{\"kind\":\"fact\",\"text\":\"\"}]}\n```";
        assert_eq!(
            parse_candidates(a),
            vec![("preference".to_string(), "返事は短いほうがいい".to_string())]
        );
        assert!(parse_candidates("{\"memories\":[]}").is_empty());
        assert!(parse_candidates("ありません").is_empty());
    }

    #[test]
    fn 指示に足す文() {
        assert!(system_block(&[]).is_none());
        let m = Memory {
            id: 1,
            kind: "preference".into(),
            text: "返事は短く".into(),
            pinned: false,
            source: "manual".into(),
            conversation_id: None,
            message_id: None,
            created_ms: 0,
            updated_ms: 0,
            used_ms: None,
            use_count: 0,
        };
        assert!(system_block(&[m]).unwrap().contains("  - 返事は短く"));
    }
}
