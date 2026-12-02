//! 声の部品を子プロセスで動かす（仕様書 5・14 章）。どちらも `127.0.0.1` の空いている番号で、窓を出さずに起こす。
//!
//! - 聞き取り：whisper.cpp の `whisper-server`。既定は CUDA の版（GPU）。GPU の空きが 1GB を切っている・CUDA の版がない・
//!   設定で GPU を切ったときは CPU の版で起こす（1 回約 17 秒かかるので、遅いと知らせる。M3-0）
//! - 読み上げ：VOICEVOX エンジン（CPU の版）
//! - 使うときに起こし、5 分使わなければ止める（Kiln・ComfyUI と GPU を分けるため）。Altair が落ちても残らないよう Windows の Job に入れる
//! - 記録は `<声の部品>\whisper.log`・`voicevox.log`（起動ごとに書き直す）

use serde::Serialize;
use serde_json::Value;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::Arc;
use std::sync::atomic::{AtomicI64, Ordering};
use std::time::Duration;
use tokio::process::{Child, Command};
use tokio::sync::Mutex;

/// 聞き取りのモデル（M3-0 で決めた）
pub const STT_MODEL: &str = "ggml-kotoba-whisper-v2.0-q5_0.bin";
/// 声のあるところだけを聞き取りに回す Silero VAD（tools/m3/setup-voice.mjs が置く）
pub const VAD_MODEL: &str = "ggml-silero-v6.2.0.bin";

/// whisper-server に渡す VAD の引数（モデルがなければ付けない）。
/// whisper は雑音やほぼ無音の音から「ごめん」「ごちそう」などの言葉を作ってしまうので、声のない区切りは聞き取らずに空にする
/// （2026-12-01。続けて聞く 6 秒の間に、黙っていても「ごめん」と話したことになった）。
/// 短い返事（「うん」「いいえ」）を落とさないよう、感度は高め（閾値 0.15・最短 30ms・前後に 250ms 足す）にした。
/// 合成の声と作った雑音で比べると、雑音 4 種はどれも空になり、短い返事 5 つはどれも残った
pub fn vad_args(model: &Path) -> Vec<String> {
    if !model.is_file() {
        return Vec::new();
    }
    [
        "--vad",
        "-vm",
        &model.to_string_lossy(),
        "-vt",
        "0.15",
        "-vspd",
        "30",
        "-vp",
        "250",
    ]
    .map(String::from)
    .to_vec()
}
/// GPU で起こすのに要る空き（MB）。whisper-server は約 0.85GB 使う
const GPU_FREE_MB: u64 = 1024;
/// 使わなければ止めるまで
pub const IDLE_MS: i64 = 5 * 60 * 1000;
#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// whisper が無音や雑音に返しがちな決まり文句（聞き取れなかったとみなす）
const HALLUCINATIONS: [&str; 6] = [
    "ご視聴ありがとうございました",
    "ご清聴ありがとうございました",
    "チャンネル登録",
    "お疲れ様でした",
    "字幕",
    "(音楽)",
];

struct Proc {
    child: Child,
    url: String,
    gpu: bool,
    /// 起こしてから空で 1 回流して温めたか
    primed: std::sync::atomic::AtomicBool,
    #[cfg(windows)]
    _job: Option<crate::opencode::job::Job>,
}

/// 部品が置いてあるか
#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Installed {
    pub whisper_gpu: bool,
    pub whisper_cpu: bool,
    pub model: bool,
    pub voicevox: bool,
}

impl Installed {
    pub fn ready(&self) -> bool {
        (self.whisper_gpu || self.whisper_cpu) && self.model && self.voicevox
    }
}

/// 部品の様子（画面に出す）
#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EngineStatus {
    pub whisper: bool,
    /// 聞き取りを GPU で動かしているか（動いていなければ None）
    pub whisper_gpu: Option<bool>,
    pub voicevox: bool,
}

pub struct Engines {
    /// 声の部品の場所（`.ksanhub\Altair\voice`）。None なら起こさない
    dir: std::sync::RwLock<Option<PathBuf>>,
    /// テストで、起こす代わりに使う宛先（聞き取り・読み上げ）
    fixed: std::sync::RwLock<Option<(String, String)>>,
    whisper: Mutex<Option<Proc>>,
    voicevox: Mutex<Option<Proc>>,
    last_used: AtomicI64,
    http: reqwest::Client,
    /// 先に始めた聞き取り（録った声の印と、その結果）。話し終わりを待つ間に始め、同じ声なら使う
    ahead: std::sync::Mutex<Option<(u64, Arc<tokio::sync::OnceCell<Heard>>)>>,
}

/// 聞き取りの結果（文・GPU を使ったか・確からしさ）
pub type Heard = Result<(String, bool, Option<f32>), String>;

fn wav_key(wav: &[u8]) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    wav.hash(&mut h);
    h.finish()
}

impl Default for Engines {
    fn default() -> Self {
        Self {
            dir: Default::default(),
            fixed: Default::default(),
            whisper: Mutex::new(None),
            voicevox: Mutex::new(None),
            last_used: AtomicI64::new(0),
            http: reqwest::Client::builder()
                .no_proxy()
                .connect_timeout(Duration::from_secs(3))
                .build()
                .unwrap_or_default(),
            ahead: std::sync::Mutex::new(None),
        }
    }
}

fn free_port() -> std::io::Result<u16> {
    Ok(
        std::net::TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, 0))?
            .local_addr()?
            .port(),
    )
}

fn threads() -> usize {
    std::thread::available_parallelism()
        .map(|n| (n.get() / 2).clamp(1, 6))
        .unwrap_or(4)
}

/// GPU の空き（MB）。nvidia-smi がなければ None
fn gpu_free_mb() -> Option<u64> {
    let mut c = std::process::Command::new("nvidia-smi");
    c.args(["--query-gpu=memory.free", "--format=csv,noheader,nounits"])
        .stdin(Stdio::null())
        .stderr(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        c.creation_flags(CREATE_NO_WINDOW);
    }
    let out = c.output().ok()?;
    String::from_utf8_lossy(&out.stdout)
        .lines()
        .next()?
        .trim()
        .parse()
        .ok()
}

impl Engines {
    pub fn set_dir(&self, dir: Option<PathBuf>) {
        *self.dir.write().unwrap_or_else(|e| e.into_inner()) = dir;
    }

    pub fn dir(&self) -> Option<PathBuf> {
        self.dir.read().unwrap_or_else(|e| e.into_inner()).clone()
    }

    /// テスト：子プロセスを起こさず、決めた宛先を使う
    pub fn use_fixed(&self, stt: &str, tts: &str) {
        *self.fixed.write().unwrap_or_else(|e| e.into_inner()) = Some((
            stt.trim_end_matches('/').into(),
            tts.trim_end_matches('/').into(),
        ));
    }

    fn fixed(&self) -> Option<(String, String)> {
        self.fixed.read().unwrap_or_else(|e| e.into_inner()).clone()
    }

    pub fn installed(&self) -> Installed {
        if self.fixed().is_some() {
            return Installed {
                whisper_gpu: true,
                whisper_cpu: true,
                model: true,
                voicevox: true,
            };
        }
        let Some(d) = self.dir() else {
            return Installed::default();
        };
        Installed {
            whisper_gpu: d
                .join("whisper")
                .join("cuda")
                .join("whisper-server.exe")
                .is_file(),
            whisper_cpu: d
                .join("whisper")
                .join("x64")
                .join("whisper-server.exe")
                .is_file(),
            model: d.join("models").join(STT_MODEL).is_file(),
            voicevox: d.join("voicevox").join("run.exe").is_file(),
        }
    }

    pub async fn status(&self) -> EngineStatus {
        let w = self.whisper.lock().await;
        let v = self.voicevox.lock().await;
        let fixed = self.fixed().is_some();
        EngineStatus {
            whisper: fixed || w.is_some(),
            whisper_gpu: w.as_ref().map(|p| p.gpu),
            voicevox: fixed || v.is_some(),
        }
    }

    fn touch(&self) {
        self.last_used.store(crate::now_ms(), Ordering::Relaxed);
    }

    /// 聞き取りの宛先（止まっていれば起こす）と、GPU で動いているか
    async fn whisper_url(&self, want_gpu: bool) -> Result<(String, bool), String> {
        self.touch();
        if let Some((stt, _)) = self.fixed() {
            return Ok((stt, want_gpu));
        }
        let mut slot = self.whisper.lock().await;
        if let Some(p) = slot.as_mut() {
            if p.child.try_wait().ok().flatten().is_none() {
                return Ok((p.url.clone(), p.gpu));
            }
            tracing::warn!("声: whisper-server が止まっていたので起こし直します");
            *slot = None;
        }
        let dir = self.dir().ok_or("声の部品の場所が決まっていません")?;
        let inst = self.installed();
        if !inst.model || !(inst.whisper_gpu || inst.whisper_cpu) {
            return Err("聞き取りの部品（whisper.cpp とモデル）が置かれていません".into());
        }
        let gpu = want_gpu && inst.whisper_gpu && gpu_free_mb().is_some_and(|mb| mb >= GPU_FREE_MB);
        if want_gpu && !gpu {
            tracing::warn!(
                "声: GPU が使えない（空きが足りない・CUDA の版がない）ので、聞き取りを CPU で動かします（遅くなります）"
            );
        }
        let exe_dir = dir.join("whisper").join(if gpu {
            "cuda"
        } else if inst.whisper_cpu {
            "x64"
        } else {
            "cuda"
        });
        let port = free_port().map_err(|e| format!("空いている番号がありません: {e}"))?;
        let model = dir.join("models").join(STT_MODEL);
        // GPU で動かすときは CPU のスレッドを 2 つにする（読み上げの VOICEVOX と CPU を取り合わないため。M3-6）
        let t = if gpu { 2 } else { threads() };
        let mut args: Vec<String> = vec![
            "-m".into(),
            model.to_string_lossy().into(),
            "-l".into(),
            "ja".into(),
            "-t".into(),
            t.to_string(),
        ];
        args.extend(["--host", "127.0.0.1", "--port"].map(String::from));
        args.push(port.to_string());
        args.push("-nt".into());
        if !gpu {
            args.push("-ng".into());
        }
        args.extend(vad_args(&dir.join("models").join(VAD_MODEL)));
        let url = format!("http://127.0.0.1:{port}");
        let p = spawn(
            &exe_dir.join("whisper-server.exe"),
            &args,
            &exe_dir,
            &dir.join("whisper.log"),
            url.clone(),
            gpu,
        )?;
        *slot = Some(p);
        if let Err(e) = self
            .wait_ready(&format!("{url}/"), Duration::from_secs(60))
            .await
        {
            *slot = None;
            return Err(format!(
                "whisper-server が起きません（{e}）。記録は whisper.log"
            ));
        }
        tracing::info!(
            "声: whisper-server を起こしました（{}）",
            if gpu { "GPU" } else { "CPU" }
        );
        Ok((url, gpu))
    }

    async fn voicevox_url(&self) -> Result<String, String> {
        self.touch();
        if let Some((_, tts)) = self.fixed() {
            return Ok(tts);
        }
        let mut slot = self.voicevox.lock().await;
        if let Some(p) = slot.as_mut() {
            if p.child.try_wait().ok().flatten().is_none() {
                return Ok(p.url.clone());
            }
            tracing::warn!("声: VOICEVOX が止まっていたので起こし直します");
            *slot = None;
        }
        let dir = self.dir().ok_or("声の部品の場所が決まっていません")?;
        if !self.installed().voicevox {
            return Err("読み上げの部品（VOICEVOX エンジン）が置かれていません".into());
        }
        let exe_dir = dir.join("voicevox");
        let port = free_port().map_err(|e| format!("空いている番号がありません: {e}"))?;
        let args: Vec<String> = vec![
            "--host".into(),
            "127.0.0.1".into(),
            "--port".into(),
            port.to_string(),
            "--cpu_num_threads".into(),
            threads().to_string(),
        ];
        let url = format!("http://127.0.0.1:{port}");
        let p = spawn(
            &exe_dir.join("run.exe"),
            &args,
            &exe_dir,
            &dir.join("voicevox.log"),
            url.clone(),
            false,
        )?;
        *slot = Some(p);
        if let Err(e) = self
            .wait_ready(&format!("{url}/version"), Duration::from_secs(90))
            .await
        {
            *slot = None;
            return Err(format!("VOICEVOX が起きません（{e}）。記録は voicevox.log"));
        }
        tracing::info!("声: VOICEVOX を起こしました");
        Ok(url)
    }

    async fn wait_ready(&self, url: &str, limit: Duration) -> Result<(), String> {
        let until = tokio::time::Instant::now() + limit;
        loop {
            if let Ok(r) = self
                .http
                .get(url)
                .timeout(Duration::from_secs(2))
                .send()
                .await
                && (r.status().is_success() || r.status() == reqwest::StatusCode::NOT_FOUND)
            {
                return Ok(());
            }
            if tokio::time::Instant::now() > until {
                return Err("待ちきれません".into());
            }
            tokio::time::sleep(Duration::from_millis(200)).await;
        }
    }

    /// 読み上げの部品を起こしておく
    pub async fn warm_tts(&self) {
        match self.voicevox_url().await {
            Ok(_) => self.prime_tts().await,
            Err(e) => tracing::warn!("声: VOICEVOX を起こせません: {e}"),
        }
    }

    /// 使う前に起こしておく（話しかけたとき・画面を開いたとき。聞き取りの間に読み上げも起こす）。
    /// 起こしたばかりの部品は 1 回目が遅い（VOICEVOX の合成は約 2 秒）ので、空で 1 回ずつ流して温める
    pub async fn warm(&self, want_gpu: bool) {
        let (a, b) = tokio::join!(self.whisper_url(want_gpu), self.voicevox_url());
        if let Err(e) = a.as_ref().map(|_| ()).and(b.as_ref().map(|_| ())) {
            tracing::warn!("声: 部品を起こせません: {e}");
        }
        let stt = async {
            if a.is_ok() && take_prime(&self.whisper).await {
                let silence = super::audio::wav_pcm16(&[0; 4800], super::audio::STT_RATE);
                let _ = self.transcribe(silence, want_gpu).await;
            }
        };
        let tts = async {
            if b.is_ok() {
                self.prime_tts().await;
            }
        };
        tokio::join!(stt, tts);
    }

    async fn prime_tts(&self) {
        if take_prime(&self.voicevox).await {
            let _ = self.synthesize("あ", 3, 1.0, 100).await;
        }
    }

    /// 16kHz・モノラルの WAV を文字にする。戻り値は文字と、GPU で聞き取ったか
    pub async fn transcribe(&self, wav: Vec<u8>, want_gpu: bool) -> Result<(String, bool), String> {
        self.transcribe_scored(wav, want_gpu)
            .await
            .map(|(t, g, _)| (t, g))
    }

    /// 聞き取り、確からしさ（区切りごとの `avg_logprob` のいちばん低いもの。区切りがなければ None）も返す
    /// 話し終わりを待つ間に、ここまでの声を先に聞き取っておく（2026-12-01：話し終えてから声が出るまでが 4.2 秒で、
    /// 目標の 3 秒に届かない）。話し終わったときの声が同じなら `transcribe_scored` がこの結果を使う。違えば捨てる
    pub async fn transcribe_ahead(&self, wav: Vec<u8>, want_gpu: bool) {
        let cell = Arc::new(tokio::sync::OnceCell::new());
        *self.ahead.lock().unwrap_or_else(|e| e.into_inner()) = Some((wav_key(&wav), cell.clone()));
        let _ = cell
            .get_or_init(|| self.transcribe_now(wav, want_gpu))
            .await;
    }

    pub async fn transcribe_scored(&self, wav: Vec<u8>, want_gpu: bool) -> Heard {
        let key = wav_key(&wav);
        let ahead = self
            .ahead
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .take()
            .filter(|(k, _)| *k == key)
            .map(|(_, c)| c);
        if let Some(cell) = ahead {
            return cell
                .get_or_init(|| self.transcribe_now(wav, want_gpu))
                .await
                .clone();
        }
        self.transcribe_now(wav, want_gpu).await
    }

    async fn transcribe_now(&self, wav: Vec<u8>, want_gpu: bool) -> Heard {
        let (url, gpu) = self.whisper_url(want_gpu).await?;
        let part = reqwest::multipart::Part::bytes(wav)
            .file_name("voice.wav")
            .mime_str("audio/wav")
            .map_err(|e| e.to_string())?;
        let form = reqwest::multipart::Form::new()
            .part("file", part)
            .text("response_format", "verbose_json")
            .text("temperature", "0");
        let r = self
            .http
            .post(format!("{url}/inference"))
            .multipart(form)
            .timeout(Duration::from_secs(120))
            .send()
            .await
            .map_err(|e| format!("聞き取りの部品につながりません: {e}"))?;
        if !r.status().is_success() {
            return Err(format!("聞き取りに失敗しました（{}）", r.status().as_u16()));
        }
        let v: Value = r
            .json()
            .await
            .map_err(|e| format!("聞き取りの答えを読めません: {e}"))?;
        self.touch();
        Ok((
            clean_transcript(v["text"].as_str().unwrap_or("")),
            gpu,
            min_logprob(&v),
        ))
    }

    /// 文を声にする（24kHz の WAV）。volume は声の大きさの % （100 がそのまま）
    pub async fn synthesize(
        &self,
        text: &str,
        speaker: u32,
        speed: f32,
        volume: u32,
    ) -> Result<Vec<u8>, String> {
        // 英語の言葉を読み仮名に（README を 1 文字ずつ読まないように）
        let spoken = super::reading::for_speech(text);
        let text = spoken.as_str();
        let url = self.voicevox_url().await?;
        let q = self
            .http
            .post(format!("{url}/audio_query"))
            .query(&[("speaker", speaker.to_string()), ("text", text.to_string())])
            .timeout(Duration::from_secs(30))
            .send()
            .await
            .map_err(|e| format!("読み上げの部品につながりません: {e}"))?;
        if !q.status().is_success() {
            return Err(format!(
                "読み上げの準備に失敗しました（{}）",
                q.status().as_u16()
            ));
        }
        let mut query: Value = q.json().await.map_err(|e| e.to_string())?;
        query["speedScale"] = serde_json::json!(speed);
        query["volumeScale"] = serde_json::json!(f64::from(volume.clamp(10, 150)) / 100.0);
        let s = self
            .http
            .post(format!("{url}/synthesis"))
            .query(&[("speaker", speaker.to_string())])
            .json(&query)
            .timeout(Duration::from_secs(60))
            .send()
            .await
            .map_err(|e| format!("読み上げの部品につながりません: {e}"))?;
        if !s.status().is_success() {
            return Err(format!("読み上げに失敗しました（{}）", s.status().as_u16()));
        }
        self.touch();
        Ok(s.bytes().await.map_err(|e| e.to_string())?.to_vec())
    }

    /// VOICEVOX のキャラクターとスタイル（`/speakers` のまま）
    pub async fn speakers(&self) -> Result<Value, String> {
        let url = self.voicevox_url().await?;
        let r = self
            .http
            .get(format!("{url}/speakers"))
            .timeout(Duration::from_secs(30))
            .send()
            .await
            .map_err(|e| e.to_string())?;
        if !r.status().is_success() {
            return Err(format!(
                "キャラクターの一覧を読めません（{}）",
                r.status().as_u16()
            ));
        }
        r.json().await.map_err(|e| e.to_string())
    }

    /// しばらく使っていなければ止める
    pub async fn stop_idle(&self, idle_ms: i64) {
        if crate::now_ms() - self.last_used.load(Ordering::Relaxed) >= idle_ms {
            let stopped = self.whisper.lock().await.take().is_some()
                | self.voicevox.lock().await.take().is_some();
            if stopped {
                tracing::info!("声: しばらく使わなかったので部品を止めました");
            }
        }
    }

    pub async fn stop_all(&self) {
        self.whisper.lock().await.take();
        self.voicevox.lock().await.take();
    }
}

fn spawn(
    exe: &Path,
    args: &[String],
    cwd: &Path,
    log: &Path,
    url: String,
    gpu: bool,
) -> Result<Proc, String> {
    let out =
        std::fs::File::create(log).map_err(|e| format!("{} を作れません: {e}", log.display()))?;
    let err = out.try_clone().map_err(|e| e.to_string())?;
    let mut c = Command::new(exe);
    c.args(args)
        .current_dir(cwd)
        .stdin(Stdio::null())
        .stdout(Stdio::from(out))
        .stderr(Stdio::from(err))
        .kill_on_drop(true);
    // whisper.cpp（OpenMP）が仕事のあとに CPU を回して待たないようにする（読み上げが遅れるため）
    c.env("OMP_WAIT_POLICY", "PASSIVE");
    #[cfg(windows)]
    c.creation_flags(CREATE_NO_WINDOW);
    let child = c
        .spawn()
        .map_err(|e| format!("{} を起こせません: {e}", exe.display()))?;
    #[cfg(windows)]
    let job = crate::opencode::job::Job::kill_on_close()
        .filter(|j| child.raw_handle().is_some_and(|h| j.assign(h)));
    Ok(Proc {
        child,
        url,
        gpu,
        primed: std::sync::atomic::AtomicBool::new(false),
        #[cfg(windows)]
        _job: job,
    })
}

/// まだ温めていない部品なら印を付けて true（温めるのは 1 回だけ）
async fn take_prime(slot: &Mutex<Option<Proc>>) -> bool {
    slot.lock()
        .await
        .as_ref()
        .is_some_and(|p| !p.primed.swap(true, Ordering::Relaxed))
}

/// 聞き取った文を整える（前後の空白と、無音に返しがちな決まり文句を除く）
/// whisper-server の verbose_json の区切りの `avg_logprob` のいちばん低いもの
pub fn min_logprob(v: &Value) -> Option<f32> {
    v["segments"]
        .as_array()?
        .iter()
        .filter_map(|s| s["avg_logprob"].as_f64())
        .map(|x| x as f32)
        .reduce(f32::min)
}

pub fn clean_transcript(text: &str) -> String {
    let t = text.split_whitespace().collect::<Vec<_>>().join(" ");
    let bare: String = t.chars().filter(|c| !"。、.!！?？ ".contains(*c)).collect();
    if bare.is_empty()
        || HALLUCINATIONS.iter().any(|h| {
            bare == *h || (bare.contains(h) && bare.chars().count() <= h.chars().count() + 4)
        })
    {
        return String::new();
    }
    t
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn vad_のモデルがあれば_声のない区切りを聞き取らない引数を付ける() {
        let d = tempfile::tempdir().unwrap();
        let m = d.path().join(VAD_MODEL);
        assert!(vad_args(&m).is_empty(), "モデルがなければ付けない");
        std::fs::write(&m, b"x").unwrap();
        let a = vad_args(&m);
        assert_eq!(a[0], "--vad");
        assert!(
            a.windows(2)
                .any(|w| w[0] == "-vm" && w[1] == m.to_string_lossy())
        );
        assert!(a.windows(2).any(|w| w[0] == "-vt" && w[1] == "0.15"));
    }

    #[test]
    fn 無音への決まり文句は聞き取れなかったことにする() {
        assert_eq!(clean_transcript("  ご視聴ありがとうございました。 "), "");
        assert_eq!(clean_transcript("。"), "");
        assert_eq!(
            clean_transcript(" ビルドが 終わったら 知らせて "),
            "ビルドが 終わったら 知らせて"
        );
        assert_eq!(
            clean_transcript("今日の作業はお疲れ様でしたと言ってから三件の作業を読み上げて"),
            "今日の作業はお疲れ様でしたと言ってから三件の作業を読み上げて"
        );
    }

    #[test]
    fn 置かれた部品を見分ける() {
        let dir = tempfile::tempdir().unwrap();
        let e = Engines::default();
        assert!(!e.installed().ready(), "場所が決まっていなければ使えない");
        e.set_dir(Some(dir.path().to_path_buf()));
        assert!(!e.installed().ready());
        for f in [
            "whisper/x64/whisper-server.exe",
            &format!("models/{STT_MODEL}"),
            "voicevox/run.exe",
        ] {
            let p = dir.path().join(f);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, b"").unwrap();
        }
        let i = e.installed();
        assert!(i.ready() && i.whisper_cpu && !i.whisper_gpu);
    }

    #[test]
    fn 区切りの確からしさのいちばん低いものを読む() {
        let v = serde_json::json!({"text": "待って", "segments": [{"avg_logprob": -0.07}, {"avg_logprob": -0.6}]});
        assert_eq!(min_logprob(&v), Some(-0.6));
        assert_eq!(min_logprob(&serde_json::json!({"text": ""})), None);
    }
}
