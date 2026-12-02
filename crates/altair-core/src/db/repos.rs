//! 登録したリポジトリ（仕様書 6 章「コード編集の依頼」・11 章「送り先の 3 段階」）。

use super::Store;
use crate::Result;
use rusqlite::{OptionalExtension, params};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Repo {
    pub id: String,
    pub name: String,
    pub path: String,
    pub default_branch: String,
    /// 確認のコマンド（例：npm run check）
    pub check_command: String,
    /// 聞かずに使わせるコマンド（npm install など）
    pub allow_commands: Vec<String>,
    /// auto（自動）・review（見てから）
    pub push_mode: String,
    /// open（制限なし）・no_retention（記録を残さない経路だけ）・local（ローカルだけ）
    pub destination: String,
    pub show_diff: bool,
    pub needs_release: bool,
    pub server_paths: Vec<String>,
    pub created_ms: i64,
    pub updated_ms: i64,
}

const COLS: &str = "id, name, path, default_branch, check_command, allow_commands, push_mode, destination, show_diff, needs_release, server_paths, created_ms, updated_ms";

fn list(s: String) -> Vec<String> {
    serde_json::from_str(&s).unwrap_or_default()
}

fn row(r: &rusqlite::Row) -> rusqlite::Result<Repo> {
    Ok(Repo {
        id: r.get(0)?,
        name: r.get(1)?,
        path: r.get(2)?,
        default_branch: r.get(3)?,
        check_command: r.get(4)?,
        allow_commands: list(r.get(5)?),
        push_mode: r.get(6)?,
        destination: r.get(7)?,
        show_diff: r.get(8)?,
        needs_release: r.get(9)?,
        server_paths: list(r.get(10)?),
        created_ms: r.get(11)?,
        updated_ms: r.get(12)?,
    })
}

impl Store {
    /// 覚えてはいけなかった「今後も許す」を消す（起動のときに呼ぶ）。消した数を返す
    pub fn prune_allow_commands(&self) -> Result<usize> {
        let mut n = 0;
        for mut r in self.repos()? {
            let before = r.allow_commands.len();
            r.allow_commands
                .retain(|c| !crate::opencode::config::harmful_allow(c));
            if r.allow_commands.len() != before {
                n += before - r.allow_commands.len();
                self.update_repo(&r)?;
            }
        }
        Ok(n)
    }

    pub fn repos(&self) -> Result<Vec<Repo>> {
        let c = self.conn();
        let mut st = c.prepare(&format!("SELECT {COLS} FROM repos ORDER BY name, id"))?;
        Ok(st.query_map([], row)?.collect::<rusqlite::Result<_>>()?)
    }

    pub fn repo(&self, id: &str) -> Result<Option<Repo>> {
        Ok(self
            .conn()
            .query_row(
                &format!("SELECT {COLS} FROM repos WHERE id = ?1"),
                [id],
                row,
            )
            .optional()?)
    }

    pub fn repo_by_path(&self, path: &str) -> Result<Option<Repo>> {
        Ok(self
            .conn()
            .query_row(
                &format!("SELECT {COLS} FROM repos WHERE path = ?1 COLLATE NOCASE"),
                [path],
                row,
            )
            .optional()?)
    }

    /// 足す（id・日時はここで決める）
    pub fn add_repo(&self, r: &Repo) -> Result<Repo> {
        let now = crate::now_ms();
        let repo = Repo {
            id: crate::new_id(),
            created_ms: now,
            updated_ms: now,
            ..r.clone()
        };
        self.write_repo("INSERT INTO repos", &repo)?;
        Ok(repo)
    }

    /// 書き換える。あれば true
    pub fn update_repo(&self, r: &Repo) -> Result<bool> {
        Ok(self.conn().execute(
            "UPDATE repos SET name = ?2, path = ?3, default_branch = ?4, check_command = ?5, allow_commands = ?6, push_mode = ?7, destination = ?8, \
             show_diff = ?9, needs_release = ?10, server_paths = ?11, updated_ms = ?12 WHERE id = ?1",
            params![
                r.id,
                r.name,
                r.path,
                r.default_branch,
                r.check_command,
                serde_json::to_string(&r.allow_commands)?,
                r.push_mode,
                r.destination,
                r.show_diff,
                r.needs_release,
                serde_json::to_string(&r.server_paths)?,
                crate::now_ms()
            ],
        )? > 0)
    }

    fn write_repo(&self, verb: &str, r: &Repo) -> Result<()> {
        self.conn().execute(
            &format!(
                "{verb} ({COLS}) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13)"
            ),
            params![
                r.id,
                r.name,
                r.path,
                r.default_branch,
                r.check_command,
                serde_json::to_string(&r.allow_commands)?,
                r.push_mode,
                r.destination,
                r.show_diff,
                r.needs_release,
                serde_json::to_string(&r.server_paths)?,
                r.created_ms,
                r.updated_ms
            ],
        )?;
        Ok(())
    }

    /// 登録を外す（作業はリポジトリなしで残る）
    pub fn remove_repo(&self, id: &str) -> Result<bool> {
        Ok(self
            .conn()
            .execute("DELETE FROM repos WHERE id = ?1", [id])?
            > 0)
    }
}

#[cfg(test)]
pub(crate) fn sample(path: &str) -> Repo {
    Repo {
        id: String::new(),
        name: "sample".into(),
        path: path.into(),
        default_branch: "main".into(),
        check_command: "npm run check".into(),
        allow_commands: vec!["npm install".into()],
        push_mode: "auto".into(),
        destination: "open".into(),
        show_diff: true,
        needs_release: false,
        server_paths: vec![],
        created_ms: 0,
        updated_ms: 0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn 足して読んで変えて外せる() {
        let s = Store::open_in_memory().unwrap();
        let r = s.add_repo(&sample("C:/repos/sample")).unwrap();
        assert_eq!(s.repo(&r.id).unwrap().unwrap(), r);
        assert_eq!(s.repo_by_path("c:/REPOS/sample").unwrap().unwrap().id, r.id);
        assert!(
            s.add_repo(&sample("C:/repos/sample")).is_err(),
            "同じ場所は 2 度登録しない"
        );
        let changed = Repo {
            destination: "local".into(),
            allow_commands: vec![],
            ..r.clone()
        };
        assert!(s.update_repo(&changed).unwrap());
        let got = s.repo(&r.id).unwrap().unwrap();
        assert_eq!(
            (got.destination.as_str(), got.allow_commands.len()),
            ("local", 0)
        );
        assert!(s.remove_repo(&r.id).unwrap());
        assert!(s.repos().unwrap().is_empty());
    }
}
