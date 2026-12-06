//! 会話の書き出し（F-CONV-06）。Markdown は表示中の分岐、JSON は分岐をすべて含める。

use serde_json::json;

use crate::{Result, db::Store};

pub fn to_markdown(store: &Store, id: &str) -> Result<String> {
    let d = store.conversation_detail(id)?;
    let mut out = format!("# {}\n\n- モデル: {}\n", d.conversation.title, d.conversation.model);
    if !d.conversation.tags.is_empty() {
        out.push_str(&format!("- タグ: {}\n", d.conversation.tags.join(", ")));
    }
    if let Some(ws) = d.conversation.workspace.as_deref() {
        out.push_str(&format!("- 作業フォルダ（エージェントモード）: {ws}\n"));
    }
    if let Some(summary) = d.conversation.handoff_summary.as_deref() {
        out.push_str(&format!("\n## 前の会話の要約\n\n{}\n", summary.trim_end()));
    }
    out.push('\n');
    for pm in &d.messages {
        let m = &pm.message;
        let who = match m.role.as_str() {
            "user" => "ユーザー".to_string(),
            "assistant" => m.model.clone().unwrap_or_else(|| "アシスタント".into()),
            other => other.to_string(),
        };
        out.push_str(&format!("## {who}\n\n"));
        if !pm.attachments.is_empty() {
            let names: Vec<&str> = pm.attachments.iter().map(|a| a.name.as_str()).collect();
            out.push_str(&format!("（添付: {}）\n\n", names.join("、")));
        }
        for s in &pm.steps {
            if !s.preface.trim().is_empty() {
                out.push_str(&format!("{}\n\n", s.preface.trim_end()));
            }
            out.push_str(&format!("> 道具 `{}`（{}）: `{}`\n", s.tool, step_status(&s.status), s.args));
            for line in s.result.lines().take(20) {
                out.push_str(&format!("> {line}\n"));
            }
            out.push('\n');
        }
        if !m.content.trim().is_empty() {
            out.push_str(&format!("{}\n\n", m.content.trim_end()));
        }
        if m.stopped {
            out.push_str("（途中で停止）\n\n");
        }
    }
    Ok(out)
}

fn step_status(status: &str) -> &str {
    match status {
        "done" => "実行",
        "denied" => "拒否",
        "error" => "エラー",
        "cancelled" => "停止",
        other => other,
    }
}

/// 添付は名前と種類だけを書く（画像やファイルの中身は入れない）。エージェントモードの道具の記録は含める
pub fn to_json(store: &Store, id: &str) -> Result<String> {
    let conversation = store.conversation(id)?;
    let messages = store.messages_of(id)?;
    let steps: Vec<_> = store.steps_of_conversation(id)?.into_values().flatten().collect();
    let attachments: Vec<_> = store
        .attachments_of_conversation(id)?
        .into_values()
        .flatten()
        .map(|a| json!({"messageId": a.message_id, "kind": a.kind, "name": a.name, "mime": a.mime, "size": a.size}))
        .collect();
    Ok(serde_json::to_string_pretty(&json!({
        "app": "Deneb",
        "version": 1,
        "conversation": conversation,
        "messages": messages,
        "attachments": attachments,
        "agentSteps": steps,
    }))?)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{chat, db::ConvPatch, engine::ChatStats};

    #[test]
    fn 書き出しの内容() {
        let mut s = Store::open_in_memory().unwrap();
        let c = s.create_conversation("qwen", None).unwrap();
        s.update_conversation(&c.id, &ConvPatch { title: Some("題".into()), tags: Some(vec!["t".into()]), ..Default::default() }).unwrap();
        let start = chat::prepare_send(&s, &c.id, "質問", None).unwrap();
        s.finish_message(&start.message_id, "回答", "", &ChatStats::default(), true).unwrap();
        let other = chat::prepare_regenerate(&s, &start.message_id).unwrap();
        s.finish_message(&other, "別の回答", "", &ChatStats::default(), false).unwrap();

        let md = to_markdown(&s, &c.id).unwrap();
        assert!(md.starts_with("# 題\n"), "{md}");
        assert!(md.contains("## ユーザー\n\n質問") && md.contains("## qwen\n\n別の回答"), "{md}");
        assert!(!md.contains("\n回答"), "表示中でない分岐は入らない: {md}");

        let v: serde_json::Value = serde_json::from_str(&to_json(&s, &c.id).unwrap()).unwrap();
        assert_eq!(v["messages"].as_array().unwrap().len(), 3, "分岐をすべて含む");
        assert_eq!(v["conversation"]["title"], "題");

        s.switch_branch(&start.message_id).unwrap();
        assert!(to_markdown(&s, &c.id).unwrap().contains("（途中で停止）"));
    }

    #[test]
    fn エージェントの道具の記録も書き出す() {
        let s = Store::open_in_memory().unwrap();
        let opts = crate::db::ConvOptions { workspace: Some("C:\\work".into()), ..Default::default() };
        let c = s.create_conversation_with("qwen", None, &opts).unwrap();
        let start = chat::prepare_send(&s, &c.id, "一覧して", None).unwrap();
        s.insert_step(&crate::db::AgentStep {
            id: "s1".into(),
            message_id: start.message_id.clone(),
            round: 0,
            position: 0,
            preface: "見ます。".into(),
            tool: "list_dir".into(),
            args: json!({"path": "."}),
            preview: None,
            result: "src/\nREADME.md".into(),
            status: "done".into(),
            created_at: 0,
        })
        .unwrap();
        s.finish_message(&start.message_id, "2 件ありました", "", &ChatStats::default(), false).unwrap();
        let md = to_markdown(&s, &c.id).unwrap();
        assert!(md.contains("作業フォルダ（エージェントモード）: C:\\work"), "{md}");
        assert!(md.contains("見ます。\n\n> 道具 `list_dir`（実行）: `{\"path\":\".\"}`\n> src/\n> README.md\n\n2 件ありました"), "{md}");
        let v: serde_json::Value = serde_json::from_str(&to_json(&s, &c.id).unwrap()).unwrap();
        assert_eq!(v["agentSteps"][0]["tool"], "list_dir");
    }
}
