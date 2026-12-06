// このファイルは scratchpad の gendispatch.js で Deneb の lib.rs から作った（2026-12-07）。命令を足したら、同じ形で足す。
//! 画面からの命令を名前で呼び分ける（Tauri の generate_handler の代わり）。

use super::*;
use serde::de::DeserializeOwned;
use serde_json::Value;
use tokio::sync::mpsc;

/// 画面の引数を読む（ないときは null として読む。Option の引数は None になる）
fn arg<T: DeserializeOwned>(args: &Value, name: &str) -> Result<T, String> {
    serde_json::from_value(args.get(name).cloned().unwrap_or(Value::Null))
        .map_err(|e| format!("引数 {name} を読めません: {e}"))
}

fn ok<T: serde::Serialize>(v: T) -> Result<Value, String> {
    serde_json::to_value(v).map_err(|e| e.to_string())
}

fn bytes(r: tauri::ipc::Response) -> Result<Value, String> {
    use base64::Engine;
    Ok(Value::String(
        base64::engine::general_purpose::STANDARD.encode(r.0),
    ))
}

/// 命令の名前の一覧（試験と、知らない名前を断るのに使う）
pub const COMMANDS: &[&str] = &[
    "app_status",
    "engine_health",
    "engine_start",
    "models_dir_get",
    "models_dir_change",
    "app_force_quit",
    "chat_send",
    "chat_regenerate",
    "chat_handoff",
    "chat_handoff_cancel",
    "file_read",
    "attachment_get",
    "memory_list",
    "memory_add",
    "memory_update",
    "memory_delete",
    "memory_clear",
    "agent_approve",
    "chat_stop",
    "conv_create",
    "conv_list",
    "conv_get",
    "conv_search",
    "conv_update",
    "conv_delete",
    "conv_restore",
    "conv_delete_forever",
    "conv_switch_branch",
    "conv_tags",
    "conv_export",
    "model_list",
    "model_show",
    "model_ps",
    "model_pull",
    "model_pull_cancel",
    "model_delete",
    "hf_search",
    "hf_files",
    "net_activity",
    "ollama_setup_latest",
    "ollama_setup_install",
    "vram_estimate",
    "gpu_info",
    "preset_list",
    "preset_save",
    "preset_delete",
    "preset_for_model",
    "preset_export",
    "preset_import",
    "settings_get",
    "settings_set",
    "compare_start",
    "compare_list",
    "compare_verdict",
    "compare_delete",
    "bench_suites",
    "bench_start",
    "bench_stop",
    "bench_list",
    "bench_detail",
    "bench_score",
    "bench_delete",
    "kiln_send",
    "kiln_outbox",
    "data_backup",
    "data_backup_to_hub",
    "data_move",
    "lock_unlock",
    "lock_set",
    "lock_clear",
    "ollama_setup_status",
    "ollama_setup_cancel",
];

/// 命令を動かす。流す知らせ（Channel）は tx に入る。知らない名前は Err
pub async fn invoke(
    app: &AppHandle,
    cmd: &str,
    args: Value,
    tx: mpsc::UnboundedSender<Value>,
) -> Result<Value, String> {
    let state = app
        .try_state::<AppState>()
        .map(|s| s.arc())
        .ok_or_else(|| "Deneb を開けていません".to_string())?;
    let _ = &tx;
    match cmd {
        "app_status" => ok(app_status(app.clone(), State::from_arc(state.clone()))?),
        "engine_health" => ok(engine_health(State::from_arc(state.clone())).await?),
        "engine_start" => ok(engine_start(State::from_arc(state.clone())).await?),
        "models_dir_get" => ok(models_dir_get(State::from_arc(state.clone()))?),
        "models_dir_change" => {
            let path: Option<String> = arg(&args, "path")?;
            let move_existing: bool = arg(&args, "moveExisting")?;
            ok(models_dir_change(
                State::from_arc(state.clone()),
                path,
                move_existing,
                Channel::new("channel", tx.clone()),
            )
            .await?)
        }
        "app_force_quit" => {
            app_force_quit(app.clone());
            Ok(Value::Null)
        }
        "chat_send" => {
            let conversation_id: String = arg(&args, "conversationId")?;
            let content: String = arg(&args, "content")?;
            let parent_id: Option<String> = arg(&args, "parentId")?;
            let attachments: Option<Vec<NewAttachment>> = arg(&args, "attachments")?;
            let attachments_from: Option<String> = arg(&args, "attachmentsFrom")?;
            ok(chat_send(
                app.clone(),
                State::from_arc(state.clone()),
                conversation_id,
                content,
                parent_id,
                attachments,
                attachments_from,
                Channel::new("channel", tx.clone()),
            )?)
        }
        "chat_regenerate" => {
            let message_id: String = arg(&args, "messageId")?;
            ok(chat_regenerate(
                app.clone(),
                State::from_arc(state.clone()),
                message_id,
                Channel::new("channel", tx.clone()),
            )?)
        }
        "chat_handoff" => {
            let conversation_id: String = arg(&args, "conversationId")?;
            ok(chat_handoff(
                State::from_arc(state.clone()),
                conversation_id,
                Channel::new("channel", tx.clone()),
            )
            .await?)
        }
        "chat_handoff_cancel" => {
            let conversation_id: String = arg(&args, "conversationId")?;
            {
                chat_handoff_cancel(State::from_arc(state.clone()), conversation_id);
                Ok(Value::Null)
            }
        }
        "file_read" => {
            let path: String = arg(&args, "path")?;
            bytes(file_read(path)?)
        }
        "attachment_get" => {
            let id: String = arg(&args, "id")?;
            ok(attachment_get(State::from_arc(state.clone()), id)?)
        }
        "memory_list" => ok(memory_list(State::from_arc(state.clone()))?),
        "memory_add" => {
            let content: String = arg(&args, "content")?;
            ok(memory_add(State::from_arc(state.clone()), content)?)
        }
        "memory_update" => {
            let id: String = arg(&args, "id")?;
            let content: String = arg(&args, "content")?;
            ok(memory_update(State::from_arc(state.clone()), id, content)?)
        }
        "memory_delete" => {
            let id: String = arg(&args, "id")?;
            ok(memory_delete(State::from_arc(state.clone()), id)?)
        }
        "memory_clear" => ok(memory_clear(State::from_arc(state.clone()))?),
        "agent_approve" => {
            let step_id: String = arg(&args, "stepId")?;
            let allow: bool = arg(&args, "allow")?;
            ok(agent_approve(
                State::from_arc(state.clone()),
                step_id,
                allow,
            )?)
        }
        "chat_stop" => {
            let message_id: String = arg(&args, "messageId")?;
            {
                chat_stop(State::from_arc(state.clone()), message_id);
                Ok(Value::Null)
            }
        }
        "conv_create" => {
            let model: String = arg(&args, "model")?;
            let preset_id: Option<String> = arg(&args, "presetId")?;
            let temporary: Option<bool> = arg(&args, "temporary")?;
            let use_memory: Option<bool> = arg(&args, "useMemory")?;
            let workspace: Option<String> = arg(&args, "workspace")?;
            let agent_auto: Option<bool> = arg(&args, "agentAuto")?;
            ok(conv_create(
                State::from_arc(state.clone()),
                model,
                preset_id,
                temporary,
                use_memory,
                workspace,
                agent_auto,
            )?)
        }
        "conv_list" => {
            let filter: ConvFilter = arg(&args, "filter")?;
            ok(conv_list(State::from_arc(state.clone()), filter)?)
        }
        "conv_get" => {
            let id: String = arg(&args, "id")?;
            ok(conv_get(State::from_arc(state.clone()), id)?)
        }
        "conv_search" => {
            let query: String = arg(&args, "query")?;
            ok(conv_search(State::from_arc(state.clone()), query)?)
        }
        "conv_update" => {
            let id: String = arg(&args, "id")?;
            let patch: ConvPatch = arg(&args, "patch")?;
            ok(conv_update(State::from_arc(state.clone()), id, patch)?)
        }
        "conv_delete" => {
            let id: String = arg(&args, "id")?;
            ok(conv_delete(State::from_arc(state.clone()), id)?)
        }
        "conv_restore" => {
            let id: String = arg(&args, "id")?;
            ok(conv_restore(State::from_arc(state.clone()), id)?)
        }
        "conv_delete_forever" => {
            let id: String = arg(&args, "id")?;
            ok(conv_delete_forever(State::from_arc(state.clone()), id)?)
        }
        "conv_switch_branch" => {
            let message_id: String = arg(&args, "messageId")?;
            ok(conv_switch_branch(
                State::from_arc(state.clone()),
                message_id,
            )?)
        }
        "conv_tags" => ok(conv_tags(State::from_arc(state.clone()))?),
        "conv_export" => {
            let id: String = arg(&args, "id")?;
            let format: String = arg(&args, "format")?;
            let path: String = arg(&args, "path")?;
            ok(conv_export(
                State::from_arc(state.clone()),
                id,
                format,
                path,
            )?)
        }
        "model_list" => ok(model_list(State::from_arc(state.clone())).await?),
        "model_show" => {
            let name: String = arg(&args, "name")?;
            ok(model_show(State::from_arc(state.clone()), name).await?)
        }
        "model_ps" => ok(model_ps(State::from_arc(state.clone())).await?),
        "model_pull" => {
            let name: String = arg(&args, "name")?;
            ok(model_pull(
                app.clone(),
                State::from_arc(state.clone()),
                name,
                Channel::new("channel", tx.clone()),
            )
            .await?)
        }
        "model_pull_cancel" => {
            let name: String = arg(&args, "name")?;
            {
                model_pull_cancel(State::from_arc(state.clone()), name);
                Ok(Value::Null)
            }
        }
        "model_delete" => {
            let name: String = arg(&args, "name")?;
            ok(model_delete(State::from_arc(state.clone()), name).await?)
        }
        "hf_search" => {
            let query: String = arg(&args, "query")?;
            ok(hf_search(app.clone(), query).await?)
        }
        "hf_files" => {
            let repo: String = arg(&args, "repo")?;
            ok(hf_files(app.clone(), repo).await?)
        }
        "net_activity" => ok(net_activity(app.clone())),
        "ollama_setup_latest" => ok(ollama_setup_latest_tracked(app.clone()).await?),
        "ollama_setup_install" => ok(ollama_setup_install_tracked(app.clone()).await?),
        "vram_estimate" => {
            let model_ref: ModelRef = arg(&args, "modelRef")?;
            let n_ctx: u64 = arg(&args, "nCtx")?;
            ok(vram_estimate(State::from_arc(state.clone()), model_ref, n_ctx).await?)
        }
        "gpu_info" => ok(gpu_info(State::from_arc(state.clone()))?),
        "preset_list" => ok(preset_list(State::from_arc(state.clone()))?),
        "preset_save" => {
            let id: Option<String> = arg(&args, "id")?;
            let input: PresetInput = arg(&args, "input")?;
            ok(preset_save(State::from_arc(state.clone()), id, input)?)
        }
        "preset_delete" => {
            let id: String = arg(&args, "id")?;
            ok(preset_delete(State::from_arc(state.clone()), id)?)
        }
        "preset_for_model" => {
            let model: String = arg(&args, "model")?;
            ok(preset_for_model(State::from_arc(state.clone()), model)?)
        }
        "preset_export" => {
            let path: String = arg(&args, "path")?;
            ok(preset_export(State::from_arc(state.clone()), path)?)
        }
        "preset_import" => {
            let path: String = arg(&args, "path")?;
            ok(preset_import(State::from_arc(state.clone()), path)?)
        }
        "settings_get" => ok(settings_get(State::from_arc(state.clone()))?),
        "settings_set" => {
            let settings: Settings = arg(&args, "settings")?;
            ok(settings_set(
                app.clone(),
                State::from_arc(state.clone()),
                settings,
            )?)
        }
        "compare_start" => {
            let prompt: String = arg(&args, "prompt")?;
            let left_model: String = arg(&args, "leftModel")?;
            let right_model: String = arg(&args, "rightModel")?;
            let preset_id: Option<String> = arg(&args, "presetId")?;
            ok(compare_start(
                app.clone(),
                State::from_arc(state.clone()),
                prompt,
                left_model,
                right_model,
                preset_id,
                Channel::new("left", tx.clone()),
                Channel::new("right", tx.clone()),
            )
            .await?)
        }
        "compare_list" => ok(compare_list(State::from_arc(state.clone()))?),
        "compare_verdict" => {
            let run_id: String = arg(&args, "runId")?;
            let verdict: Option<String> = arg(&args, "verdict")?;
            let note: Option<String> = arg(&args, "note")?;
            ok(compare_verdict(
                State::from_arc(state.clone()),
                run_id,
                verdict,
                note,
            )?)
        }
        "compare_delete" => {
            let run_id: String = arg(&args, "runId")?;
            ok(compare_delete(State::from_arc(state.clone()), run_id)?)
        }
        "bench_suites" => ok(bench_suites(State::from_arc(state.clone()))?),
        "bench_start" => {
            let suite_id: String = arg(&args, "suiteId")?;
            let model: String = arg(&args, "model")?;
            ok(bench_start(
                app.clone(),
                State::from_arc(state.clone()),
                suite_id,
                model,
                Channel::new("channel", tx.clone()),
            )?)
        }
        "bench_stop" => {
            bench_stop(State::from_arc(state.clone()));
            Ok(Value::Null)
        }
        "bench_list" => ok(bench_list(State::from_arc(state.clone()))?),
        "bench_detail" => {
            let run_id: String = arg(&args, "runId")?;
            ok(bench_detail(State::from_arc(state.clone()), run_id)?)
        }
        "bench_score" => {
            let result_id: String = arg(&args, "resultId")?;
            let score: Option<i64> = arg(&args, "score")?;
            ok(bench_score(
                State::from_arc(state.clone()),
                result_id,
                score,
            )?)
        }
        "bench_delete" => {
            let run_id: String = arg(&args, "runId")?;
            ok(bench_delete(State::from_arc(state.clone()), run_id)?)
        }
        "kiln_send" => {
            let prompt: String = arg(&args, "prompt")?;
            let model: Option<String> = arg(&args, "model")?;
            let conversation_id: Option<String> = arg(&args, "conversationId")?;
            ok(kiln_send(
                State::from_arc(state.clone()),
                prompt,
                model,
                conversation_id,
            )?)
        }
        "kiln_outbox" => ok(kiln_outbox(State::from_arc(state.clone()))?),
        "data_backup" => {
            let path: String = arg(&args, "path")?;
            ok(data_backup(State::from_arc(state.clone()), path)?)
        }
        "data_backup_to_hub" => {
            let stamp: String = arg(&args, "stamp")?;
            ok(data_backup_to_hub(
                app.clone(),
                State::from_arc(state.clone()),
                stamp,
            )?)
        }
        "data_move" => {
            let path: String = arg(&args, "path")?;
            ok(data_move(State::from_arc(state.clone()), path)?)
        }
        "lock_unlock" => {
            let code: String = arg(&args, "code")?;
            ok(lock_unlock(State::from_arc(state.clone()), code)?)
        }
        "lock_set" => {
            let current: Option<String> = arg(&args, "current")?;
            let code: String = arg(&args, "code")?;
            ok(lock_set(State::from_arc(state.clone()), current, code)?)
        }
        "lock_clear" => {
            let current: String = arg(&args, "current")?;
            ok(lock_clear(State::from_arc(state.clone()), current)?)
        }
        "ollama_setup_status" => ok(tool_install::ollama_setup_status()),
        "ollama_setup_cancel" => {
            tool_install::ollama_setup_cancel();
            Ok(Value::Null)
        }
        _ => Err(format!("知らない命令です: {cmd}")),
    }
}
