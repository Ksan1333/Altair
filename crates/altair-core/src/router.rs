//! 0 円フォールバック・ルーター（仕様書 4・7 章。2026-12-02 の改良）。
//!
//! モデルが 429（回数の上限）や 5xx（混雑・障害）で断ったら、止まらずに次の無料のモデルへ切り替える。
//! 有料のモデルは設定の `fallback.allowPaid` を入れたときだけ使う（勝手にお金を使わない）。
//! 鍵が入っていない先は、呼ぶ前に飛ばす（中継が 402 を返して止まるのを避ける）。

use crate::pricing::price_table;
use crate::settings::Settings;

/// 既定の無料の先（OpenRouter の `:free`。2026-12-02）
pub const DEFAULT_FREE: &[&str] = &[
    "openrouter/deepseek/deepseek-r1:free",
    "openrouter/qwen/qwen3-coder:free",
    "openrouter/meta-llama/llama-3.3-70b-instruct:free",
];

/// 有料の先（`allowPaid` が入っているときだけ、無料の先のあとに使う）
pub const DEFAULT_PAID: &[&str] = &["moonshotai/kimi-k3.1-pro", "deepseek/deepseek-v4-pro"];

/// そのモデルの料金が 0 円か（料金表にあるものだけ）
pub fn is_free(model: &str, settings: &Settings) -> bool {
    price_table(&settings.prices)
        .get(model)
        .is_some_and(|p| p.hit <= 0.0 && p.miss <= 0.0 && p.output <= 0.0 && p.cache_write <= 0.0)
}

/// 切り替える先を、使う順に返す（いまのモデルは除く）。料金表にないモデルは数えられないので除く。
/// 無料のモデルを先に、`allowPaid` が入っていれば有料のモデルを後ろに足す。`maxTries` で切る
pub fn candidates(settings: &Settings, current: &str) -> Vec<String> {
    if !settings.fallback.enabled || settings.fallback.max_tries == 0 || current.trim().is_empty() {
        return Vec::new();
    }
    let configured: Vec<String> = if settings.fallback.models.is_empty() {
        let mut list: Vec<String> = DEFAULT_FREE.iter().map(|m| (*m).to_string()).collect();
        if settings.fallback.allow_paid {
            list.extend(DEFAULT_PAID.iter().map(|m| (*m).to_string()));
        }
        list
    } else {
        settings.fallback.models.clone()
    };
    let table = price_table(&settings.prices);
    let mut out: Vec<String> = Vec::new();
    for model in configured {
        if model == current || out.contains(&model) {
            continue;
        }
        let Some(price) = table.get(&model) else { continue };
        let free = price.hit <= 0.0 && price.miss <= 0.0 && price.output <= 0.0 && price.cache_write <= 0.0;
        if !free && !settings.fallback.allow_paid {
            continue;
        }
        out.push(model);
        if out.len() >= usize::from(settings.fallback.max_tries.min(5)) {
            break;
        }
    }
    out
}

/// 中継の道から、そのモデルのプロバイダーの鍵の資格情報の名前（`altair.<名前>`）を返す
pub fn credential_for(model: &str) -> Option<String> {
    let provider = model.split_once('/')?.0;
    crate::relay::default_routes().into_iter().find(|r| r.provider == provider).map(|r| r.credential)
}

/// 上流の状態が、別のモデルへ切り替えてよさそうか（429 と 5xx。頼みの誤り 4xx は切り替えない）
pub fn retryable(status: u16) -> bool {
    status == 429 || (500..=599).contains(&status)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pricing::Price;
    use std::collections::BTreeMap;

    #[test]
    fn 既定は無料のモデルだけを順に返す() {
        let s = Settings::default();
        let got = candidates(&s, "deepseek/deepseek-flash");
        assert_eq!(got, DEFAULT_FREE.iter().map(|m| (*m).to_string()).collect::<Vec<_>>());
        assert!(got.iter().all(|m| is_free(m, &s)));
        assert!(!got.contains(&"deepseek/deepseek-flash".to_string()));
    }

    #[test]
    fn 有料は許可スイッチが入っているときだけ足す() {
        let mut s = Settings::default();
        s.fallback.max_tries = 5;
        s.fallback.allow_paid = true;
        let got = candidates(&s, "deepseek/deepseek-flash");
        assert_eq!(got.len(), DEFAULT_FREE.len() + DEFAULT_PAID.len());
        assert_eq!(got.last().map(String::as_str), Some("deepseek/deepseek-v4-pro"));
    }

    #[test]
    fn 切る_上限_重複_料金表にないもの() {
        let mut s = Settings::default();
        s.fallback.enabled = false;
        assert!(candidates(&s, "deepseek/deepseek-flash").is_empty());

        let mut s = Settings::default();
        s.fallback.max_tries = 1;
        assert_eq!(candidates(&s, "deepseek/deepseek-flash").len(), 1);

        let mut s = Settings::default();
        s.fallback.models = vec![DEFAULT_FREE[0].into(), DEFAULT_FREE[0].into(), "unknown/model".into(), "deepseek/deepseek-flash".into()];
        assert_eq!(candidates(&s, "deepseek/deepseek-flash"), vec![DEFAULT_FREE[0].to_string()]);
    }

    #[test]
    fn 設定で有料のモデルを書いても_許可がなければ使わない() {
        let mut s = Settings::default();
        s.fallback.models = vec!["deepseek/deepseek-v4-pro".into(), DEFAULT_FREE[1].into()];
        let got = candidates(&s, "deepseek/deepseek-flash");
        assert_eq!(got, vec![DEFAULT_FREE[1].to_string()]);
    }

    #[test]
    fn 料金表を設定で上書きすると無料とみなす() {
        let mut s = Settings::default();
        s.fallback.models = vec!["custom/free-model".into()];
        s.prices = BTreeMap::from([("custom/free-model".into(), Price { hit: 0.0, miss: 0.0, output: 0.0, cache_write: 0.0, peak_multiplier: 1.0 })]);
        assert_eq!(candidates(&s, "deepseek/deepseek-flash"), vec!["custom/free-model".to_string()]);
    }

    #[test]
    fn 切り替えてよい状態と_鍵の名前() {
        assert!(retryable(429));
        assert!(retryable(503));
        assert!(!retryable(400));
        assert!(!retryable(402));
        assert_eq!(credential_for("openrouter/deepseek/deepseek-r1:free").as_deref(), Some("altair.openrouter"));
        assert_eq!(credential_for("deepseek/deepseek-flash").as_deref(), Some("altair.deepseek"));
        assert_eq!(credential_for("local/qwen").as_deref(), None);
    }
}
