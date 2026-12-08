//! 先回りして知らせる（仕様書 8 章。M2-4）。
//!
//! - 見張り（30 秒ごと）が作業の記録を読み、知らせに変える（承認待ち・作業の結果）。予算は同じ見張りで、残高は 1 時間ごとに見る
//! - うるさくしない：止めた種類は出さない・同じ知らせ（キー）は 24 時間に 1 回（予算はその月に 1 回）・
//!   夜（23〜7 時）は急ぎ以外を取っておいて朝に 1 つにまとめる・1 日 10 件まで（急ぎは数えない。超えた分は履歴だけ）
//! - 経路：PC は Windows の通知（窓の側が入れる）。Vega は Web Push（題名と 1 行だけ。コードや差分は入れない）。
//!   PC を操作中（最後の入力から 2 分以内）なら Vega には送らない

pub mod ahead;
pub mod daily;
pub mod apps;

use crate::db::Task;
use crate::server::{AppState, Shared};
use serde_json::Value;
use std::sync::{Arc, Mutex};

const HOUR_MS: i64 = 3_600_000;
const DAY_MS: i64 = 24 * HOUR_MS;
const JST_MS: i64 = 9 * HOUR_MS;
/// 残高を見る間隔
const BALANCE_EVERY_MS: i64 = HOUR_MS;

/// 知らせの種類（設定の「もう知らせない」の単位）
pub const KINDS: &[(&str, &str)] = &[
    ("approval", "承認待ち"),
    ("result", "作業の結果"),
    ("budget", "予算"),
    ("balance", "DeepSeek の残高"),
    ("release", "Release 忘れ"),
    ("tidy", "片づけ忘れ"),
    ("due", "タスクの期限"),
    ("summary", "朝のまとめ"),
    ("wallet", "Claude 財布の配分"),
    ("model", "モデルの切り替え"),
    ("reminder", "リマインダー"),
    ("noon", "昼のリマインド"),
    ("routine", "夜の日課（MediaShelf）"),
    ("backup", "バックアップの声かけ"),
    ("reviewinsight", "ReviewInsight の実績の入れ忘れ"),
    ("kurashi", "Kurashi の記録の入れ忘れ"),
    ("basho", "Basho の旅行の前日"),
    ("schedule", "定期タスクの結果"),
];

/// 出したい知らせ
#[derive(Debug, Clone, PartialEq)]
pub struct Notice {
    pub kind: &'static str,
    pub title: String,
    /// 1 行
    pub body: String,
    /// 同じ知らせを見分けるキー
    pub key: String,
    pub urgent: bool,
    /// 押したときに開く画面（`#/work/<id>` など）
    pub link: String,
    /// 同じキーを出さない長さ（既定 24 時間）
    pub window_ms: i64,
    /// PC の Windows の通知を出さない（声で読み上げるとき。2026-12-01 に「いちいち Windows の通知が出るのがうざい」と言われた）
    pub no_toast: bool,
}

impl Notice {
    pub fn new(
        kind: &'static str,
        title: impl Into<String>,
        body: impl Into<String>,
        key: impl Into<String>,
    ) -> Self {
        Self {
            kind,
            title: title.into(),
            body: one_line(&body.into()),
            key: key.into(),
            urgent: false,
            link: String::new(),
            window_ms: DAY_MS,
            no_toast: false,
        }
    }
    pub fn urgent(mut self) -> Self {
        self.urgent = true;
        self
    }
    pub fn link(mut self, link: impl Into<String>) -> Self {
        self.link = link.into();
        self
    }
    pub fn once_ever(mut self) -> Self {
        self.window_ms = i64::MAX / 2;
        self
    }
}

/// 1 行にし、80 文字で切る
fn one_line(s: &str) -> String {
    let line = s
        .lines()
        .map(str::trim)
        .find(|l| !l.is_empty())
        .unwrap_or("");
    let mut out: String = line.chars().take(80).collect();
    if line.chars().count() > 80 {
        out.push('…');
    }
    out
}

/// PC の通知を出す（窓の側が入れる）
pub type ToastHook = Arc<dyn Fn(&Notice) + Send + Sync>;

/// 見張りが覚えておくこと
#[derive(Default)]
pub struct Watch {
    /// 読んだ作業の記録の最後の id（None なら、まだ読んでいない＝起動前の記録は知らせない）
    pub last_event: Option<i64>,
    pub last_balance_ms: i64,
    /// clone を最後に読んだ時刻（M4-2）
    pub last_git_ms: i64,
    /// 最後に読んだとき Release がまだだったリポジトリ（朝のまとめに入れる）
    pub releases: Vec<String>,
    /// 朝のまとめを出した日（日本時間の 0 時）
    pub morning_day: Option<i64>,
    /// 朝のまとめの読み上げ（その日・文）。PC を最初にさわったときに読む
    pub morning_speech: Option<(i64, String)>,
    /// 昼・夜・バックアップの声の呼びかけ（読む期限・文・「はい」で開くアプリ）。PC にいるときに 1 つずつ読む（2026-12-07）
    pub call_outs: Vec<(i64, String, Option<crate::voice::ask::Ask>)>,
}

/// 知らせの置き場（AppState が持つ）
#[derive(Default)]
pub struct Notifier {
    pub toast: std::sync::RwLock<Option<ToastHook>>,
    pub watch: Mutex<Watch>,
    /// 残高を聞く先（テストで差し替える）
    pub balance_url: std::sync::RwLock<Option<String>>,
}

/// 日本時間の時（0〜23）
pub(crate) fn hour_jst(ms: i64) -> u8 {
    (((ms + JST_MS).rem_euclid(DAY_MS)) / HOUR_MS) as u8
}

/// 日本時間のその日の 0 時
pub(crate) fn day_start_jst(ms: i64) -> i64 {
    (ms + JST_MS).div_euclid(DAY_MS) * DAY_MS - JST_MS
}

/// 夜か（from > to なら日をまたぐ）
pub fn is_night(hour: u8, from: u8, to: u8) -> bool {
    if from == to {
        false
    } else if from > to {
        hour >= from || hour < to
    } else {
        hour >= from && hour < to
    }
}

/// どう扱うか
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Fate {
    /// 出さない（止めた種類・24 時間以内に同じもの）
    Drop,
    Sent,
    Night,
    Over,
}

impl Fate {
    fn state(self) -> &'static str {
        match self {
            Fate::Sent => "sent",
            Fate::Night => "night",
            Fate::Over => "over",
            Fate::Drop => "",
        }
    }
}

/// 問いにする知らせの選択肢（T1。2026-12-06）。Release 忘れ・片づけ忘れ・期限
pub const CHOICES: [&str; 3] = ["今やる", "明日", "無視"];

/// 問いにする種類か
pub fn asks(kind: &str) -> bool {
    matches!(kind, "release" | "tidy" | "due" | "wallet")
}

/// 種類ごとの選択肢（Claude 財布の配分は「変える／今月はそのまま」。T4）
pub fn choices_of(kind: &str) -> &'static [&'static str] {
    match kind {
        "wallet" => &crate::wallet::CHOICES,
        k if asks(k) => &CHOICES,
        _ => &[],
    }
}

/// 選択肢を出すのは、出してからこの長さまで（古い知らせは問いにしない）
pub const ASK_FRESH_MS: i64 = 3 * DAY_MS;

/// 「無視」で止める長さ
pub const IGNORE_MS: i64 = 30 * DAY_MS;

/// 止めるときのキーの頭（期限はキーの日付を外す。毎日キーが変わるため）
pub fn snooze_key(key: &str) -> String {
    if key.starts_with("due:") {
        key.split(':').take(2).collect::<Vec<_>>().join(":") + ":"
    } else {
        key.to_string()
    }
}

/// 問いの知らせへの答えで、すること
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Answer {
    /// 作業を頼む画面を開き、頼みを入れておく（Release 忘れ）
    Propose {
        repo_id: String,
        title: String,
        goal: String,
    },
    /// 画面を開く（片づけ忘れ・期限：Altair の作業にできないもの）
    Open { link: String },
    /// key の頭の知らせを until_ms まで出さない
    Snooze { key: String, until_ms: i64 },
    /// Claude 財布の配分の案に答える（承認したら変える。T4）
    Wallet { approve: bool },
}

/// 答えを決める（モデルは使わない）。明日＝あすの朝のまとめの時刻まで、無視＝30 日
pub fn answer_effect(
    kind: &str,
    key: &str,
    title: &str,
    link: &str,
    choice: &str,
    now: i64,
    morning_hour: u8,
) -> Option<Answer> {
    if !asks(kind) {
        return None;
    }
    if kind == "wallet" {
        return match choice {
            "変える" => Some(Answer::Wallet { approve: true }),
            "今月はそのまま" => Some(Answer::Wallet { approve: false }),
            _ => None,
        };
    }
    match choice {
        "今やる" => Some(match (kind, key.strip_prefix("release:")) {
            ("release", Some(repo)) => Answer::Propose {
                repo_id: repo.to_string(),
                title: format!("Release の準備：{}", title.trim_start_matches("Release がまだです：")),
                goal: "Release の準備をする。版を SemVer で上げて版の定義をそろえ、CHANGELOG の [Unreleased] を新しい版にまとめる。タグと Release は作らない（持ち主が行う）。".into(),
            },
            _ => Answer::Open { link: link.to_string() },
        }),
        "明日" => Some(Answer::Snooze {
            key: snooze_key(key),
            until_ms: day_start_jst(now) + DAY_MS + i64::from(morning_hour) * HOUR_MS,
        }),
        "無視" => Some(Answer::Snooze {
            key: snooze_key(key),
            until_ms: now + IGNORE_MS,
        }),
        _ => None,
    }
}

/// 止めている知らせか
pub fn snoozed(list: &[crate::settings::Snooze], key: &str, now: i64) -> bool {
    list.iter()
        .any(|s| s.until_ms > now && key.starts_with(&s.key))
}

/// 決まりに当てる（DB に書く前）
pub fn decide(app: &AppState, n: &Notice, now: i64) -> crate::Result<Fate> {
    let s = app.settings().notify;
    if s.muted.iter().any(|k| k == n.kind) {
        return Ok(Fate::Drop);
    }
    if snoozed(&s.snoozed, &n.key, now) {
        return Ok(Fate::Drop);
    }
    if app
        .store
        .notice_key_since(&n.key, now.saturating_sub(n.window_ms))?
    {
        return Ok(Fate::Drop);
    }
    if n.urgent {
        return Ok(Fate::Sent);
    }
    if is_night(hour_jst(now), s.night_from, s.night_to) {
        return Ok(Fate::Night);
    }
    if app.store.sent_plain_since(day_start_jst(now))? >= i64::from(s.daily_max) {
        return Ok(Fate::Over);
    }
    Ok(Fate::Sent)
}

/// 知らせる。履歴に書いたら Some(id)
pub async fn send(app: &Shared, n: Notice, now: i64) -> Option<i64> {
    send_with_fate(app, n, now).await.map(|(id, _)| id)
}

/// 知らせる。履歴に書いたら Some((id, 出したか・夜にまとめたかなど))
pub async fn send_with_fate(app: &Shared, n: Notice, now: i64) -> Option<(i64, Fate)> {
    let fate = match decide(app, &n, now) {
        Ok(f) => f,
        Err(e) => {
            tracing::warn!("知らせの決まりを確かめられません: {e}");
            return None;
        }
    };
    if fate == Fate::Drop {
        return None;
    }
    let id = app
        .store
        .add_notice(
            now,
            n.kind,
            &n.title,
            &n.body,
            &n.key,
            n.urgent,
            &n.link,
            fate.state(),
        )
        .ok()?;
    if fate == Fate::Sent {
        deliver(app, &n).await;
    }
    Some((id, fate))
}

/// PC と Vega に出す
pub async fn deliver(app: &Shared, n: &Notice) {
    let toast = app
        .notifier()
        .toast
        .read()
        .unwrap_or_else(|e| e.into_inner())
        .clone();
    if let Some(f) = &toast
        && !n.no_toast
    {
        f(n);
    }
}

/// 作業の記録 1 つを知らせに変える
pub fn from_event(
    event_id: i64,
    task_id: &str,
    title: &str,
    result: &str,
    kind: &str,
    body: &Value,
) -> Option<Notice> {
    let link = format!("#/work/{task_id}");
    let key = format!("event:{event_id}");
    let n = match kind {
        "approval.asked" => Notice::new(
            "approval",
            format!("承認待ち：{title}"),
            body["danger"].as_str().map_or_else(
                || "エージェントがコマンドの許可を求めています".to_string(),
                |d| format!("エージェントが危ないかもしれないコマンドの許可を求めています：{d}"),
            ),
            key,
        )
        .urgent(),
        "plan.ready" => Notice::new(
            "approval",
            format!("計画の承認待ち：{title}"),
            "計画を読んで、進めるか決めてください",
            key,
        )
        .urgent(),
        "merge.review" => Notice::new(
            "approval",
            format!("取り込みの承認待ち：{title}"),
            "確認が通りました。取り込むか決めてください",
            key,
        )
        .urgent(),
        // エージェントの聞き返し（2026-12-06）。止めて聞く知らせはこちらで出し、stuck（わけ question）では出さない
        "question.asked" => Notice::new(
            "approval",
            format!("質問：{title}"),
            format!(
                "エージェントが聞いています：{}",
                body["question"].as_str().unwrap_or_default()
            ),
            key,
        )
        .urgent(),
        "stuck" if body["why"] == "question" => return None,
        "stuck" => {
            let why = match body.get("why").and_then(Value::as_str).unwrap_or("") {
                "check" => "確認のコマンドに続けて落ちました",
                "money" => "作業の金額の上限に達しました",
                "approvals" => "コマンドの承認が多すぎるので止めました",
                "month" => "月の予算に達しました",
                "time" => "時間の上限に達しました",
                "conflict" => "取り込みで衝突しました",
                "workflow" => "GitHub Actions のワークフローが変わっています",
                "push" => "push できませんでした",
                _ => "止めて聞いています",
            };
            Notice::new("result", format!("止めて聞いています：{title}"), why, key).urgent()
        }
        "failed" => Notice::new(
            "result",
            format!("失敗しました：{title}"),
            if result.is_empty() {
                "作業が失敗しました"
            } else {
                result
            },
            key,
        )
        .urgent(),
        "merged" => {
            let c = body.get("commit").and_then(Value::as_str).unwrap_or("");
            Notice::new(
                "result",
                format!("終わりました：{title}"),
                format!("push しました（{}）", c.chars().take(7).collect::<String>()),
                key,
            )
        }
        "merge.nothing" => Notice::new(
            "result",
            format!("終わりました：{title}"),
            "変更がなかったので、取り込むものはありませんでした",
            key,
        ),
        "done" => Notice::new(
            "result",
            format!("終わりました：{title}"),
            "モデルが終わりました（確認のコマンドがないので、確かめていません）",
            key,
        ),
        // 予備のモデルで続けている（G-7）。同じ作業では 1 日 1 回
        crate::ai::events::FALLBACK => Notice::new(
            "model",
            format!("予備のモデルで続けています：{title}"),
            crate::ai::events::text(kind, body).unwrap_or_default(),
            format!("model.fallback:{task_id}"),
        ),
        _ => return None,
    };
    Some(n.link(link))
}

/// 会話から頼んだ作業なら、その会話にも Altair の短い発言として残す（声の読み上げと同じ内容。2026-12-04）
fn post_to_conversation(app: &Shared, t: &Task, text: &str) {
    let Some(cid) = t.conversation_id.as_deref() else {
        return;
    };
    if let Err(e) = app
        .store
        .add_message(cid, "assistant", text, None, None, "notice")
    {
        tracing::warn!("会話 {cid} に作業の知らせを残せません: {e}");
    }
}

/// 見張りから 30 秒ごとに呼ぶ
pub async fn scan(app: &Shared, now: i64) {
    // 作業の記録
    let last = app
        .notifier()
        .watch
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .last_event;
    let Some(last) = last else {
        // 起動したときは、それまでの記録を知らせない
        if let Ok(max) = app.store.last_task_event_id() {
            app.notifier()
                .watch
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .last_event = Some(max);
        }
        return;
    };
    let events = app.store.task_events_after(last).unwrap_or_default();
    if let Some((id, ..)) = events.last() {
        app.notifier()
            .watch
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .last_event = Some(*id);
    }
    for (id, task_id, kind, body) in events {
        let Some(t) = app.store.task(&task_id).ok().flatten() else {
            continue;
        };
        // 声を使っていれば読み上げるので、PC の Windows の通知は出さない（画面の知らせと Vega には出す）
        let spoken = app.settings().voice.enabled;
        if let Some(n) = from_event(id, &task_id, &t.title, &t.result, &kind, &body) {
            let n = Notice {
                no_toast: spoken,
                ..n
            };
            // 声を使っていれば読み上げ、承認待ちなら声で答えられるようにする（夜にまとめたものは読まない）
            let said = format!("{}：{}", n.title, n.body);
            if let Some((_, Fate::Sent)) = send_with_fate(app, n, now).await {
                post_to_conversation(app, &t, &said);
                crate::voice::ask::announce(app, &kind, &task_id, &body);
            }
        }
    }
    budget(app, now).await;
    ahead::tick(app, now).await;
    let due = {
        let mut w = app
            .notifier()
            .watch
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let due = now - w.last_balance_ms >= BALANCE_EVERY_MS;
        if due {
            w.last_balance_ms = now;
        }
        due
    };
    if due {
        balance(app, now).await;
    }
}

/// 予算：月の 80%・100%、動いている作業の上限の 80%
async fn budget(app: &Shared, now: i64) {
    let s = app.settings();
    let rate = s.yen_per_usd;
    if !(rate.is_finite() && rate > 0.0) {
        return;
    }
    let (y, m) = crate::clock::month_jst(now);
    let (from, to) = crate::clock::month_range_jst(y, m);
    let spent = app.store.api_usd_between(from, to).unwrap_or(0.0) * rate;
    let cap = f64::from(s.budget.monthly_yen);
    if cap > 0.0 {
        let text = format!(
            "今月 {} 円 / {} 円",
            spent.round() as i64,
            s.budget.monthly_yen
        );
        if spent >= cap {
            send(
                app,
                Notice::new(
                    "budget",
                    "月の予算に達しました",
                    format!("{text}。外部のモデルを使う新しい作業は止まります"),
                    format!("budget100:{y}-{m}"),
                )
                .urgent()
                .once_ever()
                .link("#/spend"),
                now,
            )
            .await;
        } else if spent >= cap * 0.8 {
            send(
                app,
                Notice::new(
                    "budget",
                    "月の予算の 80% を超えました",
                    text,
                    format!("budget80:{y}-{m}"),
                )
                .once_ever()
                .link("#/spend"),
                now,
            )
            .await;
        }
    }
    for t in app.store.tasks(Some("altair"), None).unwrap_or_default() {
        if !crate::work::ACTIVE.contains(&t.status.as_str()) {
            continue;
        }
        let (limit, _) = crate::work::limits(app, &t);
        let used = crate::work::spent_yen(app, &t);
        if limit > 0 && used >= limit as f64 * 0.8 && used < limit as f64 {
            let n = Notice::new(
                "budget",
                format!("作業の上限に近づいています：{}", t.title),
                format!("{} 円 / {limit} 円", used.round() as i64),
                format!("task80:{}", t.id),
            );
            send(app, n.once_ever().link(format!("#/work/{}", t.id)), now).await;
        }
    }
}

/// 残高の突き合わせの間（1 日前の残高から見る）
const GAP_SPAN_MS: i64 = 23 * HOUR_MS;
/// 起点の残高がこれより古ければ比べない（PC を止めていた間の入金などが混ざるため）
const GAP_MAX_MS: i64 = 30 * HOUR_MS;

/// 残高の減り（前 − 今）と、中継が数えた金額の差が 10% を超えたら、知らせる文（G-8）。`hours` は起点からの時間。
/// 残高が増えた（入金した）・どちらも小さい（5 セント未満）ときは比べない。
/// 数えた方が多いのは、間に入金があったときにも起きるので、そう書く
pub fn balance_gap(prev_usd: f64, now_usd: f64, counted_usd: f64, hours: f64) -> Option<String> {
    let drop = prev_usd - now_usd;
    if drop < 0.0 {
        return None;
    }
    let base = drop.max(counted_usd);
    if base < 0.05 {
        return None;
    }
    let gap = (drop - counted_usd).abs() / base;
    if gap <= 0.10 {
        return None;
    }
    let head = format!(
        "この {hours:.0} 時間の残高の減りは ${drop:.2}、Altair が数えたのは ${counted_usd:.2}（差 {:.0}%）。",
        gap * 100.0
    );
    Some(if drop > counted_usd {
        format!(
            "{head}数えていない呼び出し（ほかのアプリ・使った量が返らなかったもの）があるかもしれません"
        )
    } else {
        format!("{head}間に入金したか、Altair の料金表が実際より高いかもしれません")
    })
}

/// DeepSeek の残高を聞いて記録し、設定の額を下回ったら知らせる
async fn balance(app: &Shared, now: i64) {
    let Some(key) = app.keys().read(&crate::keys::target("deepseek")) else {
        return;
    };
    let url = app
        .notifier()
        .balance_url
        .read()
        .unwrap_or_else(|e| e.into_inner())
        .clone()
        .unwrap_or_else(|| "https://api.deepseek.com/user/balance".into());
    let usd = match fetch_balance(&url, &key).await {
        Ok(Some(v)) => v,
        Ok(None) => return,
        Err(e) => {
            tracing::warn!("DeepSeek の残高を聞けません: {e}");
            return;
        }
    };
    let _ = app.store.add_balance("deepseek", now, usd);
    // 突き合わせ（G-8。仕様書 4 章「1 日 1 回突き合わせ、差が 10% を超えたら知らせる」）：
    // 1 日前の残高からの減りと、中継が数えた DeepSeek の金額を比べる
    if let Ok(Some(prev)) = app
        .store
        .balance_at_or_before("deepseek", now - GAP_SPAN_MS)
        && now - prev.0 <= GAP_MAX_MS
        && let Ok(counted) = app.store.provider_usd_between("deepseek", prev.0, now)
        && let Some(text) =
            balance_gap(prev.1, usd, counted, (now - prev.0) as f64 / HOUR_MS as f64)
    {
        let n = Notice::new(
            "balance",
            "DeepSeek の残高の減りと、Altair が数えた金額が合いません",
            text,
            "balance-gap:deepseek",
        );
        send(app, n.link("#/spend"), now).await;
    }
    let floor = app.settings().notify.balance_floor_usd;
    if usd <= 0.0 {
        balance_empty(app, now).await;
    } else if usd < floor {
        let n = Notice::new(
            "balance",
            "DeepSeek の残高が少なくなりました",
            format!("残り ${usd:.2}（知らせる額 ${floor:.2}）"),
            "balance:deepseek",
        );
        send(app, n.link("#/spend"), now).await;
    }
}

/// DeepSeek の残高がなくなった（中継が残高切れの 402 を受けた・聞いた残高が 0 以下）。急ぎで、1 日 1 回。
/// 「少なくなりました」とは別のキーにする（その日に出したあとでも、なくなったことは知らせる）
pub async fn balance_empty(app: &Shared, now: i64) {
    let n = Notice::new(
        "balance",
        "DeepSeek の残高がなくなりました",
        "DeepSeek のモデルを使う作業と会話は止まります。入金すると続けられます",
        "balance-empty:deepseek",
    )
    .urgent()
    .link("#/spend");
    send(app, n, now).await;
}

/// 残高（ドル）。ドルの残高がなければ None
pub async fn fetch_balance(url: &str, key: &str) -> Result<Option<f64>, String> {
    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(20))
        .build()
        .map_err(|e| e.to_string())?;
    let resp = client
        .get(url)
        .bearer_auth(key)
        .send()
        .await
        .map_err(|e| e.to_string())?;
    if !resp.status().is_success() {
        return Err(format!("{} が返りました", resp.status()));
    }
    let bytes = resp.bytes().await.map_err(|e| e.to_string())?;
    let v: Value = serde_json::from_slice(&bytes).map_err(|e| e.to_string())?;
    Ok(parse_balance(&v))
}

/// `{"balance_infos":[{"currency":"USD","total_balance":"4.20"}]}` からドルの残高
pub fn parse_balance(v: &Value) -> Option<f64> {
    v.get("balance_infos")?
        .as_array()?
        .iter()
        .find(|b| b.get("currency").and_then(Value::as_str) == Some("USD"))
        .and_then(|b| {
            let t = b.get("total_balance")?;
            t.as_str()
                .and_then(|s| s.parse().ok())
                .or_else(|| t.as_f64())
        })
}

#[cfg(test)]
mod tests;
