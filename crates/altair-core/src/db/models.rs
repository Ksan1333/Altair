//! モデルの能力の記録（提供元の API と試しの結果）

use super::Store;
use crate::Result;
use crate::ai::capability::{ModelCaps, Source};
use rusqlite::params;

impl Store {
    /// 能力の記録を置く（同じモデルと出どころの前の記録は置き換える）
    pub fn put_model_caps(&self, caps: &ModelCaps, source: Source, at_ms: i64) -> Result<()> {
        let src = serde_json::to_value(source)?;
        self.conn().execute(
            "INSERT INTO model_capabilities (model, source, caps, checked_ms) VALUES (?1, ?2, ?3, ?4)
             ON CONFLICT (model, source) DO UPDATE SET caps = excluded.caps, checked_ms = excluded.checked_ms",
            params![
                caps.id,
                src.as_str().unwrap_or_default(),
                serde_json::to_string(caps)?,
                at_ms
            ],
        )?;
        Ok(())
    }

    /// 記録した能力（弱い出どころから順。能力の表で重ねる順）。読めない行は飛ばす
    pub fn model_caps_layers(&self) -> Result<Vec<ModelCaps>> {
        let c = self.conn();
        let mut st = c.prepare("SELECT source, caps FROM model_capabilities")?;
        let mut rows: Vec<(Source, ModelCaps)> = st
            .query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?
            .filter_map(|r| r.ok())
            .filter_map(|(s, j)| {
                let source = serde_json::from_value(serde_json::Value::String(s)).ok()?;
                let caps = serde_json::from_str(&j)
                    .map_err(|e| tracing::warn!("能力の記録を読めません: {e}"))
                    .ok()?;
                Some((source, caps))
            })
            .collect();
        rows.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.id.cmp(&b.1.id)));
        Ok(rows.into_iter().map(|(_, m)| m).collect())
    }

    /// あるモデルの、ある出どころの記録を消す（Ollama から消えたモデルなど）
    pub fn delete_model_caps(&self, model: &str, source: Source) -> Result<()> {
        let src = serde_json::to_value(source)?;
        self.conn().execute(
            "DELETE FROM model_capabilities WHERE model = ?1 AND source = ?2",
            params![model, src.as_str().unwrap_or_default()],
        )?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use crate::ai::capability::{Fact, ModelCaps, Source, registry};
    use crate::db::Store;

    #[test]
    fn 能力の記録を置き換えて読み_表に重ねる() {
        let s = Store::open_in_memory().unwrap();
        let mut a = ModelCaps::new("local/qwen3:8b");
        a.tool_calling = Fact::known(false, Source::Provider, Some(1));
        s.put_model_caps(&a, Source::Provider, 1).unwrap();
        a.tool_calling = Fact::known(true, Source::Provider, Some(2));
        s.put_model_caps(&a, Source::Provider, 2).unwrap();
        let mut p = ModelCaps::new("local/qwen3:8b");
        p.context_tokens = Fact::known(32_768, Source::Probe, Some(3));
        s.put_model_caps(&p, Source::Probe, 3).unwrap();
        let layers = s.model_caps_layers().unwrap();
        assert_eq!(layers.len(), 2, "同じモデルと出どころは 1 行");
        let t = registry(&layers, 3);
        let m = &t["local/qwen3:8b"];
        assert_eq!(m.tool_calling.value, Some(true));
        assert_eq!(m.context_tokens.value, Some(32_768));
        s.delete_model_caps("local/qwen3:8b", Source::Probe)
            .unwrap();
        assert_eq!(s.model_caps_layers().unwrap().len(), 1);
    }

    #[test]
    fn 壊れた能力の記録は飛ばす() {
        let s = Store::open_in_memory().unwrap();
        s.conn()
            .execute(
                "INSERT INTO model_capabilities VALUES ('local/x', 'provider', '{oops', 1)",
                [],
            )
            .unwrap();
        s.conn()
            .execute(
                "INSERT INTO model_capabilities VALUES ('local/y', 'nonsense', '{}', 1)",
                [],
            )
            .unwrap();
        assert!(s.model_caps_layers().unwrap().is_empty());
    }
}
