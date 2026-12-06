//! エージェントモード。会話ごとに選んだフォルダの中で、モデルが道具（ファイルの読み書き・検索・コマンド）を
//! 使いながら依頼をやり遂げる。
//!
//! 1 回の応答の流れ: モデルに履歴と道具の定義を渡す → 道具の呼び出しが来たら実行して結果を返す → を、
//! モデルが道具を呼ばずに答えるまで（最大 [`MAX_ROUNDS`] 回）繰り返す。
//! 書き換えとコマンドは、会話の設定が「毎回聞く」なら [`Approver`] で許可を待つ。
//!
//! 応答は今までどおり assistant の発言 1 件に入れ、道具の記録は agent_steps に置く。
//! 次に送るときは、記録を assistant（tool_calls）と tool の発言に戻してモデルへ渡す。

pub mod diff;
pub mod path;
pub mod tools;

use std::{collections::HashMap, future::Future, pin::Pin, sync::Arc, time::Instant};

use tokio_util::sync::CancellationToken;

use crate::{
    Result,
    chat::{SharedStore, build_messages_full, compose_system, explain_error, lock, uses_memory, MEMORY_PROMPT_BUDGET},
    db::AgentStep,
    engine::{ChatEnd, ChatEvent, ChatRequest, ChatStats, Delta, GenParams, LlmEngine, ToolCall},
    new_id, now_ms,
};
use path::Workspace;

/// 1 回の応答で道具を使うやり取りの上限
pub const MAX_ROUNDS: usize = 30;
/// プリセットに指定がないときのコンテキスト長。道具の結果で長くなるので、普通のチャットより長くする
pub const AGENT_NUM_CTX: u32 = 32768;

/// 書き換え・コマンドの許可を求める。呼んだ時点で答えの受け付けを始め、返した Future で答えを待つ
/// （画面へ知らせる前に受け付けを始めておかないと、すぐ押された答えを取りこぼす）
pub trait Approver: Send + Sync {
    fn ask(&self, step_id: &str) -> Pin<Box<dyn Future<Output = bool> + Send>>;
}

/// 常に同じ答えを返す（テスト用・すべて自動のとき）
pub struct FixedApprover(pub bool);

impl Approver for FixedApprover {
    fn ask(&self, _step_id: &str) -> Pin<Box<dyn Future<Output = bool> + Send>> {
        let v = self.0;
        Box::pin(async move { v })
    }
}

/// エージェント用のシステムプロンプト
pub fn system_prompt(workspace: &str) -> String {
    format!(
        "あなたはユーザーの PC（Windows）で動くコーディングエージェントです。道具を使ってファイルを読み、探し、書き換え、コマンドを動かして、ユーザーの依頼をやり遂げてください。

作業フォルダ: {workspace}

決まり:
- パスは作業フォルダからの相対パスで書く。作業フォルダの外には触れられない。
- 推測で答えず、まず list_dir・search・read_file で確かめる。
- 書き換える前に、必ず read_file で今の中身を読む。一部の変更は edit_file（old_text は今の中身からそのまま写し、1 か所だけに一致させる）、新しいファイルや全体の書き直しは write_file を使う。
- コマンドは cmd で動く（PowerShell が要るときは shell に \"powershell\" を指定する）。対話を求めるコマンドや、終わらないサーバーは動かさない。
- 書き換えたら、できればテストやビルドのコマンドで確かめる。
- ユーザーが道具の実行を拒否したら、同じことを繰り返さず、別のやり方を考えるかユーザーに確かめる。
- 終わったら、何をしたか・何を確かめたかを日本語で短く報告する。確かめていないことを「できた」と言わない。"
    )
}

/// 応答の入れ物 `message_id` に、エージェントとして応答する。結果は DB と `on_event` の両方へ流す
pub async fn run(
    store: &SharedStore,
    engine: Arc<dyn LlmEngine>,
    message_id: &str,
    keep_alive: Option<String>,
    approver: &dyn Approver,
    on_event: &mut (dyn FnMut(ChatEvent) + Send),
    cancel: &CancellationToken,
) -> Result<Option<ChatStats>> {
    let prepared = {
        let s = lock(store);
        prepare(&s, message_id, keep_alive)
    };
    let (mut req, ws, conversation_id) = match prepared {
        Ok(v) => v,
        Err(e) => {
            let _ = lock(store).discard_empty_assistant(message_id);
            on_event(ChatEvent::Error { message: e.to_string() });
            return Ok(None);
        }
    };

    let mut thinking = String::new();
    let mut total = ChatStats::default();
    let mut steps_saved = 0usize;
    let started = Instant::now();

    for round in 0..MAX_ROUNDS {
        let mut text = String::new();
        let mut calls: Vec<ToolCall> = Vec::new();
        let result = {
            let mut sink = |d: Delta| match d {
                Delta::Token(t) => {
                    text.push_str(&t);
                    on_event(ChatEvent::Token { text: t });
                }
                Delta::Thinking(t) => {
                    thinking.push_str(&t);
                    on_event(ChatEvent::Thinking { text: t });
                }
                Delta::ToolCall(c) => calls.push(c),
            };
            engine.chat_stream(req.clone(), &mut sink, cancel).await
        };
        let end: ChatEnd = match result {
            Ok(end) => end,
            Err(e) => {
                let s = lock(store);
                if text.is_empty() && thinking.is_empty() && steps_saved == 0 {
                    s.discard_empty_assistant(message_id)?;
                } else {
                    s.finish_message(message_id, &text, &thinking, &total, true)?;
                }
                drop(s);
                on_event(ChatEvent::Error { message: explain_error(&e.to_string()) });
                return Ok(None);
            }
        };
        add_stats(&mut total, &end.stats);
        if end.cancelled || calls.is_empty() {
            // 道具を呼ばずに答えた（または止めた）。この回の文が応答の本文
            let stopped = end.cancelled || end.stats.limit_reached;
            total.duration_ms = started.elapsed().as_millis() as u64;
            lock(store).finish_message(message_id, &text, &thinking, &total, stopped)?;
            on_event(ChatEvent::Done { stats: total.clone(), stopped });
            return Ok(Some(total));
        }

        // この回の文は、道具を呼ぶ前の前置きとして記録に移す
        let mut asked = crate::engine::ChatMessage::new("assistant", text.clone());
        asked.tool_calls = calls.clone();
        req.messages.push(asked);
        let _ = lock(store).save_partial(message_id, "", &thinking);
        for (position, call) in calls.into_iter().enumerate() {
            let mut step = AgentStep {
                id: new_id(),
                message_id: message_id.to_string(),
                round: round as i64,
                position: position as i64,
                preface: if position == 0 { text.clone() } else { String::new() },
                tool: call.function.name.clone(),
                args: call.function.arguments.clone(),
                preview: None,
                result: String::new(),
                status: "running".into(),
                created_at: now_ms(),
            };
            let stop = run_step(store, &ws, &conversation_id, &mut step, approver, on_event, cancel).await;
            lock(store).insert_step(&step)?;
            steps_saved += 1;
            on_event(ChatEvent::Step { step: step.clone() });
            let mut result = crate::engine::ChatMessage::new("tool", step.result.clone());
            result.tool_name = Some(step.tool.clone());
            req.messages.push(result);
            if stop {
                total.duration_ms = started.elapsed().as_millis() as u64;
                lock(store).finish_message(message_id, "", &thinking, &total, true)?;
                on_event(ChatEvent::Done { stats: total.clone(), stopped: true });
                return Ok(Some(total));
            }
        }
    }

    let note = format!("（道具を使う回数が上限の {MAX_ROUNDS} 回に達したので止めました。続けるときは「続けて」と送ってください）");
    on_event(ChatEvent::Token { text: note.clone() });
    total.duration_ms = started.elapsed().as_millis() as u64;
    lock(store).finish_message(message_id, &note, &thinking, &total, true)?;
    on_event(ChatEvent::Done { stats: total.clone(), stopped: true });
    Ok(Some(total))
}

/// 道具を 1 つ動かす（必要なら許可を待つ）。`step` に結果と状態を書く。止められたら true
async fn run_step(
    store: &SharedStore,
    ws: &Workspace,
    conversation_id: &str,
    step: &mut AgentStep,
    approver: &dyn Approver,
    on_event: &mut (dyn FnMut(ChatEvent) + Send),
    cancel: &CancellationToken,
) -> bool {
    if tools::needs_approval(&step.tool) {
        match tools::preview(ws, &step.tool, &step.args) {
            Ok(p) => step.preview = Some(p),
            Err(e) => {
                step.status = "error".into();
                step.result = format!("エラー: {e}");
                return false;
            }
        }
        // 「すべて自動」は送信の途中でも切り替えられるので、そのつど読む
        let auto = lock(store).conversation(conversation_id).map(|c| c.agent_auto).unwrap_or(false);
        if !auto {
            let answer = approver.ask(&step.id);
            step.status = "pending".into();
            on_event(ChatEvent::Step { step: step.clone() });
            let allowed = tokio::select! {
                a = answer => a,
                _ = cancel.cancelled() => {
                    step.status = "cancelled".into();
                    step.result = "ユーザーが応答を止めました".into();
                    return true;
                }
            };
            if !allowed {
                step.status = "denied".into();
                step.result = "ユーザーがこの操作を拒否しました。同じ操作を繰り返さず、別のやり方を考えるか、ユーザーに確かめてください".into();
                return false;
            }
        }
    }
    step.status = "running".into();
    on_event(ChatEvent::Step { step: step.clone() });
    match tools::execute(ws, &step.tool, &step.args, cancel).await {
        Ok(out) => {
            step.status = "done".into();
            step.result = out;
        }
        Err(e) if cancel.is_cancelled() => {
            step.status = "cancelled".into();
            step.result = format!("ユーザーが応答を止めました（{e}）");
            return true;
        }
        Err(e) => {
            step.status = "error".into();
            step.result = format!("エラー: {e}");
        }
    }
    false
}

fn add_stats(total: &mut ChatStats, s: &ChatStats) {
    // 最後の回のプロンプトの長さが、今のコンテキストの使用量
    if s.prompt_tokens > 0 {
        total.prompt_tokens = s.prompt_tokens + s.completion_tokens;
    }
    total.completion_tokens += s.completion_tokens;
    if s.tps > 0.0 {
        total.tps = s.tps;
    }
    total.limit_reached |= s.limit_reached;
}

/// 送る内容を組み立てる。（要求, 作業フォルダ, 会話 ID）
fn prepare(s: &crate::db::Store, message_id: &str, keep_alive: Option<String>) -> Result<(ChatRequest, Workspace, String)> {
    let m = s.message(message_id)?;
    let conv = s.conversation(&m.conversation_id)?;
    let dir = conv.workspace.clone().ok_or_else(|| crate::Error::Invalid("この会話はエージェントモードではありません".into()))?;
    let ws = Workspace::open(&dir)?;
    let parent = m.parent_id.clone().ok_or_else(|| crate::Error::Invalid("発言のない応答です".into()))?;
    let path = s.path_to(&parent)?;
    let mut attachments = HashMap::new();
    let mut steps = HashMap::new();
    for pm in &path {
        if pm.role == "user" {
            let list = s.attachment_data_of_message(&pm.id)?;
            if !list.is_empty() {
                attachments.insert(pm.id.clone(), list);
            }
        } else {
            let list = s.steps_of_message(&pm.id)?;
            if !list.is_empty() {
                steps.insert(pm.id.clone(), list);
            }
        }
    }
    let mut params: GenParams = m.params_json.as_deref().and_then(|j| serde_json::from_str(j).ok()).unwrap_or_default();
    params.num_ctx.get_or_insert(AGENT_NUM_CTX);
    let (system, _) = s.generation_params(conv.preset_id.as_deref())?;
    let memory = if uses_memory(&s.settings()?, &conv) { s.memory_prompt(MEMORY_PROMPT_BUDGET)? } else { None };
    let mut system = compose_system(&system, memory.as_deref(), conv.handoff_summary.as_deref());
    let agent = system_prompt(&ws.display(ws.root()));
    system = if system.is_empty() { agent } else { format!("{agent}\n\n{system}") };
    let model = m.model.clone().unwrap_or(conv.model);
    let req = ChatRequest {
        model,
        messages: build_messages_full(&system, &path, &attachments, &steps),
        params,
        keep_alive,
        tools: Some(tools::definitions()),
    };
    Ok((req, ws, m.conversation_id))
}
