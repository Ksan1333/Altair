//! 音の下ごしらえ（Tauri に依存しない。録音そのものは src-tauri）：WAV の読み書き・16kHz への変換・話し終わりの見分け。
//!
//! 話し終わりは音の大きさで見分ける（M3-1 で決めた）。whisper.cpp の Silero VAD は送ったファイルの中の無音を除くだけで、
//! 録りながら区切りを決める用ではないため。周りの音の大きさ（床）を覚え、それより十分大きい音が続いたら話し始め、
//! 話し始めてから無音が 0.8 秒続いたら話し終わりとする。

/// 聞き取り（whisper.cpp）に渡す音の速さ
pub const STT_RATE: u32 = 16_000;
/// 話し終わりとみなす無音の長さの既定（仕様書 5 章。設定の「話し終わりの待ち」で 0.6〜2.0 秒に変えられる。2026-12-01 に「話している途中で話し始める」
/// 「会話の途中で切れる」と言われて 0.8 秒から 1.2 秒にした）
pub const END_SILENCE_MS: u32 = 1_200;
/// 呼びかけを待つときの区切りの無音（「アルタイル、」のあとの間で切らないよう、少し長くする）
pub const WAKE_SILENCE_MS: u32 = 1_500;
/// 返事のあとに続けて聞くとき、話し始めるのを待つ長さ
pub const FOLLOW_WAIT_MS: u32 = 6_000;
/// 1 回に録る長さの上限
pub const MAX_SPEECH_MS: u32 = 30_000;
/// 話しかけてから、話し始めるのを待つ長さ
pub const START_WAIT_MS: u32 = 8_000;

/// 16bit・モノラルの WAV にする
pub fn wav_pcm16(samples: &[i16], rate: u32) -> Vec<u8> {
    let data_len = (samples.len() * 2) as u32;
    let mut out = Vec::with_capacity(44 + data_len as usize);
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&(36 + data_len).to_le_bytes());
    out.extend_from_slice(b"WAVEfmt ");
    out.extend_from_slice(&16u32.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes()); // PCM
    out.extend_from_slice(&1u16.to_le_bytes()); // モノラル
    out.extend_from_slice(&rate.to_le_bytes());
    out.extend_from_slice(&(rate * 2).to_le_bytes());
    out.extend_from_slice(&2u16.to_le_bytes());
    out.extend_from_slice(&16u16.to_le_bytes());
    out.extend_from_slice(b"data");
    out.extend_from_slice(&data_len.to_le_bytes());
    for s in samples {
        out.extend_from_slice(&s.to_le_bytes());
    }
    out
}

/// 読んだ WAV（16bit の PCM だけ）
#[derive(Debug, Clone, PartialEq)]
pub struct Pcm {
    pub rate: u32,
    pub channels: u16,
    /// チャンネルを交互に並べたもの
    pub samples: Vec<i16>,
}

impl Pcm {
    /// 長さ（ミリ秒）
    pub fn duration_ms(&self) -> u64 {
        if self.rate == 0 || self.channels == 0 {
            return 0;
        }
        self.samples.len() as u64 * 1000 / (u64::from(self.rate) * u64::from(self.channels))
    }
}

/// 16bit の PCM の WAV を読む。ほかの形なら None
pub fn read_wav(bytes: &[u8]) -> Option<Pcm> {
    if bytes.len() < 12 || &bytes[0..4] != b"RIFF" || &bytes[8..12] != b"WAVE" {
        return None;
    }
    let mut pos = 12;
    let (mut rate, mut channels, mut bits) = (0u32, 0u16, 0u16);
    while pos + 8 <= bytes.len() {
        let id = &bytes[pos..pos + 4];
        let len = u32::from_le_bytes(bytes[pos + 4..pos + 8].try_into().ok()?) as usize;
        let body = pos + 8;
        let end = body.checked_add(len)?.min(bytes.len());
        if id == b"fmt " && end - body >= 16 {
            let fmt = u16::from_le_bytes([bytes[body], bytes[body + 1]]);
            channels = u16::from_le_bytes([bytes[body + 2], bytes[body + 3]]);
            rate = u32::from_le_bytes(bytes[body + 4..body + 8].try_into().ok()?);
            bits = u16::from_le_bytes([bytes[body + 14], bytes[body + 15]]);
            if fmt != 1 && fmt != 0xFFFE {
                return None;
            }
        } else if id == b"data" {
            if bits != 16 || channels == 0 || rate == 0 {
                return None;
            }
            let samples = bytes[body..end]
                .as_chunks::<2>()
                .0
                .iter()
                .map(|c| i16::from_le_bytes(*c))
                .collect();
            return Some(Pcm {
                rate,
                channels,
                samples,
            });
        }
        pos = body + len + (len & 1);
    }
    None
}

/// チャンネルを混ぜてモノラルにする（f32 は -1〜1）
pub fn downmix(interleaved: &[f32], channels: u16) -> Vec<f32> {
    let ch = usize::from(channels.max(1));
    interleaved
        .chunks(ch)
        .map(|f| f.iter().sum::<f32>() / f.len() as f32)
        .collect()
}

/// 速さを変える（線形の補間。声の聞き取りには足りる）
pub fn resample(input: &[f32], from: u32, to: u32) -> Vec<f32> {
    if from == to || input.is_empty() || from == 0 || to == 0 {
        return input.to_vec();
    }
    let n = (input.len() as u64 * u64::from(to) / u64::from(from)) as usize;
    let step = f64::from(from) / f64::from(to);
    (0..n)
        .map(|i| {
            let x = i as f64 * step;
            let j = x.floor() as usize;
            let t = (x - j as f64) as f32;
            let a = input[j.min(input.len() - 1)];
            let b = input[(j + 1).min(input.len() - 1)];
            a + (b - a) * t
        })
        .collect()
}

pub fn to_i16(samples: &[f32]) -> Vec<i16> {
    samples
        .iter()
        .map(|s| (s.clamp(-1.0, 1.0) * 32767.0) as i16)
        .collect()
}

/// 話し終わりを見分けた結果
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Endpoint {
    /// まだ録る
    Listening,
    /// 話し終わった（話し始めから終わりまでを使う）
    Done,
    /// 話し始めないまま待ちきれなかった
    NoSpeech,
    /// 長すぎたので切った（そこまでを使う）
    TooLong,
}

/// 16kHz・モノラルの音を 20ms ずつ受けて、話し始めと話し終わりを決める
#[derive(Debug, Clone)]
pub struct Endpointer {
    frame: Vec<f32>,
    /// 周りの音の大きさ（RMS）。静かなときに少しずつ合わせる
    floor: f32,
    loud_frames: u32,
    speaking: bool,
    silence_ms: u32,
    elapsed_ms: u32,
    speech_ms: u32,
    /// 録った音（話し始める少し前から）
    kept: Vec<f32>,
    /// 話し始める前の 0.3 秒（頭の音を切らないため）
    pre: std::collections::VecDeque<f32>,
    /// 話し終わりとみなす無音の長さ
    end_ms: u32,
    /// 話し始めるのを待つ長さ
    start_wait_ms: u32,
    /// 話し始めたあと、小さめの声も話し続けているとみなすか（録音では入。呼びかけ・割り込みの見張りでは切：
    /// スピーカーの Altair の声で区切りが来なくなり、割り込めなかった。2026-12-01）
    lenient: bool,
}

const FRAME: usize = (STT_RATE / 50) as usize; // 20ms
const PRE_ROLL: usize = (STT_RATE * 3 / 10) as usize;
/// これより小さい音は、床がどれほど静かでも声とみなさない
const MIN_SPEECH_RMS: f32 = 0.012;
/// 話し始めたあと、これより大きければ話し続けているとみなす
const MIN_KEEP_RMS: f32 = 0.006;
const CALIBRATE_MS: u32 = 200;

impl Default for Endpointer {
    fn default() -> Self {
        Self {
            frame: Vec::with_capacity(FRAME),
            floor: 0.004,
            loud_frames: 0,
            speaking: false,
            silence_ms: 0,
            elapsed_ms: 0,
            speech_ms: 0,
            kept: Vec::new(),
            pre: std::collections::VecDeque::with_capacity(PRE_ROLL),
            end_ms: END_SILENCE_MS,
            start_wait_ms: START_WAIT_MS,
            lenient: true,
        }
    }
}

impl Endpointer {
    /// 話し終わりの無音（ミリ秒。600〜2000 に収める）と、話し始めるのを待つ長さを決めて作る
    pub fn with(end_ms: u32, start_wait_ms: u32) -> Self {
        Self {
            end_ms: end_ms.clamp(600, 2_000),
            start_wait_ms,
            ..Self::default()
        }
    }

    /// 呼びかけ・割り込みの見張り用：話し始めと同じしきい値で区切る（小さな音を話し続けとみなさない）
    pub fn strict(mut self) -> Self {
        self.lenient = false;
        self
    }

    /// 途中から録音と同じ区切り方にする（読み上げを止めて、スピーカーの声がなくなったあと。2026-12-03）
    pub fn relax(&mut self) {
        self.lenient = true;
    }
}

/// 読み上げの途中で話し始めたら、すぐ止める（2026-12-03 ユーザーの希望「しゃべり始めたら即座に中断して聞き取りに。声に被らないで」）。
///
/// 読み上げている間に大きな音が 0.24 秒続いたら、まず読み上げを一時停止する（[`Gate::Pause`]）。
/// スピーカーの Altair の声をマイクが拾っただけなら、止めたとたんに音が消えるので、止めてから 0.12〜0.5 秒の間に
/// 大きな音がほとんどなければ読み上げを戻す（[`Gate::Resume`]）。音が続いていれば人の声とみなす（[`Gate::Confirmed`]）
#[derive(Debug, Default)]
pub struct BargeGate {
    frame: Vec<f32>,
    loud_ms: u32,
    /// 一時停止してからの時間と、その間の大きな音の長さ
    paused_ms: Option<u32>,
    loud_after_ms: u32,
    done: bool,
}

/// [`BargeGate`] の判断
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Gate {
    Keep,
    Pause,
    Resume,
    Confirmed,
}

/// 話し始めとみなす長さ・止めてから見る間（ミリ秒）
pub const BARGE_ONSET_MS: u32 = 240;
const BARGE_GRACE_MS: u32 = 120;
const BARGE_CHECK_MS: u32 = 500;
/// 止めたあと、この長さだけ大きな音があれば人の声
const BARGE_KEEP_MS: u32 = 120;

impl BargeGate {
    /// 16kHz・モノラルの音を足す。`floor` は周りの音の大きさ（[`Endpointer::level`]）、`playing` は読み上げている最中か
    /// `voice` は物音を引く部品が出した「人の声らしさ」（使わないときは 1.0）。低ければ、大きな音でも話し始めに数えない
    pub fn push(&mut self, samples: &[f32], floor: f32, playing: bool, voice: f32) -> Gate {
        let mut out = Gate::Keep;
        for &s in samples {
            self.frame.push(s);
            if self.frame.len() < FRAME {
                continue;
            }
            let rms = (self.frame.iter().map(|x| x * x).sum::<f32>() / FRAME as f32).sqrt();
            self.frame.clear();
            let g = self.on_frame(
                rms > (floor * 3.0).max(MIN_SPEECH_RMS) && voice >= VOICE_PROB,
                playing,
            );
            if g != Gate::Keep {
                out = g;
            }
        }
        out
    }

    fn on_frame(&mut self, loud: bool, playing: bool) -> Gate {
        if self.done {
            return Gate::Keep;
        }
        match self.paused_ms {
            None => {
                self.loud_ms = if loud && playing {
                    self.loud_ms + 20
                } else {
                    0
                };
                if self.loud_ms >= BARGE_ONSET_MS {
                    self.paused_ms = Some(0);
                    self.loud_after_ms = 0;
                    return Gate::Pause;
                }
                Gate::Keep
            }
            Some(t) => {
                let t = t + 20;
                self.paused_ms = Some(t);
                if loud && t > BARGE_GRACE_MS {
                    self.loud_after_ms += 20;
                }
                if t < BARGE_CHECK_MS {
                    return Gate::Keep;
                }
                if self.loud_after_ms >= BARGE_KEEP_MS {
                    self.done = true;
                    Gate::Confirmed
                } else {
                    self.paused_ms = None;
                    self.loud_ms = 0;
                    Gate::Resume
                }
            }
        }
    }

    /// 一時停止している最中か
    pub fn paused(&self) -> bool {
        self.paused_ms.is_some() && !self.done
    }
}

impl Endpointer {
    pub fn speaking(&self) -> bool {
        self.speaking
    }

    /// 今の音の大きさの目安（0〜1。画面のメーター用）
    pub fn level(&self) -> f32 {
        self.floor
    }

    /// 16kHz・モノラルの音を足す
    pub fn push(&mut self, samples: &[f32]) -> Endpoint {
        for &s in samples {
            self.frame.push(s);
            if self.frame.len() == FRAME {
                let r = self.on_frame();
                if r != Endpoint::Listening {
                    return r;
                }
            }
        }
        Endpoint::Listening
    }

    fn on_frame(&mut self) -> Endpoint {
        let frame = std::mem::take(&mut self.frame);
        let rms = (frame.iter().map(|s| s * s).sum::<f32>() / frame.len() as f32).sqrt();
        self.elapsed_ms += 20;
        // 初めの 0.2 秒は周りの音を測るだけ（そのあいだの最も静かな 20ms を床にする。頭の声は前の 0.3 秒として残る）
        if self.elapsed_ms <= CALIBRATE_MS {
            self.floor = if self.elapsed_ms == 20 {
                rms
            } else {
                self.floor.min(rms)
            }
            .max(0.002);
            self.keep_pre(&frame);
            self.frame = frame;
            self.frame.clear();
            return Endpoint::Listening;
        }
        let loud = rms > (self.floor * 3.0).max(MIN_SPEECH_RMS);
        if self.speaking {
            self.kept.extend_from_slice(&frame);
            self.speech_ms += 20;
            // 話し始めたあとは、小さめの声（語尾・言いよどみ）も話し続けているとみなす（始めるときより低いしきい値。
            // 2026-12-01 に「会話の途中で切れる」と言われた）。床は、はっきり静かなときだけ合わせる
            let still_talking = if self.lenient {
                rms > (self.floor * 1.8).max(MIN_KEEP_RMS)
            } else {
                loud
            };
            if still_talking {
                self.silence_ms = 0;
            } else {
                self.silence_ms += 20;
                if rms < self.floor * 1.3 {
                    self.floor = self.floor * 0.95 + rms * 0.05;
                }
            }
            if self.silence_ms >= self.end_ms {
                // 終わりの無音は 0.3 秒だけ残す
                let cut = ((self.silence_ms - 300) as usize * STT_RATE as usize / 1000)
                    .min(self.kept.len());
                self.kept.truncate(self.kept.len() - cut);
                return Endpoint::Done;
            }
            if self.speech_ms >= MAX_SPEECH_MS {
                return Endpoint::TooLong;
            }
        } else {
            self.keep_pre(&frame);
            if loud {
                self.loud_frames += 1;
                // 60ms 続いたら話し始め（短い物音では始めない）
                if self.loud_frames >= 3 {
                    self.speaking = true;
                    self.kept.extend(self.pre.drain(..));
                }
            } else {
                self.loud_frames = 0;
                self.floor = self.floor * 0.9 + rms * 0.1;
            }
            if self.elapsed_ms >= self.start_wait_ms {
                return Endpoint::NoSpeech;
            }
        }
        self.frame = frame;
        self.frame.clear();
        Endpoint::Listening
    }

    fn keep_pre(&mut self, frame: &[f32]) {
        for &s in frame {
            if self.pre.len() == PRE_ROLL {
                self.pre.pop_front();
            }
            self.pre.push_back(s);
        }
    }

    /// 話している途中の無音の長さ（ミリ秒）
    pub fn silence_ms(&self) -> u32 {
        if self.speaking { self.silence_ms } else { 0 }
    }

    /// 今ここで話し終わったとしたときの声（終わりの無音は 0.3 秒だけ残す）。このあと話さずに区切れば、
    /// `take_speech` と同じものになる（先に聞き取っておくため）
    pub fn speech_so_far(&self) -> Vec<f32> {
        let cut = (self.silence_ms.saturating_sub(300) as usize * STT_RATE as usize / 1000)
            .min(self.kept.len());
        self.kept[..self.kept.len() - cut].to_vec()
    }

    /// 録った声（16kHz・モノラル）。話し始めていなければ空
    pub fn take_speech(&mut self) -> Vec<f32> {
        std::mem::take(&mut self.kept)
    }
}

/// 口の開き方：声の大きさを step_ms ごとに 0〜100 にしたもの（いちばん大きい区切りを 100 にする）。
/// 画面の右下のキャラクターの口を、読み上げに合わせて動かす（2026-12-02 ユーザー希望「リップシンクぽいこと」）
pub fn mouth_levels(wav: &[u8], step_ms: u32) -> Vec<u8> {
    let Some(p) = read_wav(wav) else {
        return Vec::new();
    };
    let ch = usize::from(p.channels.max(1));
    let per = (p.rate as usize * step_ms as usize / 1000).max(1) * ch;
    let rms: Vec<f32> = p
        .samples
        .chunks(per)
        .map(|c| {
            (c.iter()
                .map(|&s| (f32::from(s) / 32768.0).powi(2))
                .sum::<f32>()
                / c.len().max(1) as f32)
                .sqrt()
        })
        .collect();
    let top = rms.iter().copied().fold(0.0_f32, f32::max);
    if top <= 0.0 {
        return vec![0; rms.len()];
    }
    // 小さな息の音では口を開けない（いちばん大きい区切りの 15% より小さければ 0）
    rms.iter()
        .map(|&r| {
            if r < top * 0.15 {
                0
            } else {
                ((r / top) * 100.0).round().clamp(0.0, 100.0) as u8
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tone(ms: u32, amp: f32) -> Vec<f32> {
        (0..STT_RATE * ms / 1000)
            .map(|i| amp * (i as f32 * 0.07).sin())
            .collect()
    }

    #[test]
    fn wav_を書いて読み戻せる() {
        let s: Vec<i16> = vec![0, 1000, -1000, i16::MAX, i16::MIN];
        let wav = wav_pcm16(&s, 16_000);
        assert_eq!(wav.len(), 44 + 10);
        let p = read_wav(&wav).unwrap();
        assert_eq!((p.rate, p.channels, p.samples), (16_000, 1, s));
        assert!(read_wav(b"RIFF0000WAVEjunk").is_none());
        assert!(read_wav(b"not a wav").is_none());
    }

    #[test]
    fn 速さの変換とモノラル() {
        let x: Vec<f32> = (0..48_000).map(|i| i as f32).collect();
        let y = resample(&x, 48_000, 16_000);
        assert_eq!(y.len(), 16_000);
        assert!((y[100] - 300.0).abs() < 1e-3);
        assert_eq!(downmix(&[1.0, 0.0, 0.5, 0.5], 2), vec![0.5, 0.5]);
    }

    #[test]
    fn 途中で先に取った声は_そのまま黙って区切った声と同じ() {
        let mut e = Endpointer::default();
        e.push(&tone(500, 0.0));
        e.push(&tone(1000, 0.3));
        assert_eq!(e.push(&tone(640, 0.0)), Endpoint::Listening);
        assert!(e.silence_ms() >= 600);
        let early = e.speech_so_far();
        assert_eq!(e.push(&tone(1000, 0.0)), Endpoint::Done);
        assert_eq!(early, e.take_speech());
    }

    #[test]
    fn 口の開き方は大きい所を_100_にし_小さな息は閉じる() {
        // 16kHz で 40 ms ずつ：大きい・半分・ごく小さい・無音
        let mut s: Vec<i16> = Vec::new();
        for amp in [16_000_i16, 8_000, 1_000, 0] {
            s.extend((0..640).map(|i| if i % 2 == 0 { amp } else { -amp }));
        }
        let lv = mouth_levels(&wav_pcm16(&s, 16_000), 40);
        assert_eq!(lv, vec![100, 50, 0, 0]);
        assert!(mouth_levels(b"not a wav", 40).is_empty());
    }

    #[test]
    fn 話して_決めた長さだけ黙ったら終わり() {
        let mut e = Endpointer::with(800, START_WAIT_MS);
        assert_eq!(e.push(&tone(500, 0.0)), Endpoint::Listening);
        assert_eq!(e.push(&tone(1500, 0.3)), Endpoint::Listening);
        assert!(e.speaking());
        assert_eq!(
            e.push(&tone(700, 0.0)),
            Endpoint::Listening,
            "0.7 秒ではまだ"
        );
        assert_eq!(e.push(&tone(200, 0.0)), Endpoint::Done);
        // 既定の 1.2 秒なら、1.1 秒の間では切らない（話している途中の間）
        let mut d = Endpointer::default();
        d.push(&tone(500, 0.0));
        d.push(&tone(1000, 0.3));
        assert_eq!(d.push(&tone(1100, 0.0)), Endpoint::Listening);
        assert_eq!(
            d.push(&tone(1000, 0.3)),
            Endpoint::Listening,
            "続けて話せば続く"
        );
        // 話し始めたあとは、始めるには小さすぎる声（語尾）でも続いているとみなす
        assert_eq!(
            d.push(&tone(1500, 0.009)),
            Endpoint::Listening,
            "小さな語尾では切らない"
        );
        assert_eq!(d.push(&tone(1200, 0.0)), Endpoint::Done);
        // 見張り用は、小さな音を話し続けとみなさない
        let mut s = Endpointer::default().strict();
        s.push(&tone(500, 0.0));
        s.push(&tone(1000, 0.3));
        assert_eq!(
            s.push(&tone(1500, 0.009)),
            Endpoint::Done,
            "見張りは小さな音で区切る"
        );
        // 返事のあとに続けて聞くときは、6 秒で待つのをやめる
        let mut f = Endpointer::with(1000, FOLLOW_WAIT_MS);
        assert_eq!(f.push(&tone(FOLLOW_WAIT_MS, 0.0)), Endpoint::NoSpeech);
        let speech = e.take_speech();
        // 頭の 0.3 秒 ＋ 声 1.5 秒 ＋ 終わりの 0.3 秒くらい
        let ms = speech.len() as u32 * 1000 / STT_RATE;
        assert!((1900..=2300).contains(&ms), "{ms} ms");
    }

    #[test]
    fn 短い物音では話し始めず_黙ったままなら待ちきれない() {
        let mut e = Endpointer::default();
        assert_eq!(e.push(&tone(300, 0.0)), Endpoint::Listening);
        assert_eq!(e.push(&tone(40, 0.5)), Endpoint::Listening);
        assert!(!e.speaking());
        assert_eq!(e.push(&tone(START_WAIT_MS, 0.0)), Endpoint::NoSpeech);
        assert!(e.take_speech().is_empty());
    }

    #[test]
    fn 長すぎたら切る() {
        let mut e = Endpointer::default();
        assert_eq!(e.push(&tone(300, 0.0)), Endpoint::Listening);
        assert_eq!(e.push(&tone(MAX_SPEECH_MS + 1000, 0.3)), Endpoint::TooLong);
    }

    #[test]
    fn 周りがうるさければ床が上がり_同じくらいの音では始めない() {
        let mut e = Endpointer::default();
        let noise: Vec<f32> = (0..STT_RATE * 2)
            .map(|i| if i % 2 == 0 { 0.02 } else { -0.02 })
            .collect();
        assert_eq!(e.push(&noise), Endpoint::Listening);
        assert!(!e.speaking(), "床 {:.4}", e.level());
        assert_eq!(e.push(&tone(300, 0.4)), Endpoint::Listening);
        assert!(e.speaking());
    }
}

#[cfg(test)]
mod barge_tests {
    use super::*;

    fn tone(ms: u32, amp: f32) -> Vec<f32> {
        (0..(STT_RATE * ms / 1000))
            .map(|i| amp * ((i as f32) * 0.3).sin())
            .collect()
    }

    #[test]
    fn 読み上げ中に話し始めたら止め_声が続けば人の声とみなす() {
        let mut g = BargeGate::default();
        // 短い物音では止めない
        assert_eq!(g.push(&tone(100, 0.2), 0.004, true, 1.0), Gate::Keep);
        assert_eq!(g.push(&tone(100, 0.0), 0.004, true, 1.0), Gate::Keep);
        // 0.24 秒続いたら止める
        assert_eq!(g.push(&tone(260, 0.2), 0.004, true, 1.0), Gate::Pause);
        assert!(g.paused());
        // 止めても声が続く → 人の声
        assert_eq!(g.push(&tone(500, 0.2), 0.004, false, 1.0), Gate::Confirmed);
        assert!(!g.paused());
        // 決めたあとは何も言わない
        assert_eq!(g.push(&tone(500, 0.2), 0.004, true, 1.0), Gate::Keep);
    }

    #[test]
    fn 止めたとたんに消える音はスピーカーの声とみなして戻す() {
        let mut g = BargeGate::default();
        assert_eq!(g.push(&tone(260, 0.2), 0.004, true, 1.0), Gate::Pause);
        // 止めた直後の 0.1 秒だけ残り、あとは静か
        let mut after = tone(100, 0.2);
        after.extend(tone(450, 0.0));
        assert_eq!(g.push(&after, 0.004, false, 1.0), Gate::Resume);
        assert!(!g.paused());
        // 読み上げていないときは止めない
        assert_eq!(g.push(&tone(400, 0.2), 0.004, false, 1.0), Gate::Keep);
    }
}

/// マイクの音から物音（キーボードを打つ音・ファンなど）を引く（2026-12-03 ユーザーの希望「キーボードのカタカタ音を拾う。
/// Discord のようなノイズ除去を」）。RNNoise（nnnoiseless。PC の中で動き、外へは送らない）を使う。
/// RNNoise は 48kHz・10 ミリ秒ごとなので、16kHz の音を 3 倍に伸ばして通し、3 つずつまとめて戻す（遅れは 10 ミリ秒まで）
pub struct Denoiser {
    state: Box<nnnoiseless::DenoiseState<'static>>,
    /// 48kHz に伸ばした、まだ通していない音（16 ビットの大きさ）
    pending: Vec<f32>,
    prev: f32,
    /// 最初の 1 枚は立ち上がりの雑音が乗るので捨てる
    primed: bool,
}

impl Default for Denoiser {
    fn default() -> Self {
        Self {
            state: nnnoiseless::DenoiseState::new(),
            pending: Vec::with_capacity(960),
            prev: 0.0,
            primed: false,
        }
    }
}

impl Denoiser {
    /// 16kHz・モノラルの音を通す。物音を引いた音（通し終えた分だけ）と、その中の「人の声らしさ」（0〜1 の最大。
    /// 1 枚も通し終えていなければ None）を返す
    pub fn push(&mut self, samples: &[f32]) -> (Vec<f32>, Option<f32>) {
        const N: usize = nnnoiseless::DenoiseState::FRAME_SIZE;
        for &s in samples {
            let (a, b) = (self.prev, s);
            self.pending.push((a + (b - a) / 3.0) * 32768.0);
            self.pending.push((a + (b - a) * 2.0 / 3.0) * 32768.0);
            self.pending.push(b * 32768.0);
            self.prev = s;
        }
        let mut out = Vec::with_capacity(samples.len());
        let mut voice: Option<f32> = None;
        let mut frame = [0.0f32; N];
        let mut at = 0;
        while self.pending.len() - at >= N {
            let p = self
                .state
                .process_frame(&mut frame, &self.pending[at..at + N]);
            at += N;
            if !self.primed {
                self.primed = true;
                out.extend(std::iter::repeat_n(0.0, N / 3));
                continue;
            }
            voice = Some(voice.map_or(p, |v: f32| v.max(p)));
            out.extend(
                frame
                    .as_chunks::<3>()
                    .0
                    .iter()
                    .map(|c| ((c[0] + c[1] + c[2]) / 3.0 / 32768.0).clamp(-1.0, 1.0)),
            );
        }
        self.pending.drain(..at);
        (out, voice)
    }
}

/// これより「人の声らしさ」が低い音は、大きくても割り込みの話し始めに数えない（キーボードの音は 0.1 前後、声は 0.9 前後）
pub const VOICE_PROB: f32 = 0.5;

#[cfg(test)]
mod denoise_tests {
    use super::*;

    #[test]
    fn 物音を引いても長さはほぼ同じで_カチッという音は小さくなる() {
        let mut d = Denoiser::default();
        // 1 秒の静けさの中に、20 ミリ秒おきの短い打鍵のような音（1 ミリ秒の鋭い山）
        let mut input = vec![0.0f32; STT_RATE as usize];
        for k in (0..input.len()).step_by(3200) {
            for i in 0..16 {
                input[k + i] = if i % 2 == 0 { 0.5 } else { -0.5 };
            }
        }
        let mut out = Vec::new();
        let mut voice: f32 = 0.0;
        for chunk in input.chunks(441) {
            let (o, v) = d.push(chunk);
            out.extend(o);
            voice = voice.max(v.unwrap_or(0.0));
        }
        assert!(
            out.len() + 160 >= input.len() && out.len() <= input.len(),
            "長さ {}",
            out.len()
        );
        let rms = |x: &[f32]| (x.iter().map(|s| s * s).sum::<f32>() / x.len() as f32).sqrt();
        assert!(
            rms(&out) < rms(&input) * 0.7,
            "引いたあと {} ・前 {}",
            rms(&out),
            rms(&input)
        );
        assert!(voice < VOICE_PROB, "打鍵の音は声らしくない（{voice}）");
    }
}

#[cfg(test)]
mod barge_voice_tests {
    use super::*;

    #[test]
    fn 声らしくない大きな音では読み上げを止めない() {
        let mut g = BargeGate::default();
        let loud: Vec<f32> = (0..STT_RATE)
            .map(|i| 0.2 * ((i as f32) * 0.3).sin())
            .collect();
        assert_eq!(g.push(&loud, 0.004, true, 0.1), Gate::Keep);
        assert!(!g.paused());
    }
}
