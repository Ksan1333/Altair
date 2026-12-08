//! 道具のキット（2026-12-07 ユーザーの希望「話した内容から何のアプリかを推測し、そのアプリの道具キットのみを渡すことで節約する」）。
//!
//! 道具は名前でキットに分ける（[`kit_of`]）。会話に渡すのは、いつも渡す「基本」と、直近の会話の言葉から推測したキット（[`guess`]）だけ。
//! 推測が外れたときのために、キットを足す小さな道具 `use_kit` をいつも渡す（モデルが呼ぶと、次の回からそのキットの道具も渡す）。

use serde_json::{Value, json};

pub const USE_KIT: &str = "use_kit";
/// いつも渡すキット
pub const CORE: &str = "core";

/// (キット, 説明, 推測に使う言葉（ASCII は小文字で）)
pub const KITS: &[(&str, &str, &[&str])] = &[
    ("pc", "PC のファイル・スクリプト・アプリの起動・GitHub", &["ファイル", "フォルダ", "スクリプト", "パソコン", "起動", "github", "コマンド", "ダウンロードフォルダ", "デスクトップ", "クリップボード", "コピー"]),
    ("work", "作業（エージェントに頼む・作業の様子）とリポジトリを読む", &["作業", "リポジトリ", "コード", "直して", "実装", "バグ", "commit", "push", "ブランチ", "repo", "エージェント", "opencode"]),
    ("apps", "自作アプリの様子・バックアップ・入れる・更新する（KsanHub）", &["アプリ", "バックアップ", "インストール", "アンインストール", "更新", "アップデート", "最新", "ksanhub", "版"]),
    ("web", "Web のページを読む（URL）", &["http", "url", "記事", "ページ", "サイト", "リンク"]),
    ("browser", "Altair 専用のブラウザ（ログインしたサイトを読む・操作する）", &["ブラウザ", "メルカリ", "ヤフオク", "ラクマ", "ログイン", "巡回", "中古", "通販", "amazon", "アマゾン", "楽天"]),
    ("kurashi", "Kurashi（体重・食事・運動・習慣の記録）", &["kurashi", "暮らし", "くらし", "クラシ", "クラス", "体重", "食事", "朝食", "昼食", "夕食", "朝ご飯", "朝ごはん", "昼ご飯", "昼ごはん", "晩ご飯", "晩ごはん", "夜ご飯", "ご飯", "ごはん", "間食", "おやつ", "運動", "歩数", "習慣", "筋トレ", "ジム", "ウォーキング", "kg", "キロ"]),
    ("reviewinsight", "ReviewInsight（仕事の作業実績・レビュー指摘）", &["reviewinsight", "レビュー", "指摘", "実績", "工数", "作業時間", "人日", "案件"]),
    ("basho", "Basho（旅行の予定・行きたい所・旅メモ）", &["basho", "旅行", "旅", "行きたい", "観光", "ホテル", "宿", "行程", "旅メモ", "出かけ"]),
    ("mediashelf", "MediaShelf（毎夜の取り込み・新着）", &["mediashelf", "メディアシェルフ", "日課", "youtube", "再生リスト", "動画", "取り込み"]),
    ("instavault", "InstaVault（Instagram の投稿の保存）", &["instavault", "インスタ", "instagram", "投稿"]),
    ("kiln", "Kiln（画像の生成・焼き上がり）", &["kiln", "キルン", "焼", "プロンプト", "画像を作", "画像生成", "生成", "comfy", "イラスト"]),
    ("notoha", "Notoha（メモ）を探す・書き足す", &["notoha", "ノトハ", "メモ", "ノート", "書き留め", "控え"]),
];

/// 道具の名前からキット
pub fn kit_of(name: &str) -> &'static str {
    match name {
        "pc_script" | "pc_apps" | "pc_app_open" | "file_find" | "file_read" | "github" | "clipboard" => "pc",
        "work_list" | "work_say" | "work_act" | "work_start" | "repo_list" | "repo_read" | "repo_find" => "work",
        "apps" | "app_open" | "app_status" | "app_backup" | "app_install" | "app_update" => "apps",
        "web_fetch" => "web",
        n if n.starts_with("browser_") => "browser",
        n if n.starts_with("kurashi_") => "kurashi",
        n if n.starts_with("reviewinsight_") => "reviewinsight",
        n if n.starts_with("basho_") => "basho",
        n if n.starts_with("mediashelf_") => "mediashelf",
        n if n.starts_with("instavault_") => "instavault",
        n if n.starts_with("kiln_") => "kiln",
        n if n.starts_with("notoha_") => "notoha",
        _ => CORE,
    }
}

/// 会話の言葉から、渡すキットを推測する（基本は入れない）
pub fn guess(text: &str) -> Vec<&'static str> {
    let t = text.to_lowercase();
    KITS.iter()
        .filter(|(_, _, words)| words.iter().any(|w| t.contains(w)))
        .map(|(k, ..)| *k)
        .collect()
}

/// キットを足す道具。`missing` は今渡していないキット（空なら渡さない）
pub fn use_kit_spec(missing: &[&str]) -> Value {
    let list: Vec<String> = KITS
        .iter()
        .filter(|(k, ..)| missing.contains(k))
        .map(|(k, d, _)| format!("{k}={d}"))
        .collect();
    json!({ "type": "function", "function": {
        "name": USE_KIT,
        "description": format!("今は渡していない道具のキットを使えるようにする（次の回から使える）。頼みに合う道具が見当たらないときに呼ぶ。キット：{}", list.join("、")),
        "parameters": { "type": "object", "properties": {
            "kit": { "type": "string", "enum": missing }
        }, "required": ["kit"] }
    } })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn 言葉からキットを推測する() {
        assert_eq!(guess("今日の体重を85kgとして記録して"), vec!["kurashi"]);
        assert_eq!(guess("来週の旅行の予定に朝市を入れて"), vec!["basho"]);
        assert!(guess("この記事を要約して https://example.com/a").contains(&"web"));
        assert!(guess("Kiln でプロンプトを焼いて").contains(&"kiln"));
        assert!(guess("こんにちは").is_empty());
    }

    #[test]
    fn 道具の名前はキットに分かれ_知らない名前は基本() {
        assert_eq!(kit_of("kurashi_update"), "kurashi");
        assert_eq!(kit_of("pc_script"), "pc");
        assert_eq!(kit_of("app_backup"), "apps");
        assert_eq!(kit_of("memory_add"), CORE);
        assert_eq!(kit_of("chart"), CORE);
        for (k, ..) in KITS {
            assert_ne!(*k, CORE);
        }
    }

    #[test]
    fn キットを足す道具は渡していないキットだけを並べる() {
        let s = use_kit_spec(&["kiln", "basho"]);
        let d = s["function"]["description"].as_str().unwrap();
        assert!(d.contains("kiln=") && d.contains("basho=") && !d.contains("kurashi="));
        assert_eq!(s["function"]["parameters"]["properties"]["kit"]["enum"], json!(["kiln", "basho"]));
    }
}
