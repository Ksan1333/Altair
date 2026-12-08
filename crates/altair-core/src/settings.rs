//! 設定（`settings.json`。仕様書 12 章）。足りない項目は既定の値で読む（前の版の設定もそのまま読める）。
//! API の鍵はここに書かない（資格情報マネージャー。11 章）。

use crate::Result;
use crate::pricing::Price;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::Path;

/// ホームの見た目（10 章）。中身と操作は同じで、並べ方だけが変わる
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum HomeLook {
    /// 星座早見盤（既定。ナビの名前は「今日の空」）
    #[default]
    Sky,
    /// シンプル（行で並べる。ナビの名前は「ホーム」）
    Simple,
}

/// アプリのアイコン（B が既定）。差し色もこれで変わる。値は画面の `data-icon`（tokens.css）と同じ大文字
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum AppIcon {
    #[default]
    B,
    A,
    C,
}

/// 明るさと色の組。system は「Windows に合わせる」（Vega は「端末に合わせる」）。
/// Chart（昼の星図。明るい）と Blueprint（青焼きの星図。暗い）は 2026-12-07 に足した（tokens.css の data-palette）
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum Theme {
    #[default]
    System,
    Dark,
    Light,
    Chart,
    Blueprint,
}

impl Theme {
    /// 明るさを決めている色なら、暗いか（System は Windows に従うので None）
    pub fn fixed_dark(self) -> Option<bool> {
        match self {
            Theme::System => None,
            Theme::Dark | Theme::Blueprint => Some(true),
            Theme::Light | Theme::Chart => Some(false),
        }
    }
}

/// 主なボタンの色（差し色）。Auto は今まで通り「色」とアイコンで決まる（夜空・昼はアイコンの星の色、青焼きは黄色）。
/// ほかはどの「色」でも同じ色の仲間を使う（2026-12-07 ユーザーの希望）。値は tokens.css の data-accent
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum Accent {
    #[default]
    Auto,
    Cyan,
    White,
    Gold,
    Ice,
}

/// 見た目の設定。PC と Vega で 1 つ（どちらで変えても両方に効く）
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Look {
    pub home: HomeLook,
    pub icon: AppIcon,
    pub theme: Theme,
    /// 主なボタンの色（2026-12-07 に足した。前の設定には無いので Auto で読む）
    pub accent: Accent,
    /// 背景の宇宙（ざらつき・星のまたたき・星図の線）をゆっくり動かすか。止めても 1 枚の絵は残る
    pub motion: bool,
    /// PC の窓が見えている間、宇宙の BGM を小さく流すか（Vega では流さない）
    pub sound: bool,
    /// BGM の音量（0〜100。既定 80）
    pub volume: u8,
}

impl Default for Look {
    fn default() -> Self {
        Self {
            home: HomeLook::default(),
            icon: AppIcon::default(),
            theme: Theme::Dark,
            accent: Accent::Auto,
            motion: true,
            sound: true,
            volume: 80,
        }
    }
}

impl Look {
    /// 受け取った値を使える範囲にそろえる（音量は 100 まで）
    pub fn clamped(mut self) -> Self {
        self.volume = self.volume.min(100);
        self
    }
}

/// 予算（4 章。金額は仮で、設定で変える）
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Budget {
    /// 月の上限（円）。80% で知らせ、100% で外部のモデルを使う新しい作業を止める
    pub monthly_yen: u32,
    /// 1 つの作業の上限（円）
    pub task_yen: u32,
    /// 1 つの作業の時間の上限（分。M2-2）
    pub task_min: u32,
}

impl Default for Budget {
    fn default() -> Self {
        Self {
            monthly_yen: 5000,
            task_yen: 30,
            task_min: 30,
        }
    }
}

/// 0 円のモデルへの切り替え（2026-12-03。Issue #3）。
/// いつものモデルが混雑・上限・鍵切れで使えないとき、無料のモデルやローカルのモデルで続ける。
/// `chain` は「プロバイダー/モデル」を試す順。鍵のないもの・動いていないものは飛ばす。
/// 外部へ出してよいかは、作業のリポジトリの送り先（`destination`）に従う（「ローカルだけ」ではローカルだけ）。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Fallback {
    /// 使うか（既定は入。使えなければ今までどおり断る）
    pub enabled: bool,
    /// 試す順（最大 5 つ）
    pub chain: Vec<String>,
    /// いつものモデルのほかに試す数（1〜5。0 なら切り替えない）
    pub max_attempts: u8,
}

/// 無料枠のクラウド（T2）。会話（持ち主がモデルを選ばなかったもの）と付き物（題名・記憶の候補）は、ここを上から試し、
/// 使えなければふだんのモデル（DeepSeek）→ ローカルのモデルの順。入力が学習に使われるので、個人の話・外へ出さない会話には使わない
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct FreeCloud {
    /// 使うか
    pub enabled: bool,
    /// 試す順（`プロバイダー/モデル`）
    pub models: Vec<String>,
    /// プロバイダーごとの 1 日の回数の上限（Altair が数えた分の 8 割を超えたら後ろへ回す）。書いていなければ数えない
    pub daily: BTreeMap<String, u32>,
}

/// Claude 財布（T4。2026-12-06）。帳簿の上の数字だけで、実際のクレジットは持ち主がコンソールで買う。
/// 決まり（1 回の上限・ペース・最低残高・配分の変え方）は `wallet.rs` の定数
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct ClaudeWallet {
    /// 使うか（止めると、計画にも格上げにも Claude を使わない）
    pub enabled: bool,
    /// 月初に足す額（円）
    pub monthly_yen: i64,
    /// 財布の上限（円。繰り越しはここまで）
    pub cap_yen: i64,
    /// 財布を始めた月（「2026-12」。初めて使ったときに入る。繰り越しはこの月から数える）
    pub start_month: Option<String>,
    /// 計画に回す割合（%。残りは格上げ）
    pub plan_share: u8,
    /// 朝のまとめで聞いている配分の変更（承認したら plan_share に入る）
    pub proposal: Option<WalletProposal>,
}

/// 配分の変更の案（前の月の効き目から、Rust の決まりで作る）
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WalletProposal {
    /// 案を作った月（「2026-12」。この月の決まりとして聞く）
    pub month: String,
    pub plan_share: u8,
    /// 答えを出した（承認・そのまま）
    #[serde(default)]
    pub decided: bool,
}

impl Default for ClaudeWallet {
    fn default() -> Self {
        Self {
            enabled: true,
            monthly_yen: 1_000,
            cap_yen: 3_000,
            start_month: None,
            plan_share: 70,
            proposal: None,
        }
    }
}

impl Default for FreeCloud {
    fn default() -> Self {
        Self {
            enabled: true,
            models: vec![
                // Cerebras（2026-12-08 足した）は上限が大きく速いので先頭。Gemini は混雑（503）・黙ったままが続いたので 2 番目
                // （2026-12-08 持ち主「Gemini はなんか安定しないね」）。Groq は 1 分あたりの量が小さく、すぐ断られるので最後
                "cerebras/gpt-oss-120b".into(),
                "gemini/gemini-3.8-flash".into(),
                "openrouter/deepseek/deepseek-chat-v3.1:free".into(),
                // Groq は 12-14 から 1 日 100 回と伝えられているので、短い会話の予備だけ（付き物には使わない）
                "groq/openai/gpt-oss-120b".into(),
            ],
            daily: BTreeMap::from([("openrouter".into(), 50), ("groq".into(), 100)]),
        }
    }
}

impl FreeCloud {
    /// 前の既定の並びのままなら、今の既定に替える。持ち主が並びを変えていれば触らない
    pub fn upgraded(mut self) -> Self {
        // 12-06（Cerebras なし）と 12-08 の昼（Gemini が先頭）の既定
        let olds: [&[&str]; 2] = [
            &[
                "gemini/gemini-3.8-flash",
                "openrouter/deepseek/deepseek-chat-v3.1:free",
                "groq/openai/gpt-oss-120b",
            ],
            &[
                "gemini/gemini-3.8-flash",
                "cerebras/gpt-oss-120b",
                "openrouter/deepseek/deepseek-chat-v3.1:free",
                "groq/openai/gpt-oss-120b",
            ],
        ];
        if olds.iter().any(|old| self.models.iter().map(String::as_str).eq(old.iter().copied())) {
            self.models = Self::default().models;
        }
        self
    }
}

impl Default for Fallback {
    fn default() -> Self {
        Self {
            enabled: true,
            chain: vec![
                "openrouter/deepseek/deepseek-chat-v3.1:free".into(),
                "local/qwen2.5-coder:7b".into(),
            ],
            max_attempts: 2,
        }
    }
}

impl Fallback {
    pub fn clamped(mut self) -> Self {
        self.max_attempts = self.max_attempts.min(5);
        self.chain
            .retain(|m| m.contains('/') && !m.trim().is_empty());
        self.chain.truncate(5);
        self
    }
}

/// 知らせ（8 章。M2-4）
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Notify {
    /// もう知らせない種類（approval・result・budget・balance）
    pub muted: Vec<String>,
    /// 1 日に出す数（急ぎは数えない）
    pub daily_max: u32,
    /// 夜（急ぎ以外を朝にまとめる）の始めと終わり（日本時間の時）
    pub night_from: u8,
    pub night_to: u8,
    /// DeepSeek の残高がこれ（ドル）を下回ったら知らせる
    pub balance_floor_usd: f64,
    /// 朝のまとめを出す時（日本時間。M4-2）。期限の知らせもこの時を過ぎてから出す
    pub morning_hour: u8,
    /// 昼のリマインドを出す時（日本時間。2026-12-07）。この時から 18 時まで
    pub noon_hour: u8,
    /// 夜の日課（MediaShelf のダウンロード）を聞く時（日本時間。2026-12-07）
    pub evening_hour: u8,
    /// 最後のバックアップからこの日数たったら、取るかを聞く（2026-12-07）
    pub backup_days: u32,
    /// 朝のまとめ・昼のリマインド・夜の日課・バックアップを、PC にいるとき声で呼びかける（声を入れているときだけ。2026-12-07）
    pub call_out: bool,
    /// 問いの知らせに「明日」「無視」と答えたもの（キーの頭と、また出してよい時刻。T1。2026-12-06）
    pub snoozed: Vec<Snooze>,
}

/// 知らせを止めておく（問いの知らせへの答え）
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Snooze {
    pub key: String,
    pub until_ms: i64,
}

impl Default for Notify {
    fn default() -> Self {
        Self {
            muted: Vec::new(),
            daily_max: 10,
            night_from: 23,
            night_to: 7,
            balance_floor_usd: 5.0,
            morning_hour: 8,
            noon_hour: 12,
            evening_hour: 21,
            backup_days: 14,
            call_out: true,
            snoozed: Vec::new(),
        }
    }
}

/// 既定の呼び方
pub const DEFAULT_WAKE_NAME: &str = "アルテア";

/// 声（5 章。M3）。部品は `.ksanhub\Altair\voice`（`tools/m3/setup-voice.mjs` で置く）
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Voice {
    /// 声を使うか（既定は切。入れると PC のホットキーが効き、部品を使うときに起こす）
    pub enabled: bool,
    /// VOICEVOX のスタイルの番号（既定 3＝ずんだもん（ノーマル））
    pub speaker: u32,
    /// 話す速さ（0.5〜2.0）
    pub speed: f32,
    /// PC で話しかけるホットキー（Tauri の書き方。例 "Ctrl+Alt+Space"）。空なら使わない
    pub hotkey: String,
    /// 聞き取りを GPU で動かすか（既定は入。CPU では 1 回約 17 秒かかる。M3-0）
    pub gpu: bool,
    /// 画面（ホーム・会話）を開いたとき・Vega でボタンに触れたときに、部品を先に起こすか（既定は入）
    pub warm_on_open: bool,
    /// 部品を止めずに起こしたままにするか（既定は切。GPU を約 0.85GB 使い続ける）
    pub keep_warm: bool,
    /// 「アルタイル」と呼びかけて話しかけるか（既定は切。PC のマイクを開いたままにし、区切りごとに PC の中で聞き取って名前を探す）
    pub wake_word: bool,
    /// 話し終わりとみなす無音の長さ（ミリ秒。600〜2000。PC のマイクだけ）
    pub end_silence_ms: u32,
    /// Altair が答え終わったら、続けて少しの間（6 秒）聞くか（PC だけ。既定は入。話さなければ黙って待つのをやめる）
    pub follow_up: bool,
    /// Altair が考えている・話している途中に話しかけたら、名前を呼ばなくても止めて聞くか（PC だけ。既定は入。
    /// やりとりの間だけマイクを開き、Altair 自身の声は捨てる）
    pub barge_in: bool,
    /// 声の大きさ（%。10〜150、既定 100。VOICEVOX の音量で変える。2026-12-01 ユーザーの希望）
    pub volume: u32,
    /// 「アルタイル」のほかに呼びかけに使う言葉（3 文字以上・5 つまで。2026-12-03 ユーザーの希望「反応しやすい言葉で呼びかけたい」）
    pub wake_words: Vec<String>,
    /// マイクの物音（キーボードの音など）を引くか（PC だけ。既定は入。RNNoise を PC の中で動かす。2026-12-03）
    pub noise_suppress: bool,
    /// 呼び方（既定は「アルテア」。もとの名前の仲間（アルタイル・アルテア）なら、仲間の聞き違いも認める。2026-12-03 ユーザー決定）
    pub wake_name: String,
}

impl Default for Voice {
    fn default() -> Self {
        Self {
            enabled: false,
            speaker: DEFAULT_SPEAKER,
            speed: 1.0,
            hotkey: "Ctrl+Alt+Space".into(),
            gpu: true,
            warm_on_open: true,
            keep_warm: false,
            wake_word: false,
            end_silence_ms: crate::voice::audio::END_SILENCE_MS,
            follow_up: true,
            barge_in: true,
            volume: 100,
            wake_words: Vec::new(),
            noise_suppress: true,
            wake_name: DEFAULT_WAKE_NAME.into(),
        }
    }
}

/// 選べる声（VOICEVOX のスタイルの番号と見せる名前）。2026-12-01 ユーザー決定：低めの女性（既定）と渋い男性だけ
pub const SPEAKERS: [(u32, &str); 2] = [
    (14, "冥鳴ひまり（低めの女性）"),
    (53, "麒ヶ島宗麟（渋い男性）"),
];
pub const DEFAULT_SPEAKER: u32 = 14;

impl Voice {
    /// 受け取った値を使える範囲にそろえる
    pub fn clamped(mut self) -> Self {
        self.speed = if self.speed.is_finite() {
            self.speed.clamp(0.5, 2.0)
        } else {
            1.0
        };
        self.end_silence_ms = self.end_silence_ms.clamp(600, 2_000);
        self.volume = self.volume.clamp(10, 150);
        // 選べる声のほかは既定の声にする（前の既定のずんだもんなど）
        if !SPEAKERS.iter().any(|(id, _)| *id == self.speaker) {
            self.speaker = DEFAULT_SPEAKER;
        }
        // 空なら「ホットキーを使わない」
        self.hotkey = self.hotkey.trim().to_string();
        // 呼びかけの言葉：空白を除き、3〜12 文字のものを 8 つまで（録音して覚えた聞こえ方も入る）（同じものは 1 つに）
        let mut words: Vec<String> = Vec::new();
        for w in &self.wake_words {
            let w: String = w.chars().filter(|c| !c.is_whitespace()).collect();
            if (3..=12).contains(&w.chars().count()) && !words.contains(&w) && words.len() < 8 {
                words.push(w);
            }
        }
        self.wake_words = words;
        // 呼び方：空白を除き、3〜12 文字。外れたら既定に戻す
        let name: String = self
            .wake_name
            .chars()
            .filter(|c| !c.is_whitespace())
            .collect();
        self.wake_name = if (3..=12).contains(&name.chars().count()) {
            name
        } else {
            DEFAULT_WAKE_NAME.into()
        };
        self
    }
}

/// 作業の決まった段階で回す、決まった手順の 1 つ（2026-12-06。work/steps.rs）
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Step {
    /// 変わらない名前（最初から入れてある手順は builtin- で始まる）
    pub id: String,
    pub name: String,
    /// start（worktree を作った直後・計画の前）・after_impl（変更を終えた直後・確認のコマンドの前）・end（確認が通ったあと・取り込みの前）
    pub stage: String,
    /// altair（Altair が自分で回す。モデルは使わない）・agent（エージェントに文で頼み、終わるまで待つ）
    pub kind: String,
    /// altair のときの中身：rebase（既定のブランチの最新を取り込む）・check（確認のコマンド）
    pub action: String,
    /// agent のときに頼む文
    pub text: String,
    pub enabled: bool,
}

impl Default for Step {
    fn default() -> Self {
        Self {
            id: String::new(),
            name: String::new(),
            stage: "end".into(),
            kind: "agent".into(),
            action: String::new(),
            text: String::new(),
            enabled: true,
        }
    }
}

/// 決まった手順の一覧と、リポジトリごとに外す手順
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Steps {
    /// 並び順に回す（段階ごとに、この順）
    pub list: Vec<Step>,
    /// リポジトリの ID → そのリポジトリでは回さない手順の id
    pub repo_off: BTreeMap<String, Vec<String>>,
}

impl Default for Steps {
    fn default() -> Self {
        Self {
            list: crate::work::steps::builtin(),
            repo_off: BTreeMap::new(),
        }
    }
}

impl Steps {
    /// 形の正しくない手順を捨て、最初から入れてある手順がなくなっていれば（外したのではなく消えていれば）足し直す
    pub fn clamped(mut self) -> Self {
        crate::work::steps::clamp(&mut self);
        self
    }
}

/// フォルダーを選んで頼んだときの仮の登録（2026-12-06。work/folder.rs）
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct TempRepo {
    /// git（その場で仮に登録したリポジトリ）・copy（git でないフォルダーの写し）
    pub kind: String,
    /// 持ち主が選んだ元のフォルダー
    pub source: String,
    /// 写しの置き場（copy のとき。`<作業の場所>olders\<ID>`）
    pub copy_dir: String,
}

/// 会話の道具（2026-12-04）。どの道具をモデルに渡さないかを決める。既定は全部使う
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Tools {
    /// 使わない道具の名前（`crate::tools::catalog()` の名前）
    pub disabled: Vec<String>,
    /// file_find・file_read で探してよいフォルダー（T5。2026-12-06）
    pub folders: Vec<String>,
    /// 天気の場所（名前・緯度・経度。外へ出るのは緯度・経度だけ）
    pub weather_place: String,
    pub weather_lat: Option<f64>,
    pub weather_lon: Option<f64>,
    /// Altair 専用のブラウザの操作（押す・入れる・送る）："deny"（既定）・"confirm"・"allow"（2026-12-08）
    pub browser_write: String,
}

impl Tools {
    /// 知らない名前を捨て、重なりを 1 つにする
    pub fn clamped(mut self) -> Self {
        let known: Vec<&str> = crate::tools::catalog().iter().map(|d| d.name).collect();
        self.disabled.retain(|n| known.iter().any(|k| k == n));
        self.disabled.sort();
        self.disabled.dedup();
        self
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Settings {
    /// 内蔵サーバーのポート（`127.0.0.1` だけで待つ。`tailscale serve` の転送先）
    pub port: u16,
    pub look: Look,
    pub budget: Budget,
    /// 1 ドルの円（既定は 159 円。11 月中旬の相場）
    pub yen_per_usd: f64,
    /// OpenCode（1.19.6）の exe の場所。空なら Altair が置いたもの
    pub opencode_path: String,
    /// OpenCode とエージェントのコマンドを外へ出してよいか。false（既定）なら、プロキシーの環境変数で 127.0.0.1 のほかへ出さない
    /// （従うもの＝OpenCode・git・curl だけに効く。決めるのは 16 章。決まるまでは出さない）
    pub opencode_allow_net: bool,
    /// 料金表の上書きと足し（「プロバイダー/モデル」→ 100 万トークンのドル）。書かなかったモデルは既定の表（pricing.rs）
    pub prices: BTreeMap<String, Price>,
    /// 中国の祝日（北京時間の日付。例 "2027-02-09"）。DeepSeek はこの日を一日中空き時間帯にする。既定の表に足す
    pub cn_holidays: Vec<String>,
    /// 作業用の Windows ユーザー（16 章。例 "altair-work"）。空なら持ち主のまま OpenCode を起こす。
    /// 合言葉は鍵の置き場（資格情報マネージャーの altair.work-user）。作り方は docs/work-user.md
    pub work_user: String,
    /// 作業用ユーザーで動かすときの作業の場所（OpenCode の写し・データ・リポジトリの写し・worktree）
    pub work_root: String,
    /// 作業を頼んだら、先に計画を書かせて承認を待つか（7 章。慣れたら false で省ける）
    pub plan_first: bool,
    /// 頼みがあいまい（ルールで判定）なら、計画の前に 1 問だけ聞かせるか（T1。2026-12-06。既定は聞く）
    pub ask_first: bool,
    /// 作業・会話・付き物を、0 円のモデル（主に準備したローカルのモデル）だけで行うか。
    /// ルーターが決めるものだけに効き、持ち主が選んだモデルは変えない
    pub free_only: bool,
    /// いつものモデルが使えないときに、0 円のモデルへ切り替える（Issue #3）
    pub fallback: Fallback,
    /// 会話と付き物で先に試す無料枠のクラウド（T2。2026-12-06）
    pub free_cloud: FreeCloud,
    /// Claude 財布（T4）
    pub claude_wallet: ClaudeWallet,
    /// 「見てから」のリポジトリでも、変えたのがテストと文書だけなら、確認が通ったら聞かずに取り込むか（2026-12-01 から既定で取り込む）
    pub auto_merge_safe: bool,
    /// 同時に動かす作業の数（1〜4。仕様書 7 章。超えた分は順番待ちにし、空いたら始める）
    pub max_running: u8,
    pub notify: Notify,
    pub voice: Voice,
    pub tools: Tools,
    /// 決まった段階で回す手順（2026-12-06）
    pub steps: Steps,
    /// フォルダーを選んで頼んだときの仮の登録（リポジトリの ID → 中身。2026-12-06）
    pub temp_repos: BTreeMap<String, TempRepo>,
    /// 登録したフォルダー（2026-12-07 ユーザーの希望「フォルダを登録しておくだけ」）。
    /// 中の git のリポジトリ（そのフォルダー自身か、すぐ下のフォルダー）を Altair が見つけて登録する
    pub repo_folders: Vec<RepoFolder>,
}

/// 登録したフォルダーと、その中のリポジトリの送り先（open・no_retention・local。仕事のフォルダーは local にする）
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(default, rename_all = "camelCase")]
pub struct RepoFolder {
    pub path: String,
    pub destination: String,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            port: 8790,
            look: Look::default(),
            budget: Budget::default(),
            yen_per_usd: 159.0,
            opencode_path: String::new(),
            opencode_allow_net: false,
            prices: BTreeMap::new(),
            cn_holidays: Vec::new(),
            work_user: String::new(),
            work_root: r"C:\AltairWork".into(),
            plan_first: true,
            ask_first: true,
            free_only: false,
            fallback: Fallback::default(),
            free_cloud: FreeCloud::default(),
            claude_wallet: ClaudeWallet::default(),
            auto_merge_safe: !cfg!(test),
            max_running: 2,
            notify: Notify::default(),
            voice: Voice::default(),
            tools: Tools::default(),
            steps: Steps::default(),
            temp_repos: BTreeMap::new(),
            repo_folders: Vec::new(),
        }
    }
}

impl Settings {
    /// 読む。ファイルがなければ既定の値
    pub fn load(path: &Path) -> Result<Self> {
        match std::fs::read(path) {
            Ok(bytes) => {
                let mut s: Self = serde_json::from_slice(&bytes)?;
                // 選べなくなった声（前の既定のずんだもんなど）は、読んだときに既定の声にする
                s.voice = s.voice.clamped();
                s.fallback = s.fallback.clamped();
                s.free_cloud = s.free_cloud.upgraded();
                s.tools = s.tools.clamped();
                s.steps = s.steps.clamped();
                Ok(s)
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Self::default()),
            Err(e) => Err(e.into()),
        }
    }

    /// 書く。途中で落ちても前のファイルが残るように、別の名前で書いてから置き換える
    pub fn save(&self, path: &Path) -> Result<()> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let tmp = path.with_extension("json.tmp");
        std::fs::write(&tmp, serde_json::to_vec_pretty(self)?)?;
        std::fs::rename(&tmp, path)?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ないときは既定の値() {
        let dir = tempfile::tempdir().unwrap();
        let s = Settings::load(&dir.path().join("settings.json")).unwrap();
        assert_eq!(s, Settings::default());
        assert_eq!(
            (s.port, s.budget.monthly_yen, s.budget.task_yen),
            (8790, 5000, 30)
        );
        assert_eq!(
            (s.look.home, s.look.icon, s.look.theme),
            (HomeLook::Sky, AppIcon::B, Theme::Dark),
            "明るさの既定は暗い（2026-12-01 ユーザー決定）"
        );
        assert_eq!(
            (s.look.motion, s.look.sound, s.look.volume),
            (true, true, 80),
            "背景の動きと BGM は既定で入り、音量は 80"
        );
        assert_eq!(
            Look {
                volume: 250,
                ..Default::default()
            }
            .clamped()
            .volume,
            100
        );
    }

    #[test]
    fn 書いて読み戻せて_足りない項目は既定で読む() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a").join("settings.json");
        let s = Settings {
            look: Look {
                home: HomeLook::Simple,
                icon: AppIcon::C,
                theme: Theme::Dark,
                ..Default::default()
            },
            ..Default::default()
        };
        s.save(&path).unwrap();
        assert_eq!(Settings::load(&path).unwrap(), s);
        let json: serde_json::Value =
            serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        assert_eq!(json["look"]["home"], "simple");
        assert_eq!(json["look"]["icon"], "C");
        assert_eq!(json["look"]["accent"], "auto");
        let gold: Look = serde_json::from_str(r#"{"theme":"blueprint","accent":"gold"}"#).unwrap();
        assert_eq!((gold.theme, gold.accent), (Theme::Blueprint, Accent::Gold));

        std::fs::write(&path, r#"{"look":{"theme":"light"}}"#).unwrap();
        let old = Settings::load(&path).unwrap();
        assert_eq!(
            old.look,
            Look {
                theme: Theme::Light,
                ..Default::default()
            }
        );
        assert_eq!(old.port, 8790);
        assert!(old.prices.is_empty() && old.cn_holidays.is_empty());
        assert!(!old.free_only);
    }

    #[test]
    fn ゼロ円だけの設定はfree_onlyで読み書きする() {
        let s: Settings = serde_json::from_str(r#"{"freeOnly":true}"#).unwrap();
        assert!(s.free_only);
        assert!(!Settings::default().free_only);
        assert_eq!(
            serde_json::to_value(&s).unwrap()["freeOnly"],
            serde_json::json!(true)
        );
    }

    #[test]
    fn やめた設定のauto_upgradeが残っていても読める() {
        // 2026-12-04 に「計画も普段のモデル」にしてやめた。前の settings.json に残っていても読み、書くときは落とす
        let s: Settings = serde_json::from_str(r#"{"autoUpgrade":true,"planFirst":true}"#).unwrap();
        assert!(s.plan_first);
        assert!(!serde_json::to_string(&s).unwrap().contains("autoUpgrade"));
    }

    #[test]
    fn 料金表と祝日は設定で足せる() {
        let s: Settings = serde_json::from_str(
            r#"{"prices":{"deepseek/deepseek-flash":{"hit":0.004,"miss":0.2,"output":0.8,"peakMultiplier":2}},"cnHolidays":["2027-02-09"]}"#,
        )
        .unwrap();
        let p = s.prices["deepseek/deepseek-flash"];
        assert_eq!(
            (p.hit, p.miss, p.output, p.cache_write, p.peak_multiplier),
            (0.004, 0.2, 0.8, 0.0, 2.0)
        );
        assert_eq!(s.cn_holidays, vec!["2027-02-09".to_string()]);
    }

    #[test]
    fn 無料の切り替えは_試す数と並びを範囲にそろえる() {
        let f = Settings::default().fallback;
        assert!(f.enabled);
        assert_eq!(f.max_attempts, 2);
        assert_eq!(f.chain[0], "openrouter/deepseek/deepseek-chat-v3.1:free");
        let many: Vec<String> = (0..9).map(|i| format!("p{i}/m{i}")).collect();
        let got = Fallback {
            max_attempts: 99,
            chain: many,
            ..Default::default()
        }
        .clamped();
        assert_eq!(got.max_attempts, 5);
        assert_eq!(got.chain.len(), 5);
        assert_eq!(
            Fallback {
                max_attempts: 0,
                ..Default::default()
            }
            .clamped()
            .max_attempts,
            0
        );
    }

    #[test]
    fn 壊れたファイルは読まずに知らせる() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.json");
        std::fs::write(&path, "{ こわれている").unwrap();
        assert!(Settings::load(&path).is_err());
    }

    #[test]
    fn 声の既定は切で_速さは範囲にそろえる() {
        let v = Settings::default().voice;
        assert_eq!(
            (v.enabled, v.speaker, v.speed, v.hotkey.as_str(), v.gpu),
            (false, 14, 1.0, "Ctrl+Alt+Space", true)
        );
        assert_eq!(
            Voice {
                speaker: 3,
                ..Default::default()
            }
            .clamped()
            .speaker,
            14,
            "ずんだもんは既定の声にする"
        );
        assert_eq!(
            Voice {
                speaker: 53,
                ..Default::default()
            }
            .clamped()
            .speaker,
            53
        );
        assert_eq!(
            Voice {
                speed: 9.0,
                hotkey: "  ".into(),
                ..Default::default()
            }
            .clamped(),
            Voice {
                speed: 2.0,
                hotkey: String::new(),
                ..Default::default()
            }
        );
        assert!(v.warm_on_open && !v.keep_warm && !v.wake_word && v.follow_up && v.barge_in);
        assert_eq!(v.end_silence_ms, 1_200);
        assert_eq!(
            Voice {
                end_silence_ms: 50,
                ..Voice::default()
            }
            .clamped()
            .end_silence_ms,
            600
        );
        assert_eq!(
            Voice {
                speed: f32::NAN,
                ..Default::default()
            }
            .clamped()
            .speed,
            1.0
        );
    }
}
