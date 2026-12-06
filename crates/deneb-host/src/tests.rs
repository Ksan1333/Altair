//! 振り分け（Tauri の代わり）の試験。DB は試験用の一時フォルダーに作り、本物の Deneb のデータには触れない。

use crate::{COMMANDS, invoke, open};
use serde_json::{Value, json};
use tokio::sync::mpsc;

fn app() -> (tempfile::TempDir, crate::AppHandle) {
    let dir = tempfile::tempdir().unwrap();
    let app = open(None, Some(dir.path().join("Deneb")), "0.0.0-test").unwrap();
    (dir, app)
}

async fn call(app: &crate::AppHandle, cmd: &str, args: Value) -> Result<Value, String> {
    let (tx, _rx) = mpsc::unbounded_channel();
    invoke(app, cmd, args, tx).await
}

#[test]
fn 命令は単独の_deneb_と同じ_72_個で_名前が重ならない() {
    assert_eq!(COMMANDS.len(), 72);
    let mut names = COMMANDS.to_vec();
    names.sort();
    names.dedup();
    assert_eq!(names.len(), 72);
    for n in [
        "chat_send",
        "conv_list",
        "model_pull",
        "compare_start",
        "bench_start",
        "kiln_send",
        "ollama_setup_status",
        "ollama_setup_latest",
    ] {
        assert!(COMMANDS.contains(&n), "{n}");
    }
}

#[tokio::test]
async fn 会話を作って一覧と中身を読み_知らない命令は断る() {
    let (_dir, app) = app();
    let conv = call(
        &app,
        "conv_create",
        json!({ "model": "qwen3:8b", "temporary": false }),
    )
    .await
    .unwrap();
    let id = conv["id"].as_str().unwrap().to_string();
    let list = call(
        &app,
        "conv_list",
        json!({ "filter": { "archived": false, "trash": false } }),
    )
    .await
    .unwrap();
    assert!(
        list.as_array()
            .unwrap()
            .iter()
            .any(|c| c["id"] == id.as_str())
    );
    let detail = call(&app, "conv_get", json!({ "id": id })).await.unwrap();
    assert!(detail.is_object());
    // 引数の名前は画面と同じ camelCase（Tauri と同じ）
    call(
        &app,
        "conv_update",
        json!({ "id": id, "patch": { "title": "[題名]" } }),
    )
    .await
    .unwrap();
    let e = call(&app, "no_such_command", json!({})).await.unwrap_err();
    assert!(e.contains("知らない命令"), "{e}");
    let e = call(&app, "conv_get", json!({})).await.unwrap_err();
    assert!(e.contains("id"), "{e}");
}

#[tokio::test]
async fn 設定を読み書きでき_外の宛先は保存させない() {
    let (_dir, app) = app();
    let mut s = call(&app, "settings_get", json!({})).await.unwrap();
    s["engineUrl"] = json!("https://example.com");
    let e = call(&app, "settings_set", json!({ "settings": s })).await;
    assert!(e.is_err(), "外の宛先を保存してはいけない");
}

#[tokio::test]
async fn 返り値のない命令は_null_を返す() {
    let (_dir, app) = app();
    assert_eq!(
        call(&app, "chat_stop", json!({ "messageId": "x" }))
            .await
            .unwrap(),
        Value::Null
    );
    assert_eq!(
        call(&app, "bench_stop", json!({})).await.unwrap(),
        Value::Null
    );
}

#[tokio::test]
async fn 知らせは購読した先に届く() {
    let (_dir, app) = app();
    let mut rx = app.subscribe();
    app.emit("conv-updated", "abc").unwrap();
    let e = rx.recv().await.unwrap();
    assert_eq!(
        (e.event.as_str(), e.payload),
        ("conv-updated", json!("abc"))
    );
}
