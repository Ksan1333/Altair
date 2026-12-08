//! Web 検索（Tavily）。会話のモデルが道具 `web_search` を呼んだときだけ使う（天気・ニュース・調べもの）。
//! 鍵は資格情報マネージャーの `altair.tavily`（鍵の置き場で入れる）。鍵がなければ道具をモデルに見せない。
//! 外へ出るのは、モデルが作った検索の言葉だけ。リポジトリの中身は会話に入らないので、検索にも出ない。

use serde::Serialize;
use serde_json::{Value, json};
use std::time::Duration;

/// 鍵の置き場の名前（資格情報は `altair.tavily`）
pub const KEY_NAME: &str = "tavily";
/// Tavily の API（試験では手元の偽物に向ける）
pub const DEFAULT_BASE: &str = "https://api.tavily.com";
/// 道具の名前
pub const TOOL: &str = "web_search";
/// 返事の下に付ける出典の見出し（声の会話で返事を書き直すときに残すための印にもなる）
pub const SOURCES_HEAD: &str = "\n\n調べたところ：";
/// 1 回の検索で受け取る件数と、1 件あたりモデルに渡す長さ
const MAX_RESULTS: u32 = 5;
const CONTENT_CHARS: usize = 600;
/** 出典の中の画像の行の頭（2026-12-03 ユーザーの希望「文字だけ並べられても分からないので写真も載せて」）。画面が写真にする */
pub const IMAGE_MARK: &str = "画像: ";
/// 1 つの返事に付ける画像の数
const MAX_IMAGES: usize = 4;
/// モデルに選ばせる画像の数（そのうち答えに合うものだけを出す。2026-12-08）
const PICK_IMAGES: usize = 8;
/// 答えの中で画像を選ぶ印（[写真:3]）。残す前に取り除く
pub const IMAGE_PICK: &str = "[写真:";

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Hit {
    pub title: String,
    pub url: String,
    pub content: String,
}

#[derive(Debug, Clone, Default, Serialize, PartialEq)]
pub struct Found {
    pub answer: Option<String>,
    pub hits: Vec<Hit>,
    /// 検索で見つかった画像の URL（https だけ）
    pub images: Vec<String>,
    /// 画像の説明（images と同じ並び。Tavily の include_image_descriptions。ないときは空）
    pub image_notes: Vec<String>,
}

/// モデルに見せる道具の説明（OpenAI 互換の tools）
pub fn tool_spec() -> Value {
    json!({
        "type": "function",
        "function": {
            "name": TOOL,
            "description": "Web を検索して、新しい情報（天気・ニュース・値段・営業時間・最近の出来事・知らないこと）を調べる。覚えていることで足りるときは使わない。",
            "parameters": {
                "type": "object",
                "properties": {
                    "query": { "type": "string", "description": "検索する言葉。日本語でよい。地名・日付など、調べるのに要ることを入れる" }
                },
                "required": ["query"]
            }
        }
    })
}

/// 道具の呼び出しの引数（JSON の文字列）から、検索の言葉を取り出す
pub fn query_of(arguments: &str) -> Option<String> {
    let v: Value = serde_json::from_str(arguments).ok()?;
    let q = v["query"].as_str()?.trim();
    (!q.is_empty()).then(|| q.chars().take(200).collect())
}

/// Tavily で検索する
/// `deep`：リサーチのとき。深く調べ（Tavily の advanced。1 回で 2 回分を使う）、結果を多めに取る
pub async fn search(base: &str, key: &str, query: &str, deep: bool) -> Result<Found, String> {
    let client = reqwest::Client::builder()
        .no_proxy()
        .connect_timeout(Duration::from_secs(5))
        .timeout(Duration::from_secs(20))
        .build()
        .map_err(|e| e.to_string())?;
    let body = json!({ "query": query, "search_depth": if deep { "advanced" } else { "basic" }, "max_results": if deep { RESEARCH_RESULTS } else { MAX_RESULTS }, "include_answer": true, "include_images": true, "include_image_descriptions": true });
    let resp = client
        .post(format!("{}/search", base.trim_end_matches('/')))
        .bearer_auth(key)
        .json(&body)
        .send()
        .await
        .map_err(|_| "検索のサービスにつながりませんでした".to_string())?;
    let status = resp.status().as_u16();
    match status {
        200 => {}
        401 | 403 => {
            return Err(
                "検索の鍵が通りませんでした（鍵の置き場の Tavily の鍵を確かめてください）".into(),
            );
        }
        429 | 432 | 433 => return Err("検索の回数の上限に達しました".into()),
        _ => return Err(format!("検索に失敗しました（{status}）")),
    }
    let v: Value = resp
        .json()
        .await
        .map_err(|_| "検索の答えを読めませんでした".to_string())?;
    Ok(parse(&v))
}

/// Tavily の答えを読む
pub fn parse(v: &Value) -> Found {
    let answer = v["answer"]
        .as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(String::from);
    let hits = v["results"]
        .as_array()
        .map(|a| {
            a.iter()
                .filter_map(|r| {
                    let url = r["url"].as_str()?.to_string();
                    if !(url.starts_with("https://") || url.starts_with("http://")) {
                        return None;
                    }
                    Some(Hit {
                        title: r["title"].as_str().unwrap_or(&url).trim().to_string(),
                        url,
                        content: r["content"]
                            .as_str()
                            .unwrap_or("")
                            .chars()
                            .take(CONTENT_CHARS)
                            .collect(),
                    })
                })
                .collect()
        })
        .unwrap_or_default();
    // 画像は文字の URL か { url } の形で来る。https だけを使う（写しは本体が中継する）
    let pairs: Vec<(String, String)> = v["images"]
        .as_array()
        .map(|a| {
            a.iter()
                .filter_map(|i| {
                    let u = i.as_str().or_else(|| i["url"].as_str())?.trim();
                    let note = i["description"].as_str().unwrap_or("").chars().take(120).collect::<String>();
                    Some((u.to_string(), note))
                })
                .filter(|(u, _)| {
                    u.starts_with("https://")
                        && !u.contains(char::is_whitespace)
                        && u.len() <= 1_000
                })
                .take(PICK_IMAGES)
                .collect()
        })
        .unwrap_or_default();
    let (images, image_notes) = pairs.into_iter().unzip();
    Found {
        answer,
        hits,
        images,
        image_notes,
    }
}

/// モデルに返す道具の結果。画像は通し番号（first から）と説明を見せ、答えに合うものだけを選ばせる
pub fn tool_result(found: &Found, first: usize) -> String {
    let images: Vec<Value> = found
        .images
        .iter()
        .enumerate()
        .map(|(i, _)| json!({ "no": first + i, "about": found.image_notes.get(i).cloned().unwrap_or_default() }))
        .collect();
    json!({
        "answer": found.answer,
        "results": found.hits.iter().map(|h| json!({ "title": h.title, "url": h.url, "content": h.content })).collect::<Vec<_>>(),
        "images": images,
        "note": "検索の結果です。ここに書かれていることだけを根拠に答え、分からないところは分からないと言ってください。URL は答えに書かなくてよい（画面に出典を出します）。images は見つかった画像の番号と説明です。答えで挙げた物そのもの（例：おすすめした製品）が写っていると説明から分かる画像だけ、その物を書いた行の終わりに [写真:番号] と書いてください（画面がその写真を出します）。合うか分からない画像・関係のない画像は書きません。画像の URL は書きません。"
    })
    .to_string()
}

/// 答えから [写真:番号] を取り除き、選ばれた番号（出てきた順・重なりなし）を返す
pub fn take_image_picks(text: &str) -> (String, Vec<usize>) {
    let mut out = String::with_capacity(text.len());
    let mut picks = Vec::new();
    let mut rest = text;
    while let Some(i) = rest.find(IMAGE_PICK) {
        out.push_str(&rest[..i]);
        let after = &rest[i + IMAGE_PICK.len()..];
        match after.find(']') {
            Some(j) if j <= 6 => {
                for n in after[..j].split([',', '、']).filter_map(|x| x.trim().parse::<usize>().ok()) {
                    if !picks.contains(&n) {
                        picks.push(n);
                    }
                }
                rest = &after[j + 1..];
                // 印の前の空白は残さない
                while out.ends_with(' ') {
                    out.pop();
                }
            }
            _ => {
                out.push_str(IMAGE_PICK);
                rest = after;
            }
        }
    }
    out.push_str(rest);
    (out, picks)
}

/// リサーチの検索の結果（モデルに渡す文）。出典に通し番号（`number` が URL から決める）を付け、本文で [番号] と書けるようにする
pub fn tool_result_numbered(found: &Found, number: impl Fn(&str) -> usize) -> String {
    json!({
        "answer": found.answer,
        "results": found.hits.iter().map(|h| json!({ "no": number(&h.url), "title": h.title, "url": h.url, "content": h.content })).collect::<Vec<_>>(),
        "note": "検索の結果です。ここに書かれていることだけを根拠にし、報告書では根拠にした結果の no を [1] のように文の後ろに付けてください。URL は書かなくてよい（画面に番号付きの出典を出します）。"
    })
    .to_string()
}

/// リサーチで 1 回の検索から取る結果の数・出典に並べる数
const RESEARCH_RESULTS: u32 = 6;
pub const RESEARCH_SOURCES: usize = 40;

/// 返事の下に付ける出典（同じ URL は 1 つにまとめ、6 件まで）と、見つかった画像（4 つまで。行の頭は IMAGE_MARK）
pub fn sources_footer(hits: &[Hit], images: &[String]) -> String {
    sources_footer_with(hits, images, 6, false)
}

/// [`sources_footer`] の、並べる数と番号（リサーチ。題名の前に [1] を付ける）を選べる形
pub fn sources_footer_with(hits: &[Hit], images: &[String], max: usize, numbered: bool) -> String {
    let mut seen = Vec::<&str>::new();
    let mut lines = String::new();
    for h in hits {
        if seen.contains(&h.url.as_str()) || seen.len() >= max {
            continue;
        }
        seen.push(&h.url);
        let title: String = h.title.chars().take(60).collect();
        if numbered {
            lines.push_str(&format!("\n- [{}] {title} {}", seen.len(), h.url));
        } else {
            lines.push_str(&format!("\n- {title} {}", h.url));
        }
    }
    let mut shown = Vec::<&str>::new();
    for u in images {
        if shown.contains(&u.as_str()) || shown.len() >= MAX_IMAGES {
            continue;
        }
        shown.push(u);
        lines.push_str(&format!("\n- {IMAGE_MARK}{u}"));
    }
    if lines.is_empty() {
        String::new()
    } else {
        format!("{SOURCES_HEAD}{lines}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn 道具の引数から検索の言葉を取り出す() {
        assert_eq!(
            query_of(r#"{"query":" 東京 天気 明日 "}"#).as_deref(),
            Some("東京 天気 明日")
        );
        assert_eq!(query_of(r#"{"query":""}"#), None);
        assert_eq!(query_of("壊れた"), None);
        assert_eq!(
            query_of(&format!(r#"{{"query":"{}"}}"#, "あ".repeat(300)))
                .unwrap()
                .chars()
                .count(),
            200
        );
    }

    #[test]
    fn 答えを読み_http_でない出典は捨てる() {
        let v = json!({
            "answer": "明日の東京は晴れ。",
            "results": [
                { "title": "天気予報", "url": "https://example.com/a", "content": "晴れ 最高 12 度" },
                { "title": "あやしい", "url": "javascript:alert(1)", "content": "x" },
                { "url": "https://example.com/b", "content": "あ".repeat(1000) }
            ]
        });
        let f = parse(&v);
        assert_eq!(f.answer.as_deref(), Some("明日の東京は晴れ。"));
        assert_eq!(f.hits.len(), 2);
        assert_eq!(f.hits[1].title, "https://example.com/b");
        assert_eq!(f.hits[1].content.chars().count(), 600);
        assert!(tool_result(&f, 1).contains("晴れ 最高 12 度"));
    }

    #[test]
    fn 答えの写真の印を取り除き_番号を返す() {
        let (t, p) = take_image_picks("1 位：製品 A [写真:2]\n2 位：製品 B [写真:5、2]\n価格は [写真:x] 不明");
        assert_eq!(t, "1 位：製品 A\n2 位：製品 B\n価格は 不明");
        assert_eq!(p, vec![2, 5]);
    }

    #[test]
    fn 出典は同じ_url_をまとめる() {
        let h = |u: &str| Hit {
            title: "題".into(),
            url: u.into(),
            content: String::new(),
        };
        let s = sources_footer(
            &[
                h("https://a.example"),
                h("https://a.example"),
                h("https://b.example"),
            ],
            &[],
        );
        assert_eq!(
            s,
            format!("{SOURCES_HEAD}\n- 題 https://a.example\n- 題 https://b.example")
        );
        assert_eq!(sources_footer(&[], &[]), "");
        let s = sources_footer(
            &[],
            &[
                "https://img.example/a.jpg".into(),
                "https://img.example/a.jpg".into(),
            ],
        );
        assert_eq!(
            s,
            format!("{SOURCES_HEAD}\n- {IMAGE_MARK}https://img.example/a.jpg")
        );
        let f = parse(
            &json!({ "images": ["https://i.example/1.png", { "url": "https://i.example/2.png" }, "http://i.example/3.png", "javascript:x"] }),
        );
        assert_eq!(
            f.images,
            vec!["https://i.example/1.png", "https://i.example/2.png"]
        );
    }
}
