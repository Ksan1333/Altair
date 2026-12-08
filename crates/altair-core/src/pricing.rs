//! 料金と時間帯（仕様書 4 章）。M0 の `tools/m0/lib/pricing.mjs` を移したもの。
//! 値は 2026-11-29 に DeepSeek の料金のページと models.dev（OpenCode 1.19.6 の一覧）で確かめた。
//! 変わったら、設定（settings.json の `prices`）で上書きする。ここの表は既定。

use crate::clock::{BEIJING_MS, minutes_of_day_utc, weekday_utc, ymd};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;

/// 100 万トークンあたりのドル
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Price {
    /// 入力・キャッシュに当たった分
    pub hit: f64,
    /// 入力・当たらなかった分
    pub miss: f64,
    pub output: f64,
    /// キャッシュの書き込み（Kimi）
    #[serde(default)]
    pub cache_write: f64,
    /// DeepSeek の混む時間帯の倍率（ほかは 1）
    #[serde(default = "one")]
    pub peak_multiplier: f64,
    /// 入力（キャッシュを含む）がこのトークン数を超えた呼び出しは、全部の値に `long_multiplier` をかける（Claude Haiku 5.5 の 10 万。0 は境目なし）
    #[serde(default)]
    pub long_from: i64,
    #[serde(default = "one")]
    pub long_multiplier: f64,
}

fn one() -> f64 {
    1.0
}

/// 既定の料金表。名前は「プロバイダー/モデル」（OpenCode の書き方）
pub fn default_prices() -> BTreeMap<String, Price> {
    BTreeMap::from([
        (
            "deepseek/deepseek-flash".into(),
            Price {
                hit: 0.003,
                miss: 0.15,
                output: 0.6,
                cache_write: 0.0,
                peak_multiplier: 2.0,
                long_from: 0,
                long_multiplier: 1.0,
            },
        ),
        (
            "deepseek/deepseek-v4-pro".into(),
            Price {
                hit: 0.022,
                miss: 0.66,
                output: 1.98,
                cache_write: 0.0,
                peak_multiplier: 2.0,
                long_from: 0,
                long_multiplier: 1.0,
            },
        ),
        // Kimi は公式の表が読めなかったので、models.dev（OpenCode）と BenchLM の値。キャッシュの書き込みは 5 分の値
        (
            "moonshotai/kimi-k3.1-pro".into(),
            Price {
                hit: 0.2,
                miss: 2.0,
                output: 10.0,
                cache_write: 2.0,
                peak_multiplier: 1.0,
                long_from: 0,
                long_multiplier: 1.0,
            },
        ),
        // Claude（T3。2026-12-06）。Anthropic の料金の表（Claude Code の claude-api の手引きの 2026-11-03 の写し）の値。
        // hit はキャッシュの読み込み（Opus $0.20・Sonnet $0.10・Haiku $0.01）、cache_write は 5 分のキャッシュの書き込み（入力の 1.25 倍）。
        // Haiku 5.5 は入力が 10 万トークンを超えると、入力 $0.50・出力 $2.50（5 倍）。キャッシュの値も同じ倍率と見ている（未確認）
        (
            "anthropic/claude-opus-5-5".into(),
            claude(4.0, 20.0, 0.20, 0, 1.0),
        ),
        (
            "anthropic/claude-sonnet-5-5".into(),
            claude(2.0, 10.0, 0.10, 0, 1.0),
        ),
        (
            "anthropic/claude-haiku-5-5".into(),
            claude(0.10, 0.50, 0.01, 100_000, 5.0),
        ),
    ])
}

/// Claude の料金：キャッシュの書き込み（5 分）は入力の 1.25 倍。読み込みはモデルで比が違う
/// （Opus・Sonnet 5.5 は入力の 0.05 倍、Haiku 5.5 は 0.1 倍）ので値で渡す
fn claude(input: f64, output: f64, read: f64, long_from: i64, long_multiplier: f64) -> Price {
    Price {
        hit: read,
        miss: input,
        output,
        cache_write: input * 1.25,
        peak_multiplier: 1.0,
        long_from,
        long_multiplier,
    }
}

/// Claude（Messages API）の usage を分ける。`input_tokens` はキャッシュに当たらなかった分だけで、
/// 書き込み（`cache_creation_input_tokens`）と読み込み（`cache_read_input_tokens`）は別に数えられる
pub fn split_anthropic_usage(usage: &Value) -> Option<Usage> {
    if !usage.is_object() {
        return None;
    }
    let n = |k: &str| usage[k].as_i64().unwrap_or(0);
    let miss = n("input_tokens");
    let cache_write = n("cache_creation_input_tokens");
    let hit = n("cache_read_input_tokens");
    Some(Usage {
        prompt: miss + cache_write + hit,
        hit,
        miss,
        cache_write,
        output: n("output_tokens"),
        reasoning: 0,
    })
}

/// Claude の流す答え（SSE）から使った量を集める。`message_start` に入力の数、`message_delta` に出力の数（それまでの合計）が来る。
/// 後から来た値で上書きする（delta に入力の数が入る版もあるため）
pub fn anthropic_usage_from_sse(buf: &[u8]) -> Option<Value> {
    let text = String::from_utf8_lossy(buf);
    let mut acc = serde_json::Map::new();
    for line in text.lines() {
        let Some(data) = line.strip_prefix("data:") else {
            continue;
        };
        let Ok(v) = serde_json::from_str::<Value>(data.trim()) else {
            continue;
        };
        let u = match v["type"].as_str() {
            Some("message_start") => &v["message"]["usage"],
            Some("message_delta") => &v["usage"],
            _ => continue,
        };
        if let Some(o) = u.as_object() {
            for (k, val) in o {
                if val.is_number() {
                    acc.insert(k.clone(), val.clone());
                }
            }
        }
    }
    (!acc.is_empty()).then_some(Value::Object(acc))
}

/// 無料枠の鍵で使うクラウドのプロバイダー（T2。2026-12-06）。中継の `altair.gemini`・`altair.groq` は無料枠の鍵として扱い、
/// 0 円で数える（請求を有効にした鍵を入れたときは、設定の料金表に値を書けばそちらが使われる）
pub const FREE_TIER_PROVIDERS: [&str; 3] = ["gemini", "cerebras", "groq"];

/// 料金表を見なくても 0 円と決まるモデル：ローカル・OpenRouter の `:free`・無料枠のプロバイダー
pub fn free_by_rule(id: &str) -> bool {
    let provider = id.split('/').next().unwrap_or_default();
    provider == "local" || id.ends_with(":free") || FREE_TIER_PROVIDERS.contains(&provider)
}

/// 使う料金表：既定に、設定の上書き・足したものを重ねる
pub fn price_table(overrides: &BTreeMap<String, Price>) -> BTreeMap<String, Price> {
    let mut t = default_prices();
    t.extend(overrides.iter().map(|(k, v)| (k.clone(), *v)));
    t
}

/// 中国の祝日（DeepSeek はこの日を一日中「空き」にする）。北京時間の日付。
/// 2027 年の休みの組み方は 2026-11-29 の時点で確かめていない。設定の `cnHolidays` で足す
pub const DEFAULT_CN_HOLIDAYS: &[&str] = &["2027-01-01"];

/// DeepSeek の混む時間帯か。UTC の月〜金の 01:00〜04:00 と 06:00〜10:00（日本時間の 10〜13 時・15〜19 時）。
/// 始まりは含み、終わりは含まない（10:00 ちょうどは混む、13:00 ちょうどは空き）。中国の祝日は一日中空き
pub fn is_deepseek_peak(ms: i64, extra_holidays: &[String]) -> bool {
    let day = weekday_utc(ms);
    if day == 0 || day == 6 {
        return false;
    }
    let beijing = ymd(ms, BEIJING_MS);
    if DEFAULT_CN_HOLIDAYS.contains(&beijing.as_str())
        || extra_holidays.iter().any(|h| h == &beijing)
    {
        return false;
    }
    let m = minutes_of_day_utc(ms);
    (60..240).contains(&m) || (360..600).contains(&m)
}

/// 1 回の呼び出しで使ったトークン
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Usage {
    pub prompt: i64,
    pub hit: i64,
    pub miss: i64,
    pub cache_write: i64,
    pub output: i64,
    pub reasoning: i64,
}

/// 金額（ドル）。混む時間帯なら倍率をかける
pub fn call_cost_usd(p: &Price, u: &Usage, peak: bool) -> f64 {
    let mut mult = if peak { p.peak_multiplier } else { 1.0 };
    if p.long_from > 0 && u.prompt > p.long_from {
        mult *= p.long_multiplier;
    }
    (u.hit as f64 * p.hit
        + u.miss as f64 * p.miss
        + u.output as f64 * p.output
        + u.cache_write as f64 * p.cache_write)
        * mult
        / 1e6
}

/// DeepSeek・Moonshot の応答の usage から、命中・命中なし・書き込み・出力を取り出す。
/// DeepSeek：prompt_cache_hit_tokens・prompt_cache_miss_tokens（prompt_tokens = 2 つの和）
/// Moonshot：prompt_tokens_details.cached_tokens・cache_write_tokens（prompt_tokens = 命中＋書き込み＋残り）
pub fn split_usage(usage: &Value) -> Option<Usage> {
    if !usage.is_object() {
        return None;
    }
    let n = |v: &Value| v.as_i64().unwrap_or(0);
    let prompt = n(&usage["prompt_tokens"]);
    let output = n(&usage["completion_tokens"]);
    let reasoning = n(&usage["completion_tokens_details"]["reasoning_tokens"]);
    if usage.get("prompt_cache_hit_tokens").is_some()
        || usage.get("prompt_cache_miss_tokens").is_some()
    {
        let hit = n(&usage["prompt_cache_hit_tokens"]);
        let miss = usage["prompt_cache_miss_tokens"]
            .as_i64()
            .unwrap_or(prompt - hit);
        return Some(Usage {
            prompt,
            hit,
            miss,
            cache_write: 0,
            output,
            reasoning,
        });
    }
    // Moonshot の名前は最初の本物の呼び出しで確かめる。どちらの置き場所でも読む
    let hit = usage["prompt_tokens_details"]["cached_tokens"]
        .as_i64()
        .or_else(|| usage["cached_tokens"].as_i64())
        .unwrap_or(0);
    let cache_write = usage["prompt_tokens_details"]["cache_write_tokens"]
        .as_i64()
        .or_else(|| usage["cache_write_tokens"].as_i64())
        .unwrap_or(0);
    Some(Usage {
        prompt,
        hit,
        miss: (prompt - hit - cache_write).max(0),
        cache_write,
        output,
        reasoning,
    })
}

/// 命中率（入力のうちキャッシュに当たった割合）。入力がなければ None
pub fn hit_rate(hit: i64, miss: i64, cache_write: i64) -> Option<f64> {
    let total = hit + miss + cache_write;
    (total > 0).then(|| hit as f64 / total as f64)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::clock::jst;
    use serde_json::json;

    fn flash() -> Price {
        default_prices()["deepseek/deepseek-flash"]
    }

    #[test]
    fn 混む時間帯は平日の日本時間_10_から_13_時と_15_から_19_時() {
        let peak = |d, h, m| is_deepseek_peak(jst(2026, 12, d, h, m), &[]);
        // 2026-12-01 は火曜。始まりを含み、終わりを含まない
        assert!(!peak(1, 9, 59));
        assert!(peak(1, 10, 0));
        assert!(peak(1, 12, 59));
        assert!(!peak(1, 13, 0));
        assert!(!peak(1, 14, 59));
        assert!(peak(1, 15, 0));
        assert!(peak(1, 18, 59));
        assert!(!peak(1, 19, 0));
        assert!(is_deepseek_peak(jst(2026, 11, 30, 10, 30), &[]), "月曜");
    }

    #[test]
    fn 土日と中国の祝日は一日中空き() {
        assert!(!is_deepseek_peak(jst(2026, 11, 29, 11, 0), &[]), "日曜");
        assert!(!is_deepseek_peak(jst(2026, 12, 5, 16, 0), &[]), "土曜");
        assert!(!is_deepseek_peak(jst(2027, 1, 1, 11, 0), &[]), "金曜・元日");
        // 設定で足した祝日も空き
        assert!(is_deepseek_peak(jst(2027, 2, 9, 11, 0), &[]));
        assert!(!is_deepseek_peak(
            jst(2027, 2, 9, 11, 0),
            &["2027-02-09".into()]
        ));
    }

    #[test]
    fn 金額_deepseek_は混む時間帯に_2_倍_kimi_は書き込みを足す() {
        let m = 1_000_000;
        let u = Usage {
            hit: m,
            miss: m,
            output: m,
            ..Default::default()
        };
        assert!((call_cost_usd(&flash(), &u, false) - 0.753).abs() < 1e-12);
        assert!((call_cost_usd(&flash(), &u, true) - 1.506).abs() < 1e-12);
        let kimi = default_prices()["moonshotai/kimi-k3.1-pro"];
        let k = Usage {
            hit: m,
            miss: m,
            cache_write: m,
            output: m,
            ..Default::default()
        };
        assert!(
            (call_cost_usd(&kimi, &k, true) - 14.2).abs() < 1e-12,
            "Kimi は時間帯で変わらない"
        );
    }

    #[test]
    fn 設定の料金表は既定に重ねる() {
        let over = BTreeMap::from([
            (
                "deepseek/deepseek-flash".to_string(),
                Price {
                    hit: 0.01,
                    miss: 0.2,
                    output: 0.8,
                    cache_write: 0.0,
                    peak_multiplier: 1.0,
                    long_from: 0,
                    long_multiplier: 1.0,
                },
            ),
            (
                "zai/glm-x".to_string(),
                Price {
                    hit: 0.0,
                    miss: 0.5,
                    output: 1.0,
                    cache_write: 0.0,
                    peak_multiplier: 1.0,
                    long_from: 0,
                    long_multiplier: 1.0,
                },
            ),
        ]);
        let t = price_table(&over);
        assert_eq!(t["deepseek/deepseek-flash"].hit, 0.01);
        assert!(t.contains_key("deepseek/deepseek-v4-pro"));
        assert!(t.contains_key("zai/glm-x"));
        // 設定に書くときは、書かなかった項目を既定で読む
        let p: Price =
            serde_json::from_value(json!({ "hit": 0.1, "miss": 1.0, "output": 2.0 })).unwrap();
        assert_eq!((p.cache_write, p.peak_multiplier), (0.0, 1.0));
    }

    #[test]
    fn usage_の読み方_deepseek_と_moonshot() {
        assert_eq!(
            split_usage(
                &json!({ "prompt_tokens": 1000, "completion_tokens": 50, "prompt_cache_hit_tokens": 640, "prompt_cache_miss_tokens": 360, "completion_tokens_details": { "reasoning_tokens": 20 } })
            ),
            Some(Usage {
                prompt: 1000,
                hit: 640,
                miss: 360,
                cache_write: 0,
                output: 50,
                reasoning: 20
            })
        );
        assert_eq!(
            split_usage(
                &json!({ "prompt_tokens": 1000, "completion_tokens": 10, "prompt_tokens_details": { "cached_tokens": 600, "cache_write_tokens": 300 } })
            ),
            Some(Usage {
                prompt: 1000,
                hit: 600,
                miss: 100,
                cache_write: 300,
                output: 10,
                reasoning: 0
            })
        );
        assert_eq!(
            split_usage(
                &json!({ "prompt_tokens": 500, "completion_tokens": 5, "cached_tokens": 200 })
            )
            .unwrap()
            .hit,
            200
        );
        assert_eq!(split_usage(&Value::Null), None);
    }

    #[test]
    fn 命中率() {
        assert_eq!(hit_rate(3, 1, 0), Some(0.75));
        assert_eq!(hit_rate(2, 1, 1), Some(0.5));
        assert_eq!(hit_rate(0, 0, 0), None);
    }
}
