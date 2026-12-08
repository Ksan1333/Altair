//! モデルの能力の表（`docs/AI_SYSTEM.md` 1 章）。
//! 能力ごとに「ある・ない・分からない」を区別し、分からないものを「ある」として扱わない。
//! 出どころ（既定の表・公式の文書・提供元の API・Altair の試し・持ち主の設定）と、確かめた時刻・確からしさを持つ。
//! 使えるかどうか（止まっている・鍵がない・残高切れ）はここに入れない（ルーターが別に見る）

use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;

/// 試した結果が古いとみなす長さ（確からしさを 1 段下げる）
pub const STALE_MS: i64 = 30 * 24 * 60 * 60 * 1000;

/// 作業（OpenCode）に要る窓の長さ。OpenCode の指示と道具の一覧だけで 1 万トークンを超え、
/// Ollama の既定の 4096 では入りきらずに何も変えずに終わった（2026-12-03）
pub const TASK_MIN_CONTEXT: u32 = 32_768;

/// Ollama がモデルを動かすときの既定の窓（num_ctx）。この PC の Ollama 0.40.19 で `/api/ps` が 4096 を返した（2026-12-04）。
/// OpenAI 互換の窓口（/v1）は頼みの num_ctx を無視するので、広げるには Altair 専用の派生モデルを作る（[`super::ollama`]）
pub const OLLAMA_DEFAULT_CTX: u32 = 4096;

/// 作業に要るもの（道具・窓の長さ。送り先が「ローカルだけ」なら外へ出ないこと）
pub fn task_needs(local_only: bool) -> Needs {
    Needs {
        tools: true,
        context_tokens: Some(TASK_MIN_CONTEXT),
        local_only,
        ..Needs::default()
    }
}

/// 既定の表を公式の文書・models.dev で確かめた日（2026-12-04 0 時 JST）
const CHECKED_DOCS_MS: i64 = 1_796_310_000_000;
/// M0 の比べ（2026-11-30）で、OpenCode からの道具呼び出しが本物のモデルで通った日
const CHECKED_M0_MS: i64 = 1_795_964_400_000;

/// 出どころ。並びが強さの順（後ろほど強い）
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Source {
    /// コードの既定の表（文書を写したもの）
    Builtin,
    /// 公式の文書・models.dev
    Docs,
    /// 持ち主が設定で書いた
    Owner,
    /// 提供元の API が返した（Ollama の /api/show など）
    Provider,
    /// Altair が実際に試した
    Probe,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Confidence {
    Low,
    Medium,
    High,
}

impl Source {
    pub fn confidence(self) -> Confidence {
        match self {
            Source::Probe | Source::Provider => Confidence::High,
            Source::Builtin | Source::Docs | Source::Owner => Confidence::Medium,
        }
    }
}

/// 1 つの能力の事実。`value` が None なら「分からない」
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Fact<T> {
    pub value: Option<T>,
    pub source: Source,
    pub checked_ms: Option<i64>,
    pub confidence: Confidence,
}

impl<T> Default for Fact<T> {
    fn default() -> Self {
        Self::unknown()
    }
}

impl<T> Fact<T> {
    /// 分からない
    pub fn unknown() -> Self {
        Self {
            value: None,
            source: Source::Builtin,
            checked_ms: None,
            confidence: Confidence::Low,
        }
    }

    pub fn known(value: T, source: Source, checked_ms: Option<i64>) -> Self {
        Self {
            value: Some(value),
            source,
            checked_ms,
            confidence: source.confidence(),
        }
    }

    /// 重ねる：other が分かっていて、出どころが同じか強ければ other を使う。分からないもので上書きしない
    fn over(self, other: Self) -> Self {
        match (&self.value, &other.value) {
            (_, None) => self,
            (None, Some(_)) => other,
            (Some(_), Some(_)) if other.source >= self.source => other,
            _ => self,
        }
    }

    /// 試した結果が古ければ、確からしさを 1 段下げる
    fn aged(mut self, now_ms: i64) -> Self {
        if self.source == Source::Probe
            && self.checked_ms.is_some_and(|t| now_ms - t > STALE_MS)
            && self.confidence == Confidence::High
        {
            self.confidence = Confidence::Medium;
        }
        self
    }
}

/// 外へ出るか
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Location {
    Cloud,
    Local,
}

/// データの行き先
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DataPolicy {
    /// この PC から出ない
    Local,
    /// 外の会社に送る
    External,
    Unknown,
}

/// 1 つのモデルの能力
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelCaps {
    /// `プロバイダー/モデル`
    pub id: String,
    pub location: Location,
    pub data: DataPolicy,
    pub tool_calling: Fact<bool>,
    pub vision: Fact<bool>,
    pub structured_output: Fact<bool>,
    pub streaming: Fact<bool>,
    pub reasoning: Fact<bool>,
    pub code: Fact<bool>,
    pub context_tokens: Fact<u32>,
    pub max_output_tokens: Fact<u32>,
    /// 入力が提供元の学習に使われ得るか（T2。2026-12-06）。無料枠のクラウド（Gemini の無料枠・OpenRouter の `:free`・Groq）は
    /// 使われるとして扱い、外へ出さない会話・個人の話には使わない（[`trains_rule`]）
    #[serde(default)]
    pub trains_on_input: bool,
}

/// 入力が学習に使われるとして扱うモデルか（名前で決める）。Gemini の無料枠は公式に「改善に使う」とあり、
/// OpenRouter の `:free` は提供元しだい、Groq は確かめていないので、どれも安全側で「使われる」とする
pub fn trains_rule(id: &str) -> bool {
    let p = provider_of(id);
    p == "gemini" || p == "cerebras" || p == "groq" || id.ends_with(":free")
}

impl ModelCaps {
    /// 何も分からないモデル。`local/` で始まれば local（データは出ない）、ほかは cloud（外へ出る）
    pub fn new(id: &str) -> Self {
        let local = provider_of(id) == "local";
        Self {
            id: id.to_string(),
            location: if local {
                Location::Local
            } else {
                Location::Cloud
            },
            data: if local {
                DataPolicy::Local
            } else {
                DataPolicy::External
            },
            tool_calling: Fact::unknown(),
            vision: Fact::unknown(),
            structured_output: Fact::unknown(),
            streaming: Fact::unknown(),
            reasoning: Fact::unknown(),
            code: Fact::unknown(),
            context_tokens: Fact::unknown(),
            max_output_tokens: Fact::unknown(),
            trains_on_input: trains_rule(id),
        }
    }

    /// 別の出どころの能力を重ねる（項目ごとに強いほう。分からないものでは上書きしない）
    pub fn overlay(self, o: &ModelCaps) -> Self {
        // 外へ出るかは安全側に倒す（どれかの出どころが外と言えば外。Ollama のクラウドのモデルなど）
        let location = if self.location == Location::Cloud || o.location == Location::Cloud {
            Location::Cloud
        } else {
            Location::Local
        };
        let data = match (self.data, o.data) {
            (DataPolicy::External, _) | (_, DataPolicy::External) => DataPolicy::External,
            (DataPolicy::Unknown, _) | (_, DataPolicy::Unknown) => DataPolicy::Unknown,
            _ => DataPolicy::Local,
        };
        Self {
            id: self.id,
            location,
            data,
            tool_calling: self.tool_calling.over(o.tool_calling.clone()),
            vision: self.vision.over(o.vision.clone()),
            structured_output: self.structured_output.over(o.structured_output.clone()),
            streaming: self.streaming.over(o.streaming.clone()),
            reasoning: self.reasoning.over(o.reasoning.clone()),
            code: self.code.over(o.code.clone()),
            context_tokens: self.context_tokens.over(o.context_tokens.clone()),
            max_output_tokens: self.max_output_tokens.over(o.max_output_tokens.clone()),
            // 学習に使われるかも安全側（どれかが使われると言えば使われる）
            trains_on_input: self.trains_on_input || o.trains_on_input,
        }
    }

    /// 古い試しの確からしさを下げる
    pub fn aged(self, now_ms: i64) -> Self {
        Self {
            tool_calling: self.tool_calling.aged(now_ms),
            vision: self.vision.aged(now_ms),
            structured_output: self.structured_output.aged(now_ms),
            streaming: self.streaming.aged(now_ms),
            reasoning: self.reasoning.aged(now_ms),
            code: self.code.aged(now_ms),
            context_tokens: self.context_tokens.aged(now_ms),
            max_output_tokens: self.max_output_tokens.aged(now_ms),
            ..self
        }
    }
}

/// `プロバイダー/モデル` のプロバイダー
pub fn provider_of(id: &str) -> &str {
    id.split('/').next().unwrap_or_default()
}

/// 頼みに要るもの
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Needs {
    /// 道具を呼ぶ（作業・調べもの）
    pub tools: bool,
    pub vision: bool,
    pub structured: bool,
    /// 窓の長さの下限
    pub context_tokens: Option<u32>,
    /// 1 回に書く長さの下限
    pub output_tokens: Option<u32>,
    /// 外に出せない（送り先「ローカルだけ」）
    pub local_only: bool,
    /// 入力を学習に使うモデルには出せない（個人の話・外へ出さない会話。T2）
    pub no_training: bool,
}

/// 判定に使う能力
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Cap {
    ToolCalling,
    Vision,
    StructuredOutput,
    Context,
    Output,
    LocalData,
    /// 入力を学習に使わないこと
    NoTraining,
}

/// 外したわけ
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "kind", content = "cap")]
pub enum Reject {
    /// はっきり「ない」・長さが足りない
    Lacks(Cap),
    /// 分からないので外した
    Unknown(Cap),
    /// 宣言はあるが、この用途に要る確かめ（試し・提供元の API）がない
    Unverified(Cap),
}

impl Reject {
    /// 画面と記録に出す短い説明
    pub fn text(self) -> String {
        let (cap, how) = match self {
            Reject::Lacks(c) => (c, "足りません"),
            Reject::Unknown(c) => (c, "分かりません"),
            Reject::Unverified(c) => (c, "確かめていません"),
        };
        let name = match cap {
            Cap::ToolCalling => "道具の呼び出し",
            Cap::Vision => "画像の読み取り",
            Cap::StructuredOutput => "JSON の形の返事",
            Cap::Context => "窓の長さ",
            Cap::Output => "書ける長さ",
            Cap::LocalData => "データを外に出さないこと",
            Cap::NoTraining => "入力を学習に使わないこと",
        };
        format!("{name}が{how}")
    }
}

fn need_flag(f: &Fact<bool>, cap: Cap, out: &mut Vec<Reject>) {
    match f.value {
        Some(true) => {}
        Some(false) => out.push(Reject::Lacks(cap)),
        None => out.push(Reject::Unknown(cap)),
    }
}

fn need_len(f: &Fact<u32>, min: Option<u32>, cap: Cap, out: &mut Vec<Reject>) {
    let Some(min) = min else { return };
    match f.value {
        Some(v) if v >= min => {}
        Some(_) => out.push(Reject::Lacks(cap)),
        None => out.push(Reject::Unknown(cap)),
    }
}

/// 頼みに要るものを満たすか。空なら使ってよい。理由は全部集める（1 つ目で止めない）
pub fn judge(m: &ModelCaps, n: &Needs) -> Vec<Reject> {
    let mut out = Vec::new();
    if n.tools {
        need_flag(&m.tool_calling, Cap::ToolCalling, &mut out);
        // ローカルのモデルを道具に使うのは、試したか提供元の API が言ったときだけ（文書・既定の表の宣言では使わない）
        if m.location == Location::Local
            && m.tool_calling.value == Some(true)
            && m.tool_calling.source < Source::Provider
        {
            out.push(Reject::Unverified(Cap::ToolCalling));
        }
    }
    if n.vision {
        need_flag(&m.vision, Cap::Vision, &mut out);
    }
    if n.structured {
        need_flag(&m.structured_output, Cap::StructuredOutput, &mut out);
    }
    need_len(&m.context_tokens, n.context_tokens, Cap::Context, &mut out);
    need_len(&m.max_output_tokens, n.output_tokens, Cap::Output, &mut out);
    if n.local_only {
        match m.data {
            DataPolicy::Local => {}
            DataPolicy::External => out.push(Reject::Lacks(Cap::LocalData)),
            DataPolicy::Unknown => out.push(Reject::Unknown(Cap::LocalData)),
        }
    }
    if n.no_training && m.trains_on_input {
        out.push(Reject::Lacks(Cap::NoTraining));
    }
    out
}

fn docs<T>(v: T) -> Fact<T> {
    Fact::known(v, Source::Docs, Some(CHECKED_DOCS_MS))
}

/// 既定の表（2026-12-04 時点。出どころは `docs/AI_SYSTEM.md` 1.6）
pub fn builtin() -> Vec<ModelCaps> {
    // DeepSeek の公式の料金のページ（https://api-docs.deepseek.com/quick_start/pricing）
    let deepseek = |id: &str, vision: bool| ModelCaps {
        tool_calling: docs(true),
        vision: docs(vision),
        structured_output: docs(true),
        streaming: docs(true),
        reasoning: docs(true),
        code: docs(true),
        context_tokens: docs(1_000_000),
        max_output_tokens: docs(384_000),
        ..ModelCaps::new(id)
    };
    // Kimi は公式の表を読めていない。models.dev（OpenCode の一覧）の値と、M0 で OpenCode から道具を呼べた実績
    let kimi = ModelCaps {
        tool_calling: Fact::known(true, Source::Probe, Some(CHECKED_M0_MS)),
        vision: docs(true),
        streaming: Fact::known(true, Source::Probe, Some(CHECKED_M0_MS)),
        reasoning: docs(true),
        context_tokens: docs(1_048_576),
        max_output_tokens: docs(1_048_576),
        ..ModelCaps::new("moonshotai/kimi-k3.1-pro")
    };
    // 無料枠のクラウド（T2。会話・付き物の予備。窓の長さだけを入れる。道具は試すまで「分からない」＝道具は渡さない）。
    // 窓は公式の文書の値（Gemini の Flash 系 1,048,576・gpt-oss-120b 131,072）。名前と枠は変わりやすいので、設定の freeCloud で直す
    // 0 円のクラウド（Gemini の OpenAI 互換・Groq の gpt-oss）は、どちらも文書で道具（function calling）を受ける。
    // 書いていなかったので、道具を使う会話の予備から黙って外れていた（2026-12-08）
    let free = |id: &str, ctx: u32| ModelCaps {
        tool_calling: docs(true),
        streaming: docs(true),
        context_tokens: docs(ctx),
        ..ModelCaps::new(id)
    };
    // Claude（T3。Anthropic の文書：窓 100 万・出力 128K・道具・画像）。高いので自動の候補には入れない（ルーターの「上のモデル」は承認つき）
    let claude = |id: &str| ModelCaps {
        tool_calling: docs(true),
        vision: docs(true),
        structured_output: docs(true),
        streaming: docs(true),
        reasoning: docs(true),
        code: docs(true),
        context_tokens: docs(1_000_000),
        max_output_tokens: docs(128_000),
        ..ModelCaps::new(id)
    };
    vec![
        deepseek("deepseek/deepseek-flash", true),
        claude("anthropic/claude-opus-5-5"),
        claude("anthropic/claude-sonnet-5-5"),
        claude("anthropic/claude-haiku-5-5"),
        deepseek("deepseek/deepseek-v4-pro", false),
        kimi,
        free("gemini/gemini-3.8-flash", 1_048_576),
        // Cerebras の無料枠は窓を 65,536 に絞っている（2026-12-08 足した）
        free("cerebras/gpt-oss-120b", 65_536),
        free("groq/openai/gpt-oss-120b", 131_072),
    ]
}

/// 表を作る：既定の表に、出どころの強い記録（試し・提供元・持ち主）を重ね、古い試しの確からしさを下げる
pub fn registry(layers: &[ModelCaps], now_ms: i64) -> BTreeMap<String, ModelCaps> {
    let mut t: BTreeMap<String, ModelCaps> =
        builtin().into_iter().map(|m| (m.id.clone(), m)).collect();
    for l in layers {
        let base = t.remove(&l.id).unwrap_or_else(|| ModelCaps::new(&l.id));
        t.insert(l.id.clone(), base.overlay(l));
    }
    t.into_iter().map(|(k, v)| (k, v.aged(now_ms))).collect()
}

/// Ollama のモデルが外（ollama.com など）へ中継するものか。`/api/show` の `remote_host`・`remote_model`、
/// または名前の `-cloud`・`:cloud`（Ollama 0.12 からのクラウドのモデル）。分からないものは外へ出るとみなさないが、
/// 名前か応答のどちらかに印があれば外とする（安全側）
pub fn ollama_remote(name: &str, show: &Value) -> bool {
    let n = name.to_lowercase();
    show.get("remote_host").is_some_and(|v| !v.is_null())
        || show.get("remote_model").is_some_and(|v| !v.is_null())
        || n.contains("-cloud")
        || n.contains(":cloud")
}

/// Ollama の `/api/show` の parameters（`num_ctx 32768` のような行）から、そのモデルを動かす窓の長さ。
/// 書いていなければ Ollama の既定（[`OLLAMA_DEFAULT_CTX`]）で動く
pub fn run_ctx_of(show: &Value) -> u32 {
    show.get("parameters")
        .and_then(Value::as_str)
        .and_then(|p| {
            p.lines().find_map(|l| {
                let mut it = l.split_whitespace();
                (it.next() == Some("num_ctx"))
                    .then(|| it.next().and_then(|v| v.parse().ok()))
                    .flatten()
            })
        })
        .unwrap_or(OLLAMA_DEFAULT_CTX)
}

/// Ollama の `/api/show` の応答から能力を作る（出どころ provider）。
/// `run_ctx` は Altair が動かす窓の長さ（num_ctx）。モデルの上限と小さいほうを窓の長さにする。
/// `capabilities` がない古い版では、道具・画像は「分からない」のまま
pub fn from_ollama_show(
    name: &str,
    show: &Value,
    run_ctx: Option<u32>,
    now_ms: i64,
) -> Result<ModelCaps, String> {
    if !show.is_object() {
        return Err("Ollama の応答の形が違います".into());
    }
    let at = Some(now_ms);
    let fact = |v: bool| Fact::known(v, Source::Provider, at);
    let mut m = ModelCaps::new(&format!("local/{name}"));
    // Ollama のクラウドのモデル（`-cloud` など。ollama.com へ中継する）は、この PC から外へ出る。ローカルとして扱わない
    if ollama_remote(name, show) {
        m.location = Location::Cloud;
        m.data = DataPolicy::External;
    }
    if let Some(caps) = show.get("capabilities").and_then(Value::as_array) {
        let has = |c: &str| caps.iter().any(|x| x.as_str() == Some(c));
        m.tool_calling = fact(has("tools"));
        m.vision = fact(has("vision"));
        m.reasoning = fact(has("thinking"));
        m.streaming = fact(true);
    }
    let model_ctx = show
        .get("model_info")
        .and_then(Value::as_object)
        .and_then(|o| {
            o.iter()
                .find(|(k, _)| k.ends_with(".context_length"))
                .and_then(|(_, v)| v.as_u64())
        })
        .map(|v| u32::try_from(v).unwrap_or(u32::MAX));
    let ctx = match (model_ctx, run_ctx) {
        (Some(a), Some(b)) => Some(a.min(b)),
        // 動かす長さを決めていなければ、Ollama の既定（小さい）で動くので分からないとする
        (Some(_), None) => None,
        (None, _) => None,
    };
    if let Some(c) = ctx {
        m.context_tokens = Fact::known(c, Source::Provider, at);
    }
    Ok(m)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn 無料枠のクラウドは道具を使う会話の予備になれる() {
        let n = Needs { tools: true, ..Default::default() };
        for id in ["gemini/gemini-3.8-flash", "groq/openai/gpt-oss-120b"] {
            let m = builtin().into_iter().find(|m| m.id == id).unwrap();
            assert!(judge(&m, &n).is_empty(), "{id}: {:?}", judge(&m, &n));
        }
    }
    use serde_json::json;

    fn local(id: &str) -> ModelCaps {
        ModelCaps::new(&format!("local/{id}"))
    }

    fn tools_needs() -> Needs {
        Needs {
            tools: true,
            context_tokens: Some(32_000),
            ..Default::default()
        }
    }

    #[test]
    fn 分からない能力は使ってよいことにしない() {
        let m = ModelCaps::new("openrouter/some:free");
        let r = judge(&m, &tools_needs());
        assert!(r.contains(&Reject::Unknown(Cap::ToolCalling)), "{r:?}");
        assert!(r.contains(&Reject::Unknown(Cap::Context)), "{r:?}");
        // 要らないものは見ない
        assert!(judge(&m, &Needs::default()).is_empty());
    }

    #[test]
    fn ない能力と足りない長さは外し_理由を全部返す() {
        let mut m = local("x");
        m.tool_calling = Fact::known(false, Source::Provider, None);
        m.vision = Fact::known(false, Source::Provider, None);
        m.context_tokens = Fact::known(31_999, Source::Provider, None);
        let r = judge(
            &m,
            &Needs {
                vision: true,
                ..tools_needs()
            },
        );
        assert_eq!(
            r,
            vec![
                Reject::Lacks(Cap::ToolCalling),
                Reject::Lacks(Cap::Vision),
                Reject::Lacks(Cap::Context)
            ]
        );
        // ちょうどは足りる
        m.context_tokens = Fact::known(32_000, Source::Provider, None);
        m.tool_calling = Fact::known(true, Source::Provider, None);
        assert!(judge(&m, &tools_needs()).is_empty());
    }

    #[test]
    fn ローカルの道具は文書の宣言だけでは使わない() {
        let mut m = local("x");
        m.context_tokens = Fact::known(40_000, Source::Provider, None);
        m.tool_calling = docs(true);
        assert_eq!(
            judge(&m, &tools_needs()),
            vec![Reject::Unverified(Cap::ToolCalling)]
        );
        m.tool_calling = Fact::known(true, Source::Owner, None);
        assert_eq!(
            judge(&m, &tools_needs()),
            vec![Reject::Unverified(Cap::ToolCalling)]
        );
        m.tool_calling = Fact::known(true, Source::Provider, None);
        assert!(judge(&m, &tools_needs()).is_empty());
        m.tool_calling = Fact::known(true, Source::Probe, None);
        assert!(judge(&m, &tools_needs()).is_empty());
    }

    #[test]
    fn クラウドの道具は公式の文書で使える() {
        let t = registry(&[], CHECKED_DOCS_MS);
        for id in [
            "deepseek/deepseek-flash",
            "deepseek/deepseek-v4-pro",
            "moonshotai/kimi-k3.1-pro",
        ] {
            assert!(judge(&t[id], &tools_needs()).is_empty(), "{id}");
        }
    }

    #[test]
    fn ローカルだけの送り先では外へ出るモデルと分からないモデルを外す() {
        let n = Needs {
            local_only: true,
            ..Default::default()
        };
        assert!(judge(&local("x"), &n).is_empty());
        let t = registry(&[], 0);
        assert_eq!(
            judge(&t["deepseek/deepseek-flash"], &n),
            vec![Reject::Lacks(Cap::LocalData)]
        );
        let mut u = ModelCaps::new("other/x");
        u.data = DataPolicy::Unknown;
        assert_eq!(judge(&u, &n), vec![Reject::Unknown(Cap::LocalData)]);
    }

    #[test]
    fn 画像はv4_proにはなくflashとkimiにある() {
        let t = registry(&[], 0);
        let n = Needs {
            vision: true,
            ..Default::default()
        };
        assert!(judge(&t["deepseek/deepseek-flash"], &n).is_empty());
        assert!(judge(&t["moonshotai/kimi-k3.1-pro"], &n).is_empty());
        assert_eq!(
            judge(&t["deepseek/deepseek-v4-pro"], &n),
            vec![Reject::Lacks(Cap::Vision)]
        );
    }

    #[test]
    fn 強い出どころが勝ち_分からないもので上書きしない() {
        let mut probe = ModelCaps::new("deepseek/deepseek-flash");
        probe.vision = Fact::known(false, Source::Probe, Some(5));
        let t = registry(&[probe], 10);
        let f = &t["deepseek/deepseek-flash"];
        assert_eq!(f.vision.value, Some(false));
        assert_eq!(f.vision.source, Source::Probe);
        // 試しが分からないと言った項目は、文書の値のまま
        assert_eq!(f.tool_calling.value, Some(true));
        assert_eq!(f.tool_calling.source, Source::Docs);
        // 弱い出どころ（既定の表）では、文書の値を上書きしない
        let mut weak = ModelCaps::new("deepseek/deepseek-flash");
        weak.vision = Fact::known(false, Source::Builtin, None);
        let t = registry(&[weak], 10);
        assert_eq!(t["deepseek/deepseek-flash"].vision.value, Some(true));
    }

    #[test]
    fn 古い試しは確からしさを下げる() {
        let mut p = local("x");
        p.tool_calling = Fact::known(true, Source::Probe, Some(0));
        let fresh = registry(std::slice::from_ref(&p), STALE_MS);
        assert_eq!(fresh["local/x"].tool_calling.confidence, Confidence::High);
        let old = registry(&[p], STALE_MS + 1);
        assert_eq!(old["local/x"].tool_calling.confidence, Confidence::Medium);
        // 値と出どころは変えない（作業に使えるかは出どころで見る）
        assert_eq!(old["local/x"].tool_calling.value, Some(true));
    }

    #[test]
    fn 表にないモデルは何も分からないとして足す() {
        let mut p = local("qwen3:8b");
        p.tool_calling = Fact::known(true, Source::Provider, Some(1));
        let t = registry(&[p], 1);
        let m = &t["local/qwen3:8b"];
        assert_eq!(m.location, Location::Local);
        assert_eq!(m.data, DataPolicy::Local);
        assert_eq!(m.vision.value, None);
    }

    #[test]
    fn ollamaのshowから能力と窓を読む() {
        let show = json!({
            "capabilities": ["completion", "tools", "thinking"],
            "model_info": { "qwen3.context_length": 40960, "general.architecture": "qwen3" }
        });
        let m = from_ollama_show("qwen3:8b", &show, Some(32_768), 7).unwrap();
        assert_eq!(m.id, "local/qwen3:8b");
        assert_eq!(m.tool_calling.value, Some(true));
        assert_eq!(m.tool_calling.source, Source::Provider);
        assert_eq!(m.tool_calling.checked_ms, Some(7));
        assert_eq!(m.vision.value, Some(false));
        assert_eq!(m.reasoning.value, Some(true));
        // モデルの上限と動かす長さの小さいほう
        assert_eq!(m.context_tokens.value, Some(32_768));
        let m = from_ollama_show("qwen3:8b", &show, Some(65_536), 7).unwrap();
        assert_eq!(m.context_tokens.value, Some(40_960));
    }

    #[test]
    fn ollamaの応答が足りなければ分からないのままにする() {
        // 動かす長さを決めていない（Ollama の既定の小さい窓で動く）
        let show = json!({ "capabilities": ["completion", "tools"], "model_info": { "x.context_length": 32768 } });
        let m = from_ollama_show("a", &show, None, 1).unwrap();
        assert_eq!(m.context_tokens.value, None);
        // capabilities がない古い版
        let m = from_ollama_show("a", &json!({ "model_info": {} }), Some(8192), 1).unwrap();
        assert_eq!(m.tool_calling.value, None);
        assert_eq!(m.vision.value, None);
        assert_eq!(m.context_tokens.value, None);
        // 形が違う
        assert!(from_ollama_show("a", &json!("oops"), None, 1).is_err());
        assert!(from_ollama_show("a", &Value::Null, None, 1).is_err());
    }

    #[test]
    fn 動かす窓の長さをparametersから読み_なければollamaの既定() {
        let derived = json!({ "parameters": "temperature 0.6\nnum_ctx                        32768\ntop_k 20" });
        assert_eq!(run_ctx_of(&derived), 32_768);
        assert_eq!(
            run_ctx_of(&json!({ "parameters": "top_k 20" })),
            OLLAMA_DEFAULT_CTX
        );
        assert_eq!(run_ctx_of(&json!({})), OLLAMA_DEFAULT_CTX);
        // 既定の窓のモデルは作業に使えない（2026-12-03 の失敗）
        let show =
            json!({ "capabilities": ["tools"], "model_info": { "q.context_length": 40960 } });
        let m = from_ollama_show("qwen3:8b", &show, Some(run_ctx_of(&show)), 1).unwrap();
        assert_eq!(
            judge(&m, &task_needs(false)),
            vec![Reject::Lacks(Cap::Context)]
        );
    }

    #[test]
    fn ollamaのクラウドのモデルはローカルとして扱わない() {
        let show = json!({ "capabilities": ["tools"], "model_info": { "x.context_length": 131072 }, "parameters": "num_ctx 32768" });
        for (name, s) in [
            ("gpt-oss:120b-cloud", show.clone()),
            ("qwen3-coder:480b-cloud", show.clone()),
            ("some:cloud", show.clone()),
            (
                "plain:7b",
                json!({ "remote_host": "https://ollama.com:443", "remote_model": "x", "capabilities": ["tools"] }),
            ),
        ] {
            let m = from_ollama_show(name, &s, Some(32_768), 1).unwrap();
            assert_eq!(m.location, Location::Cloud, "{name}");
            assert_eq!(m.data, DataPolicy::External, "{name}");
            assert!(judge(&m, &task_needs(true)).contains(&Reject::Lacks(Cap::LocalData)));
        }
        let m = from_ollama_show("qwen3:8b", &show, Some(32_768), 1).unwrap();
        assert_eq!(m.location, Location::Local);
    }

    #[test]
    fn 外したわけを日本語で出す() {
        assert_eq!(
            Reject::Unknown(Cap::ToolCalling).text(),
            "道具の呼び出しが分かりません"
        );
        assert_eq!(Reject::Lacks(Cap::Context).text(), "窓の長さが足りません");
        let j = serde_json::to_value(Reject::Unverified(Cap::ToolCalling)).unwrap();
        assert_eq!(j, json!({ "kind": "unverified", "cap": "tool_calling" }));
    }
}
