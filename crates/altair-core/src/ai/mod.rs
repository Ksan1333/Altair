//! モデルの能力・選び方（`docs/AI_SYSTEM.md`）。判定は Rust で決定論的に行い、モデル自身に決めさせない

pub mod capability;
pub mod events;
pub mod ollama;
pub mod router;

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

/// 調子を見る長さ（中継の記録のこの間の分）
const HEALTH_WINDOW_MS: i64 = 10 * 60 * 1000;

/// Model Router に頼む（今の能力の表・料金表・今月の残り・モデルの調子を集めて決める）。記録はしない（[`record`]）
pub fn route(
    app: &AppState,
    kind: router::Kind,
    local_only: bool,
    preferred: Option<&str>,
) -> router::Decision {
    let now = crate::now_ms();
    let table = models(app);
    let s = app.settings();
    let prices = crate::pricing::price_table(&s.prices);
    let (y, m) = crate::clock::month_jst(now);
    let (from, to) = crate::clock::month_range_jst(y, m);
    // 円の換算が正しくなければ、今月の残りは分からない（有料のモデルを使わない）
    let month_left_yen = (s.yen_per_usd.is_finite() && s.yen_per_usd > 0.0)
        .then(|| app.store.api_usd_between(from, to).ok())
        .flatten()
        .map(|usd| f64::from(s.budget.monthly_yen) - usd * s.yen_per_usd);
    let health = router::health_of(
        &app.store
            .recent_calls(now - HEALTH_WINDOW_MS)
            .unwrap_or_default(),
    );
    router::decide(
        &router::Request {
            kind,
            local_only,
            preferred,
        },
        &router::World {
            table: &table,
            prices: &prices,
            month_left_yen,
            health: &health,
            default_model: crate::opencode::config::DEFAULT_MODEL,
        },
    )
}

/// 判断を残す（分析のため。中身は持たない）
pub fn record(
    app: &AppState,
    d: &router::Decision,
    task_id: Option<&str>,
    conversation_id: Option<&str>,
) {
    if let Err(e) = app
        .store
        .add_routing_decision(crate::now_ms(), d, task_id, conversation_id)
    {
        tracing::warn!("モデルの判断を残せません: {e}");
    }
}

/// 会話の付き物（題名・記憶の候補）を作るモデル。会話でローカルのモデルを使ったなら、そのローカルのモデル
/// （ローカルで話したことを、題名や記憶のために外のモデルへ送らない。2026-12-04 の確かめで、題名が DeepSeek に送られていた）。
/// そうでなければふだんのモデル
pub fn side_model(app: &AppState, conversation_id: &str) -> String {
    let used_local = app
        .store
        .messages(conversation_id)
        .unwrap_or_default()
        .iter()
        .rev()
        .filter_map(|m| m.model.clone())
        .find(|m| m.starts_with("local/"));
    // ローカルのモデルで話した会話・外へ出さない会話は、外のモデルを候補に入れない（Model Router。段階 5）
    let local_only = used_local.is_some() || crate::memory::local_only(app, conversation_id);
    let d = route(app, router::Kind::Side, local_only, used_local.as_deref());
    record(app, &d, None, Some(conversation_id));
    d.chosen.or(used_local).unwrap_or_else(|| {
        if local_only {
            // ローカルで使えるモデルがなければ、外へ送らずに断らせる（中継の境目で止まる名前にしない）
            String::new()
        } else {
            crate::opencode::config::DEFAULT_MODEL.to_string()
        }
    })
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
