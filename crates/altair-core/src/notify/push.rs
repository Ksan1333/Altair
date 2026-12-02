//! Web Push（仕様書 10 章 VEGA-05）。VAPID の鍵は Altair が作り、秘密鍵は資格情報マネージャー（`altair.vapid`）に置く。
//! 中身は題名と 1 行と開く画面だけ（配達はブラウザーの会社のサーバーを通るため）。消えた宛先（404・410）は消す。

use super::Notice;
use crate::db::PushTarget;
use crate::server::{AppState, Shared};
use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use std::time::Duration;
use web_push_native::jwt_simple::algorithms::{ECDSAP256PublicKeyLike, ES256KeyPair};
use web_push_native::{Auth, WebPushBuilder, p256};

/// 資格情報の名前（鍵の画面には出さない）
const VAPID: &str = "vapid";
/// 配達サービスに名乗る連絡先（持ち主のメールは送らない）
const CONTACT: &str = "mailto:altair@localhost.invalid";

fn b64(s: &str) -> Result<Vec<u8>, String> {
    URL_SAFE_NO_PAD
        .decode(
            s.trim()
                .trim_end_matches('=')
                .replace('+', "-")
                .replace('/', "_"),
        )
        .map_err(|e| e.to_string())
}

/// VAPID の鍵（なければ作って置く）
pub fn vapid(app: &AppState) -> Result<ES256KeyPair, String> {
    // 同時に呼ばれても鍵を 2 つ作らない
    static ONE: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    let keys = app.keys();
    let target = crate::keys::target(VAPID);
    if let Some(s) = keys.read(&target) {
        if let Ok(kp) =
            b64(&s).and_then(|b| ES256KeyPair::from_bytes(&b).map_err(|e| e.to_string()))
        {
            return Ok(kp);
        }
        tracing::warn!("VAPID の鍵が読めないので作り直します（Vega の通知は登録し直しが要ります）");
    }
    let kp = ES256KeyPair::generate();
    keys.write(&target, &URL_SAFE_NO_PAD.encode(kp.to_bytes()))
        .map_err(|e| format!("VAPID の鍵を置けません: {e}"))?;
    // 前の鍵で登録した宛先は、送ったときに配達サービスが断る（401・403）ので、そこで消す
    Ok(kp)
}

/// ブラウザーに渡す公開鍵（base64url。applicationServerKey）
pub fn public_key(app: &AppState) -> Result<String, String> {
    Ok(URL_SAFE_NO_PAD.encode(
        vapid(app)?
            .public_key()
            .public_key()
            .to_bytes_uncompressed(),
    ))
}

/// 宛先の鍵を確かめる（登録のとき）
pub fn check_keys(p256dh: &str, auth: &str) -> Result<(), String> {
    p256::PublicKey::from_sec1_bytes(&b64(p256dh)?)
        .map_err(|_| "公開鍵が正しくありません".to_string())?;
    if b64(auth)?.len() != 16 {
        return Err("認証の値が正しくありません".into());
    }
    Ok(())
}

/// 送る中身（service worker が読む JSON）
pub fn payload(n: &Notice) -> String {
    serde_json::json!({ "title": n.title, "body": n.body, "link": n.link, "tag": n.kind, "urgent": n.urgent }).to_string()
}

/// 1 つの宛先へ送る要求を作る
pub fn build(
    kp: &ES256KeyPair,
    t: &PushTarget,
    body: &str,
    urgent: bool,
) -> Result<reqwest::Request, String> {
    let ua_public =
        p256::PublicKey::from_sec1_bytes(&b64(&t.p256dh)?).map_err(|e| e.to_string())?;
    let auth = b64(&t.auth)?;
    if auth.len() != 16 {
        return Err("認証の値が 16 バイトではありません".into());
    }
    let ua_auth = Auth::clone_from_slice(&auth);
    let mut req = WebPushBuilder::new(
        t.endpoint
            .parse()
            .map_err(|e| format!("宛先が正しくありません: {e}"))?,
        ua_public,
        ua_auth,
    )
    .with_valid_duration(Duration::from_secs(if urgent {
        12 * 3600
    } else {
        24 * 3600
    }))
    .with_vapid(kp, CONTACT)
    .build(body.as_bytes().to_vec())
    .map_err(|e| e.to_string())?;
    req.headers_mut().insert(
        "Urgency",
        if urgent { "high" } else { "normal" }
            .parse()
            .expect("ASCII"),
    );
    reqwest::Request::try_from(req).map_err(|e| e.to_string())
}

/// すべての宛先へ送る。返すのは届けられた数
pub async fn to_all(app: &Shared, n: &Notice) -> usize {
    let targets = app.store.push_targets().unwrap_or_default();
    if targets.is_empty() {
        return 0;
    }
    let kp = match vapid(app) {
        Ok(k) => k,
        Err(e) => {
            tracing::warn!("{e}");
            return 0;
        }
    };
    let body = payload(n);
    let client = match reqwest::Client::builder()
        .timeout(Duration::from_secs(20))
        .build()
    {
        Ok(c) => c,
        Err(_) => return 0,
    };
    let mut ok = 0;
    for t in targets {
        let req = match build(&kp, &t, &body, n.urgent) {
            Ok(r) => r,
            Err(e) => {
                tracing::warn!("端末 {} への通知を作れません: {e}", t.device_id);
                continue;
            }
        };
        match client.execute(req).await {
            Ok(r) if r.status().is_success() => ok += 1,
            Ok(r) if matches!(r.status().as_u16(), 401 | 403 | 404 | 410) => {
                tracing::info!(
                    "端末 {} の通知の宛先が無くなったか鍵が合わないので消します（{}。届けるには端末で登録し直す）",
                    t.device_id,
                    r.status()
                );
                let _ = app.store.remove_push_target(&t.endpoint);
            }
            Ok(r) => tracing::warn!(
                "端末 {} への通知が {} で断られました",
                t.device_id,
                r.status()
            ),
            Err(e) => tracing::warn!("端末 {} へ通知を送れません: {e}", t.device_id),
        }
    }
    ok
}
