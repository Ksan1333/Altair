//! データの置き場（共通ルールの「データの置き場所」）。
//!
//! - データ：`%USERPROFILE%\.ksanhub\Altair`（環境変数 `KSANHUB_HOME` があれば `<KSANHUB_HOME>\Altair`）
//! - 作業用の git worktree：`%USERPROFILE%\.altair-work`（使い捨てで大きくなるので、データの場所には置かない。
//!   KsanHub の移動やバックアップに入れないため）

use std::path::{Path, PathBuf};

/// データの置き場の名前
pub const APP_DIR: &str = "Altair";
/// DB のファイル名
pub const DB_FILE: &str = "altair.db";
/// 設定のファイル名
pub const SETTINGS_FILE: &str = "settings.json";

/// 自作アプリのデータをまとめる場所。KsanHub の「場所を変更」で移していれば環境変数 `KSANHUB_HOME`、
/// なければ `<ホーム>\.ksanhub`。テストでは環境変数を見ない（共通ルール）
pub fn ksan_home(home: &Path) -> PathBuf {
    #[cfg(not(test))]
    if let Some(v) = std::env::var_os("KSANHUB_HOME").filter(|v| !v.is_empty()) {
        return PathBuf::from(v);
    }
    home.join(".ksanhub")
}

/// Altair のデータの置き場（`altair.db`・`settings.json`・`webview`・`logs`）
pub fn data_dir(home: &Path) -> PathBuf {
    ksan_home(home).join(APP_DIR)
}

/// 作業ごとの git worktree の置き場
pub fn work_root(home: &Path) -> PathBuf {
    home.join(".altair-work")
}

/// 持ち主の共通ルール（AgentRules の clone の AGENTS.md）。作業のとき外部のモデルにも渡す
pub fn common_rules(home: &Path) -> PathBuf {
    home.join("Documents")
        .join("Claude")
        .join("AgentRules")
        .join("AGENTS.md")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn テストでは環境変数を見ずにホームの下に置く() {
        let home = Path::new(r"C:\Users\someone");
        assert_eq!(data_dir(home), home.join(".ksanhub").join("Altair"));
        assert_eq!(work_root(home), home.join(".altair-work"));
    }
}
