//! Basho（持ち主の旅行の記録の Web アプリ。AWS）を読む・予定や行きたい所を足す。
//!
//! Altair は Basho の「オーナーの端末」として登録して使う（Basho の 設定 › 端末 で出る一度きり・10 分のコードを、
//! `basho_pair` で受け取る）。受け取った端末の合言葉は資格情報マネージャー（`altair.basho-device`）にだけ置き、モデルには渡さない。
//! API の URL は鍵の置き場の `basho-url` に入れる。オーナーの鍵（KsanHub の `owner-key.Basho`）には触らない。

use crate::server::Shared;
use serde_json::{Value, json};
use std::time::Duration;

pub const PAIR: &str = "basho_pair";
pub const READ: &str = "basho_read";
pub const ADD: &str = "basho_add";
pub const URL_KEY: &str = "basho-url";
pub const DEVICE_KEY: &str = "basho-device";

pub fn specs() -> Vec<(&'static str, &'static str, bool, Value)> {
    vec![
        (
            PAIR,
            "Altair を Basho の端末として登録する（確認つき。Basho で出したコードを使う）",
            true,
            json!({ "type": "function", "function": {
                "name": PAIR,
                "description": "Altair を持ち主の Basho（旅行の記録のアプリ）の端末として登録する。持ち主が Basho の設定の「端末を足す」で出した一度きりのコード（10 分で切れる）を渡す。登録は一度だけでよい（1 年もつ）。",
                "parameters": { "type": "object", "properties": {
                    "code": { "type": "string", "description": "Basho が出した一度きりのコード" }
                }, "required": ["code"] }
            } }),
        ),
        (
            READ,
            "Basho の旅行（予定・行きたい所・訪ねた所・メモ・支出）を読む",
            false,
            json!({ "type": "function", "function": {
                "name": READ,
                "description": "持ち主の Basho の旅行を読む。trip を省くと旅行の一覧（id・題名・日付）。trip（id か題名の一部）を渡すと、その旅行の日ごとの予定・行きたい所・訪ねた所・旅メモ・支出の合計が返る。",
                "parameters": { "type": "object", "properties": {
                    "trip": { "type": "string", "description": "旅行の id か題名の一部（省くと一覧）" }
                } }
            } }),
        ),
        (
            ADD,
            "Basho の旅行に予定・行きたい所・メモを足す（確認つき）",
            true,
            json!({ "type": "function", "function": {
                "name": ADD,
                "description": "持ち主の Basho の旅行に足す。kind=plan は予定（date・time・name が要る。旅行の日付の中だけ）、kind=wish は行きたい所（name。memo に営業時間・理由など）、kind=note は旅メモ（text）。会話で決まったことを入れるときに使う。頼まれたら文で聞き返さずにすぐ呼ぶ（書く前の確認は Altair が出す）。",
                "parameters": { "type": "object", "properties": {
                    "trip": { "type": "string", "description": "旅行の id か題名の一部" },
                    "kind": { "type": "string", "enum": ["plan", "wish", "note"] },
                    "name": { "type": "string", "description": "予定の行き先・行きたい所の名前（60 字まで）" },
                    "date": { "type": "string", "description": "予定の日 YYYY-MM-DD" },
                    "time": { "type": "string", "description": "予定の時刻 HH:MM（現地の時刻）" },
                    "memo": { "type": "string", "description": "行きたい所のメモ（500 字まで）" },
                    "text": { "type": "string", "description": "旅メモの文（500 字まで）" }
                }, "required": ["trip", "kind"] }
            } }),
        ),
    ]
}

pub fn confirm_summary(name: &str, v: &Value) -> Option<String> {
    let s = |k: &str| v[k].as_str().unwrap_or_default().trim().to_string();
    match name {
        PAIR => Some("Altair を Basho の端末として登録する".into()),
        ADD => Some(match s("kind").as_str() {
            "plan" => format!("Basho の「{}」に予定を足す：{} {} {}", s("trip"), s("date"), s("time"), s("name")),
            "wish" => format!("Basho の「{}」に行きたい所を足す：{}", s("trip"), s("name")),
            _ => format!("Basho の「{}」に旅メモを足す：{}", s("trip"), s("text").chars().take(80).collect::<String>()),
        }),
        _ => None,
    }
}

pub async fn run(app: &Shared, name: &str, v: &Value) -> Option<Value> {
    Some(match name {
        PAIR => pair(app, v).await,
        READ => read(app, v).await,
        ADD => add(app, v).await,
        _ => return None,
    })
}

fn client() -> Result<reqwest::Client, Value> {
    reqwest::Client::builder()
        .timeout(Duration::from_secs(30))
        .build()
        .map_err(|e| json!({ "error": e.to_string() }))
}

fn base(app: &Shared) -> Result<String, Value> {
    let b = app
        .keys()
        .read(&crate::keys::target(URL_KEY))
        .ok_or_else(|| json!({ "error": "Basho の API の URL が入っていません（設定の鍵の置き場に入れる）" }))?;
    let b = b.trim().trim_end_matches('/').to_string();
    if !b.starts_with("https://") {
        return Err(json!({ "error": "Basho の URL は https で始まるものだけ使えます" }));
    }
    Ok(b)
}

async fn pair(app: &Shared, v: &Value) -> Value {
    let code = v["code"].as_str().map(str::trim).unwrap_or_default();
    if code.is_empty() || code.len() > 200 {
        return json!({ "error": "コードを入れてください" });
    }
    let (b, c) = match (base(app), client()) {
        (Ok(b), Ok(c)) => (b, c),
        (Err(e), _) | (_, Err(e)) => return e,
    };
    let r = c.post(format!("{b}/owner/pair/claim")).json(&json!({ "code": code, "label": "Altair" })).send().await;
    match r {
        Ok(r) if r.status().is_success() => {
            let body: Value = r.json().await.unwrap_or(Value::Null);
            let Some(token) = body["token"].as_str() else {
                return json!({ "error": "Basho の答えに合言葉がありません" });
            };
            match app.keys().write(&crate::keys::target(DEVICE_KEY), token) {
                Ok(()) => json!({ "ok": true, "note": "Basho の端末の一覧に「Altair」として出ます（1 年もちます）" }),
                Err(e) => json!({ "error": format!("合言葉を資格情報マネージャーに置けません（{e}）") }),
            }
        }
        Ok(r) if r.status().as_u16() == 410 => json!({ "error": "コードが切れているか、もう使われています。Basho でもう一度出してください" }),
        Ok(r) => json!({ "error": format!("Basho に登録できません（{}）", r.status()) }),
        Err(_) => json!({ "error": "Basho につながりません" }),
    }
}

struct Conn {
    c: reqwest::Client,
    base: String,
    auth: String,
}

fn connect(app: &Shared) -> Result<Conn, Value> {
    let base = base(app)?;
    let token = app
        .keys()
        .read(&crate::keys::target(DEVICE_KEY))
        .ok_or_else(|| json!({ "error": "Altair を Basho の端末として登録していません。Basho の設定で「端末を足す」のコードを出し、basho_pair で登録する" }))?;
    Ok(Conn { c: client()?, base, auth: format!("Owner-Device {}", token.trim()) })
}

async fn get(c: &Conn, path: &str) -> Result<Value, Value> {
    match c.c.get(format!("{}{path}", c.base)).header("authorization", &c.auth).send().await {
        Ok(r) if r.status().as_u16() == 401 => Err(json!({ "error": "Basho の端末の登録が切れています。basho_pair で登録し直す" })),
        Ok(r) if r.status().is_success() => Ok(r.json().await.unwrap_or(Value::Null)),
        Ok(r) => Err(json!({ "error": format!("Basho を読めません（{}）", r.status()) })),
        Err(_) => Err(json!({ "error": "Basho につながりません" })),
    }
}

/// 一覧から旅行を選ぶ（id がそのまま合えばそれ、なければ題名に含むもの。2 つ以上なら断る）
pub fn pick_trip<'a>(list: &'a [Value], want: &str) -> Result<&'a Value, String> {
    let want = want.trim();
    if let Some(t) = list.iter().find(|t| t["id"] == want) {
        return Ok(t);
    }
    let hits: Vec<&Value> = list.iter().filter(|t| t["title"].as_str().is_some_and(|s| s.contains(want))).collect();
    match hits.as_slice() {
        [one] => Ok(one),
        [] => Err(format!("「{want}」という旅行がありません（basho_read で一覧を見る）")),
        _ => Err(format!(
            "「{want}」に合う旅行が 2 つ以上あります：{}",
            hits.iter().filter_map(|t| t["title"].as_str()).collect::<Vec<_>>().join("・")
        )),
    }
}

/// 知らせ用：旅行の一覧（Altair を端末として登録していなければ・読めなければ None）
pub async fn trip_list(app: &Shared) -> Option<Vec<Value>> {
    let c = connect(app).ok()?;
    match get(&c, "/trips").await {
        Ok(Value::Array(a)) => Some(a),
        _ => None,
    }
}

async fn read(app: &Shared, v: &Value) -> Value {
    let c = match connect(app) {
        Ok(c) => c,
        Err(e) => return e,
    };
    let list = match get(&c, "/trips").await {
        Ok(Value::Array(a)) => a,
        Ok(_) => Vec::new(),
        Err(e) => return e,
    };
    let Some(want) = v["trip"].as_str().filter(|s| !s.trim().is_empty()) else {
        let trips: Vec<Value> = list
            .iter()
            .map(|t| json!({ "id": t["id"], "title": t["title"], "start": t["startDate"], "end": t["endDate"], "places": t["placeCount"], "total": t["total"] }))
            .collect();
        return json!({ "trips": trips });
    };
    let t = match pick_trip(&list, want) {
        Ok(t) => t,
        Err(e) => return json!({ "error": e }),
    };
    match get(&c, &format!("/trips/{}", t["id"].as_str().unwrap_or_default())).await {
        Ok(b) => summarize(&b),
        Err(e) => e,
    }
}

/// 旅行の中身から、モデルに渡すものだけを取る（写真・線・添付は渡さない）
pub fn summarize(b: &Value) -> Value {
    let arr = |k: &str| b[k].as_array().cloned().unwrap_or_default();
    let mut plan: Vec<Value> = arr("plan")
        .iter()
        .map(|p| json!({ "at": p["plannedAt"], "name": p["placeName"], "kind": p["kind"], "memo": p["memo"], "done": p["actualAt"].is_string() }))
        .collect();
    plan.sort_by(|a, b| a["at"].as_str().cmp(&b["at"].as_str()));
    let wishes: Vec<Value> = arr("wishes")
        .iter()
        .map(|w| json!({ "name": w["name"], "category": w["category"], "area": w["area"], "memo": w["memo"], "planned": w["planItemId"].is_string() }))
        .collect();
    let mut places: Vec<Value> = arr("places").iter().map(|p| json!({ "at": p["arrivedAt"], "name": p["name"] })).collect();
    places.sort_by(|a, b| a["at"].as_str().cmp(&b["at"].as_str()));
    let notes: Vec<Value> = arr("notes").iter().map(|n| json!({ "at": n["createdAt"], "text": n["text"] })).collect();
    let expenses = arr("expenses");
    let total: f64 = expenses.iter().filter_map(|e| e["amount"].as_f64()).sum();
    json!({
        "trip": { "id": b["trip"]["id"], "title": b["trip"]["title"], "start": b["trip"]["startDate"], "end": b["trip"]["endDate"], "utcOffset": b["trip"]["utcOffset"] },
        "members": arr("members").iter().map(|m| m["name"].clone()).collect::<Vec<_>>(),
        "plan": plan,
        "wishes": wishes,
        "visited": places,
        "notes": notes,
        "expenses": { "count": expenses.len(), "total": total },
    })
}

async fn add(app: &Shared, v: &Value) -> Value {
    let c = match connect(app) {
        Ok(c) => c,
        Err(e) => return e,
    };
    let list = match get(&c, "/trips").await {
        Ok(Value::Array(a)) => a,
        Ok(_) => Vec::new(),
        Err(e) => return e,
    };
    let t = match pick_trip(&list, v["trip"].as_str().unwrap_or_default()) {
        Ok(t) => t.clone(),
        Err(e) => return json!({ "error": e }),
    };
    let (path, body) = match build_add(&t, v, &new_id(), &now_iso()) {
        Ok(x) => x,
        Err(e) => return json!({ "error": e }),
    };
    match c.c.put(format!("{}{path}", c.base)).header("authorization", &c.auth).json(&body).send().await {
        Ok(r) if r.status().is_success() => json!({ "ok": true, "trip": t["title"], "kind": v["kind"] }),
        Ok(r) if r.status().as_u16() == 400 => {
            let d: Value = r.json().await.unwrap_or(Value::Null);
            json!({ "error": format!("Basho が断りました（{}）", d["detail"].as_str().unwrap_or("形が正しくありません")) })
        }
        Ok(r) => json!({ "error": format!("Basho に書けません（{}）", r.status()) }),
        Err(_) => json!({ "error": "Basho につながりません" }),
    }
}

/// 足す道と中身を作る（Basho の画面の savePlan・saveWish・saveNote と同じ形）
pub fn build_add(trip: &Value, v: &Value, id: &str, now_iso: &str) -> Result<(String, Value), String> {
    let tid = trip["id"].as_str().unwrap_or_default();
    let s = |k: &str| v[k].as_str().map(str::trim).unwrap_or_default().to_string();
    let within = |n: &str, max: usize, what: &str| -> Result<(), String> {
        if n.is_empty() || n.chars().count() > max { Err(format!("{what}は 1〜{max} 字です")) } else { Ok(()) }
    };
    match s("kind").as_str() {
        "plan" => {
            let (name, date, time) = (s("name"), s("date"), s("time"));
            within(&name, 60, "行き先")?;
            if !super::is_ymd(&date) {
                return Err("予定の日は YYYY-MM-DD で入れてください".into());
            }
            let (start, end) = (trip["startDate"].as_str().unwrap_or_default(), trip["endDate"].as_str().unwrap_or_default());
            if date.as_str() < start || date.as_str() > end {
                return Err(format!("予定の日は旅行の日付（{start}〜{end}）の中にしてください"));
            }
            let ok_time = time.len() == 5 && time.as_bytes()[2] == b':' && time[..2].parse::<u32>().is_ok_and(|h| h < 24) && time[3..].parse::<u32>().is_ok_and(|m| m < 60);
            if !ok_time {
                return Err("予定の時刻は HH:MM で入れてください".into());
            }
            let offset = trip["utcOffset"].as_str().unwrap_or("+09:00");
            let day = day_number(start, &date);
            Ok((
                format!("/trips/{tid}/plan/p-{id}"),
                json!({ "item": { "id": format!("p-{id}"), "tripId": tid, "day": day, "plannedAt": format!("{date}T{time}:00{offset}"), "placeName": name }, "expectedVersion": 0 }),
            ))
        }
        "wish" => {
            let name = s("name");
            within(&name, 60, "名前")?;
            let memo = s("memo");
            if memo.chars().count() > 500 {
                return Err("メモは 500 字までです".into());
            }
            let mut wish = json!({ "id": format!("w-{id}"), "tripId": tid, "name": name });
            if !memo.is_empty() {
                wish["memo"] = json!(memo);
            }
            Ok((format!("/trips/{tid}/wishes/w-{id}"), json!({ "wish": wish, "expectedVersion": 0 })))
        }
        "note" => {
            let text = s("text");
            within(&text, 500, "旅メモ")?;
            Ok((format!("/trips/{tid}/notes/n-{id}"), json!({ "note": { "id": format!("n-{id}"), "tripId": tid, "text": text, "createdAt": now_iso } })))
        }
        _ => Err("kind は plan・wish・note のどれかです".into()),
    }
}

/// 旅行の何日目か（Basho の dayNumber と同じ。始まりの日が 1）
fn day_number(start: &str, date: &str) -> i64 {
    let d = |s: &str| {
        let n = |a: usize, b: usize| s.get(a..b).and_then(|x| x.parse::<i64>().ok()).unwrap_or(0);
        crate::clock::days_from_civil(n(0, 4), n(5, 7) as u32, n(8, 10) as u32)
    };
    d(date) - d(start) + 1
}

/// Basho の newId と同じ長さ（16 文字の 16 進）
fn new_id() -> String {
    use rand::RngCore;
    let mut b = [0u8; 8];
    rand::rng().fill_bytes(&mut b);
    b.iter().map(|x| format!("{x:02x}")).collect()
}

fn now_iso() -> String {
    let now = crate::now_ms();
    let secs = now.rem_euclid(crate::clock::DAY_MS) / 1000;
    format!("{}T{:02}:{:02}:{:02}Z", crate::clock::ymd(now, 0), secs / 3600, secs / 60 % 60, secs % 60)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn trip() -> Value {
        json!({ "id": "t1", "title": "架空の北海道旅行", "startDate": "2026-12-20", "endDate": "2026-12-22", "utcOffset": "+09:00" })
    }

    #[test]
    fn 予定は旅行の日付の中だけ_何日目かを付ける() {
        let (path, body) = build_add(&trip(), &json!({ "kind": "plan", "name": "朝市", "date": "2026-12-21", "time": "07:30" }), "abc", "x").unwrap();
        assert_eq!(path, "/trips/t1/plan/p-abc");
        assert_eq!(body["item"]["day"], 2);
        assert_eq!(body["item"]["plannedAt"], "2026-12-21T07:30:00+09:00");
        assert_eq!(body["expectedVersion"], 0);
        assert!(build_add(&trip(), &json!({ "kind": "plan", "name": "朝市", "date": "2026-12-25", "time": "07:30" }), "a", "x").is_err());
        assert!(build_add(&trip(), &json!({ "kind": "plan", "name": "朝市", "date": "2026-12-21", "time": "7時" }), "a", "x").is_err());
    }

    #[test]
    fn 行きたい所とメモの形() {
        let (p, b) = build_add(&trip(), &json!({ "kind": "wish", "name": "架空の喫茶店", "memo": "10時から" }), "abc", "x").unwrap();
        assert_eq!((p.as_str(), &b["wish"]["memo"]), ("/trips/t1/wishes/w-abc", &json!("10時から")));
        let (p, b) = build_add(&trip(), &json!({ "kind": "note", "text": "雪が多い" }), "abc", "2026-12-07T00:00:00Z").unwrap();
        assert_eq!((p.as_str(), &b["note"]["createdAt"]), ("/trips/t1/notes/n-abc", &json!("2026-12-07T00:00:00Z")));
        assert!(build_add(&trip(), &json!({ "kind": "wish", "name": "" }), "a", "x").is_err());
        assert!(build_add(&trip(), &json!({ "kind": "x" }), "a", "x").is_err());
    }

    #[test]
    fn 旅行は_id_か題名の一部で選ぶ() {
        let list = vec![trip(), json!({ "id": "t2", "title": "架空の京都旅行" })];
        assert_eq!(pick_trip(&list, "t2").unwrap()["id"], "t2");
        assert_eq!(pick_trip(&list, "北海道").unwrap()["id"], "t1");
        assert!(pick_trip(&list, "旅行").is_err());
        assert!(pick_trip(&list, "沖縄").is_err());
    }

    #[test]
    fn 中身は予定を時刻の順に並べ写真は渡さない() {
        let b = json!({ "trip": trip(), "members": [{ "name": "ニックネーム" }],
            "plan": [{ "plannedAt": "2026-12-21T10:00:00+09:00", "placeName": "B" }, { "plannedAt": "2026-12-20T10:00:00+09:00", "placeName": "A" }],
            "photos": [{ "id": "x" }], "expenses": [{ "amount": 1000 }, { "amount": 500 }] });
        let s = summarize(&b);
        assert_eq!(s["plan"][0]["name"], "A");
        assert!(s.get("photos").is_none());
        assert_eq!(s["expenses"]["total"], 1500.0);
    }
}
