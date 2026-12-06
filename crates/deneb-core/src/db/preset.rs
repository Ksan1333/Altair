//! プリセット（システムプロンプトと生成パラメータ）。

use rusqlite::{OptionalExtension, Row, params};
use serde::{Deserialize, Serialize};

use super::Store;
use crate::{Error, Result, engine::GenParams, new_id, now_ms};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Preset {
    pub id: String,
    pub name: String,
    pub system_prompt: String,
    pub params: GenParams,
    pub default_for_model: Option<String>,
    pub created_at: i64,
    pub updated_at: i64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PresetInput {
    pub name: String,
    #[serde(default)]
    pub system_prompt: String,
    #[serde(default)]
    pub params: GenParams,
    #[serde(default)]
    pub default_for_model: Option<String>,
}

const COLS: &str = "id, name, system_prompt, params_json, default_for_model, created_at, updated_at";

fn from_row(r: &Row) -> rusqlite::Result<Preset> {
    let params_json: String = r.get(3)?;
    Ok(Preset {
        id: r.get(0)?,
        name: r.get(1)?,
        system_prompt: r.get(2)?,
        params: serde_json::from_str(&params_json).unwrap_or_default(),
        default_for_model: r.get(4)?,
        created_at: r.get(5)?,
        updated_at: r.get(6)?,
    })
}

impl Store {
    pub fn list_presets(&self) -> Result<Vec<Preset>> {
        let mut st = self.conn.prepare(&format!("SELECT {COLS} FROM presets ORDER BY created_at, id"))?;
        let rows = st.query_map([], from_row)?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    pub fn preset(&self, id: &str) -> Result<Option<Preset>> {
        Ok(self
            .conn
            .query_row(&format!("SELECT {COLS} FROM presets WHERE id = ?1"), params![id], from_row)
            .optional()?)
    }

    /// モデルに紐付いた既定のプリセット（F-PRESET-03）
    pub fn preset_for_model(&self, model: &str) -> Result<Option<Preset>> {
        Ok(self
            .conn
            .query_row(&format!("SELECT {COLS} FROM presets WHERE default_for_model = ?1"), params![model], from_row)
            .optional()?)
    }

    /// `id` が None なら新規作成。1 つのモデルに紐付くのは 1 件だけにする
    pub fn save_preset(&self, id: Option<&str>, p: &PresetInput) -> Result<Preset> {
        if p.name.trim().is_empty() {
            return Err(Error::Invalid("プリセットの名前を入力してください".into()));
        }
        let now = now_ms();
        let params_json = serde_json::to_string(&p.params)?;
        let default_for = p.default_for_model.as_deref().filter(|m| !m.is_empty());
        let id = match id {
            Some(id) => {
                let n = self.conn.execute(
                    "UPDATE presets SET name = ?2, system_prompt = ?3, params_json = ?4, default_for_model = ?5, updated_at = ?6 WHERE id = ?1",
                    params![id, p.name.trim(), p.system_prompt, params_json, default_for, now],
                )?;
                if n == 0 {
                    return Err(Error::NotFound(format!("プリセット {id}")));
                }
                id.to_string()
            }
            None => {
                let id = new_id();
                self.conn.execute(
                    "INSERT INTO presets (id, name, system_prompt, params_json, default_for_model, created_at, updated_at)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?6)",
                    params![id, p.name.trim(), p.system_prompt, params_json, default_for, now],
                )?;
                id
            }
        };
        if let Some(model) = default_for {
            self.conn.execute(
                "UPDATE presets SET default_for_model = NULL WHERE default_for_model = ?1 AND id <> ?2",
                params![model, id],
            )?;
        }
        self.preset(&id)?.ok_or_else(|| Error::NotFound(id))
    }

    /// 別の DB のプリセットを同じ ID のまま写す（一時チャットの DB に、使うプリセットを置くため）
    pub fn put_preset_copy(&self, p: &Preset) -> Result<()> {
        // 置き換え（REPLACE）だと、使っている会話の参照に引っかかるので更新にする
        self.conn.execute(
            "INSERT INTO presets (id, name, system_prompt, params_json, default_for_model, created_at, updated_at)
             VALUES (?1, ?2, ?3, ?4, NULL, ?5, ?6)
             ON CONFLICT(id) DO UPDATE SET name = excluded.name, system_prompt = excluded.system_prompt,
               params_json = excluded.params_json, updated_at = excluded.updated_at",
            params![p.id, p.name, p.system_prompt, serde_json::to_string(&p.params)?, p.created_at, p.updated_at],
        )?;
        Ok(())
    }

    /// 使っている会話は「プリセットなし」に戻す
    pub fn delete_preset(&mut self, id: &str) -> Result<()> {
        let tx = self.conn.transaction()?;
        tx.execute("UPDATE conversations SET preset_id = NULL WHERE preset_id = ?1", params![id])?;
        tx.execute("DELETE FROM presets WHERE id = ?1", params![id])?;
        tx.commit()?;
        Ok(())
    }

    /// JSON からまとめて取り込む（F-PRESET-04）。同じ名前は別の 1 件として足す。取り込んだ件数を返す
    pub fn import_presets(&self, json: &str) -> Result<usize> {
        let items: Vec<PresetInput> = serde_json::from_str(json)?;
        for p in &items {
            // 取り込んだだけでモデルの既定が変わらないよう、紐付けは持ち込まない
            self.save_preset(None, &PresetInput { default_for_model: None, ..p.clone() })?;
        }
        Ok(items.len())
    }

    pub fn export_presets(&self) -> Result<String> {
        let items: Vec<PresetInput> = self
            .list_presets()?
            .into_iter()
            .map(|p| PresetInput {
                name: p.name,
                system_prompt: p.system_prompt,
                params: p.params,
                default_for_model: p.default_for_model,
            })
            .collect();
        Ok(serde_json::to_string_pretty(&items)?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn input(name: &str) -> PresetInput {
        PresetInput {
            name: name.into(),
            system_prompt: "日本語で答える".into(),
            params: GenParams { temperature: Some(0.2), num_ctx: Some(8192), seed: Some(42), ..Default::default() },
            default_for_model: None,
        }
    }

    #[test]
    fn 作成更新削除() {
        let mut s = Store::open_in_memory().unwrap();
        let p = s.save_preset(None, &input("翻訳")).unwrap();
        assert_eq!(p.params.num_ctx, Some(8192));
        let p2 = s.save_preset(Some(&p.id), &PresetInput { name: "翻訳2".into(), ..input("") }).unwrap();
        assert_eq!((p2.id.as_str(), p2.name.as_str()), (p.id.as_str(), "翻訳2"));
        assert!(s.save_preset(None, &input("  ")).is_err());
        assert!(s.save_preset(Some("ない"), &input("x")).is_err());

        let c = s.create_conversation("m", Some(&p.id)).unwrap();
        s.delete_preset(&p.id).unwrap();
        assert_eq!(s.conversation(&c.id).unwrap().preset_id, None, "使用中でも消せる");
    }

    #[test]
    fn モデルの既定は1件だけ() {
        let s = Store::open_in_memory().unwrap();
        let a = s.save_preset(None, &PresetInput { default_for_model: Some("m".into()), ..input("A") }).unwrap();
        assert_eq!(s.preset_for_model("m").unwrap().unwrap().id, a.id);
        let b = s.save_preset(None, &PresetInput { default_for_model: Some("m".into()), ..input("B") }).unwrap();
        assert_eq!(s.preset_for_model("m").unwrap().unwrap().id, b.id);
        assert_eq!(s.preset(&a.id).unwrap().unwrap().default_for_model, None);
        assert_eq!(s.preset_for_model("other").unwrap(), None);
    }

    #[test]
    fn 書き出して取り込める() {
        let s = Store::open_in_memory().unwrap();
        s.save_preset(None, &PresetInput { default_for_model: Some("m".into()), ..input("A") }).unwrap();
        let json = s.export_presets().unwrap();
        let other = Store::open_in_memory().unwrap();
        assert_eq!(other.import_presets(&json).unwrap(), 2, "標準と A");
        let list = other.list_presets().unwrap();
        let a = list.iter().find(|p| p.name == "A").unwrap();
        assert_eq!(a.params.seed, Some(42));
        assert_eq!(a.default_for_model, None);
        assert!(other.import_presets("壊れた JSON").is_err());
    }
}
