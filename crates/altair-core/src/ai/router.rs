//! Model Router（段階 5。`docs/AI_SYSTEM.md` 5 章）。頼みの種類と、能力の表・料金表・今月の残り・モデルの調子から、
//! 決定論的にモデルを選ぶ。モデル自身に選ばせない。選んだモデルだけでなく、候補ごとに通した・外したわけを返す（記録に残す）。
//!
//! 守り：
//! - 高いモデル（上のモデル・Kimi）は自動の候補に入れない。使うのは持ち主が承認したやり直し（3+2）だけ（2026-12-04 持ち主の決定）
//! - 送り先が外へ出さない設定なら、外のモデルは候補から外す（中継の境目でも止める）
//! - 能力が分からない・料金が分からないモデルは使わない。今月の上限に達したら有料のモデルは使わない

use super::capability::{self, Location, ModelCaps, Needs};
use crate::pricing::Price;
use serde::Serialize;
use std::collections::{BTreeMap, HashMap};

/// 頼みの種類
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    /// 作業（OpenCode。計画・実装・修正を同じモデルで）
    Task,
    /// 長い頼みを作業に分ける
    Split,
    /// 会話（持ち主がモデルを選ばなかったとき）
    Chat,
    /// 会話の付き物（題名・記憶の候補）
    Side,
}

/// モデルの調子（中継の記録の直近から）
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Health {
    Ok,
    /// 待てば直りそうな失敗が続いている（混雑・上流の障害・つながらない）。順番を後ろにする
    Degraded(String),
    /// 待っても直らない（鍵がない・残高切れ・鍵が通らない・一日の上限）。使わない
    Unavailable(String),
}

/// 選ぶのに使う世界の様子
pub struct World<'a> {
    pub table: &'a BTreeMap<String, ModelCaps>,
    pub prices: &'a BTreeMap<String, Price>,
    /// 今月の残り（円）。None なら分からない（有料のモデルを使わない）
    pub month_left_yen: Option<f64>,
    pub health: &'a HashMap<String, Health>,
    /// ふだんのモデル（料金の基準。これより高いモデルは承認なしに使わない）
    pub default_model: &'a str,
    /// 会話と付き物で先に試す無料枠のクラウド（T2。設定の freeCloud。使わないなら空）
    pub free_cloud: &'a [String],
    /// 今日の無料枠の回数が尽きそうなプロバイダー（後ろへ回す）
    pub quota_low: &'a std::collections::HashSet<String>,
}

/// 頼み
pub struct Request<'a> {
    pub kind: Kind,
    /// 送り先が外へ出さない設定（ローカルだけ・記録を残さない経路だけ）
    pub local_only: bool,
    /// 先に試してほしいモデル（会話でローカルのモデルを使っていたなら、そのモデルで題名を作る、など）
    pub preferred: Option<&'a str>,
    /// 個人の話（入力を学習に使うモデルには送らない。T2）
    pub no_training: bool,
}

/// 候補 1 つの判定
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Candidate {
    pub model: String,
    pub ok: bool,
    /// 通した・外したわけ（日本語）
    pub why: String,
}

/// 選んだ結果
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Decision {
    pub kind: Kind,
    /// 選んだモデル（使えるモデルがなければ None）
    pub chosen: Option<String>,
    /// 選んだわけ・選べなかったわけ
    pub why: String,
    pub candidates: Vec<Candidate>,
}

/// 頼みに要るもの
pub fn needs_of(kind: Kind, local_only: bool, no_training: bool) -> Needs {
    match kind {
        Kind::Task => Needs {
            no_training,
            ..capability::task_needs(local_only)
        },
        // 分けるのは JSON で返させるが、形は Altair が読んで確かめるので、JSON の能力は求めない（分からないモデルも多い）
        Kind::Split | Kind::Chat | Kind::Side => Needs {
            context_tokens: Some(capability::OLLAMA_DEFAULT_CTX),
            local_only,
            no_training,
            ..Needs::default()
        },
    }
}

/// 料金の比べ（出力の 100 万トークンあたり）。料金表になければ None
fn output_price(prices: &BTreeMap<String, Price>, id: &str) -> Option<f64> {
    prices.get(id).map(|p| p.output)
}

/// 候補の並び（決まり）：ふだんのモデル、その次にローカルのモデル（窓の長い順・同じなら名前の順）。
/// 外へ出さない設定ならローカルだけ。先に試してほしいモデルがあれば先頭に
fn order(req: &Request, world: &World) -> Vec<String> {
    let mut local: Vec<&ModelCaps> = world
        .table
        .values()
        .filter(|m| m.location == Location::Local)
        .collect();
    local.sort_by(|a, b| {
        b.context_tokens
            .value
            .cmp(&a.context_tokens.value)
            .then_with(|| a.id.cmp(&b.id))
    });
    let mut out: Vec<String> = Vec::new();
    if let Some(p) = req.preferred {
        out.push(p.to_string());
    }
    // 会話と付き物は、無料枠のクラウドを先に試す（T2。Groq は 1 日の回数が少ないので短い会話だけ）
    if !req.local_only && matches!(req.kind, Kind::Chat | Kind::Side) {
        out.extend(
            world
                .free_cloud
                .iter()
                .filter(|m| req.kind == Kind::Chat || capability::provider_of(m) != "groq")
                .cloned(),
        );
    }
    if !req.local_only {
        out.push(world.default_model.to_string());
    }
    out.extend(local.into_iter().map(|m| m.id.clone()));
    let mut seen = std::collections::HashSet::new();
    out.retain(|m| seen.insert(m.clone()));
    out
}

/// モデルを選ぶ
pub fn decide(req: &Request, world: &World) -> Decision {
    let needs = needs_of(req.kind, req.local_only, req.no_training);
    let base_price = output_price(world.prices, world.default_model);
    let mut candidates: Vec<(Candidate, bool)> = Vec::new();
    for id in order(req, world) {
        let local = capability::provider_of(&id) == "local";
        let reject = |why: String| {
            (
                Candidate {
                    model: id.clone(),
                    ok: false,
                    why,
                },
                false,
            )
        };
        // 1. 送り先（外へ出さない設定なら外のモデルは使わない）
        if req.local_only && !local {
            candidates.push(reject("外へ出さない設定なので使いません".into()));
            continue;
        }
        // 2. 能力（分からないものは使わない）
        let rejected = super::judge_in(world.table, &id, &needs);
        if !rejected.is_empty() {
            candidates.push(reject(format!("能力：{}", super::reasons(&rejected))));
            continue;
        }
        // 3. 料金と予算（ローカル・無料枠は 0 円）
        // 料金表に値があればそちら（請求を有効にした鍵など）。なければ無料枠の決まり
        let free_tier = !world.prices.contains_key(&id) && crate::pricing::free_by_rule(&id);
        if !local && !free_tier {
            let Some(price) = output_price(world.prices, &id) else {
                candidates.push(reject("料金が分からないので使いません".into()));
                continue;
            };
            if base_price.is_none_or(|b| price > b * 1.5) {
                candidates.push(reject(
                    "ふだんのモデルより高いので、承認なしには使いません".into(),
                ));
                continue;
            }
            let free = world.prices.get(&id).is_some_and(|p| {
                p.hit == 0.0 && p.miss == 0.0 && p.output == 0.0 && p.cache_write == 0.0
            });
            if !free && world.month_left_yen.is_none_or(|left| left <= 0.0) {
                candidates.push(reject(match world.month_left_yen {
                    Some(_) => "今月の上限に達したので有料のモデルは使いません".into(),
                    None => "今月の支出が分からないので有料のモデルは使いません".into(),
                }));
                continue;
            }
        }
        // 4. 調子（無料枠の回数が尽きそうなものは、待てば直る失敗と同じく後ろへ）
        let low = world
            .quota_low
            .contains(capability::provider_of(&id))
            .then(|| Health::Degraded("今日の無料枠の残りが少ない".into()));
        match low
            .as_ref()
            .unwrap_or(world.health.get(&id).unwrap_or(&Health::Ok))
        {
            Health::Unavailable(r) => {
                candidates.push(reject(format!("使えません（{r}）")));
            }
            Health::Degraded(r) => candidates.push((
                Candidate {
                    model: id.clone(),
                    ok: true,
                    why: format!("使えますが、直近に失敗があります（{r}）"),
                },
                true,
            )),
            Health::Ok => candidates.push((
                Candidate {
                    model: id.clone(),
                    ok: true,
                    why: "使えます".into(),
                },
                false,
            )),
        }
    }
    // 調子の悪いものは後ろへ（並びの決まりはそのまま）
    let chosen = candidates
        .iter()
        .filter(|(c, degraded)| c.ok && !degraded)
        .chain(candidates.iter().filter(|(c, degraded)| c.ok && *degraded))
        .map(|(c, _)| c.model.clone())
        .next();
    let why = match &chosen {
        Some(m) if Some(m.as_str()) == req.preferred => "会話で使っていたモデル".to_string(),
        Some(m) if m == world.default_model => "ふだんのモデル".to_string(),
        Some(m) if world.free_cloud.contains(m) => "無料枠のクラウドのモデル".to_string(),
        Some(_) if req.local_only => "送り先が外へ出さない設定なので、ローカルのモデル".to_string(),
        Some(_) => {
            // ふだんのモデルを外したわけを書く
            let d = candidates
                .iter()
                .find(|(c, _)| c.model == world.default_model)
                .map(|(c, _)| c.why.clone())
                .unwrap_or_default();
            format!("ふだんのモデルが使えない（{d}）ので、ローカルのモデル")
        }
        None => "使えるモデルがありません".to_string(),
    };
    Decision {
        kind: req.kind,
        chosen,
        why,
        candidates: candidates.into_iter().map(|(c, _)| c).collect(),
    }
}

/// 待てば直りそうな失敗か（つながらない・混雑・上流の障害）
fn transient(note: &str) -> bool {
    note == "network" || note == "http_429" || note.starts_with("http_5")
}

/// 後ろに回すのに要る、待てば直りそうな失敗の回数（1 回の失敗で作業全体を弱いモデルにしない）
const DEGRADED_MIN_FAILURES: usize = 2;

/// 中継の記録の直近（新しい順の (モデル, 状態, note)）から、モデルごとの調子を決める。
/// いちばん新しい記録で決める（答えたあとなら Ok）。待っても直らない失敗なら使わない。
/// 待てば直りそうな失敗は、直近に 2 回以上あるときだけ後ろに回す。そのほかの失敗（400 など頼みのせい）は数えない
pub fn health_of(recent: &[(String, String, Option<String>)]) -> HashMap<String, Health> {
    let mut out = HashMap::new();
    for (model, status, note) in recent {
        if out.contains_key(model) {
            continue;
        }
        let note = note.as_deref().unwrap_or_default();
        let h = match status.as_str() {
            "ok" | "uncounted" => Health::Ok,
            "error" => match note {
                "nokey" | "balance" | "auth" | "daily_limit" => {
                    Health::Unavailable(super::events::reason_text(note))
                }
                n if transient(n) => {
                    let failures = recent
                        .iter()
                        .filter(|(m, s, x)| {
                            m == model && s == "error" && transient(x.as_deref().unwrap_or(""))
                        })
                        .count();
                    if failures >= DEGRADED_MIN_FAILURES {
                        Health::Degraded(super::events::reason_text(n))
                    } else {
                        Health::Ok
                    }
                }
                _ => Health::Ok,
            },
            // 上限で断った・料金が分からない、は中継の判断なので調子には数えない
            _ => continue,
        };
        out.insert(model.clone(), h);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ai::capability::{Fact, Source, registry};

    const FLASH: &str = "deepseek/deepseek-flash";

    fn local(id: &str, ctx: u32) -> ModelCaps {
        ModelCaps {
            tool_calling: Fact::known(true, Source::Probe, Some(1)),
            context_tokens: Fact::known(ctx, Source::Provider, Some(1)),
            ..ModelCaps::new(&format!("local/{id}"))
        }
    }

    fn world<'a>(
        table: &'a BTreeMap<String, ModelCaps>,
        prices: &'a BTreeMap<String, Price>,
        left: Option<f64>,
        health: &'a HashMap<String, Health>,
    ) -> World<'a> {
        World {
            table,
            prices,
            month_left_yen: left,
            health,
            default_model: FLASH,
            free_cloud: &[],
            quota_low: &NO_LOW,
        }
    }

    static NO_LOW: std::sync::LazyLock<std::collections::HashSet<String>> =
        std::sync::LazyLock::new(Default::default);

    fn req(kind: Kind, local_only: bool) -> Request<'static> {
        Request {
            kind,
            local_only,
            preferred: None,
            no_training: false,
        }
    }

    #[test]
    fn 会話は無料のクラウドを先に試し_個人の話と外へ出さない会話では学習に使うものを外す() {
        let table = registry(&[local("q:8b", 4096)], 1);
        let prices = crate::pricing::default_prices();
        let h = HashMap::new();
        let free = vec![
            "gemini/gemini-3.8-flash".to_string(),
            "groq/openai/gpt-oss-120b".to_string(),
        ];
        let low = std::collections::HashSet::new();
        let mk = |health: &HashMap<String, Health>,
                  low: &std::collections::HashSet<String>,
                  r: &Request| {
            decide(
                r,
                &World {
                    table: &table,
                    prices: &prices,
                    month_left_yen: Some(1000.0),
                    health,
                    default_model: FLASH,
                    free_cloud: &free,
                    quota_low: low,
                },
            )
        };
        // ふつうの会話：無料枠の Gemini（料金表になくても 0 円）
        let d = mk(&h, &low, &req(Kind::Chat, false));
        assert_eq!(d.chosen.as_deref(), Some("gemini/gemini-3.8-flash"));
        assert_eq!(d.why, "無料枠のクラウドのモデル");
        let order: Vec<&str> = d.candidates.iter().map(|c| c.model.as_str()).collect();
        assert_eq!(
            order,
            [
                "gemini/gemini-3.8-flash",
                "groq/openai/gpt-oss-120b",
                FLASH,
                "local/q:8b"
            ]
        );
        // 付き物には Groq を使わない
        let d = mk(&h, &low, &req(Kind::Side, false));
        assert!(!d.candidates.iter().any(|c| c.model.starts_with("groq/")));
        // 個人の話：学習に使うものを外して DeepSeek
        let personal = Request {
            no_training: true,
            ..req(Kind::Chat, false)
        };
        let d = mk(&h, &low, &personal);
        assert_eq!(d.chosen.as_deref(), Some(FLASH));
        assert!(
            d.candidates[0].why.contains("学習"),
            "{:?}",
            d.candidates[0]
        );
        // 外へ出さない会話：無料のクラウドは候補にも入れない
        let d = mk(&h, &low, &req(Kind::Chat, true));
        assert!(d.candidates.iter().all(|c| c.model.starts_with("local/")));
        // 混雑（429 が続いた）・今日の枠が少ない Gemini は後ろへ → 次の無料（Groq）
        let mut busy = HashMap::new();
        busy.insert(
            "gemini/gemini-3.8-flash".to_string(),
            Health::Degraded("混雑".into()),
        );
        let d = mk(&busy, &low, &req(Kind::Chat, false));
        assert_eq!(d.chosen.as_deref(), Some("groq/openai/gpt-oss-120b"));
        let low2: std::collections::HashSet<String> =
            ["gemini".to_string(), "groq".to_string()].into();
        let d = mk(&h, &low2, &req(Kind::Chat, false));
        assert_eq!(d.chosen.as_deref(), Some(FLASH));
        // 作業は今までどおり（無料のクラウドを候補に入れない）
        let d = mk(&h, &low, &req(Kind::Task, false));
        assert!(!d.candidates.iter().any(|c| c.model.starts_with("gemini/")));
    }

    #[test]
    fn ふだんはふだんのモデルを選び_高いモデルは候補に入れない() {
        let table = registry(&[local("altair-q:32k", 32_768)], 1);
        let prices = crate::pricing::default_prices();
        let h = HashMap::new();
        let d = decide(
            &req(Kind::Task, false),
            &world(&table, &prices, Some(1000.0), &h),
        );
        assert_eq!(d.chosen.as_deref(), Some(FLASH));
        assert_eq!(d.why, "ふだんのモデル");
        assert!(
            !d.candidates
                .iter()
                .any(|c| c.model.contains("v4-pro") || c.model.contains("kimi")),
            "{:?}",
            d.candidates
        );
    }

    #[test]
    fn 外へ出さない設定ならローカルだけ_なければ選ばない() {
        let prices = crate::pricing::default_prices();
        let h = HashMap::new();
        let table = registry(&[local("altair-q:32k", 32_768), local("q:8b", 4096)], 1);
        let d = decide(
            &req(Kind::Task, true),
            &world(&table, &prices, Some(1000.0), &h),
        );
        assert_eq!(d.chosen.as_deref(), Some("local/altair-q:32k"));
        let small = d
            .candidates
            .iter()
            .find(|c| c.model == "local/q:8b")
            .unwrap();
        assert!(!small.ok && small.why.contains("窓の長さ"), "{small:?}");
        assert!(d.candidates.iter().all(|c| c.model.starts_with("local/")));
        // 会話は窓 4096 でもよい
        let d = decide(
            &req(Kind::Chat, true),
            &world(&table, &prices, Some(1000.0), &h),
        );
        assert_eq!(d.chosen.as_deref(), Some("local/altair-q:32k"));
        let empty = registry(&[], 1);
        let d = decide(
            &req(Kind::Task, true),
            &world(&empty, &prices, Some(1000.0), &h),
        );
        assert_eq!(d.chosen, None);
        assert_eq!(d.why, "使えるモデルがありません");
    }

    #[test]
    fn 今月の上限や支出が分からなければ有料を外してローカルにする() {
        let table = registry(&[local("altair-q:32k", 32_768)], 1);
        let prices = crate::pricing::default_prices();
        let h = HashMap::new();
        for left in [Some(0.0), Some(-5.0), None] {
            let d = decide(&req(Kind::Task, false), &world(&table, &prices, left, &h));
            assert_eq!(d.chosen.as_deref(), Some("local/altair-q:32k"), "{left:?}");
            assert!(d.why.contains("ふだんのモデルが使えない"), "{}", d.why);
        }
    }

    #[test]
    fn 使えないモデルは外し_調子の悪いモデルは後ろへ回す() {
        let table = registry(&[local("altair-q:32k", 32_768)], 1);
        let prices = crate::pricing::default_prices();
        let mut h = HashMap::new();
        h.insert(FLASH.to_string(), Health::Unavailable("残高切れ".into()));
        let d = decide(
            &req(Kind::Task, false),
            &world(&table, &prices, Some(1000.0), &h),
        );
        assert_eq!(d.chosen.as_deref(), Some("local/altair-q:32k"));
        assert!(d.why.contains("残高切れ"), "{}", d.why);
        h.insert(FLASH.to_string(), Health::Degraded("混雑".into()));
        let d = decide(
            &req(Kind::Task, false),
            &world(&table, &prices, Some(1000.0), &h),
        );
        assert_eq!(d.chosen.as_deref(), Some("local/altair-q:32k"));
        // ほかに使えるものがなければ、調子の悪いものでも選ぶ
        let empty = registry(&[], 1);
        let d = decide(
            &req(Kind::Task, false),
            &world(&empty, &prices, Some(1000.0), &h),
        );
        assert_eq!(d.chosen.as_deref(), Some(FLASH));
    }

    #[test]
    fn 料金の分からないふだんのモデルや高いふだんのモデルは使わない() {
        let table = registry(&[], 1);
        let h = HashMap::new();
        let empty = BTreeMap::new();
        let d = decide(
            &req(Kind::Task, false),
            &world(&table, &empty, Some(1000.0), &h),
        );
        assert_eq!(d.chosen, None);
        assert!(d.candidates[0].why.contains("料金が分からない"));
    }

    #[test]
    fn 会話で使っていたローカルのモデルを付き物に使う() {
        let table = registry(&[local("altair-q:32k", 32_768), local("q:8b", 4096)], 1);
        let prices = crate::pricing::default_prices();
        let h = HashMap::new();
        let r = Request {
            kind: Kind::Side,
            local_only: false,
            preferred: Some("local/q:8b"),
            no_training: false,
        };
        let d = decide(&r, &world(&table, &prices, Some(1000.0), &h));
        assert_eq!(d.chosen.as_deref(), Some("local/q:8b"));
        assert_eq!(d.why, "会話で使っていたモデル");
    }

    #[test]
    fn 調子は中継のいちばん新しい記録で決める() {
        let rows = vec![
            (FLASH.to_string(), "ok".to_string(), None),
            (
                FLASH.to_string(),
                "error".to_string(),
                Some("http_429".to_string()),
            ),
            (
                "local/q".to_string(),
                "error".to_string(),
                Some("network".to_string()),
            ),
            (
                "moonshotai/k".to_string(),
                "error".to_string(),
                Some("balance".to_string()),
            ),
            (
                "x/y".to_string(),
                "refused".to_string(),
                Some("month_cap".to_string()),
            ),
        ];
        let h = health_of(&rows);
        assert_eq!(h[FLASH], Health::Ok);
        // つながらないが 1 回だけなら、まだ後ろに回さない
        assert_eq!(h["local/q"], Health::Ok);
        assert_eq!(h["moonshotai/k"], Health::Unavailable("残高切れ".into()));
        assert!(!h.contains_key("x/y"));
        // 2 回続けば後ろに回す。頼みのせいの失敗（400）は数えない
        let err = |m: &str, n: &str| (m.to_string(), "error".to_string(), Some(n.to_string()));
        let h = health_of(&[
            err("local/q", "network"),
            err("local/q", "http_503"),
            err("a/b", "http_400"),
            err("a/b", "http_400"),
        ]);
        assert_eq!(h["local/q"], Health::Degraded("つながらない".into()));
        assert_eq!(h["a/b"], Health::Ok);
    }
}
