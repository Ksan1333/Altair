//! 知らせの試験

use super::*;
use crate::db::{Store, Task};
use crate::settings::Settings;
use axum::Router;
use axum::body::Bytes;
use axum::http::{HeaderMap, StatusCode};
use axum::routing::{get, post};
use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use web_push_native::p256;

/// 日本時間の 2026-12-01 の h 時
fn at(h: i64) -> i64 {
    crate::clock::days_from_civil(2026, 12, 1) * DAY_MS - JST_MS + h * HOUR_MS
}

fn app() -> Shared {
    AppState::new(
        Store::open_in_memory().unwrap(),
        Settings::default(),
        None,
        None,
    )
}

fn task(st: &Shared, title: &str) -> Task {
    st.store
        .insert_task(&Task {
            title: title.into(),
            assignee: "altair".into(),
            status: "running".into(),
            ..Default::default()
        })
        .unwrap()
}

#[test]
fn 一行にして夜を見分け残高を読む() {
    assert_eq!(one_line("\n  一行目 \n二行目"), "一行目");
    assert_eq!(one_line(&"あ".repeat(90)).chars().count(), 81);
    assert!(
        is_night(23, 23, 7) && is_night(3, 23, 7) && !is_night(7, 23, 7) && !is_night(12, 23, 7)
    );
    assert!(is_night(13, 12, 14) && !is_night(14, 12, 14) && !is_night(5, 5, 5));
    assert_eq!(hour_jst(at(8)), 8);
    let v = serde_json::json!({ "is_available": true, "balance_infos": [{ "currency": "CNY", "total_balance": "30.00" }, { "currency": "USD", "total_balance": "4.20" }] });
    assert_eq!(parse_balance(&v), Some(4.2));
    assert_eq!(
        parse_balance(&serde_json::json!({ "balance_infos": [] })),
        None
    );
}

#[test]
fn 作業の記録を知らせに変える() {
    let body = serde_json::json!({ "why": "time" });
    let n = from_event(7, "t1", "[題名]", "", "stuck", &body).unwrap();
    assert_eq!(
        (
            n.kind,
            n.urgent,
            n.title.as_str(),
            n.body.as_str(),
            n.link.as_str()
        ),
        (
            "result",
            true,
            "止めて聞いています：[題名]",
            "時間の上限に達しました",
            "#/work/t1"
        )
    );
    assert!(
        from_event(8, "t1", "t", "", "plan.ready", &Value::Null)
            .unwrap()
            .urgent
    );
    let m = from_event(
        9,
        "t1",
        "t",
        "",
        "merged",
        &serde_json::json!({ "commit": "abcdef0123" }),
    )
    .unwrap();
    assert!(!m.urgent && m.body.contains("abcdef0"));
    let f = from_event(
        10,
        "t1",
        "t",
        "長い失敗の文\n二行目",
        "failed",
        &Value::Null,
    )
    .unwrap();
    assert_eq!(f.body, "長い失敗の文");
    assert!(from_event(11, "t1", "t", "", "check", &Value::Null).is_none());
}

#[tokio::test]
async fn うるさくしない決まり() {
    let st = app();
    let plain = |k: &str| Notice::new("result", "終わりました", "x", k);
    // 昼は出す。同じキーは 24 時間出さない
    assert!(send(&st, plain("a"), at(12)).await.is_some());
    assert!(send(&st, plain("a"), at(13)).await.is_none());
    assert!(send(&st, plain("a"), at(12) + DAY_MS).await.is_some());
    // 止めた種類は出さない
    st.update_settings(|s| s.notify.muted = vec!["budget".into()])
        .unwrap();
    assert!(
        send(&st, Notice::new("budget", "b", "x", "b1"), at(12))
            .await
            .is_none()
    );
    // 夜は取っておく（急ぎは出す）
    send(&st, plain("n1"), at(23)).await.unwrap();
    send(&st, plain("u1").urgent(), at(2)).await.unwrap();
    let items = st.store.notices(10).unwrap();
    assert_eq!(items[0].state, "sent");
    assert_eq!(items[1].state, "night");
    // 朝（既定 8 時）に 1 つにまとめる。7 時はまだ出さない。1 日 1 回
    ahead::tick(&st, at(7) + DAY_MS).await;
    assert_eq!(st.store.night_notices().unwrap(), 1);
    ahead::tick(&st, at(8) + DAY_MS).await;
    let items = st.store.notices(10).unwrap();
    assert_eq!(
        (
            items[0].kind.as_str(),
            items[0].title.as_str(),
            items[0].body.as_str()
        ),
        (
            "summary",
            "朝のまとめ",
            "夜の知らせ 1 件・昨日 0 円（今月 0 円）"
        )
    );
    assert_eq!(st.store.night_notices().unwrap(), 0);
    ahead::tick(&st, at(9) + DAY_MS).await;
    assert_eq!(
        st.store
            .notices(10)
            .unwrap()
            .iter()
            .filter(|n| n.kind == "summary")
            .count(),
        1
    );
    // 1 日の数を超えたら履歴だけ（急ぎは数えない）
    st.update_settings(|s| s.notify.daily_max = 2).unwrap();
    let day = at(12) + 2 * DAY_MS;
    for i in 0..3 {
        send(&st, plain(&format!("c{i}")), day).await.unwrap();
    }
    send(&st, plain("c-u").urgent(), day).await.unwrap();
    let states: Vec<String> = st
        .store
        .notices(4)
        .unwrap()
        .into_iter()
        .map(|n| n.state)
        .collect();
    assert_eq!(states, ["sent", "over", "sent", "sent"]);
}

#[tokio::test]
async fn 見張りは起動前の記録を知らせず_そのあとの記録をpcに出す() {
    let st = app();
    let got = std::sync::Arc::new(Mutex::new(Vec::<String>::new()));
    let g = got.clone();
    st.on_toast(move |n| g.lock().unwrap().push(n.title.clone()));
    // 朝のまとめはここでは見ない
    st.update_settings(|s| s.notify.muted = vec!["summary".into()])
        .unwrap();
    let t = task(&st, "[題名]");
    st.store
        .add_task_event(&t.id, "plan.ready", &Value::Null)
        .unwrap();
    scan(&st, at(12)).await;
    assert!(got.lock().unwrap().is_empty(), "起動前の記録");
    st.store
        .add_task_event(&t.id, "merge.review", &Value::Null)
        .unwrap();
    st.store
        .add_task_event(&t.id, "check", &Value::Null)
        .unwrap();
    scan(&st, at(12)).await;
    assert_eq!(*got.lock().unwrap(), ["取り込みの承認待ち：[題名]"]);
    scan(&st, at(12)).await;
    assert_eq!(got.lock().unwrap().len(), 1, "同じ記録は 2 度知らせない");
}

#[tokio::test]
async fn 知らせを出したら元の会話にも残す() {
    let st = app();
    st.update_settings(|s| s.notify.muted = vec!["summary".into()])
        .unwrap();
    let conv = st.store.add_conversation("会話", "pc").unwrap();
    let t = st
        .store
        .insert_task(&Task {
            title: "[題名]".into(),
            assignee: "altair".into(),
            status: "running".into(),
            conversation_id: Some(conv.id.clone()),
            ..Default::default()
        })
        .unwrap();
    // 起動前からある記録は知らせない（基準を作る）
    scan(&st, at(12)).await;
    st.store
        .add_task_event(
            &t.id,
            "merged",
            &serde_json::json!({ "commit": "abcdef0123" }),
        )
        .unwrap();
    scan(&st, at(12)).await;
    let got = st.store.messages(&conv.id).unwrap();
    assert_eq!(got.len(), 1, "{got:?}");
    assert_eq!(
        (got[0].role.as_str(), got[0].status.as_str()),
        ("assistant", "notice")
    );
    assert!(
        got[0].text.starts_with("終わりました：[題名]："),
        "{}",
        got[0].text
    );
    // 同じ記録で二度は残さない
    scan(&st, at(12)).await;
    assert_eq!(st.store.messages(&conv.id).unwrap().len(), 1);
}

#[tokio::test]
async fn 月の予算の80パーセントは月に1回() {
    let st = app();
    st.update_settings(|s| {
        s.budget.monthly_yen = 1000;
        s.yen_per_usd = 100.0;
    })
    .unwrap();
    let r = crate::db::UsageRecord {
        at_ms: at(10),
        provider: "deepseek".into(),
        model: "deepseek-chat".into(),
        usd: 8.5,
        status: "ok",
        ..Default::default()
    };
    st.store.record_usage(&r).unwrap();
    budget(&st, at(12)).await;
    budget(&st, at(12) + 2 * DAY_MS).await;
    let items = st.store.notices(10).unwrap();
    assert_eq!(items.len(), 1);
    assert_eq!(
        (
            items[0].title.as_str(),
            items[0].body.as_str(),
            items[0].urgent
        ),
        (
            "月の予算の 80% を超えました",
            "今月 850 円 / 1000 円",
            false
        )
    );
}

/// 配達サービスのまね。受けた中身を覚え、2 回目からは 410（宛先が消えた）を返す
async fn fake_push() -> (String, std::sync::Arc<Mutex<Vec<(HeaderMap, Bytes)>>>) {
    let got = std::sync::Arc::new(Mutex::new(Vec::new()));
    let g = got.clone();
    let app = Router::new().route(
        "/push/1",
        post(move |h: HeaderMap, b: Bytes| {
            let g = g.clone();
            async move {
                let mut v = g.lock().unwrap();
                v.push((h, b));
                if v.len() == 1 {
                    StatusCode::CREATED
                } else {
                    StatusCode::GONE
                }
            }
        }),
    );
    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}/push/1", l.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(l, app).await.unwrap() });
    (url, got)
}

#[tokio::test]
async fn web_pushは暗号にしてvapidを付け_消えた宛先は消す() {
    let st = app();
    let (url, got) = fake_push().await;
    let ua = p256::SecretKey::from_slice(&[7u8; 32]).unwrap();
    let ua_pub = URL_SAFE_NO_PAD.encode(ua.public_key().to_sec1_bytes());
    let auth = [3u8; 16];
    push::check_keys(&ua_pub, &URL_SAFE_NO_PAD.encode(auth)).unwrap();
    assert!(push::check_keys("abc", &URL_SAFE_NO_PAD.encode(auth)).is_err());
    let d = st.store.add_device("[端末名]", "h").unwrap();
    st.store
        .add_push_target(d, &url, &ua_pub, &URL_SAFE_NO_PAD.encode(auth))
        .unwrap();
    let n = Notice::new("approval", "承認待ち：[題名]", "x", "k")
        .urgent()
        .link("#/work/t1");
    assert_eq!(push::to_all(&st, &n).await, 1);
    {
        let v = got.lock().unwrap();
        let (h, body) = &v[0];
        assert_eq!(h["content-encoding"], "aes128gcm");
        assert_eq!(h["urgency"], "high");
        let vapid = h["authorization"].to_str().unwrap();
        assert!(
            vapid.starts_with("vapid t=")
                && vapid.contains(&format!("k={}", push::public_key(&st).unwrap()))
        );
        let plain = web_push_native::decrypt(
            body.to_vec(),
            &ua,
            &web_push_native::Auth::clone_from_slice(&auth),
        )
        .unwrap();
        let j: Value = serde_json::from_slice(&plain).unwrap();
        assert_eq!(j["title"], "承認待ち：[題名]");
        assert_eq!(j["link"], "#/work/t1");
    }
    // 鍵は作ったものを使い続ける
    let k1 = push::public_key(&st).unwrap();
    assert_eq!(push::public_key(&st).unwrap(), k1);
    // 410 なら宛先を消す
    assert_eq!(push::to_all(&st, &n).await, 0);
    assert!(st.store.push_targets().unwrap().is_empty());
}

#[tokio::test]
async fn 残高が少なければ知らせる() {
    let st = app();
    let app = Router::new().route(
        "/user/balance",
        get(|h: HeaderMap| async move {
            assert_eq!(h["authorization"], "Bearer sk-test-0000");
            axum::Json(serde_json::json!({ "is_available": true, "balance_infos": [{ "currency": "USD", "total_balance": "3.20" }] }))
        }),
    );
    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}/user/balance", l.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(l, app).await.unwrap() });
    *st.notifier().balance_url.write().unwrap() = Some(url);
    // 鍵がなければ聞かない
    balance(&st, at(12)).await;
    assert_eq!(st.store.last_balance("deepseek").unwrap(), None);
    st.keys()
        .write(&crate::keys::target("deepseek"), "sk-test-0000")
        .unwrap();
    balance(&st, at(12)).await;
    assert_eq!(
        st.store.last_balance("deepseek").unwrap(),
        Some((at(12), 3.2))
    );
    let n = &st.store.notices(1).unwrap()[0];
    assert_eq!(
        (n.kind.as_str(), n.body.as_str()),
        ("balance", "残り $3.20（知らせる額 $5.00）")
    );
}

#[test]
fn 予備のモデルへの切り替えは作業ごとに1日1回知らせ_能力で外しただけでは知らせない() {
    let body = crate::ai::events::fallback_body("deepseek/deepseek-flash", "local/x", "balance");
    let n = from_event(9, "t1", "[題名]", "", crate::ai::events::FALLBACK, &body).unwrap();
    assert_eq!(n.kind, "model");
    assert_eq!(n.key, "model.fallback:t1");
    assert!(n.title.contains("予備のモデル"));
    assert!(n.body.contains("残高切れ"), "{}", n.body);
    assert_eq!(n.link, "#/work/t1");
    assert!(!n.urgent);
    assert!(KINDS.iter().any(|(k, _)| *k == "model"));
    for k in [
        crate::ai::events::CAPABILITY_REJECTED,
        crate::ai::events::UNAVAILABLE,
        crate::ai::events::SELECTED,
    ] {
        assert!(
            from_event(10, "t1", "t", "", k, &Value::Null).is_none(),
            "{k}"
        );
    }
}

#[test]
fn 残高の減りと数えた金額の差が10パーセントを超えたら知らせる() {
    // 減り 1.00、数えた 0.85 → 差 15%
    let t = balance_gap(10.0, 9.0, 0.85, 24.0).unwrap();
    assert!(
        t.contains("24 時間") && t.contains("$1.00") && t.contains("$0.85") && t.contains("15%"),
        "{t}"
    );
    assert!(t.contains("数えていない"), "{t}");
    // 差 5% は知らせない
    assert!(balance_gap(10.0, 9.0, 0.95, 24.0).is_none());
    // 入金して増えた・少なすぎるときは比べない
    assert!(balance_gap(5.0, 20.0, 0.3, 24.0).is_none());
    assert!(balance_gap(10.0, 9.99, 0.0, 24.0).is_none());
    // 数えた方が多い（少しの入金が混ざったなど）は、向きに合う文で知らせる
    let t = balance_gap(10.0, 9.5, 1.0, 24.0).unwrap();
    assert!(t.contains("入金"), "{t}");
}

#[test]
fn 突き合わせの起点の残高とプロバイダーごとの金額を読む() {
    let s = Store::open_in_memory().unwrap();
    s.add_balance("deepseek", 1_000, 10.0).unwrap();
    s.add_balance("deepseek", 2_000, 9.0).unwrap();
    assert_eq!(
        s.balance_at_or_before("deepseek", 1_500).unwrap(),
        Some((1_000, 10.0))
    );
    assert_eq!(s.balance_at_or_before("deepseek", 500).unwrap(), None);
    for (p, usd) in [("deepseek", 0.4), ("moonshotai", 2.0), ("deepseek", 0.1)] {
        s.record_usage(&crate::db::UsageRecord {
            at_ms: 1_500,
            provider: p.into(),
            model: "m".into(),
            usd,
            status: "ok",
            ..Default::default()
        })
        .unwrap();
    }
    let d = s.provider_usd_between("deepseek", 1_000, 2_000).unwrap();
    assert!((d - 0.5).abs() < 1e-9, "{d}");
}

#[test]
fn 問いの知らせの3つの答え() {
    use crate::notify::{Answer, answer_effect, snoozed};
    let now = 1_765_000_000_000; // 任意の時刻
    // 今やる：Release 忘れは作業の提案、片づけ忘れは画面を開く
    match answer_effect(
        "release",
        "release:r1",
        "Release がまだです：[リポジトリ]",
        "#/work",
        "今やる",
        now,
        8,
    )
    .unwrap()
    {
        Answer::Propose {
            repo_id,
            title,
            goal,
        } => {
            assert_eq!(repo_id, "r1");
            assert_eq!(title, "Release の準備：[リポジトリ]");
            assert!(goal.contains("タグと Release は作らない"));
        }
        other => panic!("{other:?}"),
    }
    assert_eq!(
        answer_effect("tidy", "tidy:r1", "t", "#/work", "今やる", now, 8),
        Some(Answer::Open {
            link: "#/work".into()
        })
    );
    // 明日：あすの朝 8 時（日本時間）まで止める
    let Some(Answer::Snooze { key, until_ms }) =
        answer_effect("release", "release:r1", "t", "", "明日", now, 8)
    else {
        panic!()
    };
    assert_eq!(key, "release:r1");
    assert!(until_ms > now && until_ms - now <= 2 * 86_400_000);
    assert_eq!(crate::notify::hour_jst(until_ms), 8);
    let list = vec![crate::settings::Snooze {
        key: key.clone(),
        until_ms,
    }];
    assert!(snoozed(&list, "release:r1", now));
    assert!(!snoozed(&list, "release:r1", until_ms));
    assert!(!snoozed(&list, "release:r2", now));
    // 無視：30 日。期限はキーの日付を外して止める（翌日のキーも止まる）
    let Some(Answer::Snooze { key, until_ms }) =
        answer_effect("due", "due:t9:2026-12-06", "t", "", "無視", now, 8)
    else {
        panic!()
    };
    assert_eq!(until_ms - now, 30 * 86_400_000);
    let list = vec![crate::settings::Snooze { key, until_ms }];
    assert!(snoozed(&list, "due:t9:2026-12-07", now));
    assert!(!snoozed(&list, "due:t90:2026-12-07", now));
    // 問いにしない種類・知らない答えは断る
    assert_eq!(
        answer_effect("approval", "k", "t", "", "明日", now, 8),
        None
    );
    assert_eq!(
        answer_effect("release", "release:r1", "t", "", "あとで", now, 8),
        None
    );
}
