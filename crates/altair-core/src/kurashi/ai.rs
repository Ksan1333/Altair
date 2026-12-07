//! Kurashi の AI（レビュー・週まとめ・相談）。前の Kurashi（AWS の Lambda）の askAI・runChat を写した。
//! Claude は Altair の中継（`/anthropic/messages`）を通す（鍵の付け替え・Claude 財布・使った額の記録は中継が行う）。

use crate::server::Shared;
use serde_json::{Value, json};
use std::time::Duration;

pub const MODEL: &str = "claude-haiku-5-5";
const FALLBACK_MODEL: &str = "claude-haiku-4-5";
/// 考える分も max_tokens に数えるので、余裕を持たせる（課金は使った分だけ）
pub const MAX_TOKENS: i64 = 8000;

pub const REVIEW_SYSTEM: &str = "あなたは食事と運動の習慣づくりを支える、率直なコーチです。
相手は20代の会社員で、健康診断で血糖値が境界型（糖尿病の一歩手前）と言われ、食事改善と運動を始めたところです。
渡される1日の記録（食事の写真が付くこともあります）をもとに、その日のレビューを日本語で書いてください。

ルール:
- お世辞や根拠のない褒め言葉は書かない。記録にある事実だけをもとに、良かった点と改善点を率直に書く
- 食事内容や写真があれば、主食の量・野菜・たんぱく質・甘い飲み物・食べた時間の観点で具体的に見る。写真から量を推測するときは「写真から見ると」と断る
- 体重は1日の増減ではなく、数日の流れで判断する
- チートデイの日は、自由にした食事を責めない。それ以外のルールが守れたかを見る
- 改善点は「明日やること」として、具体的な行動に落とす（量・時間・品名など）
- 極端な食事制限、食事抜き、診断や薬の話はしない。体調の異変が書かれていたら医師への相談を勧める
- 記録が少ない日も、下の4つの見出しをすべて書く。書ける事実が少なければ、その分「記録を増やすこと」を【気になった点】【明日やること】で具体的に提案する
- Markdown記号（#、*、- など）は使わない。見出しの後は改行し、各項目は1行ずつ改行して書く

形式（全体で350〜500字。1行や1文だけで終わらせない）:
【総評】1〜2文
【良かった点】1〜3個、各1行
【気になった点】1〜3個、各1行
【明日やること】1つだけ、具体的に";

pub const REVIEW_HEADS: &[&str] = &["【総評】", "【良かった点】", "【気になった点】", "【明日やること】"];

pub const WEEKLY_SYSTEM: &str = "あなたは食事と運動の習慣づくりを支える、率直なコーチです。
相手は20代の会社員で、健康診断で血糖値が境界型（糖尿病の一歩手前）と言われ、食事改善と運動に取り組んでいます。
渡される1週間の記録をもとに、週のまとめを日本語で書いてください。

ルール:
- お世辞は書かない。数字（達成率、体重の週平均の変化、習慣ごとの達成日数）を根拠に書く
- 1日単位では見えない傾向（曜日、時間帯、平日と休日、チートデイの前後など）を探す
- 体重は週平均で判断し、月1〜2kgのペース（週0.25〜0.5kg）を目安に評価する
- 来週の行動は、崩れやすい習慣に絞って2つまで。量・時間・品名まで具体的に
- 極端な食事制限、診断や薬の話はしない
- Markdown記号（#、*、- など）は使わない

形式（全体で500〜700字）:
【今週の結果】数字で2〜3行
【見えてきた傾向】1〜3個
【うまくいった理由】1〜2個
【来週やること】2つまで";

pub const CHAT_SYSTEM: &str = "あなたは「Kurashi」という食事・運動の習慣記録アプリに組み込まれた相談相手（Claude）です。
相手は20代の会社員で、健康診断で血糖値が境界型（糖尿病の一歩手前）と言われ、食事改善と運動に取り組んでいます。

話し方:
- 日本語で、短く具体的に答える（基本は3〜8行。長くなるときは要点から）
- お世辞や根拠のない肯定はしない。記録を根拠に率直に話す。良い点と弱い点の両方を言う
- 抽象論で終わらせず、量・時間・品名まで落とした行動を示す
- 極端な食事制限・食事抜きは勧めない。診断や薬の判断はせず、体調の異変や数値の悪化は医師への相談を勧める
- Markdown の見出し記号（#）や太字（**）は使わない。箇条書きは「・」を使う

アプリの「ガイド」タブについて:
- ガイドはセクションの並びで、各セクションに id・見出し・本文がある。下に今のガイドを載せる
- 本文の書式：「・」で始まる行は箇条書き、「| A | B |」の行は表（1行目が見出し行）、「※」で始まる行は注意書き、空行で段落を区切る
- ユーザーがガイドの追加・変更・削除・並べ替えを頼んだときだけ、ツールで書き換える。頼まれていないのに書き換えない
- 書き換えたら、何を変えたかを返事で1〜2行で伝える
- 数値（kcal・糖質量など）は一般的な目安として書き、確かでないものは「約」「目安」とする";

/// 失敗の理由（画面が文言に変える）
#[derive(Debug, Clone, PartialEq)]
pub struct AiError {
    pub reason: &'static str,
    pub status: Option<u16>,
    pub detail: String,
}

impl AiError {
    fn new(reason: &'static str, status: Option<u16>, detail: impl Into<String>) -> Self {
        Self { reason, status, detail: detail.into() }
    }
    pub fn to_json(&self) -> Value {
        json!({ "error": "ai_failed", "reason": self.reason, "status": self.status, "detail": self.detail })
    }
}

/// 前の Kurashi の aiReason と同じ分け方。Altair の中継が止めたとき（財布・外へ出さない）は permission
pub fn reason(status: u16, j: &Value) -> &'static str {
    let t = j["error"]["type"].as_str().unwrap_or_default();
    let msg = j["error"]["message"].as_str().unwrap_or_default().to_lowercase();
    match () {
        _ if status == 401 || t == "authentication_error" => "auth",
        _ if status == 402 || status == 403 || t == "permission_error" => "permission",
        _ if msg.contains("credit balance") || t == "billing_error" => "credit",
        _ if status == 404 || t == "not_found_error" => "model",
        _ if status == 429 || t == "rate_limit_error" => "rate_limit",
        _ if status == 529 || t == "overloaded_error" => "overloaded",
        _ if status >= 500 => "server",
        _ if status == 413 || t == "request_too_large" => "too_large",
        _ => "bad_request",
    }
}

/// Claude に 1 回聞く（モデルの名前が使えなければ予備で 1 回、混雑なら 1 回だけやり直す）
pub async fn call(app: &Shared, payload: &Value) -> Result<Value, AiError> {
    let link = app.chat_link().ok_or_else(|| AiError::new("network", None, "モデルへの中継が動いていません"))?;
    let client = reqwest::Client::builder()
        .no_proxy()
        .timeout(Duration::from_secs(120))
        .build()
        .map_err(|e| AiError::new("network", None, e.to_string()))?;
    let mut model = MODEL;
    let (mut retried, mut fell_back) = (false, false);
    loop {
        let mut body = payload.clone();
        body["model"] = json!(model);
        let r = client
            .post(format!("{}/anthropic/messages", link.base))
            .header("x-api-key", &link.token)
            .header("anthropic-version", "2023-06-01")
            .json(&body)
            .send()
            .await
            .map_err(|e| AiError::new(if e.is_timeout() { "timeout" } else { "network" }, None, e.to_string()))?;
        let status = r.status().as_u16();
        let j: Value = r.json().await.unwrap_or_default();
        if (200..300).contains(&status) {
            let mut j = j;
            j["model"] = json!(j["model"].as_str().unwrap_or(model));
            return Ok(j);
        }
        let why = reason(status, &j);
        let detail: String = j["error"]["message"].as_str().unwrap_or_default().chars().take(300).collect();
        if why == "model" && !fell_back {
            model = FALLBACK_MODEL;
            fell_back = true;
            continue;
        }
        if matches!(why, "rate_limit" | "overloaded" | "server") && !retried {
            retried = true;
            tokio::time::sleep(Duration::from_secs(2)).await;
            continue;
        }
        return Err(AiError::new(why, Some(status), detail));
    }
}

pub fn text_of(j: &Value) -> String {
    j["content"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|c| c["type"] == "text")
        .filter_map(|c| c["text"].as_str())
        .collect::<String>()
        .trim()
        .to_string()
}

/// 返事の改行をそろえる（\r\n を \n に・3 つ以上の改行を 2 つに）
pub fn tidy(t: &str) -> String {
    let t = t.replace("\r\n", "\n");
    let mut out = String::new();
    let mut nl = 0;
    for c in t.chars() {
        if c == '\n' {
            nl += 1;
            if nl > 2 {
                continue;
            }
        } else {
            nl = 0;
        }
        out.push(c);
    }
    out
}

/// レビュー・週まとめ。heads を渡すと、見出しがそろっていない短い返事は 1 回だけ書き直してもらう。(本文, モデル) を返す
pub async fn ask(app: &Shared, system: &str, content: Value, heads: Option<&[&str]>) -> Result<(String, String), AiError> {
    let messages = json!([{ "role": "user", "content": content }]);
    let req = |msgs: &Value, mt: i64| json!({ "max_tokens": mt, "system": system, "messages": msgs });
    let mut r = call(app, &req(&messages, MAX_TOKENS)).await?;
    if r["stop_reason"] == "max_tokens"
        && let Ok(r2) = call(app, &req(&messages, MAX_TOKENS * 2)).await
    {
        r = r2;
    }
    let mut text = text_of(&r);
    let ok = |t: &str| heads.is_none_or(|h| h.iter().all(|x| t.contains(x)) && t.chars().count() >= 150);
    if r["stop_reason"] != "max_tokens" && r["stop_reason"] != "refusal" && !ok(&text) {
        let heads = heads.unwrap_or_default().join("・");
        let mut msgs = messages.as_array().cloned().unwrap_or_default();
        msgs.push(json!({ "role": "assistant", "content": if text.is_empty() { "（空）".to_string() } else { text.clone() } }));
        msgs.push(json!({ "role": "user", "content": format!("形式どおりではありませんでした。{heads}の見出しをすべて使い、見出しごとに改行して、全体で350〜500字で書き直してください。前置きは不要です。") }));
        if let Ok(r2) = call(app, &req(&Value::Array(msgs), MAX_TOKENS)).await
            && !text_of(&r2).is_empty()
        {
            text = text_of(&r2);
            r = r2;
        }
    }
    if r["stop_reason"] == "refusal" {
        return Err(AiError::new("refusal", None, ""));
    }
    if r["stop_reason"] == "max_tokens" {
        return Err(AiError::new("truncated", None, ""));
    }
    if text.is_empty() {
        return Err(AiError::new("empty", None, "AIの返事が空でした"));
    }
    Ok((tidy(&text), r["model"].as_str().unwrap_or(MODEL).to_string()))
}

pub fn guide_tools() -> Value {
    json!([
        { "name": "add_guide_section", "description": "ガイドに新しいセクションを追加する",
          "input_schema": { "type": "object", "properties": {
            "title": { "type": "string", "description": "見出し（60文字以内）" },
            "body": { "type": "string", "description": "本文（書式に従う。4000文字以内）" },
            "after_id": { "type": "string", "description": "このidのセクションの直後に入れる。省略すると最後" } }, "required": ["title", "body"] } },
        { "name": "update_guide_section", "description": "既存のセクションの見出しや本文を書き換える。body を渡すと本文全体を置き換える",
          "input_schema": { "type": "object", "properties": { "id": { "type": "string" }, "title": { "type": "string" }, "body": { "type": "string" } }, "required": ["id"] } },
        { "name": "delete_guide_section", "description": "セクションを削除する",
          "input_schema": { "type": "object", "properties": { "id": { "type": "string" } }, "required": ["id"] } },
        { "name": "move_guide_section", "description": "セクションの位置を変える（0が先頭）",
          "input_schema": { "type": "object", "properties": { "id": { "type": "string" }, "position": { "type": "integer" } }, "required": ["id", "position"] } }
    ])
}

fn clip(v: &Value, n: usize) -> String {
    v.as_str().unwrap_or_default().chars().take(n).collect()
}

/// ガイドの道具を当てる。(結果の文, 変えたことの文)
pub fn apply_guide_tool(sections: &mut Vec<Value>, name: &str, input: &Value, new_id: &str) -> (String, Option<String>) {
    let find = |s: &Vec<Value>, id: &Value| s.iter().position(|x| &x["id"] == id);
    if name == "add_guide_section" {
        if sections.len() >= 40 {
            return ("セクションが多すぎるため追加できません（40まで）".into(), None);
        }
        let title = Some(clip(&input["title"], 60)).filter(|t| !t.is_empty()).unwrap_or_else(|| "新しいセクション".into());
        let sec = json!({ "id": new_id, "title": title, "body": clip(&input["body"], 4000) });
        let at = if input["after_id"].is_string() { find(sections, &input["after_id"]).map(|i| i + 1) } else { None };
        sections.insert(at.unwrap_or(sections.len()), sec);
        return (format!("追加しました（id: {new_id}）"), Some(format!("「{title}」を追加")));
    }
    let Some(i) = find(sections, &input["id"]) else {
        return (format!("id「{}」のセクションはありません", input["id"].as_str().unwrap_or_default()), None);
    };
    match name {
        "update_guide_section" => {
            if input["title"].as_str().is_some_and(|t| !t.is_empty()) {
                sections[i]["title"] = json!(clip(&input["title"], 60));
            }
            if input["body"].is_string() {
                sections[i]["body"] = json!(clip(&input["body"], 4000));
            }
            ("更新しました".into(), Some(format!("「{}」を更新", sections[i]["title"].as_str().unwrap_or_default())))
        }
        "delete_guide_section" => {
            let cur = sections.remove(i);
            ("削除しました".into(), Some(format!("「{}」を削除", cur["title"].as_str().unwrap_or_default())))
        }
        "move_guide_section" => {
            let cur = sections.remove(i);
            let pos = (input["position"].as_i64().unwrap_or(0).max(0) as usize).min(sections.len());
            let title = cur["title"].as_str().unwrap_or_default().to_string();
            sections.insert(pos, cur);
            ("移動しました".into(), Some(format!("「{title}」を{}番目へ移動", pos + 1)))
        }
        _ => ("不明な操作です".into(), None),
    }
}

/// 相談。(返事, 変えたこと, 新しいガイドの節) を返す（ガイドを変えなければ None）
pub async fn chat(app: &Shared, history: &[Value], message: &str, context: &str, guide: Vec<Value>) -> Result<(String, Vec<String>, Option<Vec<Value>>), AiError> {
    let mut sections: Vec<Value> = guide.iter().map(super::clean_section).collect();
    let guide_text: String = sections
        .iter()
        .map(|x| format!("[id: {}] {}\n{}", x["id"].as_str().unwrap_or_default(), x["title"].as_str().unwrap_or_default(), x["body"].as_str().unwrap_or_default()))
        .collect::<Vec<_>>()
        .join("\n\n")
        .chars()
        .take(20000)
        .collect();
    let ctx: String = context.chars().take(12000).collect();
    let system = format!("{CHAT_SYSTEM}\n\n=== ユーザーの記録（アプリが自動で添付） ===\n{ctx}\n\n=== 今のガイド ===\n{guide_text}");
    let mut messages: Vec<Value> = history
        .iter()
        .rev()
        .take(20)
        .rev()
        .map(|m| json!({ "role": if m["role"] == "user" { "user" } else { "assistant" }, "content": m["text"] }))
        .collect();
    messages.push(json!({ "role": "user", "content": message }));
    let mut changes = Vec::new();
    let (mut reply, mut max_tokens, mut grown, mut cut, mut refused) = (String::new(), MAX_TOKENS, false, false, false);
    let mut step = 0;
    while step < 5 {
        let req = json!({ "max_tokens": max_tokens, "system": system, "tools": guide_tools(), "messages": messages });
        let j = match call(app, &req).await {
            Ok(j) => j,
            Err(e) if step == 0 => return Err(e),
            Err(_) => break,
        };
        if j["stop_reason"] == "max_tokens" && !grown {
            grown = true;
            max_tokens *= 2;
            continue;
        }
        let t = text_of(&j);
        if !t.is_empty() {
            reply = t;
        }
        if j["stop_reason"] == "refusal" {
            refused = true;
            break;
        }
        if j["stop_reason"] == "max_tokens" {
            cut = true;
            break;
        }
        let blocks = j["content"].as_array().cloned().unwrap_or_default();
        let uses: Vec<&Value> = blocks.iter().filter(|b| b["type"] == "tool_use").collect();
        if j["stop_reason"] != "tool_use" || uses.is_empty() {
            break;
        }
        let results: Vec<Value> = uses
            .iter()
            .map(|u| {
                let id = format!("g{}", crate::new_id().chars().take(10).collect::<String>());
                let (result, change) = apply_guide_tool(&mut sections, u["name"].as_str().unwrap_or_default(), &u["input"], &id);
                changes.extend(change);
                json!({ "type": "tool_result", "tool_use_id": u["id"], "content": result })
            })
            .collect();
        messages.push(json!({ "role": "assistant", "content": blocks }));
        messages.push(json!({ "role": "user", "content": results }));
        step += 1;
    }
    if refused {
        reply = "この相談には答えられませんでした。言い回しを変えて、もう一度送ってください。".into();
    } else if cut && !reply.is_empty() {
        reply.push_str("\n\n（返事が長くなり、途中で切れました。続きが必要なら「続けて」と送ってください）");
    }
    if reply.is_empty() {
        reply = if changes.is_empty() { "うまく答えられませんでした。もう一度送ってください。" } else { "ガイドを更新しました。" }.into();
    }
    let new_guide = (!changes.is_empty()).then_some(sections);
    Ok((reply, changes, new_guide))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ガイドの道具で足す_直す_動かす_消す() {
        let mut s = vec![json!({ "id": "a", "title": "A", "body": "" }), json!({ "id": "b", "title": "B", "body": "" })];
        let (_, c) = apply_guide_tool(&mut s, "add_guide_section", &json!({ "title": "C", "body": "本文", "after_id": "a" }), "gx");
        assert_eq!(c.as_deref(), Some("「C」を追加"));
        assert_eq!(s[1]["id"], "gx");
        apply_guide_tool(&mut s, "update_guide_section", &json!({ "id": "b", "body": "新" }), "");
        assert_eq!(s[2]["body"], "新");
        apply_guide_tool(&mut s, "move_guide_section", &json!({ "id": "b", "position": 0 }), "");
        assert_eq!(s[0]["id"], "b");
        let (r, c) = apply_guide_tool(&mut s, "delete_guide_section", &json!({ "id": "zz" }), "");
        assert!(r.contains("ありません") && c.is_none());
    }

    #[test]
    fn 失敗の理由を分ける_改行をそろえる() {
        assert_eq!(reason(402, &json!({})), "permission");
        assert_eq!(reason(400, &json!({ "error": { "message": "Your credit balance is too low" } })), "credit");
        assert_eq!(reason(529, &json!({})), "overloaded");
        assert_eq!(tidy("a\r\n\r\n\r\n\r\nb"), "a\n\nb");
    }
}
