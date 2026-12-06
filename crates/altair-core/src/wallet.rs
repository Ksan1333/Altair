//! Claude 財布（T4。2026-12-06。計画の文書「Altair 次の計画」）。帳簿の上の数字だけで、Altair はお金を払わない
//! （実際のクレジットは持ち主が Anthropic のコンソールで買う）。判断はすべてここの決まりで行い、モデルには決めさせない。
//!
//! - 月初に `monthlyYen`（既定 1,000 円）を足す。余りは繰り越し、財布は `capYen`（既定 3,000 円）まで
//! - ペース：「今月使った割合 ÷ 月の経過割合」が 1.2 を超えたら、計画には Claude を使わない（格上げは承認のときに知らせる）
//! - 1 回の上限：1 つの作業の計画に 50 円、格上げに 350 円。超えたら中継が Claude への頼みを断る（作業は止まって聞く）
//! - 残りが 300 円を切ったら計画には使わず、格上げ用に残す
//! - 配分：計画 70%・格上げ 30%。今月の計画の分を使い切ったら、計画には使わない
//! - 月が替わったら前の月の「1 円あたりの効き目」を計算し、変えたほうがよければ朝に聞く。最初の 3 か月は固定、
//!   どちらかが 10 件未満なら変えない、1 回に変えるのは前の割合の ±20% まで

use crate::clock;
use crate::db::WalletSample;
use crate::server::AppState;
use serde::Serialize;

pub const PACE_LIMIT: f64 = 1.2;
pub const PLAN_CALL_YEN: f64 = 50.0;
pub const UPGRADE_CALL_YEN: f64 = 350.0;
pub const PLAN_FLOOR_YEN: f64 = 300.0;
/// 配分を変えない最初の月数
pub const FIXED_MONTHS: i64 = 3;
/// 配分を変えるのに要る、使い道ごとの件数
pub const MIN_SAMPLES: usize = 10;
/// 1 回に変える幅（前の割合に対して）
pub const MAX_STEP: f64 = 0.2;
/// 「小さい作業」の変えた行数（これ未満）
pub const SMALL_LINES: i64 = 50;

/// 使い道（中継が Claude の呼び出しの note に書く）
pub const PLAN: &str = "plan";
pub const UPGRADE: &str = "upgrade";
pub const OTHER: &str = "other";

/// 配分の承認の知らせの選択肢
pub const CHOICES: [&str; 2] = ["変える", "今月はそのまま"];

pub fn month_key((y, m): (i64, u32)) -> String {
    format!("{y:04}-{m:02}")
}

fn next_month((y, m): (i64, u32)) -> (i64, u32) {
    if m == 12 { (y + 1, 1) } else { (y, m + 1) }
}

/// start から now までの月（両端を含む）。start が後なら now の月だけ
pub fn months_from(start: (i64, u32), now: (i64, u32)) -> Vec<(i64, u32)> {
    if start > now {
        return vec![now];
    }
    let mut out = vec![start];
    let mut cur = start;
    while cur < now {
        cur = next_month(cur);
        out.push(cur);
    }
    out
}

/// 月ごとの（始めの残り、終わりの残り）。月初に monthly を足し、cap で切る（使いすぎて負なら、負のまま足す）
pub fn ledger(monthly: f64, cap: f64, spent: &[f64]) -> Vec<(f64, f64)> {
    let mut prev = 0.0_f64;
    spent
        .iter()
        .map(|s| {
            let start = (prev + monthly).min(cap);
            prev = start - s;
            (start, prev)
        })
        .collect()
}

/// ペース：使った割合 ÷ 月の経過割合。経過は 1 日分より短く見ない（月初の 1 回で止まらないように）
pub fn pace(spent: f64, start_balance: f64, elapsed: f64, days_in_month: f64) -> f64 {
    if spent <= 0.0 {
        return 0.0;
    }
    if start_balance <= 0.0 {
        return f64::INFINITY;
    }
    let floor = if days_in_month > 0.0 {
        1.0 / days_in_month
    } else {
        0.0
    };
    (spent / start_balance) / elapsed.max(floor).max(f64::MIN_POSITIVE)
}

/// 財布の今
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Status {
    pub enabled: bool,
    pub month: String,
    /// 今月の始めの残り（繰り越し＋足した額）
    pub start_yen: f64,
    pub spent_yen: f64,
    pub balance_yen: f64,
    pub pace: f64,
    pub plan_share: u8,
    pub plan_spent_yen: f64,
    pub upgrade_spent_yen: f64,
    pub plan_budget_yen: f64,
    pub upgrade_budget_yen: f64,
    /// 財布を始めてからの月の数（始めた月は 0）
    pub months_used: i64,
    /// 配分を変えない期間か
    pub fixed: bool,
    pub proposal: Option<crate::settings::WalletProposal>,
}

fn start_of(s: &crate::settings::ClaudeWallet, now: (i64, u32)) -> (i64, u32) {
    s.start_month
        .as_deref()
        .and_then(clock::parse_month)
        .unwrap_or(now)
}

/// 今の財布（帳簿の usage から毎回計算する）
pub fn status(app: &AppState, now_ms: i64) -> crate::Result<Status> {
    let s = app.settings();
    let w = &s.claude_wallet;
    let rate = s.yen_per_usd;
    let now = clock::month_jst(now_ms);
    let months = months_from(start_of(w, now), now);
    let mut spent = Vec::with_capacity(months.len());
    for m in &months {
        let (from, to) = clock::month_range_jst(m.0, m.1);
        spent.push(app.store.claude_usd(from, to, None, None)? * rate);
    }
    let led = ledger(w.monthly_yen as f64, w.cap_yen as f64, &spent);
    let (start_yen, balance_yen) = led.last().copied().unwrap_or((0.0, 0.0));
    let spent_yen = spent.last().copied().unwrap_or(0.0);
    let (from, to) = clock::month_range_jst(now.0, now.1);
    let elapsed = (now_ms - from) as f64 / (to - from) as f64;
    let days = (to - from) as f64 / clock::DAY_MS as f64;
    let plan_spent_yen = app.store.claude_usd(from, to, Some(PLAN), None)? * rate;
    let upgrade_spent_yen = app.store.claude_usd(from, to, Some(UPGRADE), None)? * rate;
    let share = f64::from(w.plan_share.min(100)) / 100.0;
    let months_used = months.len() as i64 - 1;
    Ok(Status {
        enabled: w.enabled,
        month: month_key(now),
        start_yen,
        spent_yen,
        balance_yen,
        pace: pace(spent_yen, start_yen, elapsed, days),
        plan_share: w.plan_share,
        plan_spent_yen,
        upgrade_spent_yen,
        plan_budget_yen: start_yen.max(0.0) * share,
        upgrade_budget_yen: start_yen.max(0.0) * (1.0 - share),
        months_used,
        fixed: months_used < FIXED_MONTHS,
        proposal: w.proposal.clone(),
    })
}

/// 財布を始めた月を残す（初めて Claude を使うとき）
pub fn mark_started(app: &AppState, now_ms: i64) {
    if app.settings().claude_wallet.start_month.is_none() {
        let m = month_key(clock::month_jst(now_ms));
        let _ = app.update_settings(|s| {
            if s.claude_wallet.start_month.is_none() {
                s.claude_wallet.start_month = Some(m.clone());
            }
        });
    }
}

/// 計画に Claude を使ってよいか。だめならわけ（出来事に残す）
pub fn plan_gate(st: &Status) -> Result<(), &'static str> {
    if !st.enabled {
        return Err("wallet_off");
    }
    if st.balance_yen < PLAN_FLOOR_YEN {
        return Err("wallet_floor");
    }
    if st.plan_spent_yen >= st.plan_budget_yen {
        return Err("wallet_share");
    }
    if st.pace > PACE_LIMIT {
        return Err("wallet_pace");
    }
    Ok(())
}

/// 1 回の上限（円）
pub fn call_cap(use_: &str) -> Option<f64> {
    match use_ {
        PLAN => Some(PLAN_CALL_YEN),
        UPGRADE => Some(UPGRADE_CALL_YEN),
        _ => None,
    }
}

/// 中継が Claude に送る前の確かめ：財布が空でなく、その作業のその使い道で 1 回の上限に達していないこと
pub fn call_gate(st: &Status, use_: &str, task_spent_yen: f64) -> Result<(), &'static str> {
    if !st.enabled {
        return Err("wallet_off");
    }
    if st.balance_yen <= 0.0 {
        return Err("wallet_empty");
    }
    if call_cap(use_).is_some_and(|cap| task_spent_yen >= cap) {
        return Err("wallet_call");
    }
    Ok(())
}

/// わけを持ち主向けの文に
pub fn reason_text(r: &str) -> &'static str {
    match r {
        "wallet_off" => "Claude 財布を止めています",
        "wallet_floor" => "財布の残りが 300 円を切ったので、計画には使わず格上げ用に残します",
        "wallet_share" => "今月の計画の分（配分）を使い切りました",
        "wallet_pace" => "今月の使うペースが速い（1.2 倍を超えた）ので、計画には使いません",
        "wallet_empty" => "Claude 財布が空です（翌月に 1,000 円足されます）",
        "wallet_call" => "1 回の上限（計画 50 円・格上げ 350 円）に達しました",
        _ => "Claude 財布の決まりで止めました",
    }
}

/// 1 つの使い道・大きさの効き目
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Effect {
    /// plan・upgrade
    #[serde(rename = "use")]
    pub use_: &'static str,
    /// small・large・all
    pub size: &'static str,
    pub with_n: usize,
    pub without_n: usize,
    pub with_rate: Option<f64>,
    pub without_rate: Option<f64>,
    /// Claude を使った作業 1 件の Claude 代（円）
    pub yen_per_task: Option<f64>,
    /// （使った率 − 使わなかった率）÷ 1 件の Claude 代。1 円あたりの通る率の上がり
    pub per_yen: Option<f64>,
}

fn rate_of(xs: &[&WalletSample], ok: impl Fn(&WalletSample) -> bool) -> Option<f64> {
    (!xs.is_empty()).then(|| xs.iter().filter(|s| ok(s)).count() as f64 / xs.len() as f64)
}

/// 効き目を計算する。
/// - 計画：計画に Claude を使った作業と使わなかった作業の、1 回目の確認に通った率の差
/// - 格上げ：格上げを勧めた作業のうち、Claude で格上げした作業とそうでない作業の、後で確認に通った率の差
///   （格上げは 3 回落ちたあとなので、1 回目の率では比べられない）
pub fn effects(samples: &[WalletSample], yen_per_usd: f64) -> Vec<Effect> {
    let mut out = Vec::new();
    for use_ in [PLAN, UPGRADE] {
        for size in ["small", "large", "all"] {
            let in_size = |s: &&WalletSample| match size {
                "small" => s.lines < SMALL_LINES,
                "large" => s.lines >= SMALL_LINES,
                _ => true,
            };
            let pool: Vec<&WalletSample> = samples
                .iter()
                .filter(in_size)
                .filter(|s| use_ == PLAN || s.escalated)
                .collect();
            let used = |s: &WalletSample| {
                if use_ == PLAN {
                    s.plan_claude
                } else {
                    s.upgrade_claude
                }
            };
            let ok = |s: &WalletSample| {
                if use_ == PLAN {
                    s.first_pass
                } else {
                    s.passed_later
                }
            };
            let with: Vec<&WalletSample> = pool.iter().copied().filter(|s| used(s)).collect();
            let without: Vec<&WalletSample> = pool.iter().copied().filter(|s| !used(s)).collect();
            let with_rate = rate_of(&with, ok);
            let without_rate = rate_of(&without, ok);
            let yen_per_task = (!with.is_empty()).then(|| {
                with.iter().map(|s| s.claude_usd).sum::<f64>() * yen_per_usd / with.len() as f64
            });
            let per_yen = match (with_rate, without_rate, yen_per_task) {
                (Some(a), Some(b), Some(y)) if y > 0.0 => Some((a - b) / y),
                _ => None,
            };
            out.push(Effect {
                use_,
                size,
                with_n: with.len(),
                without_n: without.len(),
                with_rate,
                without_rate,
                yen_per_task,
                per_yen,
            });
        }
    }
    out
}

/// 配分の変更の案。最初の 3 か月・件数の足りないとき・差がないときは変えない。1 回に ±20% まで、10〜90% の間
pub fn propose(current: u8, effects: &[Effect], months_used: i64) -> Option<u8> {
    if months_used < FIXED_MONTHS {
        return None;
    }
    let all = |u: &str| effects.iter().find(|e| e.use_ == u && e.size == "all");
    let (plan, upgrade) = (all(PLAN)?, all(UPGRADE)?);
    if plan.with_n < MIN_SAMPLES || upgrade.with_n < MIN_SAMPLES {
        return None;
    }
    let (p, u) = (plan.per_yen?, upgrade.per_yen?);
    let cur = f64::from(current);
    let next = if p > u {
        cur * (1.0 + MAX_STEP)
    } else if p < u {
        cur * (1.0 - MAX_STEP)
    } else {
        return None;
    };
    let next = next.round().clamp(10.0, 90.0) as u8;
    (next != current).then_some(next)
}

/// 月が替わったら（朝のまとめのとき）前の月の効き目から案を作る。作ったら Some(案の割合)
pub fn monthly(app: &AppState, now_ms: i64) -> Option<u8> {
    let st = status(app, now_ms).ok()?;
    if !st.enabled || st.fixed {
        return None;
    }
    if st.proposal.as_ref().is_some_and(|p| p.month == st.month) {
        return None;
    }
    let (y, m) = clock::month_jst(now_ms);
    let prev = if m == 1 { (y - 1, 12) } else { (y, m - 1) };
    let (from, to) = clock::month_range_jst(prev.0, prev.1);
    let samples = app.store.wallet_samples(from, to).ok()?;
    let next = propose(
        st.plan_share,
        &effects(&samples, app.settings().yen_per_usd),
        st.months_used,
    )?;
    let month = st.month.clone();
    app.update_settings(|s| {
        s.claude_wallet.proposal = Some(crate::settings::WalletProposal {
            month: month.clone(),
            plan_share: next,
            decided: false,
        });
    })
    .ok()?;
    Some(next)
}

/// 朝の知らせへの答え：承認したら割合を変える。どちらでも案は「答えた」にする
pub fn decide(app: &AppState, approve: bool) -> crate::Result<Option<u8>> {
    let mut applied = None;
    app.update_settings(|s| {
        if let Some(p) = s.claude_wallet.proposal.as_mut()
            && !p.decided
        {
            p.decided = true;
            if approve {
                s.claude_wallet.plan_share = p.plan_share;
                applied = Some(p.plan_share);
            }
        }
    })?;
    Ok(applied)
}

#[cfg(test)]
mod tests;
