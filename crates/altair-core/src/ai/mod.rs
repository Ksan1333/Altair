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
    no_training: bool,
) -> router::Decision {
    let now = crate::now_ms();
    let table = models(app);
    let s = app.settings();
    let prices = crate::pricing::price_table(&s.prices);
    let (y, m) = crate::clock::month_jst(now);
    let (from, to) = crate::clock::month_range_jst(y, m);
    // 0 円のモデルだけの設定なら、有料のモデルを使わない（今月の残りを 0 円として扱う）
    // 円の換算が正しくなければ、今月の残りは分からない（有料のモデルを使わない）
    let month_left_yen = if s.free_only {
        Some(0.0)
    } else {
        (s.yen_per_usd.is_finite() && s.yen_per_usd > 0.0)
            .then(|| app.store.api_usd_between(from, to).ok())
            .flatten()
            .map(|usd| f64::from(s.budget.monthly_yen) - usd * s.yen_per_usd)
    };
    let health = router::health_of(
        &app.store
            .recent_calls(now - HEALTH_WINDOW_MS)
            .unwrap_or_default(),
    );
    // 鍵を入れていない無料枠のクラウドは候補に入れない（毎回断られて遅くならないように）
    let keys = app.keys();
    let free_cloud: Vec<String> = if s.free_cloud.enabled {
        s.free_cloud
            .models
            .iter()
            .filter(|m| {
                let p = capability::provider_of(m);
                p == "local" || keys.has(&crate::keys::target(p))
            })
            .cloned()
            .collect()
    } else {
        Vec::new()
    };
    let quota_low = quota_low(
        &app.store
            .recent_calls(crate::notify::day_start_jst(now))
            .unwrap_or_default(),
        &s.free_cloud.daily,
    );
    router::decide(
        &router::Request {
            kind,
            local_only,
            preferred,
            no_training,
        },
        &router::World {
            table: &table,
            prices: &prices,
            month_left_yen,
            health: &health,
            default_model: crate::opencode::config::DEFAULT_MODEL,
            free_cloud: &free_cloud,
            quota_low: &quota_low,
        },
    )
}

/// 今日の無料枠の回数が尽きそうなプロバイダー（Altair が中継で数えた今日の回数が、設定の 1 日の上限の 8 割以上。失敗も数える）。
/// 上流の残りの API は形が変わりやすいので見ない（T2）
pub fn quota_low(
    today: &[(String, String, Option<String>)],
    daily: &std::collections::BTreeMap<String, u32>,
) -> std::collections::HashSet<String> {
    daily
        .iter()
        .filter(|(p, max)| {
            let used = today
                .iter()
                .filter(|(m, status, _)| {
                    capability::provider_of(m) == p.as_str() && status != "refused"
                })
                .count();
            **max > 0 && used * 10 >= (**max as usize) * 8
        })
        .map(|(p, _)| p.clone())
        .collect()
}

/// 入力を学習に使わない道具（T2）。学習に使うモデルには、これ以外（記憶・支出・作業・アプリなど個人に触れる道具）を渡さない
pub const OPEN_TOOLS: [&str; 3] = [crate::search::TOOL, crate::tools::REMIND, crate::tools::ASK];

/// 個人の話とみなす言葉（T2。モデルを使わず言葉で決める。足りない分は記憶・道具を渡さないことで守る）
const PERSONAL_WORDS: [&str; 24] = [
    "予定",
    "病院",
    "通院",
    "薬",
    "体調",
    "健康",
    "体重",
    "お金",
    "支出",
    "給料",
    "口座",
    "カード",
    "借金",
    "返済",
    "住所",
    "電話番号",
    "パスワード",
    "家族",
    "妻",
    "夫",
    "子ども",
    "子供",
    "仕事の",
    "現場",
];

/// 個人の話の会話か（入力を学習に使うモデルへ送らない。T2）。外へ出さない会話、個人に触れる道具を使った会話、
/// 持ち主のひとことに個人の話の言葉がある会話
pub fn personal_chat(app: &AppState, conversation_id: &str) -> bool {
    if crate::memory::local_only(app, conversation_id) {
        return true;
    }
    if app
        .store
        .tool_names_in(conversation_id)
        .unwrap_or_default()
        .iter()
        .any(|n| !OPEN_TOOLS.contains(&n.as_str()))
    {
        return true;
    }
    app.store
        .messages(conversation_id)
        .unwrap_or_default()
        .iter()
        .rev()
        .filter(|m| m.role == "user")
        .take(20)
        .any(|m| personal_text(&m.text))
}

/// 個人の話の言葉があるか
pub fn personal_text(text: &str) -> bool {
    PERSONAL_WORDS.iter().any(|w| text.contains(w))
}

/// 入力を学習に使うモデルか（能力の表。表になければ名前で決める）
pub fn trains(app: &AppState, model: &str) -> bool {
    models(app)
        .get(model)
        .map_or_else(|| capability::trains_rule(model), |m| m.trains_on_input)
}

/// 無料枠のクラウドのモデル（OpenRouter の `:free`・Gemini・Groq）の道具を 1 回試し、能力の表に「試した」として残す（T2）。
/// 通ったものだけが作業の予備に使われる（分からないものは使わない）。OpenRouter は公開のモデル一覧から窓の長さも読む。
/// 試しの頼みは中継を通す（鍵を付け替え、記録に残す。中身は足し算だけで個人の話を含まない）
pub async fn probe_cloud(app: &crate::server::Shared, id: &str) -> Result<ModelCaps, String> {
    let now = crate::now_ms();
    let Some((provider, model)) = id.split_once('/') else {
        return Err("モデルの名前は「プロバイダー/モデル」の形で書いてください".into());
    };
    if provider == "local" || !crate::pricing::free_by_rule(id) {
        return Err("試せるのは無料枠のクラウドのモデルだけです".into());
    }
    let link = app.chat_link().ok_or("モデルへの中継が動いていません")?;
    let client = reqwest::Client::builder()
        .no_proxy()
        .timeout(std::time::Duration::from_secs(120))
        .build()
        .map_err(|e| e.to_string())?;
    let r = client
        .post(format!("{}/{provider}/chat/completions", link.base))
        .bearer_auth(&link.token)
        .json(&ollama::probe_body(model))
        .send()
        .await
        .map_err(|e| format!("中継につながりません（{e}）"))?;
    let status = r.status();
    let v: serde_json::Value = r.json().await.unwrap_or_default();
    if !status.is_success() {
        let msg = v["error"]["message"]
            .as_str()
            .unwrap_or("理由は分かりません");
        return Err(format!("試せませんでした（{}・{msg}）", status.as_u16()));
    }
    let ok = ollama::called_add(&v);
    app.store
        .put_model_caps(
            &ModelCaps {
                tool_calling: capability::Fact::known(ok, capability::Source::Probe, Some(now)),
                streaming: capability::Fact::known(true, capability::Source::Probe, Some(now)),
                ..ModelCaps::new(id)
            },
            capability::Source::Probe,
            now,
        )
        .map_err(|e| e.to_string())?;
    if provider == "openrouter"
        && let Some(ctx) = openrouter_context(&client, model).await
    {
        let _ = app.store.put_model_caps(
            &ModelCaps {
                context_tokens: capability::Fact::known(
                    ctx,
                    capability::Source::Provider,
                    Some(now),
                ),
                ..ModelCaps::new(id)
            },
            capability::Source::Provider,
            now,
        );
    }
    models(app)
        .get(id)
        .cloned()
        .ok_or_else(|| "試したモデルが能力の表にありません".into())
}

/// OpenRouter の公開のモデル一覧から窓の長さを読む（鍵は要らない）
async fn openrouter_context(client: &reqwest::Client, model: &str) -> Option<u32> {
    let base = crate::relay::fallback_routes()
        .into_iter()
        .find(|r| r.provider == "openrouter")?
        .upstream;
    let v: serde_json::Value = client
        .get(format!("{base}/models"))
        .send()
        .await
        .ok()?
        .json()
        .await
        .ok()?;
    context_of(&v, model)
}

/// モデル一覧（`data[].id`・`context_length`）から窓の長さ
pub fn context_of(list: &serde_json::Value, model: &str) -> Option<u32> {
    list["data"]
        .as_array()?
        .iter()
        .find(|m| m["id"].as_str() == Some(model))?["context_length"]
        .as_u64()
        .and_then(|n| u32::try_from(n).ok())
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
/// personal：個人の話（記憶の候補）なら、入力を学習に使うモデルを使わない（題名は会話が個人の話かで決める）
pub fn side_model(app: &AppState, conversation_id: &str, personal: bool) -> String {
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
    let no_training = personal || personal_chat(app, conversation_id);
    let d = route(
        app,
        router::Kind::Side,
        local_only,
        used_local.as_deref(),
        no_training,
    );
    record(app, &d, None, Some(conversation_id));
    // 使えるモデルがなければ空（題名・記憶の候補は作らない。ルーターが外したモデルや、外のモデルへは戻さない）
    d.chosen.unwrap_or_default()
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
