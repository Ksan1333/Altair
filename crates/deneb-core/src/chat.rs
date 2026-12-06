//! 応答の生成（送信・停止・再生成・自動タイトル）。保存とエンジンをつなぐ。
//! メモリ（覚えたことを渡す・自動で覚える）と、長い会話の引き継ぎ（要約して新しい会話へ）もここで行う。
//!
//! 途中経過は一定間隔で DB に書くので、アプリが落ちても直前までの応答が残る（SPEC §10）。

use std::{
    collections::HashMap,
    sync::{Arc, Mutex, MutexGuard},
    time::{Duration, Instant},
};

use serde::Serialize;
use tokio_util::sync::CancellationToken;

use crate::{
    Error, Result,
    db::{AgentStep, Attachment, AttachmentData, Conversation, Memory, Message, NewAssistant, NewAttachment, PathMessage, Store, validate_attachments},
    engine::{ChatEvent, ChatMessage, ChatRequest, ChatStats, DEFAULT_NUM_CTX, Delta, GenParams, LlmEngine, ToolCall},
    settings::Settings,
};

pub type SharedStore = Arc<Mutex<Store>>;

/// 途中経過を DB に書く間隔
const FLUSH_EVERY: Duration = Duration::from_millis(500);
pub const DEFAULT_TITLE: &str = "新しい会話";

/// 会話へ渡すメモリの量（文字数）。既定のコンテキスト（16384）を圧迫しない程度にする
pub const MEMORY_PROMPT_BUDGET: usize = 1500;
/// 自動で覚えるのを試す発言の長さの下限（「ありがとう」などは飛ばす）
const MEMORY_MIN_CHARS: usize = 6;
/// 1 回の発言から覚える数の上限
const MEMORY_MAX_PER_TURN: usize = 3;

pub const MEMORY_GUIDE: &str = "次は、これまでの会話から覚えている、ユーザーについての情報です。役に立つときだけ自然に使ってください。覚えていること自体を話題にしたり、毎回挙げたりはしないでください。内容が食い違うときは、後に書かれたものを優先してください。";
pub const HANDOFF_GUIDE: &str = "この会話は、長くなった前の会話の続きです。次の要約を踏まえて、話の流れを引き継いでください。";

pub const MEMORY_EXTRACT_PROMPT: &str = "あなたは、ユーザーについて長く覚えておく情報を選ぶ係です。ユーザーの発言から、今後の別の会話でも役立つ、ユーザー本人についての情報だけを取り出してください。

覚えるもの: ユーザーの呼び方、住んでいる地域、仕事や立場、趣味や好み、使っている機器やソフト、続けている取り組みや目標、応答の書き方の好み
覚えないもの: その場かぎりの質問や依頼の内容、一般的な知識、AI の応答の内容、推測、パスワード・住所・電話番号などの秘密

出力の決まり:
- 1 行に 1 件、「- ユーザーは」で始まる短い文（40 文字以内）にする
- すでに覚えていることと同じ内容は出さない
- 覚えることがなければ「なし」とだけ出力する
- 説明や前置きは書かない";

pub const HANDOFF_PROMPT: &str = "あなたは会話の記録係です。長くなった会話を新しい会話で続けられるよう、引き継ぎ用の要約を日本語で作ってください。

含めるもの:
- 会話の目的と、話している題材
- 決まったこと・結論
- 大事な事実・数値・固有名詞・コードやコマンド（必要なものはそのまま）
- まだ終わっていないこと、次にやること
- ユーザーが示した好みや条件

決まり:
- 見出しと箇条書きで簡潔に（800 字程度まで）
- 会話にないことを付け足さない
- 要約だけを出力し、前置きは書かない";

/// 要約の 1 回に渡す会話の量は、コンテキストからこれ（指示と出力の分）を除いたもの（トークン）
const HANDOFF_RESERVED_TOKENS: usize = 2500;
const HANDOFF_OUTPUT_TOKENS: i64 = 1500;

/// この会話でメモリを使うか（全体の設定・会話の設定・一時チャット・比較用の会話）
pub fn uses_memory(settings: &Settings, conv: &Conversation) -> bool {
    settings.memory_enabled && conv.use_memory && !conv.temporary && conv.kind == "chat"
}

pub fn lock(store: &SharedStore) -> MutexGuard<'_, Store> {
    store.lock().unwrap_or_else(|e| e.into_inner())
}

impl Store {
    /// プリセットから (システムプロンプト, パラメータの JSON) を作る
    pub(crate) fn generation_params(&self, preset_id: Option<&str>) -> Result<(String, String)> {
        let preset = match preset_id {
            Some(id) => self.preset(id)?,
            None => None,
        };
        let (system, params) = preset.map(|p| (p.system_prompt, p.params)).unwrap_or_default();
        Ok((system, serde_json::to_string(&params)?))
    }

    /// プリセットのコンテキスト長（タイトルやメモリの生成を本文と同じ長さにして、モデルを読み直させないため）
    fn preset_num_ctx(&self, preset_id: Option<&str>) -> Result<Option<u32>> {
        Ok(match preset_id {
            Some(id) => self.preset(id)?.and_then(|p| p.params.num_ctx),
            None => None,
        })
    }

    fn new_placeholder(&self, conversation_id: &str, parent_id: &str) -> Result<String> {
        let conv = self.conversation(conversation_id)?;
        let (_, params_json) = self.generation_params(conv.preset_id.as_deref())?;
        self.add_assistant_placeholder(&NewAssistant {
            conversation_id,
            parent_id,
            model: &conv.model,
            params_json: &params_json,
        })
    }
}

#[derive(Debug, Clone, PartialEq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ChatStart {
    pub user_message_id: String,
    pub message_id: String,
}

/// 送信の準備。発言と応答の入れ物を保存する。
/// `parent_id` が編集元の親なら、その地点からの分岐になる（F-CHAT-05）
pub fn prepare_send(store: &Store, conversation_id: &str, content: &str, parent_id: Option<&str>) -> Result<ChatStart> {
    prepare_send_with(store, conversation_id, content, parent_id, &[], None)
}

/// 添付つきの送信の準備。`attachments_from` は、編集して送り直すときの元の発言（その添付を引き継ぐ）
pub fn prepare_send_with(
    store: &Store,
    conversation_id: &str,
    content: &str,
    parent_id: Option<&str>,
    attachments: &[NewAttachment],
    attachments_from: Option<&str>,
) -> Result<ChatStart> {
    let items = validate_attachments(attachments)?;
    let inherited = match attachments_from {
        Some(from) => {
            if store.message(from)?.conversation_id != conversation_id {
                return Err(Error::Invalid("別の会話の添付は使えません".into()));
            }
            store.attachment_count(from)?
        }
        None => 0,
    };
    if content.trim().is_empty() && items.is_empty() && inherited == 0 {
        return Err(Error::Invalid("メッセージが空です".into()));
    }
    let user = store.add_user_message(conversation_id, parent_id, content)?;
    if let Some(from) = attachments_from.filter(|_| inherited > 0) {
        store.copy_attachments(from, &user)?;
    }
    store.insert_attachments(&user, &items)?;
    let message_id = store.new_placeholder(conversation_id, &user)?;
    Ok(ChatStart { user_message_id: user, message_id })
}

/// 再生成の準備（F-CHAT-04）。応答を指定すればその兄弟を、発言を指定すればその応答を作る
pub fn prepare_regenerate(store: &Store, message_id: &str) -> Result<String> {
    let m = store.message(message_id)?;
    let parent = match m.role.as_str() {
        "user" => m.id.clone(),
        _ => m.parent_id.clone().ok_or_else(|| Error::Invalid("再生成の元になる発言がありません".into()))?,
    };
    store.new_placeholder(&m.conversation_id, &parent)
}

/// エンジンへ渡す履歴を組み立てる
pub fn build_messages(system_prompt: &str, path: &[Message]) -> Vec<ChatMessage> {
    build_messages_with(system_prompt, path, &HashMap::new())
}

/// 添付つきの履歴。ファイルの文字は発言の前に `<file>` で囲んで入れ、画像は `images` に入れる
pub fn build_messages_with(system_prompt: &str, path: &[Message], attachments: &HashMap<String, Vec<AttachmentData>>) -> Vec<ChatMessage> {
    build_messages_full(system_prompt, path, attachments, &HashMap::new())
}

/// 道具の記録つきの履歴（エージェントモード）。応答ごとに、記録を回ごとの
/// assistant（tool_calls）と tool の発言に戻してから、応答の本文を置く
pub fn build_messages_full(
    system_prompt: &str,
    path: &[Message],
    attachments: &HashMap<String, Vec<AttachmentData>>,
    steps: &HashMap<String, Vec<AgentStep>>,
) -> Vec<ChatMessage> {
    let mut out = Vec::with_capacity(path.len() + 1);
    if !system_prompt.trim().is_empty() {
        out.push(ChatMessage::new("system", system_prompt));
    }
    for m in path {
        if let Some(list) = steps.get(&m.id) {
            let mut i = 0;
            while i < list.len() {
                let round = list[i].round;
                let group: Vec<&AgentStep> = list[i..].iter().take_while(|s| s.round == round).collect();
                i += group.len();
                let mut asked = ChatMessage::new("assistant", group[0].preface.clone());
                asked.tool_calls = group.iter().map(|s| ToolCall::new(s.tool.clone(), s.args.clone())).collect();
                out.push(asked);
                for s in group {
                    let mut r = ChatMessage::new("tool", s.result.clone());
                    r.tool_name = Some(s.tool.clone());
                    out.push(r);
                }
            }
        }
        // 1 文字も出ずに終わった応答は履歴に入れない
        if m.role == "assistant" && m.content.is_empty() {
            continue;
        }
        let mut msg = ChatMessage::new(m.role.clone(), m.content.clone());
        if let Some(list) = attachments.get(&m.id) {
            let files: Vec<String> = list.iter().filter(|a| a.kind == "file").map(|a| format_file(&a.name, &a.data)).collect();
            if !files.is_empty() {
                let mut content = files.join("\n\n");
                if !m.content.trim().is_empty() {
                    content.push_str("\n\n");
                    content.push_str(&m.content);
                }
                msg.content = content;
            }
            msg.images = list.iter().filter(|a| a.kind == "image").map(|a| a.data.clone()).collect();
        }
        out.push(msg);
    }
    out
}

fn format_file(name: &str, text: &str) -> String {
    format!("<file name=\"{}\">\n{}\n</file>", name.replace('"', "'"), text.trim_end())
}

/// システムプロンプトに、メモリと引き継いだ要約を足す
pub fn compose_system(system: &str, memory: Option<&str>, summary: Option<&str>) -> String {
    let mut parts: Vec<String> = Vec::new();
    if !system.trim().is_empty() {
        parts.push(system.to_string());
    }
    if let Some(m) = memory.filter(|m| !m.trim().is_empty()) {
        parts.push(format!("## ユーザーについて覚えていること\n{MEMORY_GUIDE}\n{m}"));
    }
    if let Some(s) = summary.filter(|s| !s.trim().is_empty()) {
        parts.push(format!("## 前の会話の要約\n{HANDOFF_GUIDE}\n{}", s.trim()));
    }
    parts.join("\n\n")
}

/// 添付だけの発言を、タイトルや要約のために言葉にする
fn describe_attachments(list: &[Attachment]) -> String {
    list.iter().map(|a| a.name.as_str()).collect::<Vec<_>>().join("、")
}

/// VRAM 不足らしいエラーには、対処を添える（SPEC §11）
pub fn explain_error(message: &str) -> String {
    let lower = message.to_lowercase();
    if lower.contains("memory") || lower.contains("out of vram") || lower.contains("cuda error") {
        format!("{message}\nプリセットのコンテキスト長（num_ctx）を短くするか、より小さい量子化のモデルを試してください。")
    } else {
        message.to_string()
    }
}

/// 入れ物 `message_id` に応答を生成する。結果は DB と `on_event` の両方へ流す。
pub async fn generate(
    store: &SharedStore,
    engine: Arc<dyn LlmEngine>,
    message_id: &str,
    keep_alive: Option<String>,
    on_event: &mut (dyn FnMut(ChatEvent) + Send),
    cancel: &CancellationToken,
) -> Result<Option<ChatStats>> {
    let (req, ctx) = {
        let s = lock(store);
        let m = s.message(message_id)?;
        let conv = s.conversation(&m.conversation_id)?;
        let parent = m.parent_id.clone().ok_or_else(|| Error::Invalid("発言のない応答です".into()))?;
        let path = s.path_to(&parent)?;
        let mut attachments = HashMap::new();
        for pm in path.iter().filter(|p| p.role == "user") {
            let list = s.attachment_data_of_message(&pm.id)?;
            if !list.is_empty() {
                attachments.insert(pm.id.clone(), list);
            }
        }
        let params: GenParams = m.params_json.as_deref().and_then(|j| serde_json::from_str(j).ok()).unwrap_or_default();
        let (system, _) = s.generation_params(conv.preset_id.as_deref())?;
        let memory = if uses_memory(&s.settings()?, &conv) { s.memory_prompt(MEMORY_PROMPT_BUDGET)? } else { None };
        let system = compose_system(&system, memory.as_deref(), conv.handoff_summary.as_deref());
        let model = m.model.clone().unwrap_or(conv.model);
        (
            ChatRequest { model, messages: build_messages_with(&system, &path, &attachments), params, keep_alive, tools: None },
            message_id.to_string(),
        )
    };

    let mut content = String::new();
    let mut thinking = String::new();
    let mut last_flush = Instant::now();
    let result = {
        let store_for_flush = store.clone();
        let mut sink = |d: Delta| {
            match d {
                Delta::Token(text) => {
                    content.push_str(&text);
                    on_event(ChatEvent::Token { text });
                }
                Delta::Thinking(text) => {
                    thinking.push_str(&text);
                    on_event(ChatEvent::Thinking { text });
                }
                // 道具を渡していないので来ない
                Delta::ToolCall(_) => {}
            }
            if last_flush.elapsed() >= FLUSH_EVERY {
                last_flush = Instant::now();
                // 途中経過の保存に失敗しても生成は止めない（最後にもう一度書く）
                let _ = lock(&store_for_flush).save_partial(&ctx, &content, &thinking);
            }
        };
        engine.chat_stream(req, &mut sink, cancel).await
    };

    match result {
        Ok(end) => {
            // 上限で切れた応答も、利用者の停止と同じく「途中で停止」として残す
            let stopped = end.cancelled || end.stats.limit_reached;
            lock(store).finish_message(message_id, &content, &thinking, &end.stats, stopped)?;
            on_event(ChatEvent::Done { stats: end.stats.clone(), stopped });
            Ok(Some(end.stats))
        }
        Err(e) => {
            // 途中までは残して stopped = 1。何も出ていなければ入れ物を消す（SPEC §11）
            {
                let s = lock(store);
                if content.is_empty() && thinking.is_empty() {
                    s.discard_empty_assistant(message_id)?;
                } else {
                    s.finish_message(message_id, &content, &thinking, &ChatStats::default(), true)?;
                }
            }
            on_event(ChatEvent::Error { message: explain_error(&e.to_string()) });
            Ok(None)
        }
    }
}

/// `<think>…</think>` を取り除く。モデルによっては思考が本文に混ざって届く
pub fn strip_think(text: &str) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some(start) = rest.find("<think>") {
        out.push_str(&rest[..start]);
        match rest[start..].find("</think>") {
            Some(end) => rest = &rest[start + end + "</think>".len()..],
            None => return out.trim().to_string(),
        }
    }
    out.push_str(rest);
    out.trim().to_string()
}

/// LLM の出したタイトルを 1 行に整える
pub fn clean_title(raw: &str) -> String {
    let stripped = strip_think(raw);
    let line = stripped.lines().map(str::trim).find(|l| !l.is_empty()).unwrap_or("");
    let line = line.trim_start_matches(['#', '*', ' ']);
    let line = line.strip_prefix("タイトル:").or(line.strip_prefix("タイトル：")).unwrap_or(line);
    let t = line.trim().trim_matches(['"', '「', '」', '『', '』', '*', '\'', '。', ' ']);
    t.chars().take(30).collect()
}

/// 発言の先頭から作る代わりのタイトル
fn fallback_title(user: &str) -> String {
    let one_line = user.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut t: String = one_line.chars().take(15).collect();
    if one_line.chars().count() > 15 {
        t.push('…');
    }
    t
}

/// 最初の応答のあと、同じモデルでタイトルを付ける（F-CONV-02）。付けたら true。
/// LLM が失敗したら発言の先頭をタイトルにする。
pub async fn auto_title(store: &SharedStore, engine: Arc<dyn LlmEngine>, conversation_id: &str, keep_alive: Option<String>) -> Result<bool> {
    let (model, user, reply, num_ctx) = {
        let s = lock(store);
        let d = s.conversation_detail(conversation_id)?;
        if d.conversation.title != DEFAULT_TITLE || d.messages.len() != 2 {
            return Ok(false);
        }
        // 本文と同じ長さにしないと、タイトルのためだけにモデルが読み直される
        let num_ctx = s.preset_num_ctx(d.conversation.preset_id.as_deref())?;
        let first = &d.messages[0];
        // 添付だけの発言は、添付の名前で代える
        let user = if first.message.content.trim().is_empty() { describe_attachments(&first.attachments) } else { first.message.content.clone() };
        (d.conversation.model, user, d.messages[1].message.content.clone(), num_ctx)
    };
    // 長文をもう一度読ませると待たされるので、先頭だけで付ける
    let excerpt: String = reply.chars().take(600).collect();
    let user_excerpt: String = user.chars().take(600).collect();
    let req = ChatRequest {
        model,
        messages: vec![
            ChatMessage::new(
                "system",
                "次の会話に、内容が分かる日本語のタイトルを15文字程度で付けてください。タイトルだけを1行で出力し、説明や記号は付けないでください。",
            ),
            ChatMessage::new("user", format!("発言: {user_excerpt}\n\n応答: {excerpt}")),
        ],
        // タイトルに思考は要らない。時間も VRAM も節約する
        params: GenParams { temperature: Some(0.3), think: Some(false), num_predict: Some(64), num_ctx, ..Default::default() },
        keep_alive,
        tools: None,
    };
    let mut out = String::new();
    let cancel = CancellationToken::new();
    let result = engine
        .chat_stream(
            req,
            &mut |d| {
                if let Delta::Token(t) = d {
                    out.push_str(&t);
                }
            },
            &cancel,
        )
        .await;
    let title = match result {
        Ok(_) => clean_title(&out),
        Err(_) => String::new(),
    };
    let title = if title.is_empty() { fallback_title(&user) } else { title };
    let mut s = lock(store);
    // 待っている間に利用者が名前を変えていたら上書きしない
    if s.conversation(conversation_id)?.title != DEFAULT_TITLE {
        return Ok(false);
    }
    s.update_conversation(conversation_id, &crate::db::ConvPatch { title: Some(title), ..Default::default() })?;
    Ok(true)
}

/// 文字だけを集める短い生成。停止されたら None
async fn complete(
    engine: &dyn LlmEngine,
    req: ChatRequest,
    cancel: &CancellationToken,
    on_token: &mut (dyn FnMut(&str) + Send),
) -> Result<Option<String>> {
    let mut out = String::new();
    let end = engine
        .chat_stream(
            req,
            &mut |d| {
                if let Delta::Token(t) = d {
                    on_token(&t);
                    out.push_str(&t);
                }
            },
            cancel,
        )
        .await?;
    Ok((!end.cancelled).then_some(out))
}

/// 覚えることとして LLM が出した行を取り出す。「ユーザー」で始まる行だけを受け付ける（説明や「なし」を除くため）
pub fn parse_memory_lines(raw: &str) -> Vec<String> {
    strip_think(raw)
        .lines()
        .map(|l| {
            l.trim()
                .trim_start_matches(|c: char| matches!(c, '-' | '*' | '・' | '•' | '.' | ')' | '）') || c.is_ascii_digit() || c.is_whitespace())
                .trim_matches(|c: char| matches!(c, '「' | '」' | '"') || c.is_whitespace())
                .trim_end_matches('。')
                .to_string()
        })
        .filter(|l| l.starts_with("ユーザー") && l.chars().count() <= 100)
        .take(MEMORY_MAX_PER_TURN)
        .collect()
}

/// 発言から、覚えておく値打ちのあることを LLM に選ばせて保存する（自動のメモリ）。保存した分を返す。
/// メモリがオフ・自動がオフ・会話でオフ・一時チャット・短い発言のときは何もしない
pub async fn extract_memories(
    store: &SharedStore,
    engine: Arc<dyn LlmEngine>,
    user_message_id: &str,
    keep_alive: Option<String>,
) -> Result<Vec<Memory>> {
    let (req, conversation_id) = {
        let s = lock(store);
        let settings = s.settings()?;
        let m = s.message(user_message_id)?;
        let conv = s.conversation(&m.conversation_id)?;
        let text = m.content.trim();
        if m.role != "user" || !settings.memory_auto || !uses_memory(&settings, &conv) || text.chars().count() < MEMORY_MIN_CHARS {
            return Ok(Vec::new());
        }
        let excerpt: String = text.chars().take(2000).collect();
        let known = s.memory_prompt(MEMORY_PROMPT_BUDGET)?.unwrap_or_else(|| "なし".into());
        let req = ChatRequest {
            model: conv.model.clone(),
            messages: vec![
                ChatMessage::new("system", MEMORY_EXTRACT_PROMPT),
                ChatMessage::new("user", format!("すでに覚えていること:\n{known}\n\nユーザーの発言:\n\"\"\"\n{excerpt}\n\"\"\"")),
            ],
            params: GenParams {
                temperature: Some(0.2),
                think: Some(false),
                num_predict: Some(200),
                num_ctx: s.preset_num_ctx(conv.preset_id.as_deref())?,
                ..Default::default()
            },
            keep_alive,
            tools: None,
        };
        (req, conv.id)
    };
    let Some(out) = complete(engine.as_ref(), req, &CancellationToken::new(), &mut |_| {}).await? else {
        return Ok(Vec::new());
    };
    let items = parse_memory_lines(&out);
    if items.is_empty() {
        return Ok(Vec::new());
    }
    let s = lock(store);
    // 待っている間に、設定・会話の設定が変わったり、発言が消えたりしていたら覚えない
    let settings = s.settings()?;
    let still = s.has_message(user_message_id)? && s.conversation(&conversation_id).is_ok_and(|c| uses_memory(&settings, &c));
    if !settings.memory_auto || !still {
        return Ok(Vec::new());
    }
    s.add_auto_memories(&items, &conversation_id, user_message_id)
}

/// 引き継ぎの進み具合
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum HandoffEvent {
    /// 長い会話は何回かに分けて要約する。`step` 回目（1 から）を始めた
    Progress { step: usize, total: usize },
    /// 最後の回の要約の断片
    Token { text: String },
}

/// トークン数を多めに見積もる（日本語 1 文字 1 トークン、英数字 0.4 トークン）。分けた塊がコンテキストからあふれないように
pub fn estimate_tokens_generous(text: &str) -> usize {
    text.chars().map(char_weight).sum::<usize>().div_ceil(10)
}

/// 1 文字の重み（トークンの 10 倍）
fn char_weight(c: char) -> usize {
    if (c as u32) > 0x2e7f { 10 } else { 4 }
}

/// 長すぎる 1 件を、`budget` トークンごとに文字で切る
fn split_by_tokens(text: &str, budget: usize) -> Vec<String> {
    if estimate_tokens_generous(text) <= budget {
        return vec![text.to_string()];
    }
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut weight = 0;
    for c in text.chars() {
        let w = char_weight(c);
        if (weight + w).div_ceil(10) > budget && !cur.is_empty() {
            out.push(std::mem::take(&mut cur));
            weight = 0;
        }
        cur.push(c);
        weight += w;
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    out
}

/// 書き起こしを、1 回に渡せる量（`budget` トークン）ごとの塊に分ける。発言の切れ目で分け、大きすぎる発言は文字で切る
pub fn chunk_transcript(entries: &[String], budget: usize) -> Vec<String> {
    let mut chunks = Vec::new();
    let mut cur = String::new();
    let mut used = 0;
    for piece in entries.iter().flat_map(|e| split_by_tokens(e, budget)) {
        let t = estimate_tokens_generous(&piece) + 1;
        if used + t > budget && !cur.is_empty() {
            chunks.push(std::mem::take(&mut cur));
            used = 0;
        }
        if !cur.is_empty() {
            cur.push_str("\n\n");
        }
        cur.push_str(&piece);
        used += t;
    }
    if !cur.is_empty() {
        chunks.push(cur);
    }
    chunks
}

/// 表示中の分岐を書き起こす（要約に渡す形）。添付は名前だけ
fn transcript_entries(path: &[PathMessage]) -> Vec<String> {
    path.iter()
        .filter_map(|pm| {
            let m = &pm.message;
            let who = match m.role.as_str() {
                "user" => "ユーザー",
                "assistant" => "アシスタント",
                _ => return None,
            };
            let text = if m.role == "assistant" { strip_think(&m.content) } else { m.content.trim().to_string() };
            let names = describe_attachments(&pm.attachments);
            let body = match (names.is_empty(), text.is_empty()) {
                (true, true) => return None,
                (true, false) => text,
                (false, true) => format!("（添付: {names}）"),
                (false, false) => format!("（添付: {names}）{text}"),
            };
            Some(format!("{who}: {body}"))
        })
        .collect()
}

/// 続きの会話の題名。「（続き）」が付いていれば番号を進める
pub fn continuation_title(title: &str) -> String {
    if let Some(base) = title.strip_suffix("（続き）") {
        return format!("{base}（続き2）");
    }
    if let Some(rest) = title.strip_suffix('）')
        && let Some(pos) = rest.rfind("（続き")
        && let Ok(n) = rest[pos + "（続き".len()..].parse::<u32>()
    {
        return format!("{}（続き{}）", &rest[..pos], n + 1);
    }
    format!("{title}（続き）")
}

/// 長い会話を要約して、その要約を引き継いだ新しい会話を作る。元の会話はそのまま残す。
/// 要約に渡しきれない長さなら、塊ごとに「それまでの要約 + 続き」で要約を作り直していく。停止されたら None
pub async fn handoff(
    store: &SharedStore,
    engine: Arc<dyn LlmEngine>,
    conversation_id: &str,
    keep_alive: Option<String>,
    on_event: &mut (dyn FnMut(HandoffEvent) + Send),
    cancel: &CancellationToken,
) -> Result<Option<Conversation>> {
    let (conv, chunks, num_ctx) = {
        let s = lock(store);
        let d = s.conversation_detail(conversation_id)?;
        if d.conversation.kind != "chat" {
            return Err(Error::Invalid("この会話は引き継げません".into()));
        }
        if !d.messages.iter().any(|m| m.message.role == "assistant" && !m.message.content.trim().is_empty()) {
            return Err(Error::Invalid("引き継ぐ応答がまだありません".into()));
        }
        let num_ctx = s.preset_num_ctx(d.conversation.preset_id.as_deref())?;
        let budget = (num_ctx.unwrap_or(DEFAULT_NUM_CTX) as usize).saturating_sub(HANDOFF_RESERVED_TOKENS).max(1000);
        let mut entries = Vec::new();
        if let Some(prev) = d.conversation.handoff_summary.as_deref().filter(|p| !p.trim().is_empty()) {
            entries.push(format!("（これより前の会話の要約）\n{}", prev.trim()));
        }
        entries.extend(transcript_entries(&d.messages));
        (d.conversation, chunk_transcript(&entries, budget), num_ctx)
    };
    let total = chunks.len();
    let mut summary = String::new();
    for (i, chunk) in chunks.iter().enumerate() {
        on_event(HandoffEvent::Progress { step: i + 1, total });
        let last = i + 1 == total;
        let user = if summary.is_empty() {
            format!("次の会話を要約してください。\n\n{chunk}")
        } else {
            format!("これまでの要約:\n{summary}\n\nこれまでの要約に、次の続きの会話の内容を加えて、要約全体を作り直してください。\n\n{chunk}")
        };
        let req = ChatRequest {
            model: conv.model.clone(),
            messages: vec![ChatMessage::new("system", HANDOFF_PROMPT), ChatMessage::new("user", user)],
            params: GenParams {
                temperature: Some(0.3),
                think: Some(false),
                num_predict: Some(HANDOFF_OUTPUT_TOKENS),
                num_ctx,
                ..Default::default()
            },
            keep_alive: keep_alive.clone(),
            tools: None,
        };
        let mut on_token = |t: &str| {
            if last {
                on_event(HandoffEvent::Token { text: t.to_string() });
            }
        };
        let Some(out) = complete(engine.as_ref(), req, cancel, &mut on_token).await? else {
            return Ok(None);
        };
        let next = strip_think(&out);
        if next.is_empty() {
            return Err(Error::Invalid("要約を作れませんでした。もう一度試してください".into()));
        }
        summary = next;
    }
    let mut s = lock(store);
    let next = s.create_continuation(&conv, &continuation_title(&conv.title), &summary)?;
    Ok(Some(next))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn タイトルを整える() {
        assert_eq!(clean_title("「東京の観光案内」"), "東京の観光案内");
        assert_eq!(clean_title("\n\n**タイトル：Rustの所有権**\n説明文"), "Rustの所有権");
        assert_eq!(clean_title("<think>考え中\nです</think>\n猫の飼い方"), "猫の飼い方");
        assert_eq!(clean_title("<think>終わらない"), "");
        assert_eq!(clean_title(""), "");
        assert_eq!(clean_title(&"長".repeat(50)).chars().count(), 30);
    }

    #[test]
    fn 代わりのタイトルは発言の先頭() {
        assert_eq!(fallback_title("短い 質問\nです"), "短い 質問 です");
        assert_eq!(fallback_title(&"あ".repeat(20)), format!("{}…", "あ".repeat(15)));
    }

    #[test]
    fn 思考を取り除く() {
        assert_eq!(strip_think("a<think>x</think>b<think>y</think>c"), "abc");
        assert_eq!(strip_think("思考なし"), "思考なし");
    }

    #[test]
    fn vram不足には対処を添える() {
        assert!(explain_error("model requires more system memory").contains("num_ctx"));
        assert_eq!(explain_error("not found"), "not found");
    }

    #[test]
    fn 履歴にシステムプロンプトを足し空の応答を除く() {
        let m = |role: &str, content: &str| Message {
            id: "x".into(),
            conversation_id: "c".into(),
            parent_id: None,
            role: role.into(),
            content: content.into(),
            thinking: None,
            model: None,
            params_json: None,
            prompt_tokens: None,
            completion_tokens: None,
            tokens_per_sec: None,
            duration_ms: None,
            stopped: false,
            created_at: 0,
        };
        let path = [m("user", "q"), m("assistant", ""), m("assistant", "a")];
        let roles: Vec<_> = build_messages("sys", &path).into_iter().map(|c| (c.role, c.content)).collect();
        assert_eq!(
            roles,
            vec![("system".into(), "sys".into()), ("user".into(), "q".into()), ("assistant".into(), "a".into())]
        );
        assert_eq!(build_messages("  ", &path[..1]).len(), 1);
    }

    #[test]
    fn 空の発言は送らない() {
        let s = Store::open_in_memory().unwrap();
        let c = s.create_conversation("m", None).unwrap();
        assert!(prepare_send(&s, &c.id, "  \n", None).is_err());
        assert!(s.messages_of(&c.id).unwrap().is_empty());
    }

    fn file(name: &str, text: &str) -> NewAttachment {
        NewAttachment { kind: "file".into(), name: name.into(), mime: "text/plain".into(), data: text.into(), thumb: None, size: 1 }
    }

    fn image() -> NewAttachment {
        NewAttachment { kind: "image".into(), name: "写真.png".into(), mime: "image/png".into(), data: "iVBORw0KGgo=".into(), thumb: None, size: 1 }
    }

    #[test]
    fn 添付だけでも送れ_編集では元の添付を引き継ぐ() {
        let s = Store::open_in_memory().unwrap();
        let c = s.create_conversation("m", None).unwrap();
        let start = prepare_send_with(&s, &c.id, "", None, &[file("メモ.txt", "買い物リスト")], None).unwrap();
        assert_eq!(s.attachment_count(&start.user_message_id).unwrap(), 1);

        // 編集して送り直すと、元の添付の後ろに新しい添付が並ぶ
        let edited = prepare_send_with(&s, &c.id, "要約して", None, &[image()], Some(&start.user_message_id)).unwrap();
        let names: Vec<_> = s.attachment_data_of_message(&edited.user_message_id).unwrap().into_iter().map(|a| a.name).collect();
        assert_eq!(names, ["メモ.txt", "写真.png"]);

        // 添付のない発言を元にしても、空の発言は送れない
        let plain = prepare_send(&s, &c.id, "文字だけ", None).unwrap();
        assert!(prepare_send_with(&s, &c.id, " ", None, &[], Some(&plain.user_message_id)).is_err());
        // 別の会話の発言の添付は使えない
        let other = s.create_conversation("m", None).unwrap();
        assert!(prepare_send_with(&s, &other.id, "x", None, &[], Some(&start.user_message_id)).is_err());
        // 形の正しくない添付は、発言ごと保存しない
        let before = s.messages_of(&c.id).unwrap().len();
        let bad = NewAttachment { data: "data:image/png;base64,x".into(), ..image() };
        assert!(prepare_send_with(&s, &c.id, "見て", None, &[bad], None).is_err());
        assert_eq!(s.messages_of(&c.id).unwrap().len(), before);
    }

    #[test]
    fn ファイルは発言の前に_画像はimagesに入れる() {
        let s = Store::open_in_memory().unwrap();
        let c = s.create_conversation("m", None).unwrap();
        let start = prepare_send_with(&s, &c.id, "比べて", None, &[file("a\"b.md", "本文A\n"), image()], None).unwrap();
        let path = s.path_to(&start.user_message_id).unwrap();
        let mut map = HashMap::new();
        map.insert(start.user_message_id.clone(), s.attachment_data_of_message(&start.user_message_id).unwrap());
        let msgs = build_messages_with("", &path, &map);
        assert_eq!(msgs.len(), 1);
        assert_eq!(msgs[0].content, "<file name=\"a'b.md\">\n本文A\n</file>\n\n比べて");
        assert_eq!(msgs[0].images, ["iVBORw0KGgo="]);

        // 文字のない発言はファイルだけ
        let only = prepare_send_with(&s, &c.id, "", None, &[file("x.txt", "中身")], None).unwrap();
        let mut map = HashMap::new();
        map.insert(only.user_message_id.clone(), s.attachment_data_of_message(&only.user_message_id).unwrap());
        let msgs = build_messages_with("", &s.path_to(&only.user_message_id).unwrap(), &map);
        assert_eq!(msgs[0].content, "<file name=\"x.txt\">\n中身\n</file>");
        assert!(msgs[0].images.is_empty());
    }

    #[test]
    fn システムプロンプトにメモリと要約を足す() {
        assert_eq!(compose_system("sys", None, None), "sys");
        assert_eq!(compose_system("", None, Some("  ")), "");
        let all = compose_system("sys", Some("- ユーザーは猫を飼っている"), Some("前の要約"));
        assert!(all.starts_with("sys\n\n## ユーザーについて覚えていること\n"), "{all}");
        assert!(all.contains("- ユーザーは猫を飼っている\n\n## 前の会話の要約\n"), "{all}");
        assert!(all.ends_with("前の要約"), "{all}");
        assert!(compose_system("", Some("- x"), None).starts_with("## ユーザーについて覚えていること"));
    }

    #[test]
    fn メモリを使う会話を見分ける() {
        let s = Store::open_in_memory().unwrap();
        let on = Settings::default();
        let off = Settings { memory_enabled: false, ..Settings::default() };
        let chat = s.create_conversation("m", None).unwrap();
        assert!(uses_memory(&on, &chat));
        assert!(!uses_memory(&off, &chat), "全体でオフ");
        let no = s.create_conversation_with("m", None, &crate::db::ConvOptions { use_memory: false, temporary: false, ..Default::default() }).unwrap();
        assert!(!uses_memory(&on, &no), "会話でオフ");
        let temp = s.create_conversation_with("m", None, &crate::db::ConvOptions { use_memory: true, temporary: true, ..Default::default() }).unwrap();
        assert!(!uses_memory(&on, &temp), "一時チャット");
        let cmp = s.create_conversation_kind("m", None, "compare").unwrap();
        assert!(!uses_memory(&on, &cmp), "比較");
    }

    #[test]
    fn 覚えることの行を取り出す() {
        let raw = "<think>考え</think>\n- ユーザーは札幌に住んでいる。\n2. ユーザーは「Rust」を勉強中\n・ユーザーは朝型\n- ユーザーは4つ目\n";
        assert_eq!(parse_memory_lines(raw), ["ユーザーは札幌に住んでいる", "ユーザーは「Rust」を勉強中", "ユーザーは朝型"]);
        assert!(parse_memory_lines("なし").is_empty());
        assert!(parse_memory_lines("- なし\n覚えることはありません。").is_empty());
        assert!(parse_memory_lines(&format!("- ユーザーは{}", "長".repeat(120))).is_empty(), "長すぎる行は説明とみなす");
    }

    #[test]
    fn 書き起こしを収まる塊に分ける() {
        // 日本語 1 文字 1 トークンで見積もる
        assert_eq!(estimate_tokens_generous("あいう"), 3);
        assert_eq!(estimate_tokens_generous("abcde"), 2);
        let entries: Vec<String> = ["あ".repeat(40), "い".repeat(40), "う".repeat(40)].into_iter().collect();
        let chunks = chunk_transcript(&entries, 90);
        assert_eq!(chunks.len(), 2);
        assert_eq!(chunks[0], format!("{}\n\n{}", "あ".repeat(40), "い".repeat(40)));
        // 1 件が大きすぎれば文字で切る
        let big = chunk_transcript(&["え".repeat(250)], 100);
        assert_eq!(big.iter().map(|c| c.chars().count()).collect::<Vec<_>>(), [100, 100, 50]);
        assert!(chunk_transcript(&[], 100).is_empty());
    }

    #[test]
    fn 続きの題名() {
        assert_eq!(continuation_title("旅行の計画"), "旅行の計画（続き）");
        assert_eq!(continuation_title("旅行の計画（続き）"), "旅行の計画（続き2）");
        assert_eq!(continuation_title("旅行の計画（続き9）"), "旅行の計画（続き10）");
        assert_eq!(continuation_title("（続きx）"), "（続きx）（続き）");
    }

    #[test]
    fn 再生成の親を選ぶ() {
        let s = Store::open_in_memory().unwrap();
        let c = s.create_conversation("m", Some("default")).unwrap();
        let start = prepare_send(&s, &c.id, "q", None).unwrap();
        let a2 = prepare_regenerate(&s, &start.message_id).unwrap();
        let a3 = prepare_regenerate(&s, &start.user_message_id).unwrap();
        for id in [&a2, &a3] {
            assert_eq!(s.message(id).unwrap().parent_id.as_deref(), Some(start.user_message_id.as_str()));
        }
        let params: GenParams = serde_json::from_str(s.message(&a2).unwrap().params_json.as_deref().unwrap()).unwrap();
        assert_eq!(params.temperature, Some(0.7), "プリセットの値を記録する");
    }
}
