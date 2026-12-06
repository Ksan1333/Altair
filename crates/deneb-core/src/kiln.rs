//! Kiln 連携（F-KILN-02）。共有フォルダへ JSON を 1 件 1 ファイルで書き出す。
//!
//! 書きかけを読まれないよう、一時ファイルに書いてから名前を変える。
//! 読む側（Kiln）は `*.json` を拾って、処理したら消す想定。

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::{Error, Result, new_id, now_ms};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct KilnPrompt {
    pub version: u32,
    pub source: String,
    pub id: String,
    pub prompt: String,
    pub model: Option<String>,
    pub conversation_id: Option<String>,
    pub created_at: i64,
}

pub fn send(dir: &Path, prompt: &str, model: Option<&str>, conversation_id: Option<&str>) -> Result<PathBuf> {
    let prompt = prompt.trim();
    if prompt.is_empty() {
        return Err(Error::Invalid("送るプロンプトが空です".into()));
    }
    std::fs::create_dir_all(dir)?;
    let item = KilnPrompt {
        version: 1,
        source: "deneb".into(),
        id: new_id(),
        prompt: prompt.to_string(),
        model: model.map(str::to_string),
        conversation_id: conversation_id.map(str::to_string),
        created_at: now_ms(),
    };
    let dest = dir.join(format!("deneb-{}.json", item.id));
    let tmp = dir.join(format!("deneb-{}.tmp", item.id));
    std::fs::write(&tmp, serde_json::to_vec_pretty(&item)?)?;
    std::fs::rename(&tmp, &dest)?;
    Ok(dest)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::testutil::temp_dir;

    #[test]
    fn jsonを1件書き出す() {
        let dir = temp_dir("kiln").join("outbox");
        let path = send(&dir, " 1girl, rain \n", Some("qwen"), Some("c1")).unwrap();
        let item: KilnPrompt = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        assert_eq!((item.prompt.as_str(), item.source.as_str(), item.version), ("1girl, rain", "deneb", 1));
        assert_eq!(item.model.as_deref(), Some("qwen"));
        let names: Vec<_> = std::fs::read_dir(&dir).unwrap().map(|e| e.unwrap().file_name()).collect();
        assert_eq!(names.len(), 1, "一時ファイルが残らない");
        assert!(send(&dir, "   ", None, None).is_err());
    }
}
