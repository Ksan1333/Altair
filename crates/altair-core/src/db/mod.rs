//! SQLite（`altair.db`）。WAL。版は `PRAGMA user_version` で持ち、起動時に順に上げる（仕様書 12 章）。
//! 起動時に `PRAGMA quick_check` を行い、だめなら開かない（呼ぶ側が書き込みを止めて知らせる。14 章）。

mod approvals;
mod artifacts;
mod conversations;
mod devices;
mod memories;
mod models;
mod notices;
mod repos;
mod shots;
mod subscriptions;
mod tasks;
mod tool_events;
mod uploads;
mod usage;
mod wallet;

pub use approvals::Approval;
pub use artifacts::{Artifact, ArtifactVersion};
pub use conversations::{Conversation, Message};
pub use devices::Device;
pub use memories::{Memory, NewMemory};
pub use notices::{Notice, PushTarget};
pub use repos::Repo;
pub use shots::TaskShot;
pub use subscriptions::Subscription;
pub use tasks::{Chain, Task, TaskUsage};
pub use tool_events::ToolEvent;
pub use uploads::Upload;
pub use usage::{CallRow, ModelSpend, SpendRows, TaskBudget, TaskSpend, UsageRecord};
pub use wallet::WalletSample;

#[cfg(test)]
pub(crate) use repos::sample as sample_repo;
#[cfg(test)]
pub(crate) use usage::add_task;

use crate::{Error, Result};
use rusqlite::Connection;
use std::path::Path;
use std::sync::{Mutex, MutexGuard};
use std::time::Duration;

/// 版ごとの DB の作り。足すときは末尾に足し、前のものは変えない
const MIGRATIONS: &[&str] = &[
    include_str!("../../migrations/0001_init.sql"),
    include_str!("../../migrations/0002_usage_detail.sql"),
    include_str!("../../migrations/0003_approvals.sql"),
    include_str!("../../migrations/0004_task_base.sql"),
    include_str!("../../migrations/0005_message_detail.sql"),
    include_str!("../../migrations/0006_plan_check.sql"),
    include_str!("../../migrations/0007_notifications.sql"),
    include_str!("../../migrations/0008_memory.sql"),
    include_str!("../../migrations/0009_artifacts_pin.sql"),
    include_str!("../../migrations/0010_uploads.sql"),
    include_str!("../../migrations/0011_task_chain.sql"),
    include_str!("../../migrations/0012_task_transcripts.sql"),
    include_str!("../../migrations/0013_task_batch_original.sql"),
    include_str!("../../migrations/0014_usage_task_index.sql"),
    include_str!("../../migrations/0015_model_capabilities.sql"),
    include_str!("../../migrations/0016_routing_decisions.sql"),
    include_str!("../../migrations/0017_task_shots.sql"),
    include_str!("../../migrations/0017_task_conversation.sql"),
    include_str!("../../migrations/0018_tool_events.sql"),
];

/// DB。1 つの接続を Mutex で守って使う（Altair の書き込みは少ないので、これで足りる）
pub struct Store {
    conn: Mutex<Connection>,
}

impl Store {
    /// ファイルの DB を開く（なければ作る）
    pub fn open(path: &Path) -> Result<Self> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let conn = Connection::open(path)?;
        conn.busy_timeout(Duration::from_secs(5))?;
        // 壊れた DB には何も書かない（WAL への切り替えも書き込みなので、確かめてから）
        quick_check(&conn)?;
        let _: String = conn.query_row("PRAGMA journal_mode = WAL", [], |r| r.get(0))?;
        Self::prepare(conn)
    }

    /// メモリの DB（テスト用）
    pub fn open_in_memory() -> Result<Self> {
        Self::prepare(Connection::open_in_memory()?)
    }

    fn prepare(conn: Connection) -> Result<Self> {
        conn.execute_batch("PRAGMA foreign_keys = ON; PRAGMA synchronous = NORMAL;")?;
        migrate(&conn)?;
        Ok(Self {
            conn: Mutex::new(conn),
        })
    }

    /// 接続を借りる。前の持ち主が途中で落ちていても使い続ける（SQLite の取り消しは接続の側で済んでいる）
    pub fn conn(&self) -> MutexGuard<'_, Connection> {
        self.conn.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// 今の DB の版
    pub fn version(&self) -> Result<i64> {
        Ok(self
            .conn()
            .query_row("PRAGMA user_version", [], |r| r.get(0))?)
    }

    /// 画面を新しくする目安。作業と承認を別々に返す（同じ値なら、その側は変わっていない）
    pub fn live_versions(&self) -> Result<(i64, i64)> {
        Ok(self.conn().query_row(
            "SELECT (SELECT COALESCE(MAX(updated_ms), 0) + COUNT(*) FROM tasks),
                    (SELECT COALESCE(MAX(created_ms), 0) + COALESCE(MAX(decided_ms), 0) + COUNT(*) FROM approvals)",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )?)
    }
}

/// 壊れていないかを確かめる（仕様書 14 章。だめなら開かず、呼ぶ側が知らせる）
fn quick_check(conn: &Connection) -> Result<()> {
    // 壊れ方によっては、確かめる問い合わせそのものが失敗する（ファイルが DB でないなど）
    let check: String = conn
        .query_row("PRAGMA quick_check", [], |r| r.get(0))
        .map_err(|e| Error::Corrupt(e.to_string()))?;
    if check != "ok" {
        return Err(Error::Corrupt(check));
    }
    Ok(())
}

/// 版を順に上げる。1 つの版ごとに 1 つのトランザクションで行い、失敗したらその版の前に戻す
fn migrate(conn: &Connection) -> Result<()> {
    let current: i64 = conn.query_row("PRAGMA user_version", [], |r| r.get(0))?;
    let target = MIGRATIONS.len() as i64;
    if current > target {
        return Err(Error::Invalid(format!(
            "この DB は新しい版の Altair で作られています（DB の版 {current}）。Altair を新しくしてください"
        )));
    }
    for (i, sql) in MIGRATIONS.iter().enumerate().skip(current as usize) {
        let version = i as i64 + 1;
        let tx = conn.unchecked_transaction()?;
        tx.execute_batch(sql)
            .and_then(|_| tx.pragma_update(None, "user_version", version))
            .map_err(|e| Error::Migration(format!("版 {version}: {e}")))?;
        tx.commit()?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn 作ると最後の版まで上がる() {
        let s = Store::open_in_memory().unwrap();
        assert_eq!(s.version().unwrap(), MIGRATIONS.len() as i64);
    }

    #[test]
    fn 作業ごとの使用量は索引で探す() {
        // /api/tasks は作業 1 件ごとに task_usage を呼ぶ。索引が無いと usage 全体を走査し、
        // 使った量がたまるほど一覧が遅くなる（2026-12-03「一覧への反映が遅い」）
        let s = Store::open_in_memory().unwrap();
        let conn = s.conn();
        let mut st = conn
            .prepare(
                "EXPLAIN QUERY PLAN SELECT COUNT(*), COALESCE(SUM(input_hit), 0), COALESCE(SUM(input_miss), 0), \
                 COALESCE(SUM(cache_write), 0), COALESCE(SUM(output), 0) \
                 FROM usage WHERE task_id = ?1 AND status = 'ok'",
            )
            .unwrap();
        let plan = st
            .query_map(["t1"], |r| r.get::<_, String>(3))
            .unwrap()
            .map(|r| r.unwrap())
            .collect::<Vec<_>>()
            .join("\n");
        assert!(
            plan.contains("usage_task"),
            "usage を作業の索引で引いていません: {plan}"
        );
        assert!(
            !plan.contains("SCAN usage"),
            "usage 全体を走査しています: {plan}"
        );
    }

    #[test]
    fn 画面を新しくする目安は作業と承認を別々に増やす() {
        let s = Store::open_in_memory().unwrap();
        let (t0, a0) = s.live_versions().unwrap();

        add_task(&s, "t1", "作業", None, None);
        let (t1, a1) = s.live_versions().unwrap();
        assert!(t1 > t0, "作業が増えた: {t0} -> {t1}");
        assert_eq!(a1, a0, "作業だけが増えたのに承認も変わった");

        assert!(s.set_task_status("t1", "running", &[], None).unwrap());
        let (t2, a2) = s.live_versions().unwrap();
        assert!(t2 > t1, "作業の状態が変わった: {t1} -> {t2}");
        assert_eq!(a2, a1, "作業だけが変わったのに承認も変わった");

        let id = s
            .add_approval(
                Some("t1"),
                None,
                "req",
                "permission",
                &serde_json::json!({}),
            )
            .unwrap()
            .unwrap();
        let (t3, a3) = s.live_versions().unwrap();
        assert_eq!(t3, t2, "承認だけが増えたのに作業も変わった");
        assert!(a3 > a2, "承認が増えた: {a2} -> {a3}");

        assert!(s.decide_approval(id, "once", "この PC").unwrap());
        let (t4, a4) = s.live_versions().unwrap();
        assert_eq!(t4, t3, "承認に答えたのに作業も変わった");
        assert!(a4 > a3, "承認に答えた: {a3} -> {a4}");
    }

    #[test]
    fn ファイルの_db_は開き直しても版が変わらず_wal_になる() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("sub").join("altair.db");
        {
            let s = Store::open(&path).unwrap();
            s.conn().execute("INSERT INTO devices (name, token_hash, created_ms) VALUES ('[端末名]', 'h', 1)", []).unwrap();
        }
        let s = Store::open(&path).unwrap();
        assert_eq!(s.version().unwrap(), MIGRATIONS.len() as i64);
        let mode: String = s
            .conn()
            .query_row("PRAGMA journal_mode", [], |r| r.get(0))
            .unwrap();
        assert_eq!(mode, "wal");
        let n: i64 = s
            .conn()
            .query_row("SELECT COUNT(*) FROM devices", [], |r| r.get(0))
            .unwrap();
        assert_eq!(n, 1);
    }

    #[test]
    fn 新しい版の_db_は開かない() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("altair.db");
        {
            let c = Connection::open(&path).unwrap();
            c.pragma_update(None, "user_version", 99).unwrap();
        }
        let err = Store::open(&path).err().unwrap();
        assert!(err.to_string().contains("新しい版の Altair"), "{err}");
    }

    #[test]
    fn db_でないファイルは開かず_書き込みもしない() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("altair.db");
        let junk = "これは DB ではありません。".repeat(200);
        std::fs::write(&path, &junk).unwrap();
        let err = Store::open(&path).err().unwrap();
        assert!(matches!(err, Error::Corrupt(_)), "{err}");
        assert!(err.to_string().contains("書き込みを止めました"), "{err}");
        assert_eq!(
            std::fs::read_to_string(&path).unwrap(),
            junk,
            "中身を変えない"
        );
        assert!(!dir.path().join("altair.db-wal").exists(), "WAL も作らない");
    }

    #[test]
    fn 版を上げるのに失敗したら前に戻す() {
        let c = Connection::open_in_memory().unwrap();
        c.execute_batch("CREATE TABLE devices (x INTEGER)").unwrap(); // 最初の版とぶつかる
        let err = migrate(&c).err().unwrap();
        assert!(matches!(err, Error::Migration(_)), "{err}");
        let v: i64 = c
            .query_row("PRAGMA user_version", [], |r| r.get(0))
            .unwrap();
        assert_eq!(v, 0);
        let repos: i64 = c
            .query_row(
                "SELECT COUNT(*) FROM sqlite_master WHERE name = 'repos'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(repos, 0, "途中まで作った表も残さない");
    }
}
