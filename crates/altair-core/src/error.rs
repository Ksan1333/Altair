//! エラー型。画面にはそのまま文字で見せるので、利用者に伝わる日本語にする。

use thiserror::Error;

#[derive(Debug, Error)]
pub enum Error {
    #[error("データベースの操作に失敗しました: {0}")]
    Sql(#[from] rusqlite::Error),
    #[error("ファイルの読み書きに失敗しました: {0}")]
    Io(#[from] std::io::Error),
    #[error("データの形式が正しくありません: {0}")]
    Json(#[from] serde_json::Error),
    #[error("データベースが壊れているおそれがあります（{0}）。書き込みを止めました")]
    Corrupt(String),
    #[error("データベースの更新に失敗したため、更新前の状態に戻しました: {0}")]
    Migration(String),
    #[error("見つかりません: {0}")]
    NotFound(String),
    #[error("{0}")]
    Invalid(String),
}

pub type Result<T> = std::result::Result<T, Error>;
