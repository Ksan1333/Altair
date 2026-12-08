//! 鍵の置き場（仕様書 11 章「認証と鍵」・M2-0）。API の鍵と作業用ユーザーの合言葉は、資格情報マネージャー（`altair.<名前>`）だけに置く。
//! 画面からは「入れる」「消す」「入っているか」だけができ、入れた鍵は二度と画面に出さない（設定の画面のブラックホール：入ったものは出てこない）。
//! テストでは本物の資格情報マネージャーに触れないよう、覚えておくだけの置き場を使う。

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

/// Altair が使う鍵の一覧
pub struct KeySlot {
    /// 画面と API の名前（資格情報は `altair.<name>`）
    pub name: &'static str,
    pub label: &'static str,
    pub hint: &'static str,
    /// 鍵を作る・入れ替えるページ（画面からそのまま開く。空ならなし）
    pub url: &'static str,
}

pub const KEY_SLOTS: &[KeySlot] = &[
    KeySlot {
        name: "deepseek",
        label: "DeepSeek の API の鍵",
        hint: "作業と会話のふだんのモデル。API keys で作る（sk- で始まる）",
        url: "https://platform.deepseek.com/api_keys",
    },
    KeySlot {
        name: "moonshot",
        label: "Kimi（Moonshot）の API の鍵",
        hint: "DeepSeek で通らなかった作業と画像に使う。中国本土向けの platform.kimi.com の鍵は通らない",
        url: "https://platform.moonshot.ai/console/api-keys",
    },
    KeySlot {
        name: "anthropic",
        label: "Claude（Anthropic）の API の鍵",
        hint: "計画と、詰まったときの格上げ（承認つき）に Claude Sonnet 5.5 を使う。API keys で作り、クレジットを買っておく。Claude の契約（Pro・Max）のログインとは別",
        url: "https://platform.claude.com/settings/keys",
    },
    KeySlot {
        name: "gemini",
        label: "Gemini（Google AI Studio）の API の鍵",
        hint: "会話の無料枠に使う。無料枠の入力は Google の改善に使われ得るので、個人の話・外へ出さない会話には使わない",
        url: "https://aistudio.google.com/apikey",
    },
    KeySlot {
        name: "openrouter",
        label: "OpenRouter の API の鍵",
        hint: "無料モデル（:free）を会話と予備に使う。無料モデルは 1 日 50 回まで（クレジットを 10 ドル以上買うと 1,000 回）",
        url: "https://openrouter.ai/settings/keys",
    },
    KeySlot {
        name: "cerebras",
        label: "Cerebras の API の鍵",
        hint: "会話の無料枠と予備に使う（gpt-oss-120b。1 日 100 万トークンほどまで無料・とても速い）。無料枠の入力は改善に使われ得るので、個人の話には使わない",
        url: "https://cloud.cerebras.ai/platform",
    },
    KeySlot {
        name: "groq",
        label: "Groq の API の鍵",
        hint: "短い会話の予備に使う。無料枠は少ない（1 日 100 回ほど）",
        url: "https://console.groq.com/keys",
    },
    KeySlot {
        name: "tavily",
        label: "Web 検索（Tavily）の API の鍵",
        hint: "会話で天気・ニュースなどを調べるのに使う（tvly- で始まる。毎月 1,000 回まで無料）。外へ出るのは検索の言葉だけ",
        url: "https://app.tavily.com/home",
    },
    KeySlot {
        name: "calendar-ics",
        label: "Google カレンダーの非公開 URL（iCal）",
        hint: "会話で予定を読むのに使う（読むだけ）。Google カレンダーの設定 › カレンダーの設定 › 「iCal 形式の非公開アドレス」をコピーして貼る。この URL を知っている人は予定を読めるので、鍵と同じに扱う",
        url: "https://calendar.google.com/calendar/r/settings",
    },
    KeySlot {
        name: "kurashi-url",
        label: "Kurashi の URL",
        hint: "会話で体重を Kurashi に記録するのに使う。Kurashi を配置したときに出た URL（https://…on.aws/ など）を貼る",
        url: "",
    },
    KeySlot {
        name: "kurashi-token",
        label: "Kurashi の合言葉",
        hint: "Kurashi を配置したときに出た 32 文字の合言葉（KsanHub の配置のログにも出る）。Kurashi の記録を読み書きできるので、鍵と同じに扱う",
        url: "",
    },
    KeySlot {
        name: "basho-url",
        label: "Basho の API の URL",
        hint: "会話で旅行の予定を読み書きするのに使う。Basho を配置したときに出た API の URL（https://…amazonaws.com など）を貼る。そのあと Basho の設定の「端末を足す」でコードを出し、会話で「Basho に登録して、コードは …」と頼む",
        url: "",
    },
    KeySlot {
        name: "basho-device",
        label: "Basho の端末の合言葉",
        hint: "会話で Basho に登録すると自動で入る（手で入れなくてよい）。Basho の旅行を読み書きできるので、鍵と同じに扱う",
        url: "",
    },
    KeySlot {
        name: "work-user",
        label: "作業用ユーザーの合言葉",
        hint: "作業用の Windows ユーザー（altair-work）のパスワード。OpenCode をそのユーザーで起こすときに使う",
        url: "",
    },
];

pub fn slot(name: &str) -> Option<&'static KeySlot> {
    KEY_SLOTS.iter().find(|s| s.name == name)
}

/// 資格情報の名前
pub fn target(name: &str) -> String {
    format!("altair.{name}")
}

/// 入れる鍵の確かめ：前後の空白を除き、8〜512 文字の、空白のない見える ASCII だけ
pub fn validate(value: &str) -> Result<&str, &'static str> {
    let v = value.trim();
    if v.len() < 8 {
        return Err("短すぎます（8 文字以上）");
    }
    if v.len() > 512 {
        return Err("長すぎます（512 文字まで）");
    }
    if !v.chars().all(|c| ('!'..='~').contains(&c)) {
        return Err("使えない文字が入っています（空白や全角の文字は使えません）");
    }
    Ok(v)
}

/// 鍵の置き場
pub trait KeyStore: Send + Sync {
    fn read(&self, target: &str) -> Option<String>;
    fn write(&self, target: &str, secret: &str) -> std::io::Result<()>;
    fn delete(&self, target: &str) -> std::io::Result<()>;
    fn has(&self, target: &str) -> bool {
        self.read(target).is_some()
    }
}

/// 本物：Windows の資格情報マネージャー
pub struct CredentialStore;

impl KeyStore for CredentialStore {
    fn read(&self, target: &str) -> Option<String> {
        crate::credential::read(target)
    }
    fn write(&self, target: &str, secret: &str) -> std::io::Result<()> {
        crate::credential::write(target, secret)
    }
    fn delete(&self, target: &str) -> std::io::Result<()> {
        crate::credential::delete(target)
    }
}

/// テストと画面の試し撮り用：覚えておくだけ
#[derive(Default)]
pub struct MemoryStore(Mutex<BTreeMap<String, String>>);

impl KeyStore for MemoryStore {
    fn read(&self, target: &str) -> Option<String> {
        self.0.lock().unwrap().get(target).cloned()
    }
    fn write(&self, target: &str, secret: &str) -> std::io::Result<()> {
        self.0.lock().unwrap().insert(target.into(), secret.into());
        Ok(())
    }
    fn delete(&self, target: &str) -> std::io::Result<()> {
        self.0.lock().unwrap().remove(target);
        Ok(())
    }
}

pub type SharedKeys = Arc<dyn KeyStore>;

/// 既定の置き場。テストのビルドでは本物に触れない
pub fn default_store() -> SharedKeys {
    if cfg!(test) {
        Arc::new(MemoryStore::default())
    } else {
        Arc::new(CredentialStore)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn 鍵の確かめ() {
        assert_eq!(validate("  sk-abcdefgh  "), Ok("sk-abcdefgh"));
        assert!(validate("short").is_err());
        assert!(validate("sk-abc def ghi").is_err());
        assert!(validate("sk-あいうえおかきく").is_err());
        assert!(validate(&"a".repeat(513)).is_err());
    }

    #[test]
    fn 名前と覚えておく置き場() {
        assert_eq!(target("deepseek"), "altair.deepseek");
        assert!(slot("deepseek").is_some());
        assert!(slot("anthropic").is_some());
        assert!(slot("openai").is_none());
        let s = MemoryStore::default();
        assert!(!s.has("altair.deepseek"));
        s.write("altair.deepseek", "sk-test-0000").unwrap();
        assert!(s.has("altair.deepseek"));
        s.delete("altair.deepseek").unwrap();
        assert!(!s.has("altair.deepseek"));
    }
}
