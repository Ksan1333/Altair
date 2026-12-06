//! エラー型。画面にはそのまま文字列で見せるので、利用者に伝わる日本語にする。

use thiserror::Error;

#[derive(Debug, Error)]
pub enum Error {
    #[error("データベースの操作に失敗しました: {0}")]
    Sql(#[from] rusqlite::Error),
    #[error("ファイルの読み書きに失敗しました: {0}")]
    Io(#[from] std::io::Error),
    #[error("データの形式が正しくありません: {0}")]
    Json(#[from] serde_json::Error),
    #[error("推論エンジンに接続できません（{0}）")]
    Unreachable(String),
    #[error("推論エンジンとの接続が切れました（{0}）")]
    Disconnected(String),
    #[error("推論エンジンのエラー: {0}")]
    Engine(String),
    #[error("このエンジンでは使えません: {0}")]
    Unsupported(&'static str),
    #[error("通信を許可していない宛先です: {0}")]
    Policy(String),
    #[error("Hugging Face と通信できませんでした: {0}")]
    Hf(String),
    #[error("見つかりません: {0}")]
    NotFound(String),
    #[error("{0}")]
    Invalid(String),
    #[error("データベースの更新に失敗したため、更新前の状態に戻しました: {0}")]
    Migration(String),
}

pub type Result<T> = std::result::Result<T, Error>;
