//! 日本語ベンチマーク（F-BENCH）。問題は `bench/suites/*.json` で管理する。

use std::{path::Path, sync::Arc};

use serde::{Deserialize, Serialize};
use tokio_util::sync::CancellationToken;

use crate::{
    Error, Result,
    chat::{SharedStore, lock, strip_think},
    engine::{ChatMessage, ChatRequest, Delta, GenParams, LlmEngine},
};

const BUILTIN: &str = include_str!("../bench/suites/ja-basic.json");

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Question {
    pub id: String,
    pub category: String,
    pub prompt: String,
    /// 正解。いずれかが応答に含まれれば正解。ないものは手動採点のみ
    #[serde(default)]
    pub answers: Vec<String>,
    /// 手動採点の目安
    #[serde(default)]
    pub rubric: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Suite {
    pub id: String,
    pub name: String,
    pub questions: Vec<Question>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum BenchEvent {
    Progress { index: usize, total: usize, question_id: String },
    Token { text: String },
    Done { run_id: String, cancelled: bool },
    Error { message: String },
}

/// 同梱の問題セットと、`dir` に置かれた JSON を読む。壊れたファイルは飛ばす
pub fn load_suites(dir: Option<&Path>) -> Result<Vec<Suite>> {
    let mut suites = vec![serde_json::from_str::<Suite>(BUILTIN)?];
    if let Some(dir) = dir
        && let Ok(entries) = std::fs::read_dir(dir)
    {
        for e in entries.flatten() {
            let p = e.path();
            if p.extension().is_some_and(|x| x == "json")
                && let Ok(text) = std::fs::read_to_string(&p)
                && let Ok(s) = serde_json::from_str::<Suite>(&text)
                && !suites.iter().any(|x| x.id == s.id)
            {
                suites.push(s);
            }
        }
    }
    Ok(suites)
}

/// 比較用に正規化する。全角英数を半角に、大文字を小文字にし、空白と桁区切りを除く
pub fn normalize(s: &str) -> String {
    s.chars()
        .map(|c| match c {
            '\u{FF01}'..='\u{FF5E}' => char::from_u32(c as u32 - 0xFEE0).unwrap_or(c),
            _ => c,
        })
        .filter(|c| !c.is_whitespace() && !matches!(c, ',' | '、' | '*' | '`'))
        .flat_map(char::to_lowercase)
        .collect()
}

/// 自動採点。正解があれば 1.0 か 0.0、なければ None（手動採点）
pub fn auto_score(answer: &str, q: &Question) -> Option<f64> {
    if q.answers.is_empty() {
        return None;
    }
    let got = normalize(answer);
    Some(if q.answers.iter().any(|a| got.contains(&normalize(a))) { 1.0 } else { 0.0 })
}

/// 問題セットを順に実行する（F-BENCH-02）。同じ条件で比べるため温度 0・シード固定にする
pub async fn run(
    store: &SharedStore,
    engine: Arc<dyn LlmEngine>,
    suite: &Suite,
    model: &str,
    keep_alive: Option<String>,
    on_event: &mut (dyn FnMut(BenchEvent) + Send),
    cancel: &CancellationToken,
) -> Result<String> {
    if suite.questions.is_empty() {
        return Err(Error::Invalid("問題がありません".into()));
    }
    let run_id = lock(store).create_bench_run(model, &suite.id)?;
    let total = suite.questions.len();
    for (index, q) in suite.questions.iter().enumerate() {
        if cancel.is_cancelled() {
            on_event(BenchEvent::Done { run_id: run_id.clone(), cancelled: true });
            return Ok(run_id);
        }
        on_event(BenchEvent::Progress { index, total, question_id: q.id.clone() });
        let req = ChatRequest {
            model: model.to_string(),
            messages: vec![ChatMessage::new("user", q.prompt.clone())],
            // 温度 0 で思考させると同じ文を繰り返して上限まで答えないモデルがある（実測 412 秒で回答なし）
            params: GenParams { temperature: Some(0.0), seed: Some(42), think: Some(false), ..Default::default() },
            keep_alive: keep_alive.clone(),
            tools: None,
        };
        let mut answer = String::new();
        let mut sink = |d: Delta| {
            if let Delta::Token(text) = d {
                answer.push_str(&text);
                on_event(BenchEvent::Token { text });
            }
        };
        let end = match engine.chat_stream(req, &mut sink, cancel).await {
            Ok(end) => end,
            Err(e) => {
                on_event(BenchEvent::Error { message: e.to_string() });
                return Ok(run_id);
            }
        };
        if end.cancelled {
            on_event(BenchEvent::Done { run_id: run_id.clone(), cancelled: true });
            return Ok(run_id);
        }
        let answer = strip_think(&answer);
        lock(store).add_bench_result(&run_id, &q.id, &answer, auto_score(&answer, q), end.stats.tps)?;
    }
    on_event(BenchEvent::Done { run_id: run_id.clone(), cancelled: false });
    Ok(run_id)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn q(answers: &[&str]) -> Question {
        Question {
            id: "q".into(),
            category: "計算".into(),
            prompt: "p".into(),
            answers: answers.iter().map(|a| a.to_string()).collect(),
            rubric: None,
        }
    }

    #[test]
    fn 同梱の問題セットは5分類すべてを含み正しい形() {
        let suites = load_suites(None).unwrap();
        let s = &suites[0];
        assert_eq!(s.id, "ja-basic");
        for cat in ["敬語変換", "要約", "論理", "計算", "事実確認"] {
            assert!(s.questions.iter().any(|q| q.category == cat), "{cat}");
        }
        let mut ids: Vec<_> = s.questions.iter().map(|q| &q.id).collect();
        ids.sort();
        ids.dedup();
        assert_eq!(ids.len(), s.questions.len(), "id が重複しない");
        // 正解のない問題には採点の目安を付ける
        assert!(s.questions.iter().all(|q| !q.answers.is_empty() || q.rubric.is_some()));
    }

    #[test]
    fn 追加の問題セットを読み壊れたものは飛ばす() {
        let dir = crate::db::testutil::temp_dir("suites");
        std::fs::write(dir.join("a.json"), r#"{"id":"mine","name":"自作","questions":[]}"#).unwrap();
        std::fs::write(dir.join("b.json"), "壊れた").unwrap();
        std::fs::write(dir.join("c.txt"), "対象外").unwrap();
        let ids: Vec<_> = load_suites(Some(&dir)).unwrap().into_iter().map(|s| s.id).collect();
        assert_eq!(ids, vec!["ja-basic", "mine"]);
    }

    #[test]
    fn 表記の揺れを吸収して採点する() {
        assert_eq!(auto_score("答えは 1,234 です", &q(&["1234"])), Some(1.0));
        assert_eq!(auto_score("答えは１２３４です", &q(&["1234"])), Some(1.0));
        assert_eq!(auto_score("**Tokyo**", &q(&["tokyo"])), Some(1.0));
        assert_eq!(auto_score("答えは 12 です", &q(&["1234"])), Some(0.0));
        assert_eq!(auto_score("大阪", &q(&["東京", "大阪"])), Some(1.0));
        assert_eq!(auto_score("何でも", &q(&[])), None);
    }
}
