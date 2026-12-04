//! モデルの能力・選び方（`docs/AI_SYSTEM.md`）。判定は Rust で決定論的に行い、モデル自身に決めさせない

pub mod capability;
pub mod events;
pub mod ollama;

use crate::server::AppState;
use capability::{ModelCaps, Needs, Reject};
use std::collections::BTreeMap;

/// 今の能力の表（既定の表に、DB に残した提供元・試しの記録を重ねる）
pub fn models(app: &AppState) -> BTreeMap<String, ModelCaps> {
    let layers = app.store.model_caps_layers().unwrap_or_else(|e| {
        tracing::warn!("能力の記録を読めません: {e}");
        Vec::new()
    });
    capability::registry(&layers, crate::now_ms())
}

/// 能力の表で判定する。表にないモデルは何も分からないとして判定する（分からないものを使ってよいことにしない）
pub fn judge_in(table: &BTreeMap<String, ModelCaps>, id: &str, needs: &Needs) -> Vec<Reject> {
    match table.get(id) {
        Some(m) => capability::judge(m, needs),
        None => capability::judge(&ModelCaps::new(id), needs),
    }
}

/// 作業に使えるローカルのモデル。窓が長いもの、同じなら名前の順（決定論的に選ぶ）
pub fn local_for_task(table: &BTreeMap<String, ModelCaps>) -> Option<String> {
    let needs = capability::task_needs(true);
    let mut ok: Vec<&ModelCaps> = table
        .values()
        .filter(|m| m.location == capability::Location::Local)
        .filter(|m| capability::judge(m, &needs).is_empty())
        .collect();
    ok.sort_by(|a, b| {
        b.context_tokens
            .value
            .cmp(&a.context_tokens.value)
            .then_with(|| a.id.cmp(&b.id))
    });
    ok.first().map(|m| m.id.clone())
}

/// 会話の付き物（題名・記憶の候補）を作るモデル。会話でローカルのモデルを使ったなら、そのローカルのモデル
/// （ローカルで話したことを、題名や記憶のために外のモデルへ送らない。2026-12-04 の確かめで、題名が DeepSeek に送られていた）。
/// そうでなければふだんのモデル
pub fn side_model(app: &AppState, conversation_id: &str) -> String {
    app.store
        .messages(conversation_id)
        .unwrap_or_default()
        .iter()
        .rev()
        .filter_map(|m| m.model.as_deref())
        .find(|m| m.starts_with("local/"))
        .map_or_else(
            || crate::opencode::config::DEFAULT_MODEL.to_string(),
            str::to_string,
        )
}

/// 外したわけを 1 つの文にする
pub fn reasons(r: &[Reject]) -> String {
    r.iter().map(|x| x.text()).collect::<Vec<_>>().join("・")
}

#[cfg(test)]
mod tests {
    use super::capability::{Fact, Source, registry};
    use super::*;

    fn local(id: &str, ctx: u32, tools: Source) -> ModelCaps {
        ModelCaps {
            tool_calling: Fact::known(true, tools, Some(1)),
            context_tokens: Fact::known(ctx, Source::Provider, Some(1)),
            ..ModelCaps::new(&format!("local/{id}"))
        }
    }

    #[test]
    fn 作業に使うローカルのモデルは条件を満たすものから窓の長い順に選ぶ() {
        let t = registry(
            &[
                local("qwen3:8b", 4096, Source::Provider),
                local("altair-a:32k", 32_768, Source::Provider),
                local("altair-b:64k", 65_536, Source::Docs),
                local("altair-c:32k", 32_768, Source::Probe),
            ],
            1,
        );
        // 4096 は窓が足りない。b は道具を確かめていない（文書の宣言だけ）。a と c は同じ長さなので名前の順
        assert_eq!(local_for_task(&t).as_deref(), Some("local/altair-a:32k"));
        assert_eq!(local_for_task(&registry(&[], 1)), None);
    }

    #[test]
    fn 表にないモデルは分からないとして外す() {
        let t = registry(&[], 1);
        let r = judge_in(&t, "openrouter/x:free", &capability::task_needs(false));
        assert!(r.contains(&Reject::Unknown(capability::Cap::ToolCalling)));
        assert!(
            judge_in(
                &t,
                "deepseek/deepseek-flash",
                &capability::task_needs(false)
            )
            .is_empty()
        );
        assert_eq!(
            reasons(&[
                Reject::Unknown(capability::Cap::ToolCalling),
                Reject::Lacks(capability::Cap::Context)
            ]),
            "道具の呼び出しが分かりません・窓の長さが足りません"
        );
    }
}
