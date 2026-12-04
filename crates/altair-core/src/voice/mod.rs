//! 声で会話する（仕様書 5 章。M3）。聞き取りと読み上げは PC の中で行い、外の AI に送るのは文字だけ。
//!
//! - [`audio`]：WAV・16kHz への変換・話し終わりの見分け（録音そのものは src-tauri）
//! - [`engines`]：whisper-server と VOICEVOX を子プロセスで動かす
//! - [`split`]：返事を読み上げの区切りに分ける（1 文目は読点でも区切る）
//! - [`intent`]：声で頼んだ作業を確かめてからタスクにする
//! - [`flow`]：1 回の声のやりとり（聞き取る → 返事を作る → 1 文ずつ読み上げる）
//!
//! PC はホットキー（既定 Ctrl+Alt+Space）か会話の画面の「話す」で、src-tauri が録音して [`flow::turn`] に渡し、声を流す。
//! Vega は「押して話す」で、ブラウザーが 16kHz の WAV にして `POST /api/voice/turn` に送り、声を受け取って流す。

pub mod ask;
pub mod audio;
pub mod engines;
pub mod flow;
pub mod intent;
pub mod reading;
pub mod report;
pub mod split;
pub mod wake;

#[cfg(test)]
mod flow_tests;

use intent::Proposal;
use serde::Serialize;
use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Mutex, RwLock};
use tokio::sync::broadcast;

/// 1 回のやりとりにかかった時間（M3-6 で 20 回測る）
#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TurnTiming {
    /// どこから（pc・vega）
    pub origin: String,
    pub at_ms: i64,
    /// 話し終わりを待った時間（PC は無音の 0.8 秒。Vega は押して話すので 0）
    pub end_wait_ms: i64,
    /// 聞き取り
    pub stt_ms: i64,
    /// 聞き取りを GPU でしたか
    pub gpu: bool,
    /// 聞き取りが終わってから、返事の最初の区切りができるまで
    pub first_text_ms: Option<i64>,
    /// 最初の区切りを合成するのにかかった時間
    pub first_tts_ms: Option<i64>,
    /// 話し終えてから最初の声ができるまで（話し終わりの待ちを含む）
    pub first_audio_ms: Option<i64>,
}

/// 問いかけの時刻（記録用）
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct AskTimes {
    /// 問いかけた時刻
    pub asked_at: i64,
    /// 読み上げを始めた時刻
    pub spoken_at: Option<i64>,
    /// 読み上げが終わった時刻
    pub done_at: Option<i64>,
}

/// 答えを待っている問いかけ（問い・問いかけた時刻・読み上げ開始・読み上げ終わり）
type PendingAsk = (ask::Ask, i64, Option<i64>, Option<i64>);

/// PC の窓に知らせる声の様子
#[derive(Debug, Clone, Serialize)]
#[serde(
    rename_all = "camelCase",
    rename_all_fields = "camelCase",
    tag = "type"
)]
pub enum VoiceEvent {
    /// listening（録音中）・hearing（聞き取り中）・thinking（返事を作っている）・speaking（読み上げ中）・idle
    State {
        state: String,
        conversation_id: Option<String>,
    },
    /// やりとりが終わった（会話を読み直す）。text は聞き取った文
    Done {
        conversation_id: Option<String>,
        text: String,
        error: Option<String>,
    },
    /// 「アルタイル」と呼びかけられた（早見盤を波打たせる）
    Wake,
    /// 聞き取った文を会話に残した（会話を読み直す。PC だけ）
    Heard { conversation_id: Option<String> },
    /// 返事のここまで（読み上げより先に、会話の画面に出す。PC だけ。2026-12-01 に「会話がリアルタイムで反映されない」と言われた）
    Reply {
        conversation_id: Option<String>,
        text: String,
    },
    /// 読み上げる声の口の開き方（右下のキャラクターの口の差分。PC だけ）。at_ms（UNIX ミリ秒）から step_ms ごとに 0〜100
    Mouth {
        speaker: u32,
        at_ms: i64,
        step_ms: u32,
        levels: Vec<u8>,
    },
}
/// VOICEVOX のキャラクターの絵（character_info の、そのスタイルのアイコンを持つフォルダーの portrait.png）。
/// 絵は入れた VOICEVOX のものを読むだけで、git にも Altair の配布物にも入れない
pub fn portrait_path(voice_dir: &std::path::Path, speaker: u32) -> Option<std::path::PathBuf> {
    let info = voice_dir
        .join("voicevox")
        .join("resources")
        .join("character_info");
    std::fs::read_dir(info)
        .ok()?
        .flatten()
        .map(|e| e.path())
        .find(|d| d.join("icons").join(format!("{speaker}.png")).is_file())
        .map(|d| d.join("portrait.png"))
        .filter(|p| p.is_file())
}

/// PC で話しかける（録音を始める）関数。会話の ID があればその会話に続ける
pub type ListenHook = Arc<dyn Fn(Option<String>) + Send + Sync>;
/// PC で流している声を止める関数
pub type StopHook = Arc<dyn Fn() + Send + Sync>;
/// 声の設定が変わったら呼ぶ関数（ホットキーを付け直す）
pub type SettingsHook = Arc<dyn Fn(&crate::settings::Voice) + Send + Sync>;

/// 声の状態（AppState が 1 つ持つ）
pub struct VoiceHub {
    pub engines: engines::Engines,
    /// 会話ごとに、答えを待っている作業の提案
    proposals: Mutex<HashMap<String, Proposal>>,
    timings: Mutex<VecDeque<TurnTiming>>,
    events: broadcast::Sender<VoiceEvent>,
    listen: RwLock<Option<ListenHook>>,
    stop: RwLock<Option<StopHook>>,
    settings_hook: RwLock<Option<SettingsHook>>,
    /// VOICEVOX のスタイルの番号 → キャラクターの名前（クレジットに出す）
    names: Mutex<HashMap<u32, (String, String)>>,
    /// PC で続けている声の会話と、最後に話した時刻（10 分あいたら新しい会話にする）
    pc_conversation: Mutex<Option<(String, i64)>>,
    /// ホットキーを付けられなかった理由（ほかのアプリが使っているなど。設定の画面に出す）
    hotkey_error: Mutex<Option<String>>,
    /// 今の様子（idle・listening・hearing・thinking・speaking）
    current: Mutex<String>,
    /// やりとりの番号。割り込まれたら進め、前のやりとりは様子を出さず、読み上げもやめる
    turn_gen: std::sync::atomic::AtomicU64,
    /// いまのやりとりで読み上げた文（呼びかけを待つとき、自分の声を拾っただけかを見分ける）
    said: Mutex<String>,
    /// 前のやりとりで読み上げた文（続けて聞いたときに、自分の声を拾っただけか見分ける）
    prev_said: Mutex<String>,
    /// 声で答えを待っている承認と、問いかけた時刻・読み上げ開始・読み上げ終わり（ask.rs）
    ask: Mutex<Option<PendingAsk>>,
    /// 知らせを読み上げる関数（PC の窓の側が入れる）
    announce: RwLock<Option<AnnounceHook>>,
    /// 呼び方を録音して覚えている間の、聞こえ方の一覧（覚えていなければ None。文字だけで、音は残さない）
    wake_learn: Mutex<Option<Vec<String>>>,
}

/// 知らせを読み上げる関数
pub type AnnounceHook = Arc<dyn Fn(String, Option<ask::Ask>) + Send + Sync>;

const TIMINGS_MAX: usize = 50;
/// PC の声の会話を続ける間
const PC_CONTINUE_MS: i64 = 10 * 60 * 1000;

impl Default for VoiceHub {
    fn default() -> Self {
        Self {
            engines: engines::Engines::default(),
            proposals: Mutex::default(),
            timings: Mutex::default(),
            events: broadcast::channel(64).0,
            listen: RwLock::default(),
            stop: RwLock::default(),
            settings_hook: RwLock::default(),
            names: Mutex::default(),
            pc_conversation: Mutex::default(),
            hotkey_error: Mutex::default(),
            current: Mutex::default(),
            turn_gen: std::sync::atomic::AtomicU64::new(0),
            said: Mutex::default(),
            prev_said: Mutex::default(),
            ask: Mutex::default(),
            announce: RwLock::default(),
            wake_learn: Mutex::default(),
        }
    }
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

impl VoiceHub {
    pub fn subscribe(&self) -> broadcast::Receiver<VoiceEvent> {
        self.events.subscribe()
    }

    /// 呼び方の聞こえ方を覚え始める・やめる（2026-12-03 ユーザーの希望「録音してどういう発音か記録」）
    pub fn wake_learn(&self, on: bool) {
        *self.wake_learn.lock().unwrap_or_else(|e| e.into_inner()) = on.then(Vec::new);
    }

    /// 覚えている間なら、聞こえた言葉を足して true（その声は呼びかけにも頼みにもしない）。8 つまで
    pub fn wake_learn_push(&self, heard: &str) -> bool {
        let mut g = self.wake_learn.lock().unwrap_or_else(|e| e.into_inner());
        let Some(list) = g.as_mut() else { return false };
        let h: String = heard
            .chars()
            .filter(|c| !(c.is_whitespace() || "、。，．,.!?！？「」『』…".contains(*c)))
            .take(12)
            .collect();
        if h.chars().count() >= 3 && !list.contains(&h) && list.len() < 8 {
            list.push(h);
        }
        true
    }

    pub fn wake_learned(&self) -> Option<Vec<String>> {
        self.wake_learn
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }

    pub fn emit(&self, e: VoiceEvent) {
        let _ = self.events.send(e);
    }

    pub fn state(&self, state: &str, conversation_id: Option<&str>) {
        *lock(&self.current) = state.to_string();
        self.emit(VoiceEvent::State {
            state: state.into(),
            conversation_id: conversation_id.map(Into::into),
        });
    }

    /// 声のやりとりの途中か（聞いている・考えている・話している）
    pub fn busy(&self) -> bool {
        let s = lock(&self.current);
        !s.is_empty() && s.as_str() != "idle"
    }

    /// 今の様子（idle・listening・hearing・thinking・speaking。まだ何もなければ空）
    pub fn current(&self) -> String {
        lock(&self.current).clone()
    }

    /// やりとりを始める（番号を返す）
    pub fn begin_turn(&self) -> u64 {
        let s = std::mem::take(&mut *lock(&self.said));
        if !s.is_empty() {
            *lock(&self.prev_said) = s;
        }
        self.turn_gen
            .fetch_add(1, std::sync::atomic::Ordering::SeqCst)
            + 1
    }

    /// 今のやりとりに割り込む（考えている・話している途中で話しかけられた）。前のやりとりは様子を出さず、残りを読み上げない
    pub fn interrupt(&self) {
        self.turn_gen
            .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        lock(&self.said).clear();
    }

    /// 今のやりとりの番号
    pub fn current_gen(&self) -> u64 {
        self.turn_gen.load(std::sync::atomic::Ordering::SeqCst)
    }

    /// そのやりとりがまだ割り込まれていないか
    pub fn live(&self, generation: u64) -> bool {
        self.turn_gen.load(std::sync::atomic::Ordering::SeqCst) == generation
    }

    /// 読み上げた文を覚える（最後の 600 文字まで）
    pub fn note_said(&self, text: &str) {
        let mut s = lock(&self.said);
        s.push_str(text);
        let n = s.chars().count();
        if n > 600 {
            *s = s.chars().skip(n - 600).collect();
        }
    }

    pub fn said(&self) -> String {
        lock(&self.said).clone()
    }

    /// 前のやりとりで読み上げた文
    pub fn prev_said(&self) -> String {
        lock(&self.prev_said).clone()
    }

    pub fn on_listen(&self, f: impl Fn(Option<String>) + Send + Sync + 'static) {
        *self.listen.write().unwrap_or_else(|e| e.into_inner()) = Some(Arc::new(f));
    }

    /// PC で話しかける（窓がなければ false）
    pub fn listen(&self, conversation_id: Option<String>) -> bool {
        let hook = self
            .listen
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .clone();
        hook.map(|f| f(conversation_id)).is_some()
    }

    pub fn on_stop(&self, f: impl Fn() + Send + Sync + 'static) {
        *self.stop.write().unwrap_or_else(|e| e.into_inner()) = Some(Arc::new(f));
    }

    pub fn stop_speaking(&self) {
        if let Some(f) = self.stop.read().unwrap_or_else(|e| e.into_inner()).clone() {
            f();
        }
    }

    pub fn on_settings(&self, f: impl Fn(&crate::settings::Voice) + Send + Sync + 'static) {
        *self
            .settings_hook
            .write()
            .unwrap_or_else(|e| e.into_inner()) = Some(Arc::new(f));
    }

    pub fn set_hotkey_error(&self, e: Option<String>) {
        *lock(&self.hotkey_error) = e;
    }

    pub fn hotkey_error(&self) -> Option<String> {
        lock(&self.hotkey_error).clone()
    }

    pub fn settings_changed(&self, v: &crate::settings::Voice) {
        if let Some(f) = self
            .settings_hook
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
        {
            f(v);
        }
    }

    pub fn proposal(&self, conversation_id: &str) -> Option<Proposal> {
        lock(&self.proposals).get(conversation_id).cloned()
    }

    pub fn set_proposal(&self, conversation_id: &str, p: Option<Proposal>) {
        let mut m = lock(&self.proposals);
        match p {
            Some(p) => m.insert(conversation_id.into(), p),
            None => m.remove(conversation_id),
        };
    }

    pub fn record(&self, t: TurnTiming) {
        tracing::info!(
            "声: {} 聞き取り {} ms（{}）・最初の区切りまで {:?} ms・合成 {:?} ms・話し終えてから最初の声まで {:?} ms",
            t.origin,
            t.stt_ms,
            if t.gpu { "GPU" } else { "CPU" },
            t.first_text_ms,
            t.first_tts_ms,
            t.first_audio_ms
        );
        let mut q = lock(&self.timings);
        if q.len() == TIMINGS_MAX {
            q.pop_front();
        }
        q.push_back(t);
    }

    /// 新しい順
    pub fn timings(&self) -> Vec<TurnTiming> {
        lock(&self.timings).iter().rev().cloned().collect()
    }

    pub fn remember_names(&self, speakers: &serde_json::Value) {
        let mut m = lock(&self.names);
        for sp in speakers.as_array().into_iter().flatten() {
            let name = sp["name"].as_str().unwrap_or("").to_string();
            for st in sp["styles"].as_array().into_iter().flatten() {
                if let Some(id) = st["id"].as_u64() {
                    m.insert(
                        id as u32,
                        (name.clone(), st["name"].as_str().unwrap_or("").to_string()),
                    );
                }
            }
        }
    }

    /// スタイルの番号のキャラクターの名前（まだ知らなければ None）
    pub fn character(&self, speaker: u32) -> Option<(String, String)> {
        lock(&self.names).get(&speaker).cloned()
    }

    /// PC で続ける声の会話（10 分以内に話していれば、その会話）
    pub fn pc_conversation(&self) -> Option<String> {
        lock(&self.pc_conversation)
            .as_ref()
            .filter(|(_, at)| crate::now_ms() - at < PC_CONTINUE_MS)
            .map(|(id, _)| id.clone())
    }

    pub fn set_pc_conversation(&self, id: &str) {
        *lock(&self.pc_conversation) = Some((id.into(), crate::now_ms()));
    }

    pub fn on_announce(&self, f: impl Fn(String, Option<ask::Ask>) + Send + Sync + 'static) {
        *self.announce.write().unwrap_or_else(|e| e.into_inner()) = Some(Arc::new(f));
    }

    /// 知らせを読み上げる（PC の窓がなければ何もしない）。問いかけなら答えを待つ
    pub fn announce(&self, text: String, ask: Option<ask::Ask>) {
        let Some(f) = self
            .announce
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
        else {
            return;
        };
        if let Some(a) = &ask {
            *lock(&self.ask) = Some((a.clone(), crate::now_ms(), None, None));
        }
        f(text, ask);
    }

    /// 答えを待っている問いかけ（10 分を過ぎたものは除く）
    pub fn pending_ask(&self) -> Option<ask::Ask> {
        lock(&self.ask)
            .as_ref()
            .filter(|(_, at, _, _)| crate::now_ms() - at < ask::ASK_TTL_MS)
            .map(|(a, _, _, _)| a.clone())
    }

    /// 答えを待っている問いかけの時刻（記録用）
    pub fn pending_ask_times(&self) -> Option<AskTimes> {
        lock(&self.ask)
            .as_ref()
            .filter(|(_, at, _, _)| crate::now_ms() - at < ask::ASK_TTL_MS)
            .map(|(_, asked_at, spoken_at, done_at)| AskTimes {
                asked_at: *asked_at,
                spoken_at: *spoken_at,
                done_at: *done_at,
            })
    }

    /// 問いかけの読み上げを始めた時刻（最初の声のときだけ）
    pub fn mark_ask_spoken(&self, at: i64) {
        if let Some((_, _, spoken_at, _)) = &mut *lock(&self.ask)
            && spoken_at.is_none()
        {
            *spoken_at = Some(at);
        }
    }

    /// 問いかけの読み上げが終わった時刻
    pub fn mark_ask_done(&self, at: i64) {
        if let Some((_, _, _, done_at)) = &mut *lock(&self.ask) {
            *done_at = Some(at);
        }
    }

    pub fn clear_ask(&self) {
        *lock(&self.ask) = None;
    }
}

/// 中央値（測った値の真ん中。偶数なら小さい方）
pub fn median(mut xs: Vec<i64>) -> Option<i64> {
    xs.sort_unstable();
    (!xs.is_empty()).then(|| xs[(xs.len() - 1) / 2])
}

/// 声の部品の見張り：5 分使わなければ止める（30 秒ごと）
pub async fn watch(app: std::sync::Weak<crate::server::AppState>) {
    loop {
        tokio::time::sleep(std::time::Duration::from_secs(30)).await;
        let Some(app) = app.upgrade() else { return };
        // 「起こしたままにする」・呼びかけを待っているなら止めない
        let v = app.settings().voice;
        if !(v.keep_warm || v.enabled && v.wake_word) {
            app.voice().engines.stop_idle(engines::IDLE_MS).await;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn 中央値と時間の記録は新しい順で_50_件まで() {
        assert_eq!(median(vec![]), None);
        assert_eq!(median(vec![5, 1, 3]), Some(3));
        assert_eq!(median(vec![4, 1, 3, 2]), Some(2));
        let h = VoiceHub::default();
        for i in 0..60 {
            h.record(TurnTiming {
                stt_ms: i,
                ..Default::default()
            });
        }
        let t = h.timings();
        assert_eq!((t.len(), t[0].stt_ms, t[49].stt_ms), (50, 59, 10));
    }

    #[test]
    fn 問いかけの時刻を記録する() {
        let h = VoiceHub::default();
        h.on_announce(|_, _| {});
        h.announce(
            "x".into(),
            Some(ask::Ask::Plan {
                task_id: "t".into(),
            }),
        );
        let t = h.pending_ask_times().unwrap();
        assert!(t.asked_at > 0);
        assert_eq!((t.spoken_at, t.done_at), (None, None));
        h.mark_ask_spoken(10);
        h.mark_ask_spoken(20);
        h.mark_ask_done(30);
        let t = h.pending_ask_times().unwrap();
        assert_eq!((t.spoken_at, t.done_at), (Some(10), Some(30)));
    }

    #[test]
    fn キャラクターの名前を覚えてクレジットに使う() {
        let h = VoiceHub::default();
        assert_eq!(h.character(3), None);
        h.remember_names(&serde_json::json!([{ "name": "ずんだもん", "styles": [{ "id": 3, "name": "ノーマル" }, { "id": 1, "name": "あまあま" }] }]));
        assert_eq!(
            h.character(1),
            Some(("ずんだもん".into(), "あまあま".into()))
        );
    }

    #[test]
    fn pc_の声の会話は続けて使える() {
        let h = VoiceHub::default();
        assert_eq!(h.pc_conversation(), None);
        h.set_pc_conversation("c1");
        assert_eq!(h.pc_conversation().as_deref(), Some("c1"));
    }

    #[test]
    fn 窓への知らせは画面が読む名前で書く() {
        // 画面（web/src/lib/voice.ts）は conversationId を読む。conversation_id だと会話を読み直さなかった（2026-12-01）
        let j = serde_json::to_value(VoiceEvent::State {
            state: "thinking".into(),
            conversation_id: Some("c1".into()),
        })
        .unwrap();
        assert_eq!(
            j,
            serde_json::json!({"type": "state", "state": "thinking", "conversationId": "c1"})
        );
        let j = serde_json::to_value(VoiceEvent::Reply {
            conversation_id: None,
            text: "はい".into(),
        })
        .unwrap();
        assert_eq!(
            j,
            serde_json::json!({"type": "reply", "conversationId": null, "text": "はい"})
        );
    }
}
