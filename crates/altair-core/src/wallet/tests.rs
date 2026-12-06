//! Claude 財布の決まりのテスト。日付は clock::jst で決めて渡す（今の時刻に頼らない）

use super::*;
use crate::clock::jst;
use crate::db::{Store, UsageRecord};
use crate::settings::Settings;

fn app() -> crate::server::Shared {
    AppState::new(
        Store::open_in_memory().unwrap(),
        Settings::default(),
        None,
        None,
    )
}

/// Claude に使った 1 回を帳簿に書く（円で渡す。レートは既定の 159 円）
fn spend(app: &AppState, at_ms: i64, yen: f64, use_: &str, task: Option<&str>) {
    let rate = app.settings().yen_per_usd;
    app.store
        .record_usage(&UsageRecord {
            at_ms,
            provider: "anthropic".into(),
            model: "claude-sonnet-5-5".into(),
            task_id: task.map(str::to_string),
            usd: yen / rate,
            status: "ok",
            note: Some(use_.into()),
            ..Default::default()
        })
        .unwrap();
}

fn start(app: &AppState, month: &str) {
    app.update_settings(|s| s.claude_wallet.start_month = Some(month.into()))
        .unwrap();
}

#[test]
fn 月初に足し_余りを繰り越し_上限で切る() {
    // 1 か月目 1,000 円で 200 使う → 800。2 か月目 1,800。3 か月目は使わず 2,800。4 か月目は 3,000 で切る
    let l = ledger(1000.0, 3000.0, &[200.0, 0.0, 0.0, 0.0]);
    assert_eq!(
        l,
        vec![
            (1000.0, 800.0),
            (1800.0, 1800.0),
            (2800.0, 2800.0),
            (3000.0, 3000.0)
        ]
    );
    // 使いすぎた月の負は、翌月の 1,000 円で埋める
    assert_eq!(ledger(1000.0, 3000.0, &[1200.0, 0.0])[1], (800.0, 800.0));
    // 帳簿から：12 月に 300 円、1 月に 100 円 → 1 月の始めは 1,700、残り 1,600（年をまたぐ）
    let a = app();
    start(&a, "2026-12");
    spend(&a, jst(2026, 12, 10, 12, 0), 300.0, PLAN, None);
    spend(&a, jst(2027, 1, 5, 12, 0), 100.0, UPGRADE, None);
    let st = status(&a, jst(2027, 1, 20, 12, 0)).unwrap();
    assert_eq!(st.month, "2027-01");
    assert!((st.start_yen - 1700.0).abs() < 1e-6, "{}", st.start_yen);
    assert!((st.balance_yen - 1600.0).abs() < 1e-6, "{}", st.balance_yen);
    assert!((st.upgrade_spent_yen - 100.0).abs() < 1e-6 && st.plan_spent_yen.abs() < 1e-9);
    assert_eq!(st.months_used, 1);
    assert!(st.fixed);
    // 配分は計画 70%・格上げ 30%
    assert!(
        (st.plan_budget_yen - 1190.0).abs() < 1e-6 && (st.upgrade_budget_yen - 510.0).abs() < 1e-6
    );
}

#[test]
fn ペースは使った割合を月の経過割合で割る() {
    // 1,000 円のうち 600 円を、月の半分で使った → 1.2 倍（ちょうどは超えていない）
    assert!((pace(600.0, 1000.0, 0.5, 30.0) - 1.2).abs() < 1e-9);
    assert!(pace(0.0, 1000.0, 0.0, 30.0) == 0.0);
    // 月初（経過 0）は 1 日分と見る：1 日目に 40 円なら 4% ÷ 1/30 = 1.2
    assert!((pace(40.0, 1000.0, 0.0, 30.0) - 1.2).abs() < 1e-9);
    // 帳簿から：12 月 4 日 0 時（経過 3/31）に 200 円 → 20% ÷ 9.7% ≒ 2.07 で、計画には使わない
    let a = app();
    start(&a, "2026-12");
    spend(&a, jst(2026, 12, 2, 12, 0), 200.0, PLAN, None);
    let st = status(&a, jst(2026, 12, 4, 0, 0)).unwrap();
    assert!(st.pace > PACE_LIMIT, "{}", st.pace);
    assert_eq!(plan_gate(&st), Err("wallet_pace"));
    // 月の終わりなら同じ額でもペースは速くない
    let st = status(&a, jst(2026, 12, 31, 12, 0)).unwrap();
    assert!(st.pace < PACE_LIMIT, "{}", st.pace);
    assert_eq!(plan_gate(&st), Ok(()));
}

#[test]
fn 残りが_300_円を切ったら計画に使わず_配分を使い切っても使わない() {
    let a = app();
    start(&a, "2026-12");
    let late = jst(2026, 12, 30, 12, 0);
    // 計画に 650 円（配分 700 円の内）・格上げに 100 円 → 残り 250 円で「300 円を切った」
    spend(&a, jst(2026, 12, 20, 12, 0), 650.0, PLAN, None);
    spend(&a, jst(2026, 12, 21, 12, 0), 100.0, UPGRADE, None);
    let st = status(&a, late).unwrap();
    assert_eq!(plan_gate(&st), Err("wallet_floor"));
    // 格上げ（中継の確かめ）は残りがある限り通る
    assert_eq!(call_gate(&st, UPGRADE, 0.0), Ok(()));
    // 別の財布：計画の配分（70% = 700 円）を使い切った
    let b = app();
    start(&b, "2026-12");
    spend(&b, jst(2026, 12, 20, 12, 0), 700.0, PLAN, None);
    assert_eq!(plan_gate(&status(&b, late).unwrap()), Err("wallet_share"));
    // 止めた財布はどちらも使わない
    b.update_settings(|s| s.claude_wallet.enabled = false)
        .unwrap();
    let st = status(&b, late).unwrap();
    assert_eq!(plan_gate(&st), Err("wallet_off"));
    assert_eq!(call_gate(&st, UPGRADE, 0.0), Err("wallet_off"));
}

#[test]
fn 一回の上限は計画_50_円と格上げ_350_円_空なら断る() {
    let a = app();
    start(&a, "2026-12");
    let st = status(&a, jst(2026, 12, 15, 12, 0)).unwrap();
    assert_eq!(call_gate(&st, PLAN, 49.9), Ok(()));
    assert_eq!(call_gate(&st, PLAN, 50.0), Err("wallet_call"));
    assert_eq!(call_gate(&st, UPGRADE, 349.0), Ok(()));
    assert_eq!(call_gate(&st, UPGRADE, 350.0), Err("wallet_call"));
    // 作業に結びつかない Claude の頼み（会話で選んだなど）は 1 回の上限なし。財布が空なら断る
    assert_eq!(call_gate(&st, OTHER, 10_000.0), Ok(()));
    spend(&a, jst(2026, 12, 15, 13, 0), 1000.0, OTHER, None);
    let st = status(&a, jst(2026, 12, 15, 14, 0)).unwrap();
    assert_eq!(call_gate(&st, UPGRADE, 0.0), Err("wallet_empty"));
}

fn sample(plan: bool, first_pass: bool, usd: f64, lines: i64) -> WalletSample {
    WalletSample {
        task_id: String::new(),
        first_pass,
        plan_claude: plan,
        claude_usd: usd,
        lines,
        ..Default::default()
    }
}

#[test]
fn 効き目は通った率の差を_1_件の_claude_代で割る() {
    let rate = 159.0;
    // 計画に Claude（1 件 0.2 ドル＝31.8 円）を使った 4 件のうち 3 件、使わなかった 4 件のうち 1 件が 1 回目に通った
    let mut xs = vec![
        sample(true, true, 0.2, 10),
        sample(true, true, 0.2, 10),
        sample(true, true, 0.2, 80),
        sample(true, false, 0.2, 80),
        sample(false, true, 0.0, 10),
        sample(false, false, 0.0, 10),
        sample(false, false, 0.0, 80),
        sample(false, false, 0.0, 80),
    ];
    // 格上げ：勧めた作業のうち、Claude で格上げした 1 件は後で通り、しなかった 1 件は通らなかった
    xs.push(WalletSample {
        escalated: true,
        upgrade_claude: true,
        passed_later: true,
        claude_usd: 1.0,
        ..Default::default()
    });
    xs.push(WalletSample {
        escalated: true,
        ..Default::default()
    });
    let e = effects(&xs, rate);
    let get = |u: &str, s: &str| {
        e.iter()
            .find(|x| x.use_ == u && x.size == s)
            .unwrap()
            .clone()
    };
    let all = get(PLAN, "all");
    // 格上げの 2 件は計画を使っていないので「使わない」に入る（4 件＋2 件）
    assert_eq!((all.with_n, all.without_n), (4, 6));
    assert_eq!(all.with_rate, Some(0.75));
    assert!((all.yen_per_task.unwrap() - 31.8).abs() < 1e-9);
    let want = (0.75 - 1.0 / 6.0) / 31.8;
    assert!((all.per_yen.unwrap() - want).abs() < 1e-12);
    // 大きさで分ける：小さい作業は使った 2/2・使わない 1/4（格上げの 2 件は 0 行で小さいほう）
    let small = get(PLAN, "small");
    assert_eq!(
        (small.with_n, small.without_n, small.with_rate),
        (2, 4, Some(1.0))
    );
    let large = get(PLAN, "large");
    assert_eq!(
        (large.with_n, large.with_rate, large.without_rate),
        (2, Some(0.5), Some(0.0))
    );
    // 格上げは「後で通った」で比べる（1 回目の率では比べない）
    let up = get(UPGRADE, "all");
    assert_eq!(
        (up.with_n, up.without_n, up.with_rate, up.without_rate),
        (1, 1, Some(1.0), Some(0.0))
    );
    assert!((up.per_yen.unwrap() - 1.0 / 159.0).abs() < 1e-12);
}

fn eff(use_: &'static str, n: usize, per_yen: f64) -> Effect {
    Effect {
        use_,
        size: "all",
        with_n: n,
        without_n: n,
        with_rate: None,
        without_rate: None,
        yen_per_task: None,
        per_yen: Some(per_yen),
    }
}

#[test]
fn 配分は最初の_3_か月と件数が足りないときは変えず_変えるときは_20_パーセントまで() {
    let good_plan = [eff(PLAN, 10, 0.02), eff(UPGRADE, 10, 0.001)];
    // 最初の 3 か月（0・1・2 か月目）は固定
    assert_eq!(propose(70, &good_plan, 2), None);
    // 4 か月目から：計画のほうが効くので 70 → 84（+20%）
    assert_eq!(propose(70, &good_plan, 3), Some(84));
    // 格上げのほうが効くなら 70 → 56（-20%）
    assert_eq!(
        propose(70, &[eff(PLAN, 12, 0.001), eff(UPGRADE, 12, 0.02)], 5),
        Some(56)
    );
    // どちらかが 10 件未満なら変えない
    assert_eq!(
        propose(70, &[eff(PLAN, 10, 0.02), eff(UPGRADE, 9, 0.001)], 5),
        None
    );
    // 同じなら変えない。上下は 10〜90%
    assert_eq!(
        propose(70, &[eff(PLAN, 10, 0.01), eff(UPGRADE, 10, 0.01)], 5),
        None
    );
    assert_eq!(propose(84, &good_plan, 5), Some(90));
}

#[test]
fn 案は承認したときだけ反映する() {
    let a = app();
    a.update_settings(|s| {
        s.claude_wallet.proposal = Some(crate::settings::WalletProposal {
            month: "2027-04".into(),
            plan_share: 84,
            decided: false,
        })
    })
    .unwrap();
    // そのまま：割合は変えず、案は答えた
    assert_eq!(decide(&a, false).unwrap(), None);
    let w = a.settings().claude_wallet;
    assert_eq!((w.plan_share, w.proposal.unwrap().decided), (70, true));
    // 答えた案に、もう一度「変える」と答えても変えない
    assert_eq!(decide(&a, true).unwrap(), None);
    assert_eq!(a.settings().claude_wallet.plan_share, 70);
    // 新しい案を承認したら変える
    a.update_settings(|s| {
        s.claude_wallet.proposal = Some(crate::settings::WalletProposal {
            month: "2027-05".into(),
            plan_share: 56,
            decided: false,
        })
    })
    .unwrap();
    assert_eq!(decide(&a, true).unwrap(), Some(56));
    assert_eq!(a.settings().claude_wallet.plan_share, 56);
    // 知らせの答え：配分の知らせは「変える／今月はそのまま」
    assert_eq!(
        crate::notify::answer_effect("wallet", "wallet:2027-05", "", "", "変える", 0, 7),
        Some(crate::notify::Answer::Wallet { approve: true })
    );
    assert_eq!(crate::notify::choices_of("wallet"), &CHOICES);
}

#[test]
fn 帳簿から効き目の材料を読む() {
    let a = app();
    let rate = a.settings().yen_per_usd;
    crate::db::add_task(&a.store, "t1", "[作業 1]", None, None);
    crate::db::add_task(&a.store, "t2", "[作業 2]", None, None);
    let ev = |t: &str, k: &str, v: serde_json::Value| a.store.add_task_event(t, k, &v).unwrap();
    // t1：計画に Claude、1 回目に通る、120 行。t2：1 回目に落ち、格上げを勧めて Claude で格上げ、後で通る
    ev(
        "t1",
        "plan.model",
        serde_json::json!({ "model": "anthropic/claude-sonnet-5-5" }),
    );
    ev("t1", "check", serde_json::json!({ "passed": true }));
    ev(
        "t1",
        "stat",
        serde_json::json!({ "added": 100, "removed": 20 }),
    );
    ev("t2", "check", serde_json::json!({ "passed": false }));
    ev("t2", "model.escalation_requested", serde_json::json!({}));
    ev(
        "t2",
        "model.escalation_approved",
        serde_json::json!({ "to": "anthropic/claude-sonnet-5-5" }),
    );
    ev("t2", "check", serde_json::json!({ "passed": true }));
    spend(&a, crate::now_ms(), 0.3 * rate, PLAN, Some("t1"));
    let xs = a.store.wallet_samples(0, i64::MAX).unwrap();
    assert_eq!(xs.len(), 2);
    let t1 = xs.iter().find(|s| s.task_id == "t1").unwrap();
    assert!(t1.plan_claude && t1.first_pass && !t1.escalated);
    assert_eq!(t1.lines, 120);
    assert!((t1.claude_usd - 0.3).abs() < 1e-9);
    let t2 = xs.iter().find(|s| s.task_id == "t2").unwrap();
    assert!(!t2.first_pass && t2.escalated && t2.upgrade_claude && t2.passed_later);
    // 期間の外（最初の確認がそれより前）は入れない
    assert!(
        a.store
            .wallet_samples(i64::MAX - 1, i64::MAX)
            .unwrap()
            .is_empty()
    );
}
