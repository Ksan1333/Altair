// 声（仕様書 5 章。M3）。サーバーの crates/altair-core/src/server/voice.rs と対。
// - PC：録音と再生は本体（Rust）が行う。画面は「話す」を送り（POST /api/voice/listen）、様子は altair:voice の知らせで受ける
// - Vega：押して話す。ブラウザーで録って 16kHz・モノラルの WAV にし、POST /api/voice/turn に送って、返ってきた声を順に流す
// 画面を移っても切れないよう、録音と再生と様子は画面の外（このファイル）で持つ。
import { useSyncExternalStore } from "react";
import { api, ApiError } from "./api";
import { parseSse, type ChatMessage, type Conversation } from "./chat";
import type { Task } from "./types";

export interface VoiceSettings {
  enabled: boolean;
  speaker: number;
  speed: number;
  /** 声の大きさ（%。10〜150） */
  volume: number;
  hotkey: string;
  gpu: boolean;
  warmOnOpen: boolean;
  keepWarm: boolean;
  wakeWord: boolean;
  endSilenceMs: number;
  followUp: boolean;
  bargeIn: boolean;
}

export interface VoiceProposal {
  repoId: string | null;
  repoName: string;
  title: string;
  goal: string;
  createdMs: number;
}

export interface VoiceTiming {
  origin: "pc" | "vega";
  atMs: number;
  endWaitMs: number;
  sttMs: number;
  gpu: boolean;
  firstTextMs: number | null;
  firstTtsMs: number | null;
  firstAudioMs: number | null;
}

export interface VoiceStatus {
  settings: VoiceSettings;
  installed: { whisperGpu: boolean; whisperCpu: boolean; model: boolean; voicevox: boolean };
  ready: boolean;
  engines: { whisper: boolean; whisperGpu: boolean | null; voicevox: boolean };
  character: { name: string; style: string; credit: string } | null;
  owner: boolean;
  /** ホットキーを付けられなかった理由（付いている・使わないなら null） */
  hotkeyError: string | null;
  timings: VoiceTiming[];
  median: { count: number; firstAudioMs: number | null; pc: number | null; vega: number | null };
}

export type VoiceState = "idle" | "listening" | "hearing" | "thinking" | "speaking";

export interface VoiceSnapshot {
  state: VoiceState;
  conversationId: string | null;
  /** 声の大きさ（0〜1。Vega の録音中だけ） */
  level: number;
  /** 返事の書きかけ（Vega だけ。PC は終わってから会話を読み直す） */
  partial: string;
  error: string;
  /** やりとりが終わる・聞き取るたびに増える（会話を読み直す合図） */
  version: number;
}

export type VoiceEvent =
  | { type: "heard"; conversation: Conversation | null; message: ChatMessage | null; text: string }
  | { type: "delta"; text: string }
  | { type: "searching"; query: string }
  | { type: "audio"; seq: number; text: string; wav: string }
  | { type: "done"; message: ChatMessage | null; proposal: VoiceProposal | null; task: Task | null; timing: VoiceTiming }
  | { type: "error"; message: string };

const STT_RATE = 16000;
const MIN_MS = 300;
const MAX_MS = 30000;

// ---------- 音の下ごしらえ（試験する） ----------

/** 速さを変える（線形の補間） */
export function downsample(input: Float32Array, from: number, to: number): Float32Array {
  if (from === to || input.length === 0) return input;
  const n = Math.floor((input.length * to) / from);
  const out = new Float32Array(n);
  const step = from / to;
  for (let i = 0; i < n; i++) {
    const x = i * step;
    const j = Math.floor(x);
    const t = x - j;
    const a = input[Math.min(j, input.length - 1)];
    const b = input[Math.min(j + 1, input.length - 1)];
    out[i] = a + (b - a) * t;
  }
  return out;
}

/** 16bit・モノラルの WAV にする */
export function encodeWav(samples: Float32Array, rate: number): ArrayBuffer {
  const buf = new ArrayBuffer(44 + samples.length * 2);
  const v = new DataView(buf);
  const str = (o: number, s: string) => [...s].forEach((c, i) => v.setUint8(o + i, c.charCodeAt(0)));
  str(0, "RIFF");
  v.setUint32(4, 36 + samples.length * 2, true);
  str(8, "WAVEfmt ");
  v.setUint32(16, 16, true);
  v.setUint16(20, 1, true);
  v.setUint16(22, 1, true);
  v.setUint32(24, rate, true);
  v.setUint32(28, rate * 2, true);
  v.setUint16(32, 2, true);
  v.setUint16(34, 16, true);
  str(36, "data");
  v.setUint32(40, samples.length * 2, true);
  samples.forEach((s, i) => v.setInt16(44 + i * 2, Math.max(-1, Math.min(1, s)) * 32767, true));
  return buf;
}

export function joinChunks(chunks: Float32Array[]): Float32Array {
  const out = new Float32Array(chunks.reduce((n, c) => n + c.length, 0));
  let o = 0;
  for (const c of chunks) {
    out.set(c, o);
    o += c.length;
  }
  return out;
}

/** 秒の表示（1.6 秒） */
export function seconds(ms: number | null | undefined): string {
  return ms == null ? "—" : `${(ms / 1000).toFixed(1)} 秒`;
}

/** クレジットの文（VOICE-05） */
export function creditOf(s: VoiceStatus | undefined): string {
  return s?.character?.credit ?? "VOICEVOX";
}

// ---------- 様子（画面の外で持つ） ----------

let snap: VoiceSnapshot = { state: "idle", conversationId: null, level: 0, partial: "", error: "", version: 0 };
const listeners = new Set<() => void>();

function set(p: Partial<VoiceSnapshot>) {
  snap = { ...snap, ...p };
  listeners.forEach((f) => f());
}

function subscribe(f: () => void) {
  listeners.add(f);
  return () => listeners.delete(f);
}

export function useVoice(): VoiceSnapshot {
  return useSyncExternalStore(subscribe, () => snap);
}

export function voiceSnapshot(): VoiceSnapshot {
  return snap;
}

// PC の本体からの知らせ（src-tauri/src/voice.rs）
if (typeof window !== "undefined") {
  window.addEventListener("altair:voice", (e) => {
    const d = (e as CustomEvent).detail as
      | { type: "state"; state: VoiceState; conversationId: string | null }
      | { type: "done"; conversationId: string | null; text: string; error: string | null }
      | { type: "heard"; conversationId: string | null }
      | { type: "reply"; conversationId: string | null; text: string }
      | { type: "wake" }
      | { type: "mouth" };
    // 口の動きは右下のキャラクター（Character.tsx）だけが使う
    if (!d || d.type === "mouth") return;
    // 呼びかけ：早見盤の波と背景の針に知らせる
    if (d.type === "wake") {
      window.dispatchEvent(new Event("altair:wake"));
      return;
    }
    // Vega の録音・再生をしているときは、そちらの様子を優先する
    if (rec || playing) return;
    if (d.type === "state") {
      // 聞き始めたら、前の返事の途中の文は消す
      const fresh = d.state === "listening" || d.state === "hearing";
      set({ state: d.state, conversationId: d.conversationId ?? snap.conversationId, error: "", ...(fresh ? { partial: "" } : {}) });
    }
    // 聞き取った文が会話に入った：会話を読み直す
    else if (d.type === "heard") set({ conversationId: d.conversationId ?? snap.conversationId, partial: "", version: snap.version + 1 });
    // 返事のここまで：会話の画面に先に出す
    else if (d.type === "reply") set({ conversationId: d.conversationId ?? snap.conversationId, partial: d.text });
    else if (d.type === "done") set({ state: "idle", conversationId: d.conversationId ?? snap.conversationId, error: d.error ?? "", partial: "", version: snap.version + 1 });
  });
}

// ---------- PC ----------

/** PC で話しかける（録音中なら区切る） */
export async function pcListen(conversationId?: string): Promise<void> {
  try {
    await api("/api/voice/listen", { method: "POST", body: { conversationId } });
  } catch (e) {
    set({ error: e instanceof Error ? e.message : String(e) });
  }
}

/** PC の窓で開いている会話を本体に知らせる（ホットキー・呼びかけ・続けて聞くの声をその会話に続ける） */
export function focusConversation(conversationId: string): void {
  void api("/api/voice/focus", { method: "POST", body: { conversationId } }).catch(() => undefined);
}

export async function stopSpeaking(): Promise<void> {
  stopPlayback();
  if (!rec) await api("/api/voice/stop", { method: "POST" }).catch(() => undefined);
}

// ---------- Vega：録る ----------

interface Recording {
  ctx: AudioContext;
  stream: MediaStream;
  node: ScriptProcessorNode;
  chunks: Float32Array[];
}

let rec: Recording | null = null;
/** マイクを開いている途中に離された・やめたとき（開けたらすぐ送る・捨てる） */
let starting = false;
let afterStart: { send: boolean; conversationId: string | null; model?: string } | null = null;

/** 押したとき：録り始める（マイクは HTTPS のページでしか使えない。Vega は tailscale serve を通す） */
let lastWarm = 0;

/** 声の部品を先に起こしてもらう（画面を開いたとき・Vega でボタンに触れたとき。1 分に 1 回まで。切ってあれば本体が何もしない） */
export function warmVoice(force = false): void {
  const now = Date.now();
  if (!force && now - lastWarm < 60_000) return;
  lastWarm = now;
  void fetch("/api/voice/warm", { method: "POST", headers: { "X-Altair": "1" }, credentials: "same-origin" }).catch(() => undefined);
}

export async function startRecording(conversationId: string | null): Promise<void> {
  if (rec || starting) return;
  // 録っている間に部品が起きるように
  warmVoice(true);
  stopPlayback();
  ensurePlayer();
  afterStart = null;
  if (!navigator.mediaDevices?.getUserMedia) {
    set({ error: "このページではマイクを使えません（HTTPS の Vega の入り口から開いてください）" });
    return;
  }
  let stream: MediaStream;
  starting = true;
  set({ state: "listening", conversationId, partial: "", error: "", level: 0 });
  try {
    stream = await navigator.mediaDevices.getUserMedia({ audio: { channelCount: 1, echoCancellation: true, noiseSuppression: true, autoGainControl: true } });
  } catch {
    starting = false;
    set({ state: "idle", error: "マイクを使えません。Chrome でこのサイトのマイクを許可してください" });
    return;
  } finally {
    starting = false;
  }
  const ctx = new AudioContext();
  const src = ctx.createMediaStreamSource(stream);
  const node = ctx.createScriptProcessor(4096, 1, 1);
  const chunks: Float32Array[] = [];
  node.onaudioprocess = (e) => {
    const d = e.inputBuffer.getChannelData(0);
    chunks.push(new Float32Array(d));
    let sum = 0;
    for (let i = 0; i < d.length; i += 4) sum += d[i] * d[i];
    set({ level: Math.min(1, Math.sqrt(sum / (d.length / 4)) * 6) });
  };
  src.connect(node);
  node.connect(ctx.destination);
  rec = { ctx, stream, node, chunks };
  const after = takeAfterStart();
  if (after?.send) await stopRecording(after.conversationId, after.model);
  else if (after) cancelRecording();
}

/** マイクを開くのを待つ間に離された・やめた分を取り出す（待つ間に別の操作が書き換える） */
function takeAfterStart(): typeof afterStart {
  const a = afterStart;
  afterStart = null;
  return a;
}

/** 離したとき：録るのをやめて送り、返事を流す */
export async function stopRecording(conversationId: string | null, model?: string): Promise<void> {
  const r = rec;
  if (!r) {
    if (starting) afterStart = { send: true, conversationId, model };
    return;
  }
  rec = null;
  r.node.disconnect();
  r.stream.getTracks().forEach((t) => t.stop());
  const rate = r.ctx.sampleRate;
  void r.ctx.close();
  const all = joinChunks(r.chunks);
  const ms = (all.length / rate) * 1000;
  if (ms < MIN_MS) {
    set({ state: "idle", level: 0, error: "短すぎました。ボタンを押している間に話してください" });
    return;
  }
  const pcm = downsample(all.subarray(0, Math.floor((rate * MAX_MS) / 1000)), rate, STT_RATE);
  set({ state: "hearing", level: 0 });
  await sendTurn(encodeWav(pcm, STT_RATE), conversationId, model);
}

/** 録っている途中でやめる（送らない） */
export function cancelRecording(): void {
  const r = rec;
  if (!r) {
    if (starting) afterStart = { send: false, conversationId: null };
    return;
  }
  rec = null;
  r.node.disconnect();
  r.stream.getTracks().forEach((t) => t.stop());
  void r.ctx.close();
  set({ state: "idle", level: 0 });
}

async function sendTurn(wav: ArrayBuffer, conversationId: string | null, model?: string): Promise<void> {
  const q = new URLSearchParams();
  if (conversationId) q.set("conversationId", conversationId);
  if (model) q.set("model", model);
  let res: Response;
  try {
    res = await fetch(`/api/voice/turn?${q}`, { method: "POST", headers: { "X-Altair": "1", "Content-Type": "audio/wav" }, body: wav, credentials: "same-origin" });
  } catch {
    set({ state: "idle", error: "Altair につながりません。PC の Altair が動いているか確かめてください" });
    return;
  }
  if (!res.ok || !res.body) {
    let message = `送れませんでした（${res.status}）`;
    try {
      const j = (await res.json()) as { error?: { message?: string } };
      if (j.error?.message) message = j.error.message;
    } catch {
      // 本文が JSON でなければ、上の文のまま
    }
    set({ state: "idle", error: message });
    return;
  }
  const reader = res.body.getReader();
  const decoder = new TextDecoder();
  let buffer = "";
  const on = (ev: VoiceEvent) => {
    if (ev.type === "heard") {
      if (!ev.text) set({ error: "聞き取れませんでした" });
      set({ state: "thinking", conversationId: ev.conversation?.id ?? snap.conversationId, partial: "", version: snap.version + 1 });
    } else if (ev.type === "delta") set({ partial: snap.partial + ev.text });
    else if (ev.type === "audio") enqueue(ev.wav);
    else if (ev.type === "error") set({ error: ev.message });
    else if (ev.type === "done") {
      turnDone = true;
      set({ version: snap.version + 1 });
      if (!playing) set({ state: "idle", partial: "" });
    }
  };
  turnDone = false;
  for (;;) {
    const { done, value } = await reader.read();
    if (done) break;
    buffer += decoder.decode(value, { stream: true });
    const { events, rest } = parseSse<VoiceEvent>(buffer);
    buffer = rest;
    events.forEach(on);
  }
  parseSse<VoiceEvent>(buffer + "\n\n").events.forEach(on);
  if (!turnDone) set({ state: "idle", partial: "" });
}

// ---------- Vega：流す ----------

let player: AudioContext | null = null;
let nextAt = 0;
let sources: AudioBufferSourceNode[] = [];
let playing = false;
let turnDone = true;
let chain: Promise<void> = Promise.resolve();

/** 押したときに作っておく（ブラウザーは操作のあとでないと音を出させない） */
function ensurePlayer() {
  if (!player || player.state === "closed") player = new AudioContext();
  void player.resume();
}

function enqueue(b64: string) {
  const bytes = Uint8Array.from(atob(b64), (c) => c.charCodeAt(0));
  // 届いた順に流す（decodeAudioData は順に終わるとは限らない）
  chain = chain.then(async () => {
    if (!player) return;
    const buf = await player.decodeAudioData(bytes.buffer.slice(0));
    const src = player.createBufferSource();
    src.buffer = buf;
    src.connect(player.destination);
    const at = Math.max(player.currentTime + 0.02, nextAt);
    src.start(at);
    nextAt = at + buf.duration;
    sources.push(src);
    playing = true;
    set({ state: "speaking" });
    src.onended = () => {
      sources = sources.filter((s) => s !== src);
      if (sources.length === 0) {
        playing = false;
        if (turnDone) set({ state: "idle", partial: "" });
      }
    };
  });
}

function stopPlayback() {
  sources.forEach((s) => {
    try {
      s.stop();
    } catch {
      // もう止まっている
    }
  });
  sources = [];
  playing = false;
  nextAt = 0;
}

// ---------- 設定 ----------

export async function saveVoiceSettings(p: Partial<VoiceSettings>): Promise<VoiceSettings> {
  const r = await api<{ settings: VoiceSettings }>("/api/voice/settings", { method: "PUT", body: p });
  return r.settings;
}

/** 選んだ声で試しに読む */
export async function previewVoice(speaker: number, speed: number, volume: number): Promise<void> {
  // <audio> と blob: の URL は画面の CSP（media-src は 'self' だけ）で止まるので、Vega の返事と同じく Web Audio で鳴らす。
  // 押した直後に作っておく（ブラウザーは操作のあとでないと音を出させない）
  const ctx = new AudioContext();
  void ctx.resume();
  try {
    await playPreview(ctx, speaker, speed, volume);
  } catch (e) {
    void ctx.close();
    throw e;
  }
}

async function playPreview(ctx: AudioContext, speaker: number, speed: number, volume: number): Promise<void> {
  const res = await fetch("/api/voice/preview", {
    method: "POST",
    headers: { "X-Altair": "1", "Content-Type": "application/json" },
    body: JSON.stringify({ speaker, speed, volume }),
    credentials: "same-origin",
  });
  if (!res.ok) {
    let message = `試せませんでした（${res.status}）`;
    try {
      const j = (await res.json()) as { error?: { message?: string } };
      if (j.error?.message) message = j.error.message;
    } catch {
      // そのまま
    }
    throw new ApiError(res.status, "voice", message);
  }
  const buf = await ctx.decodeAudioData(await res.arrayBuffer());
  const src = ctx.createBufferSource();
  src.buffer = buf;
  src.connect(ctx.destination);
  // 鳴り終わるまで待つ（その間ボタンは「読んでいます…」）
  await new Promise<void>((resolve) => {
    src.onended = () => resolve();
    src.start();
  });
  void ctx.close();
}

export async function answerProposal(conversationId: string, accept: boolean, repoId?: string): Promise<Task | null> {
  const r = await api<{ task: Task | null }>(`/api/voice/proposals/${encodeURIComponent(conversationId)}`, { method: "POST", body: { accept, repoId } });
  return r.task;
}

export const STATE_LABEL: Record<VoiceState, string> = {
  idle: "",
  listening: "聞いています…",
  hearing: "聞き取っています…",
  thinking: "返事を考えています…",
  speaking: "話しています…",
};
