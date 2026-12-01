//! PC の声（仕様書 5 章。M3-1・M3-2）。窓を閉じていても使えるよう、録音と再生は本体で扱う。
//!
//! - ホットキー（設定の `voice.hotkey`。既定 Ctrl+Alt+Space）か、会話の画面の「話す」（`POST /api/voice/listen`）で録音を始める
//! - 録音中にもう一度押すと、そこで区切る。読み上げ中に押すと、読み上げを止めて録音を始める
//! - 話し終わり（無音 0.8 秒）で区切り、`altair_core::voice::flow::turn` に渡して、返ってきた声を順に流す
//! - 声の様子は窓に `altair:voice` の知らせで伝える（窓がなければ伝えない）
//! - マイク・スピーカーは Windows の既定のもの。録音は聞き取りに渡したら捨てる

use altair_core::server::Shared;
use altair_core::settings::Voice;
use altair_core::voice::audio::{self, Endpoint, Endpointer};
use altair_core::voice::flow::{self, Out, TurnRequest};
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::time::{Duration, Instant};
use tauri::{AppHandle, Manager};
use tauri_plugin_global_shortcut::{GlobalShortcutExt, ShortcutState};

/// 録音中なら、区切るための旗
#[derive(Default)]
struct PcVoice {
    listening: Mutex<Option<Arc<AtomicBool>>>,
    player: Player,
}

/// ホットキーのプラグインと、声の入れ口をつなぐ
pub fn setup(app: &AppHandle, st: &Shared) -> tauri::Result<()> {
    app.manage(Arc::new(PcVoice::default()));
    app.plugin(
        tauri_plugin_global_shortcut::Builder::new()
            .with_handler(|app, _shortcut, event| {
                if event.state() == ShortcutState::Pressed {
                    toggle(app, None);
                }
            })
            .build(),
    )?;
    register_hotkey(app, st, &st.settings().voice);
    let h = app.clone();
    st.voice().on_listen(move |conv| toggle(&h, conv));
    let h = app.clone();
    st.voice().on_stop(move || h.state::<Arc<PcVoice>>().player.stop());
    let h = app.clone();
    let weak = Arc::downgrade(st);
    st.voice().on_settings(move |v| {
        if let Some(st) = weak.upgrade() {
            register_hotkey(&h, &st, v);
        }
    });
    // 声の様子を窓に伝える
    let mut rx = st.voice().subscribe();
    let h = app.clone();
    tauri::async_runtime::spawn(async move {
        loop {
            match rx.recv().await {
                Ok(e) => {
                    let detail = serde_json::to_string(&e).unwrap_or_default();
                    if let Some(w) = h.get_webview_window(crate::webview_data::MAIN) {
                        let _ = w.eval(format!("window.dispatchEvent(new CustomEvent('altair:voice',{{detail:{detail}}}))"));
                    }
                    if let Some(tray) = h.tray_by_id(crate::TRAY) {
                        let listening = matches!(&e, altair_core::voice::VoiceEvent::State { state, .. } if state == "listening");
                        let _ = tray.set_tooltip(Some(if listening { "Altair（聞いています）" } else { "Altair" }));
                    }
                }
                Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => continue,
                Err(_) => return,
            }
        }
    });
    Ok(())
}

/// 声を入れているときだけ、ホットキーを付ける
fn register_hotkey(app: &AppHandle, st: &Shared, v: &Voice) {
    let gs = app.global_shortcut();
    if let Err(e) = gs.unregister_all() {
        tracing::warn!("声: ホットキーを外せません: {e}");
    }
    // 声を切っている・ホットキーを空にした（使わない）
    if !v.enabled || v.hotkey.trim().is_empty() {
        st.voice().set_hotkey_error(None);
        return;
    }
    match gs.register(v.hotkey.as_str()) {
        Ok(()) => {
            tracing::info!("声: ホットキー {} で話しかけられます", v.hotkey);
            st.voice().set_hotkey_error(None);
        }
        Err(e) => {
            tracing::warn!("声: ホットキー {} を付けられません（ほかのアプリが使っているかもしれません）: {e}", v.hotkey);
            let why = if e.to_string().contains("already registered") {
                format!("{} はほかのアプリが使っているので付けられませんでした。別のキーにするか、空にして使わないようにしてください", v.hotkey)
            } else {
                format!("{} を付けられませんでした（{e}）。「Ctrl+Alt+A」のように書いてください", v.hotkey)
            };
            st.voice().set_hotkey_error(Some(why));
        }
    }
}

/// 話しかける：録音中なら区切り、そうでなければ（読み上げを止めて）録音を始める
fn toggle(app: &AppHandle, conversation: Option<String>) {
    let Some(ctx) = app.try_state::<crate::Ctx>() else { return };
    let st = ctx.state.clone();
    if !st.settings().voice.enabled {
        return;
    }
    let pc = app.state::<Arc<PcVoice>>().inner().clone();
    {
        let mut slot = pc.listening.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(flag) = slot.as_ref() {
            flag.store(true, Ordering::Relaxed);
            return;
        }
        pc.player.stop();
        let flag = Arc::new(AtomicBool::new(false));
        *slot = Some(flag.clone());
        drop(slot);
        start(st, pc.clone(), flag, conversation);
    }
}

fn start(st: Shared, pc: Arc<PcVoice>, stop: Arc<AtomicBool>, conversation: Option<String>) {
    let conversation = conversation.or_else(|| st.voice().pc_conversation());
    st.voice().state("listening", conversation.as_deref());
    // 録っている間に、聞き取りと読み上げの部品を起こしておく
    let warm = st.clone();
    tauri::async_runtime::spawn(async move {
        let gpu = warm.settings().voice.gpu;
        warm.voice().engines.warm(gpu).await;
    });
    std::thread::spawn(move || {
        let got = capture(&stop);
        *pc.listening.lock().unwrap_or_else(|e| e.into_inner()) = None;
        let (speech, by_silence) = match got {
            Ok(x) => x,
            Err(e) => {
                tracing::warn!("声: 録音できません: {e}");
                st.voice().state("idle", conversation.as_deref());
                st.voice().emit(altair_core::voice::VoiceEvent::Done { conversation_id: conversation, text: String::new(), error: Some(e) });
                return;
            }
        };
        if speech.is_empty() {
            st.voice().state("idle", conversation.as_deref());
            st.voice().emit(altair_core::voice::VoiceEvent::Done {
                conversation_id: conversation,
                text: String::new(),
                error: Some("声が聞こえませんでした".into()),
            });
            return;
        }
        let wav = audio::wav_pcm16(&audio::to_i16(&speech), audio::STT_RATE);
        let req = TurnRequest {
            conversation_id: conversation,
            origin: "pc".into(),
            model: None,
            wav,
            end_wait_ms: if by_silence { i64::from(audio::END_SILENCE_MS) } else { 0 },
        };
        tauri::async_runtime::spawn(async move {
            let (tx, mut rx) = tokio::sync::mpsc::channel::<Out>(64);
            let st2 = st.clone();
            tokio::spawn(async move { flow::turn(&st2, req, tx).await });
            while let Some(o) = rx.recv().await {
                if let Out::Audio { wav, .. } = o {
                    pc.player.play(wav);
                }
            }
        });
    });
}

/// 既定のマイクで録り、話し終わりか区切りの旗まで待つ。戻り値は 16kHz・モノラルの声と、無音で区切ったか
fn capture(stop: &AtomicBool) -> Result<(Vec<f32>, bool), String> {
    let host = cpal::default_host();
    let dev = host.default_input_device().ok_or("マイクが見つかりません")?;
    let cfg = dev.default_input_config().map_err(|e| format!("マイクの設定を読めません: {e}"))?;
    let (rate, channels) = (cfg.sample_rate(), cfg.channels());
    let (tx, rx) = mpsc::channel::<Vec<f32>>();
    let err = |e: cpal::Error| tracing::warn!("声: 録音の途中で: {e}");
    let stream = match cfg.sample_format() {
        cpal::SampleFormat::F32 => dev.build_input_stream::<f32, _, _>(
            cfg.config(),
            move |d: &[f32], _| {
                let _ = tx.send(d.to_vec());
            },
            err,
            None,
        ),
        cpal::SampleFormat::I16 => dev.build_input_stream::<i16, _, _>(
            cfg.config(),
            move |d: &[i16], _| {
                let _ = tx.send(d.iter().map(|&s| f32::from(s) / 32768.0).collect());
            },
            err,
            None,
        ),
        f => return Err(format!("このマイクの形（{f}）には対応していません")),
    }
    .map_err(|e| format!("マイクを開けません: {e}"))?;
    stream.play().map_err(|e| format!("録音を始められません: {e}"))?;
    let mut ep = Endpointer::default();
    let deadline = Instant::now() + Duration::from_millis(u64::from(audio::MAX_SPEECH_MS + audio::START_WAIT_MS + 2_000));
    let by_silence = loop {
        if stop.load(Ordering::Relaxed) || Instant::now() > deadline {
            break false;
        }
        let Ok(chunk) = rx.recv_timeout(Duration::from_millis(100)) else { continue };
        let mono = audio::downmix(&chunk, channels);
        match ep.push(&audio::resample(&mono, rate, audio::STT_RATE)) {
            Endpoint::Listening => {}
            Endpoint::Done => break true,
            Endpoint::TooLong => break false,
            Endpoint::NoSpeech => return Ok((Vec::new(), false)),
        }
    };
    drop(stream);
    Ok((ep.take_speech(), by_silence))
}

enum Cmd {
    Play(Vec<u8>),
    Stop,
}

/// 声を順に流す（既定のスピーカー）。流すものがなくなって 3 秒たったら、出力を閉じる
struct Player {
    tx: mpsc::Sender<Cmd>,
}

impl Default for Player {
    fn default() -> Self {
        let (tx, rx) = mpsc::channel::<Cmd>();
        std::thread::spawn(move || play_loop(rx));
        Self { tx }
    }
}

impl Player {
    fn play(&self, wav: Vec<u8>) {
        let _ = self.tx.send(Cmd::Play(wav));
    }

    fn stop(&self) {
        let _ = self.tx.send(Cmd::Stop);
    }
}

type Queue = Arc<Mutex<VecDeque<f32>>>;

fn play_loop(rx: mpsc::Receiver<Cmd>) {
    let queue: Queue = Arc::default();
    let mut out: Option<(cpal::Stream, u32)> = None;
    let mut empty_since: Option<Instant> = None;
    loop {
        match rx.recv_timeout(Duration::from_millis(250)) {
            Ok(Cmd::Play(wav)) => {
                let Some(pcm) = audio::read_wav(&wav) else { continue };
                if out.is_none() {
                    match open_output(queue.clone()) {
                        Ok(o) => out = Some(o),
                        Err(e) => {
                            tracing::warn!("声: スピーカーを開けません: {e}");
                            continue;
                        }
                    }
                }
                let rate = out.as_ref().map(|o| o.1).unwrap_or(pcm.rate);
                let f: Vec<f32> = pcm.samples.iter().map(|&s| f32::from(s) / 32768.0).collect();
                let mono = audio::downmix(&f, pcm.channels);
                queue.lock().unwrap_or_else(|e| e.into_inner()).extend(audio::resample(&mono, pcm.rate, rate));
                empty_since = None;
            }
            Ok(Cmd::Stop) => queue.lock().unwrap_or_else(|e| e.into_inner()).clear(),
            Err(mpsc::RecvTimeoutError::Timeout) => {}
            Err(mpsc::RecvTimeoutError::Disconnected) => return,
        }
        if out.is_some() && queue.lock().unwrap_or_else(|e| e.into_inner()).is_empty() {
            let since = *empty_since.get_or_insert_with(Instant::now);
            if since.elapsed() > Duration::from_secs(3) {
                out = None;
                empty_since = None;
            }
        }
    }
}

/// 既定のスピーカーを開く。戻り値は出力と、その速さ（モノラルの声を全チャンネルに同じに流す）
fn open_output(queue: Queue) -> Result<(cpal::Stream, u32), String> {
    let host = cpal::default_host();
    let dev = host.default_output_device().ok_or("スピーカーが見つかりません")?;
    let cfg = dev.default_output_config().map_err(|e| e.to_string())?;
    let (rate, ch) = (cfg.sample_rate(), usize::from(cfg.channels().max(1)));
    let err = |e: cpal::Error| tracing::warn!("声: 再生の途中で: {e}");
    let stream = match cfg.sample_format() {
        cpal::SampleFormat::F32 => dev.build_output_stream::<f32, _, _>(
            cfg.config(),
            move |d: &mut [f32], _| {
                let mut q = queue.lock().unwrap_or_else(|e| e.into_inner());
                for frame in d.chunks_mut(ch) {
                    let s = q.pop_front().unwrap_or(0.0);
                    frame.fill(s);
                }
            },
            err,
            None,
        ),
        cpal::SampleFormat::I16 => dev.build_output_stream::<i16, _, _>(
            cfg.config(),
            move |d: &mut [i16], _| {
                let mut q = queue.lock().unwrap_or_else(|e| e.into_inner());
                for frame in d.chunks_mut(ch) {
                    let s = q.pop_front().unwrap_or(0.0);
                    frame.fill((s.clamp(-1.0, 1.0) * 32767.0) as i16);
                }
            },
            err,
            None,
        ),
        f => return Err(format!("このスピーカーの形（{f}）には対応していません")),
    }
    .map_err(|e| e.to_string())?;
    stream.play().map_err(|e| e.to_string())?;
    Ok((stream, rate))
}
