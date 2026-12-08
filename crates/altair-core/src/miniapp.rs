//! 自分で作る小さなアプリ（2026-12-08 持ち主の希望「アプリ内でさくっと簡単なアプリを作れるようにしたい」）。
//!
//! - 会話で作ったアーティファクト（HTML）を「アプリとして保存」すると、アプリの画面に並び、いつでも開ける。
//!   中身はいつもそのアーティファクトのいちばん新しい版（直すときは元の会話で頼む）
//! - アプリのデータは、アプリごとに 1 つの JSON（データの場所の `miniapps/<id>.json`、1 MB まで）。
//!   アプリの中からは `window.altair.load()`・`window.altair.save(obj)` で読み書きする（画面が postMessage で取り次ぐ）
//! - 中身は今のアーティファクトと同じく切り離した枠（sandbox・CSP）で動き、外へ通信できない
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::path::{Path, PathBuf};

pub const DATA_MAX: usize = 1_000_000;
pub const APPS_MAX: usize = 50;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct MiniApp {
    pub id: String,
    pub title: String,
    pub artifact_id: String,
    pub conversation_id: String,
    pub created_ms: i64,
}

fn list_path(dir: &Path) -> PathBuf {
    dir.join("miniapps.json")
}

fn data_path(dir: &Path, id: &str) -> Option<PathBuf> {
    // id は自分で作った英数字だけ（パスの外へ出ない）
    id.chars().all(|c| c.is_ascii_alphanumeric()).then(|| dir.join("miniapps").join(format!("{id}.json")))
}

pub fn load(dir: &Path) -> Vec<MiniApp> {
    std::fs::read_to_string(list_path(dir)).ok().and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default()
}

pub fn save(dir: &Path, list: &[MiniApp]) -> std::io::Result<()> {
    std::fs::create_dir_all(dir)?;
    let tmp = dir.join("miniapps.json.tmp");
    std::fs::write(&tmp, serde_json::to_string_pretty(list).unwrap_or_default())?;
    std::fs::rename(tmp, list_path(dir))
}

pub fn read_data(dir: &Path, id: &str) -> Value {
    data_path(dir, id)
        .and_then(|p| std::fs::read_to_string(p).ok())
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or(Value::Object(Default::default()))
}

pub fn write_data(dir: &Path, id: &str, data: &Value) -> Result<(), String> {
    let p = data_path(dir, id).ok_or("アプリの番号が正しくありません")?;
    let s = serde_json::to_string(data).map_err(|e| e.to_string())?;
    if s.len() > DATA_MAX {
        return Err("アプリのデータは 1 MB までです".into());
    }
    std::fs::create_dir_all(p.parent().unwrap_or(dir)).map_err(|e| e.to_string())?;
    let tmp = p.with_extension("json.tmp");
    std::fs::write(&tmp, s).map_err(|e| e.to_string())?;
    std::fs::rename(tmp, p).map_err(|e| e.to_string())
}

pub fn remove_data(dir: &Path, id: &str) {
    if let Some(p) = data_path(dir, id) {
        let _ = std::fs::remove_file(p);
    }
}

/// アプリとして開くときに入れる取り次ぎ（window.altair.load/save → 画面へ postMessage）
pub const BRIDGE: &str = "<script>(()=>{let n=0;const w=new Map();addEventListener('message',e=>{const d=e.data;if(e.source!==parent||!d||d.altairReply==null)return;const r=w.get(d.altairReply);if(!r)return;w.delete(d.altairReply);d.error?r[1](new Error(d.error)):r[0](d.data);});const ask=(op,data)=>new Promise((ok,ng)=>{const id=++n;w.set(id,[ok,ng]);parent.postMessage({altair:op,id,data},'*');});window.altair={load:()=>ask('load'),save:(obj)=>ask('save',obj)};})();</script>";

/// 文書に取り次ぎを入れる（<head> のすぐ後ろ。なければ先頭）
pub fn with_bridge(doc: &str) -> String {
    let lower = doc.to_ascii_lowercase();
    match lower.find("<head").and_then(|i| lower[i..].find('>').map(|j| i + j + 1)) {
        Some(at) => format!("{}{BRIDGE}{}", &doc[..at], &doc[at..]),
        None => format!("{BRIDGE}{doc}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn データは_1_つの_json_で読み書きし_番号の外へ出ない() {
        let dir = std::env::temp_dir().join(format!("altair-miniapp-{}", std::process::id()));
        write_data(&dir, "m1", &serde_json::json!({ "count": 3 })).unwrap();
        assert_eq!(read_data(&dir, "m1")["count"], 3);
        assert!(write_data(&dir, "../x", &Value::Null).is_err());
        assert_eq!(read_data(&dir, "none"), serde_json::json!({}));
        let big = Value::String("a".repeat(DATA_MAX));
        assert!(write_data(&dir, "m1", &big).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn 取り次ぎは_head_の後ろに入れる() {
        assert!(with_bridge("<html><head><title>a</title></head></html>").starts_with("<html><head><script>"));
        assert!(with_bridge("<p>x</p>").starts_with("<script>"));
    }
}
