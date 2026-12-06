//! 保存（SQLite 1 ファイル）。マイグレーションと、各テーブルの読み書き。
//!
//! 注意: messages_fts は messages の rowid（seq 列）を参照する。seq は INTEGER PRIMARY KEY なので
//! VACUUM（KsanHub のバックアップの VACUUM INTO を含む）でも変わらない。

mod agentdb;
mod attach;
mod benchdb;
mod comparedb;
mod conv;
mod memory;
mod preset;

pub use agentdb::AgentStep;
pub use attach::{Attachment, AttachmentData, MAX_ATTACHMENTS, MAX_FILE_CHARS, MAX_IMAGE_BASE64, NewAttachment, validate as validate_attachments};
pub use benchdb::{BenchResult, BenchRun, BenchRunDetail, recompute_score};
pub use comparedb::{CompareRun, CompareStart, Side};
pub use conv::{
    ConvFilter, ConvLink, ConvOptions, ConvPatch, Conversation, ConversationDetail, Message, NewAssistant, PathMessage, SearchHit,
};
pub use memory::{MAX_MEMORY_CHARS, Memory, MemoryNote, is_duplicate as memory_is_duplicate};
pub use preset::{Preset, PresetInput};

use std::path::{Path, PathBuf};

use rusqlite::{Connection, OptionalExtension, backup::Backup, params};

use crate::{Error, Result, settings::Settings};

/// `migrations/NNNN_*.sql`（SPEC §6.3）。番号順に並べる
pub const MIGRATIONS: &[(i64, &str)] = &[
    (1, include_str!("../../migrations/0001_init.sql")),
    (2, include_str!("../../migrations/0002_app_extensions.sql")),
    (3, include_str!("../../migrations/0003_stable_message_rowid.sql")),
    (4, include_str!("../../migrations/0004_memory_attachments.sql")),
    (5, include_str!("../../migrations/0005_agent.sql")),
];

pub struct Store {
    pub(crate) conn: Connection,
    path: Option<PathBuf>,
}

fn bak_path(path: &Path) -> PathBuf {
    let mut s = path.as_os_str().to_owned();
    s.push(".bak");
    PathBuf::from(s)
}

fn configure(conn: &Connection) -> Result<()> {
    conn.pragma_update(None, "foreign_keys", "ON")?;
    // 生成中は頻繁に書くので WAL。NORMAL でも WAL ならアプリの異常終了で失われない
    conn.pragma_update(None, "journal_mode", "WAL")?;
    conn.pragma_update(None, "synchronous", "NORMAL")?;
    conn.busy_timeout(std::time::Duration::from_secs(5))?;
    Ok(())
}

fn user_version(conn: &Connection) -> Result<i64> {
    Ok(conn.query_row("PRAGMA user_version", [], |r| r.get(0))?)
}

fn apply(conn: &mut Connection, migrations: &[(i64, &str)], from: i64) -> Result<()> {
    // テーブルを作り直すマイグレーションで、DROP TABLE が連鎖削除を起こさないようにする。
    // この設定はトランザクションの中では変えられない
    conn.pragma_update(None, "foreign_keys", "OFF")?;
    let result = apply_each(conn, migrations, from);
    conn.pragma_update(None, "foreign_keys", "ON")?;
    result
}

fn apply_each(conn: &mut Connection, migrations: &[(i64, &str)], from: i64) -> Result<()> {
    for (version, sql) in migrations.iter().filter(|(v, _)| *v > from) {
        let tx = conn.transaction()?;
        tx.execute_batch(sql)?;
        let broken: Option<String> = tx.query_row("PRAGMA foreign_key_check", [], |r| r.get(0)).optional()?;
        if let Some(table) = broken {
            return Err(Error::Invalid(format!("マイグレーション {version} のあと {table} の参照が壊れています")));
        }
        tx.pragma_update(None, "user_version", version)?;
        tx.commit()?;
    }
    Ok(())
}

fn copy_db(src: &Connection, dest: &Path) -> Result<()> {
    if let Some(dir) = dest.parent() {
        std::fs::create_dir_all(dir)?;
    }
    if dest.exists() {
        std::fs::remove_file(dest)?;
    }
    let mut out = Connection::open(dest)?;
    let backup = Backup::new(src, &mut out)?;
    backup.run_to_completion(256, std::time::Duration::from_millis(0), None)?;
    Ok(())
}

impl Store {
    pub fn open(path: &Path) -> Result<Self> {
        Self::open_with(path, MIGRATIONS)
    }

    /// 開く。版を上げる前の複製（.bak）は `backup_dir` に作る（アプリでは KsanHub のバックアップの保存先の
    /// `iori\app-backups`。None なら DB の横）。DB の横に前の .bak があれば `backup_dir` へ移す（移せなければそのまま）。
    pub fn open_backing_up_to(path: &Path, backup_dir: Option<&Path>) -> Result<Self> {
        Self::open_inner(path, MIGRATIONS, backup_dir)
    }

    /// 適用するマイグレーションを指定して開く（失敗時の復元のテストに使う）
    pub fn open_with(path: &Path, migrations: &[(i64, &str)]) -> Result<Self> {
        Self::open_inner(path, migrations, None)
    }

    fn open_inner(path: &Path, migrations: &[(i64, &str)], backup_dir: Option<&Path>) -> Result<Self> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let bak = match backup_dir {
            Some(dir) => {
                let name = bak_path(path).file_name().map(|n| n.to_owned()).unwrap_or_default();
                let moved = dir.join(name);
                let old = bak_path(path);
                if old.is_file()
                    && !moved.exists()
                    && std::fs::create_dir_all(dir).is_ok()
                    && std::fs::rename(&old, &moved).is_err()
                    && std::fs::copy(&old, &moved).is_ok()
                {
                    let _ = std::fs::remove_file(&old);
                }
                moved
            }
            None => bak_path(path),
        };
        let mut conn = Connection::open(path)?;
        configure(&conn)?;
        let current = user_version(&conn)?;
        let latest = migrations.iter().map(|(v, _)| *v).max().unwrap_or(0);
        if current > latest {
            return Err(Error::Invalid(format!(
                "データベースの版（{current}）がこのアプリより新しいため開けません。アプリを更新してください"
            )));
        }
        if current < latest {
            // 既存のデータがあるときだけ、適用の前に .bak を作る（SPEC §11）
            if current > 0 {
                if let Some(dir) = bak.parent() {
                    std::fs::create_dir_all(dir)?;
                }
                copy_db(&conn, &bak)?;
            }
            if let Err(e) = apply(&mut conn, migrations, current) {
                drop(conn);
                if current > 0 {
                    for ext in ["-wal", "-shm"] {
                        let mut s = path.as_os_str().to_owned();
                        s.push(ext);
                        let _ = std::fs::remove_file(PathBuf::from(s));
                    }
                    std::fs::copy(&bak, path)?;
                }
                return Err(Error::Migration(e.to_string()));
            }
        }
        Ok(Self { conn, path: Some(path.to_path_buf()) })
    }

    pub fn open_in_memory() -> Result<Self> {
        let mut conn = Connection::open_in_memory()?;
        conn.pragma_update(None, "foreign_keys", "ON")?;
        apply(&mut conn, MIGRATIONS, 0)?;
        Ok(Self { conn, path: None })
    }

    pub fn path(&self) -> Option<&Path> {
        self.path.as_deref()
    }

    /// DB の写しを作る（F-SET-04）
    pub fn backup_to(&self, dest: &Path) -> Result<()> {
        copy_db(&self.conn, dest)
    }

    pub fn settings(&self) -> Result<Settings> {
        let raw: Option<String> = self
            .conn
            .query_row("SELECT value FROM settings WHERE key = 'app'", [], |r| r.get(0))
            .optional()?;
        Ok(raw.and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default())
    }

    pub fn save_settings(&self, s: &Settings) -> Result<()> {
        self.set_raw("app", &serde_json::to_string(s)?)
    }

    pub fn get_raw(&self, key: &str) -> Result<Option<String>> {
        Ok(self
            .conn
            .query_row("SELECT value FROM settings WHERE key = ?1", params![key], |r| r.get(0))
            .optional()?)
    }

    pub fn set_raw(&self, key: &str, value: &str) -> Result<()> {
        self.conn.execute(
            "INSERT INTO settings (key, value) VALUES (?1, ?2) ON CONFLICT(key) DO UPDATE SET value = excluded.value",
            params![key, value],
        )?;
        Ok(())
    }

    pub fn delete_raw(&self, key: &str) -> Result<()> {
        self.conn.execute("DELETE FROM settings WHERE key = ?1", params![key])?;
        Ok(())
    }
}

#[cfg(test)]
pub(crate) mod testutil {
    use std::path::PathBuf;

    /// テスト用の一時フォルダ
    pub fn temp_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("deneb-test-{name}-{}", crate::new_id()));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }
}

#[cfg(test)]
mod tests {
    use super::{testutil::temp_dir, *};

    #[test]
    fn すべてのマイグレーションを適用できる() {
        let s = Store::open_in_memory().unwrap();
        assert_eq!(user_version(&s.conn).unwrap(), 5);
        assert_eq!(s.list_presets().unwrap()[0].name, "標準");
    }

    #[test]
    fn 版3の会話はメモリを使う通常の会話として引き継ぐ() {
        let dir = temp_dir("upgrade4");
        let p = dir.join("iori.db");
        {
            let s = Store::open_with(&p, &MIGRATIONS[..3]).unwrap();
            insert_conversation(&s.conn);
            insert_message(&s.conn, "a", "りんごの話です");
        }
        let s = Store::open(&p).unwrap();
        assert_eq!(user_version(&s.conn).unwrap(), 5);
        let c = s.conversation("c").unwrap();
        assert!(c.use_memory && !c.temporary);
        assert_eq!((c.kind.as_str(), c.continued_from, c.handoff_summary), ("chat", None, None));
        assert!(s.list_memories().unwrap().is_empty());
        assert_eq!(hit_ids(&s, "りんごの"), ["a"]);
    }

    fn insert_message(conn: &Connection, id: &str, content: &str) {
        conn.execute(
            "INSERT INTO messages (id, conversation_id, role, content, created_at) VALUES (?1, 'c', 'user', ?2, 1)",
            params![id, content],
        )
        .unwrap();
    }

    fn insert_conversation(conn: &Connection) {
        conn.execute("INSERT INTO conversations (id, model, created_at, updated_at) VALUES ('c', 'm', 1, 1)", []).unwrap();
    }

    fn hit_ids(s: &Store, query: &str) -> Vec<String> {
        s.search(query).unwrap().into_iter().map(|h| h.message_id).collect()
    }

    #[test]
    fn vacuumした写しでも検索が別の発言を指さない() {
        let dir = temp_dir("vacuum");
        let s = Store::open(&dir.join("iori.db")).unwrap();
        insert_conversation(&s.conn);
        insert_message(&s.conn, "a", "りんごの話です");
        insert_message(&s.conn, "b", "みかんの話です");
        insert_message(&s.conn, "z", "ぶどうの話です");
        // 途中を消して rowid に穴をあける（文書の上で VACUUM が詰めてよいのは暗黙の rowid だけ）
        s.conn.execute("DELETE FROM messages WHERE id = 'b'", []).unwrap();

        let copy = dir.join("copy.db");
        s.conn.execute("VACUUM INTO ?1", params![copy.to_str().unwrap()]).unwrap();
        let restored = Store::open(&copy).unwrap();

        assert_eq!(hit_ids(&restored, "ぶどうの"), ["z"]);
        assert_eq!(hit_ids(&restored, "りんごの"), ["a"]);
        assert!(hit_ids(&restored, "みかんの").is_empty());

        // 戻したあとの編集と削除で索引が壊れない
        restored.conn.execute("UPDATE messages SET content = 'メロンの話です' WHERE id = 'z'", []).unwrap();
        assert_eq!(hit_ids(&restored, "メロンの"), ["z"]);
        assert!(hit_ids(&restored, "ぶどうの").is_empty());
        restored.conn.execute("DELETE FROM messages WHERE id = 'z'", []).unwrap();
        restored.conn.execute("INSERT INTO messages_fts(messages_fts, rank) VALUES ('integrity-check', 1)", []).unwrap();
    }

    #[test]
    fn 版2のデータをそのまま引き継ぐ() {
        let dir = temp_dir("upgrade");
        let p = dir.join("iori.db");
        {
            let s = Store::open_with(&p, &MIGRATIONS[..2]).unwrap();
            insert_conversation(&s.conn);
            insert_message(&s.conn, "a", "りんごの話です");
            insert_message(&s.conn, "b", "みかんの話です");
            s.conn.execute("UPDATE messages SET parent_id = 'a', thinking = '考え' WHERE id = 'b'", []).unwrap();
            s.conn
                .execute("INSERT INTO compare_runs (id, prompt, left_message_id, created_at) VALUES ('r', 'p', 'b', 1)", [])
                .unwrap();
        }
        let s = Store::open(&p).unwrap();
        assert_eq!(user_version(&s.conn).unwrap(), 5);
        assert!(bak_path(&p).exists());
        assert_eq!(hit_ids(&s, "みかんの"), ["b"], "索引も引き継ぐ");
        let (parent, thinking): (String, String) = s
            .conn
            .query_row("SELECT parent_id, thinking FROM messages WHERE id = 'b'", [], |r| Ok((r.get(0)?, r.get(1)?)))
            .unwrap();
        assert_eq!((parent.as_str(), thinking.as_str()), ("a", "考え"));
        let left: String = s.conn.query_row("SELECT left_message_id FROM compare_runs", [], |r| r.get(0)).unwrap();
        assert_eq!(left, "b", "比較の記録が消えない");

        // 外部キーは有効に戻っている
        let fk: i64 = s.conn.query_row("PRAGMA foreign_keys", [], |r| r.get(0)).unwrap();
        assert_eq!(fk, 1);
        s.conn.execute("DELETE FROM conversations WHERE id = 'c'", []).unwrap_err();
        s.conn.execute("DELETE FROM compare_runs", []).unwrap();
        s.conn.execute("UPDATE messages SET parent_id = NULL", []).unwrap();
        s.conn.execute("DELETE FROM conversations WHERE id = 'c'", []).unwrap();
        assert!(hit_ids(&s, "みかんの").is_empty(), "連鎖削除で索引からも消える");
    }

    #[test]
    fn 開き直しても再適用しない() {
        let dir = temp_dir("reopen");
        let p = dir.join("iori.db");
        Store::open(&p).unwrap().set_raw("k", "v").unwrap();
        let s = Store::open(&p).unwrap();
        assert_eq!(s.get_raw("k").unwrap().as_deref(), Some("v"));
        assert_eq!(s.list_presets().unwrap().len(), 1);
    }

    #[test]
    fn 失敗したら更新前の状態に戻す() {
        let dir = temp_dir("rollback");
        let p = dir.join("iori.db");
        {
            let s = Store::open(&p).unwrap();
            s.set_raw("keep", "残る").unwrap();
        }
        // 先頭は成功し、次で失敗する 2 段のマイグレーション
        let bad: &[(i64, &str)] = &[
            (1, MIGRATIONS[0].1),
            (2, MIGRATIONS[1].1),
            (3, MIGRATIONS[2].1),
            (4, MIGRATIONS[3].1),
            (5, MIGRATIONS[4].1),
            (6, "CREATE TABLE new_one (id TEXT);"),
            (7, "THIS IS NOT SQL;"),
        ];
        let err = Store::open_with(&p, bad).err().expect("失敗するはず");
        assert!(matches!(err, Error::Migration(_)), "{err}");
        assert!(bak_path(&p).exists(), "適用前に .bak を作る");

        let s = Store::open(&p).unwrap();
        assert_eq!(user_version(&s.conn).unwrap(), 5);
        assert_eq!(s.get_raw("keep").unwrap().as_deref(), Some("残る"));
        let exists: i64 = s
            .conn
            .query_row("SELECT count(*) FROM sqlite_master WHERE name = 'new_one'", [], |r| r.get(0))
            .unwrap();
        assert_eq!(exists, 0, "途中まで適用した分も消える");
    }

    #[test]
    fn 更新前の複製は指定の置き場に作り前のものも移す() {
        let dir = temp_dir("bakdir");
        let p = dir.join("data").join("iori.db");
        {
            let s = Store::open_with(&p, &MIGRATIONS[..1]).unwrap();
            s.conn.execute_batch("PRAGMA wal_checkpoint(TRUNCATE);").unwrap();
        }
        std::fs::write(bak_path(&p), "old").unwrap();
        let hub = dir.join("hub").join("iori").join("app-backups");
        let s = Store::open_backing_up_to(&p, Some(&hub)).unwrap();
        assert_eq!(user_version(&s.conn).unwrap(), MIGRATIONS.iter().map(|(v, _)| *v).max().unwrap());
        assert!(!bak_path(&p).exists(), "DB の横には残さない");
        let moved = hub.join("iori.db.bak");
        assert!(moved.is_file());
        assert_ne!(std::fs::read(&moved).unwrap(), b"old", "今回の更新前の複製で上書きする");
    }

    #[test]
    fn 新しすぎるdbは開かない() {
        let dir = temp_dir("newer");
        let p = dir.join("iori.db");
        drop(Store::open(&p).unwrap());
        let older: &[(i64, &str)] = &[(1, MIGRATIONS[0].1)];
        assert!(matches!(Store::open_with(&p, older), Err(Error::Invalid(_))));
    }

    #[test]
    fn バックアップから開ける() {
        let dir = temp_dir("backup");
        let s = Store::open(&dir.join("iori.db")).unwrap();
        s.set_raw("k", "v").unwrap();
        let dest = dir.join("sub").join("copy.db");
        s.backup_to(&dest).unwrap();
        assert_eq!(Store::open(&dest).unwrap().get_raw("k").unwrap().as_deref(), Some("v"));
    }

    #[test]
    fn 設定は既定値から始まり保存できる() {
        let s = Store::open_in_memory().unwrap();
        let mut cfg = s.settings().unwrap();
        assert_eq!(cfg.engine_url, "http://127.0.0.1:11434");
        cfg.vram_gb_manual = 12.0;
        s.save_settings(&cfg).unwrap();
        assert_eq!(s.settings().unwrap().vram_gb_manual, 12.0);
    }
}
