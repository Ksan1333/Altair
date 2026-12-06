//! ベンチマークの記録（F-BENCH）。

use rusqlite::{OptionalExtension, params};
use serde::Serialize;

use super::Store;
use crate::{Error, Result, new_id, now_ms};

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BenchRun {
    pub id: String,
    pub model: String,
    pub suite: String,
    pub avg_tps: Option<f64>,
    pub score: Option<f64>,
    pub created_at: i64,
    /// 答えた問題の数。問題セットより少なければ途中で止めた実行
    pub answered: i64,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BenchResult {
    pub id: String,
    pub run_id: String,
    pub question_id: String,
    pub answer: String,
    pub auto_score: Option<f64>,
    pub manual_score: Option<i64>,
    pub tokens_per_sec: Option<f64>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BenchRunDetail {
    pub run: BenchRun,
    pub results: Vec<BenchResult>,
}

/// 実行全体の点数（0〜100）。手動採点を優先し、どちらもない問題は数えない
pub fn recompute_score(results: &[BenchResult]) -> Option<f64> {
    let scores: Vec<f64> = results
        .iter()
        .filter_map(|r| r.manual_score.map(|m| (m as f64 - 1.0) / 4.0).or(r.auto_score))
        .collect();
    if scores.is_empty() {
        return None;
    }
    Some(scores.iter().sum::<f64>() / scores.len() as f64 * 100.0)
}

fn avg_tps(results: &[BenchResult]) -> Option<f64> {
    let t: Vec<f64> = results.iter().filter_map(|r| r.tokens_per_sec).filter(|v| *v > 0.0).collect();
    (!t.is_empty()).then(|| t.iter().sum::<f64>() / t.len() as f64)
}

impl Store {
    pub fn create_bench_run(&self, model: &str, suite: &str) -> Result<String> {
        let id = new_id();
        self.conn.execute(
            "INSERT INTO bench_runs (id, model, suite, created_at) VALUES (?1, ?2, ?3, ?4)",
            params![id, model, suite, now_ms()],
        )?;
        Ok(id)
    }

    pub fn add_bench_result(&self, run_id: &str, question_id: &str, answer: &str, auto_score: Option<f64>, tps: f64) -> Result<()> {
        self.conn.execute(
            "INSERT INTO bench_results (id, run_id, question_id, answer, auto_score, tokens_per_sec) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![new_id(), run_id, question_id, answer, auto_score, tps],
        )?;
        self.refresh_bench_summary(run_id)
    }

    fn refresh_bench_summary(&self, run_id: &str) -> Result<()> {
        let results = self.bench_results(run_id)?;
        self.conn.execute(
            "UPDATE bench_runs SET score = ?2, avg_tps = ?3 WHERE id = ?1",
            params![run_id, recompute_score(&results), avg_tps(&results)],
        )?;
        Ok(())
    }

    pub fn bench_results(&self, run_id: &str) -> Result<Vec<BenchResult>> {
        let mut st = self.conn.prepare_cached(
            "SELECT id, run_id, question_id, answer, auto_score, manual_score, tokens_per_sec
             FROM bench_results WHERE run_id = ?1 ORDER BY id",
        )?;
        let rows = st.query_map(params![run_id], |r| {
            Ok(BenchResult {
                id: r.get(0)?,
                run_id: r.get(1)?,
                question_id: r.get(2)?,
                answer: r.get(3)?,
                auto_score: r.get(4)?,
                manual_score: r.get(5)?,
                tokens_per_sec: r.get(6)?,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// 手動採点（1〜5。None で取り消し）。全体の点数も計算し直す
    pub fn set_manual_score(&self, result_id: &str, score: Option<i64>) -> Result<()> {
        if let Some(v) = score
            && !(1..=5).contains(&v)
        {
            return Err(Error::Invalid("手動採点は 1〜5 です".into()));
        }
        let run_id: Option<String> = self
            .conn
            .query_row("SELECT run_id FROM bench_results WHERE id = ?1", params![result_id], |r| r.get(0))
            .optional()?;
        let run_id = run_id.ok_or_else(|| Error::NotFound(format!("結果 {result_id}")))?;
        self.conn.execute("UPDATE bench_results SET manual_score = ?2 WHERE id = ?1", params![result_id, score])?;
        self.refresh_bench_summary(&run_id)
    }

    pub fn list_bench_runs(&self) -> Result<Vec<BenchRun>> {
        let mut st = self
            .conn
            .prepare(
                "SELECT id, model, suite, avg_tps, score, created_at,
                 (SELECT count(*) FROM bench_results b WHERE b.run_id = bench_runs.id)
                 FROM bench_runs ORDER BY created_at DESC, id DESC",
            )?;
        let rows = st.query_map([], |r| {
            Ok(BenchRun {
                id: r.get(0)?,
                model: r.get(1)?,
                suite: r.get(2)?,
                avg_tps: r.get(3)?,
                score: r.get(4)?,
                created_at: r.get(5)?,
                answered: r.get(6)?,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    pub fn bench_run_detail(&self, run_id: &str) -> Result<BenchRunDetail> {
        let run = self
            .list_bench_runs()?
            .into_iter()
            .find(|r| r.id == run_id)
            .ok_or_else(|| Error::NotFound(format!("ベンチマーク {run_id}")))?;
        Ok(BenchRunDetail { run, results: self.bench_results(run_id)? })
    }

    pub fn delete_bench_run(&self, run_id: &str) -> Result<()> {
        self.conn.execute("DELETE FROM bench_runs WHERE id = ?1", params![run_id])?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn 自動採点と手動採点を合わせて点数にする() {
        let s = Store::open_in_memory().unwrap();
        let run = s.create_bench_run("m", "ja-basic").unwrap();
        s.add_bench_result(&run, "q1", "正解", Some(1.0), 40.0).unwrap();
        s.add_bench_result(&run, "q2", "不正解", Some(0.0), 20.0).unwrap();
        s.add_bench_result(&run, "q3", "手動のみ", None, 0.0).unwrap();
        let d = s.bench_run_detail(&run).unwrap();
        assert_eq!(d.run.score, Some(50.0), "採点のない問題は数えない");
        assert_eq!(d.run.avg_tps, Some(30.0), "0 は平均に入れない");
        assert_eq!(d.run.answered, 3);

        // 手動 5 → 1.0、手動 1 → 0.0。自動より手動を優先する
        s.set_manual_score(&d.results[2].id, Some(5)).unwrap();
        s.set_manual_score(&d.results[0].id, Some(1)).unwrap();
        let score = s.bench_run_detail(&run).unwrap().run.score.unwrap();
        assert!((score - 100.0 / 3.0).abs() < 1e-9, "{score}");

        s.set_manual_score(&d.results[0].id, None).unwrap();
        let score = s.bench_run_detail(&run).unwrap().run.score.unwrap();
        assert!((score - 200.0 / 3.0).abs() < 1e-9, "{score}");

        assert!(s.set_manual_score(&d.results[0].id, Some(6)).is_err());
        assert!(s.set_manual_score("ない", Some(1)).is_err());

        s.delete_bench_run(&run).unwrap();
        assert!(s.list_bench_runs().unwrap().is_empty());
        assert!(s.bench_results(&run).unwrap().is_empty());
    }

    #[test]
    fn 採点がなければ点数はない() {
        assert_eq!(recompute_score(&[]), None);
    }
}
