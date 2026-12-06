//! 大きな頼みを分けて順に進める（2026-12-03 ユーザーの希望）。
//!
//! - 分ける：ふだんのモデル（2026-12-04 から。前は上のモデル）に、頼みの文だけを渡して、1 つずつ確かめて取り込める作業に分けさせる
//!   （リポジトリの中身は渡さない。中身を読むのは、作業ごとの計画の段）。持ち主が分け方を見て、直してから頼む
//! - 進める：分けた作業は 1 つ目だけを始め、残りは順番待ちで置く。前の作業が終わって取り込まれたら（done）、見張りが次を始める。
//!   前の作業が止まっている・失敗した間は、次は始めない（「今すぐ始める」で飛ばせる）

use super::{EditRequest, Start, WorkError, fail, start_edit, task_model};
use crate::db::{Chain, Repo, Task};
use crate::server::{AppState, Shared};
use serde_json::{Value, json};
use std::time::Duration;

/// 分けた作業の 1 つ
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Part {
    pub title: String,
    pub goal: String,
}

/// 分ける数の上限
pub const PARTS_MAX: usize = 8;

const SPLIT_SYSTEM: &str = "あなたは、持ち主がコーディングのエージェントに出す頼みを、作業に分ける係です。\n\
頼みの文を読み、1 つずつ実装して確かめ、取り込める独立した作業に分けて、JSON だけで答えます。\n\
形：{\"parts\":[{\"title\":\"20 文字までの題名\",\"goal\":\"頼む中身\"}],\"notes\":\"作業にしなかったこと（なければ空）\"}\n\
決まり：\n\
- 頼みに書いてあることだけを作業にします。足したり、広げたりしません。\n\
- 同じ画面・同じ仕組みを触るもの、片方だけでは意味がないものは、1 つの作業にまとめます。\n\
- 前の作業の結果を使うものは後ろに並べます（上から順に 1 つずつ取り込みます）。\n\
- goal には、持ち主の言葉をできるだけそのまま残し、「何を・どこを・どうなれば完了か」が分かるように書きます。\
頼みの中の例・エラーの文・固有の名前は落としません。あいまいなところは、決めつけずに「（要確認：…）」と書き添えます。\n\
- パス・コマンド・コード・エラーの文は、記号も含めて一字も変えずに写します（JSON の文字列では、\\ を \\\\ と書きます）。\n\
- 仕様書・CHANGELOG・README を直すことは、別の作業にせず、その変更をする作業の goal に入れます。\n\
- 「〜は作らない」「〜には触らない」などの条件は、作業にせず、関わる作業すべての goal に書き写します（notes には入れません）。\n\
- 質問・感想・雑談など、コードを変えない部分は parts に入れず、notes に短く書きます。\n\
- 作業は 1〜8 個。分ける必要がなければ 1 個で構いません。";

/// モデルの答え（JSON）から、作業の並びと、作業にしなかったことを読む
pub fn parse_parts(answer: &str) -> Result<(Vec<Part>, String), String> {
    let start = answer.find('{').ok_or("分け方を読めませんでした")?;
    let end = answer.rfind('}').ok_or("分け方を読めませんでした")?;
    let v: Value = serde_json::from_str(&answer[start..=end])
        .map_err(|_| "分け方を読めませんでした".to_string())?;
    let parts: Vec<Part> = v["parts"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|p| {
            let goal = p["goal"].as_str()?.trim();
            let title: String = p["title"]
                .as_str()
                .unwrap_or_default()
                .trim()
                .chars()
                .take(100)
                .collect();
            let title = if title.is_empty() {
                goal.chars().take(20).collect()
            } else {
                title
            };
            (!goal.is_empty()).then(|| Part {
                title,
                goal: goal.chars().take(20_000).collect(),
            })
        })
        .take(PARTS_MAX)
        .collect();
    if parts.is_empty() {
        return Err("作業にできることが見つかりませんでした".into());
    }
    Ok((
        parts,
        v["notes"]
            .as_str()
            .unwrap_or_default()
            .trim()
            .chars()
            .take(2000)
            .collect(),
    ))
}

/// 頼みを作業に分ける（上のモデルに頼む。使った額は月の上限に数える）
pub async fn split(
    app: &AppState,
    repo: &Repo,
    goal: &str,
) -> Result<(Vec<Part>, String), WorkError> {
    let goal = goal.trim();
    if goal.is_empty() || goal.chars().count() > 20_000 {
        return Err(WorkError::Refused(
            "頼むことは 1〜20,000 文字で入れてください".into(),
        ));
    }
    // 送り先が「ローカルだけ」などのリポジトリの頼みは、外のモデルに出さない（ローカルのモデルで分ける）。
    // 分けるのもふだんのモデル（2026-12-04 持ち主の決定：承認なしに上のモデルを使わない。G-10）
    let (model, decision) = task_model(app, repo, crate::ai::router::Kind::Split)?;
    crate::ai::record(app, &decision, None, None);
    let (provider, model_id) = model.split_once('/').unwrap_or_default();
    let link = app
        .chat_link()
        .ok_or_else(|| WorkError::Failed("モデルへの中継が動いていません".into()))?;
    let body = json!({
        "model": model_id,
        "stream": false,
        "messages": [{ "role": "system", "content": SPLIT_SYSTEM }, { "role": "user", "content": format!("リポジトリ：{}\n\n# 頼み\n\n{goal}", repo.name) }],
        "response_format": { "type": "json_object" }
    });
    let client = reqwest::Client::builder()
        .no_proxy()
        .timeout(Duration::from_secs(120))
        .build()
        .map_err(|e| WorkError::Failed(e.to_string()))?;
    let resp = client
        .post(format!("{}/{provider}/chat/completions", link.base))
        .bearer_auth(&link.token)
        .header(reqwest::header::CONTENT_TYPE, "application/json")
        // どのリポジトリの頼みか（中継が送り先を見て、外へ出さない設定なら外のモデルに送らない）
        .header(crate::relay::REPO_HEADER, &repo.id)
        .body(body.to_string())
        .send()
        .await
        .map_err(|_| WorkError::Failed("モデルにつながりませんでした".into()))?;
    if !resp.status().is_success() {
        return Err(WorkError::Failed(format!(
            "分けてもらえませんでした（{}）",
            resp.status().as_u16()
        )));
    }
    let v: Value = resp
        .json()
        .await
        .map_err(|_| WorkError::Failed("モデルの答えを読めませんでした".into()))?;
    parse_parts(
        v["choices"][0]["message"]["content"]
            .as_str()
            .unwrap_or_default(),
    )
    .map_err(WorkError::Failed)
}

/// 分けた作業を順に頼む：1 つ目は今すぐ（空きがなければ順番待ち）、残りは前の作業が終わったら始める。
/// `original` は分ける前の頼み（作業の詳しい画面で見せる。空なら残さない）
pub async fn start_batch(
    app: &Shared,
    repo_id: &str,
    parts: &[Part],
    original: Option<&str>,
    limits: (Option<i64>, Option<i64>),
    conversation_id: Option<&str>,
    model: Option<&str>,
) -> Result<Vec<Task>, WorkError> {
    if parts.is_empty() || parts.len() > PARTS_MAX {
        return Err(WorkError::Refused(format!(
            "作業は 1〜{PARTS_MAX} 個にしてください"
        )));
    }
    let batch_id = crate::new_id();
    if let Some(o) = original.map(str::trim).filter(|o| !o.is_empty()) {
        let o: String = o.chars().take(20_000).collect();
        app.store.set_batch_original(&batch_id, &o).map_err(fail)?;
    }
    let total = parts.len() as i64;
    let mut out: Vec<Task> = Vec::new();
    for (i, p) in parts.iter().enumerate() {
        let after = out.last().map(|t| t.id.clone());
        let req = EditRequest {
            repo_id: repo_id.to_string(),
            title: p.title.clone(),
            goal: p.goal.clone(),
            limit_yen: limits.0,
            limit_min: limits.1,
            start: Start::Now,
            after: after.clone(),
            conversation_id: conversation_id.map(str::to_string),
            model: model.map(str::to_string),
        };
        let t = match start_edit(app, req).await {
            Ok(t) => t,
            // 途中で断られたら、そこまでに置いた作業はそのまま残す（1 つ目はもう始まっている）
            Err(e) if out.is_empty() => return Err(e),
            Err(e) => {
                tracing::warn!("分けた作業の {} 個目を置けませんでした: {e:?}", i + 1);
                break;
            }
        };
        app.store
            .add_task_chain(
                &t.id,
                &Chain {
                    after_id: after,
                    batch_id: batch_id.clone(),
                    seq: i as i64 + 1,
                    total,
                },
            )
            .map_err(fail)?;
        out.push(t);
    }
    tracing::info!("頼みを {} 個の作業に分けて置きました", out.len());
    Ok(out)
}

/// 順番待ちの作業を始めてよいか：分けた作業なら、前の作業が終わっている（done）か、もう無いとき
pub fn ready(app: &AppState, task_id: &str) -> bool {
    match app
        .store
        .task_chain(task_id)
        .ok()
        .flatten()
        .and_then(|c| c.after_id)
    {
        Some(prev) => app
            .store
            .task(&prev)
            .ok()
            .flatten()
            .is_none_or(|t| t.status == "done"),
        None => true,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn 分け方を読む() {
        let a = "```json\n{\"parts\":[{\"title\":\"一覧を日にちで分ける\",\"goal\":\"作業の一覧を日にちで分ける\"},{\"title\":\"\",\"goal\":\"行のどこを押しても開くようにする\"},{\"title\":\"空\",\"goal\":\" \"}],\"notes\":\"感想は作業にしていません\"}\n```";
        let (parts, notes) = parse_parts(a).unwrap();
        assert_eq!(parts.len(), 2);
        assert_eq!(
            parts[0],
            Part {
                title: "一覧を日にちで分ける".into(),
                goal: "作業の一覧を日にちで分ける".into()
            }
        );
        assert_eq!(parts[1].title, "行のどこを押しても開くようにする");
        assert_eq!(notes, "感想は作業にしていません");
        assert!(parse_parts("{\"parts\":[]}").is_err());
        assert!(parse_parts("分けられません").is_err());
    }
}
