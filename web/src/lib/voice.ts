// 声（仕様書 5 章。M3）。サーバーの crates/altair-core/src/server/voice.rs と対。
// - PC：録音と再生は本体（Rust）が行う。画面は「話す」を送り（POST /api/voice/listen）、様子は altair:voice の知らせで受ける
// - Vega：声は使わない（押して話すは 2026-12-02 にやめた。ユーザーの希望「Vega に音声認識機能はなくていい」）
// 画面を移っても切れないよう、様子は画面の外（このファイル）で持つ。
import { useSyncExternalStore } from "react";
import { api, ApiError } from "./api";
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
  /** 「アルタイル」のほかの呼びかけの言葉 */
  wakeWords: string[];
  /** マイクの物音（キーボードの音など）を引く */
  noiseSuppress: boolean;
  /** 呼び方（既定は「アルテア」） */
  wakeName: string;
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
  /** 呼び方を声で覚えている間の聞こえ方（覚えていなければ null） */
  wakeLearn?: string[] | null;
  timings: VoiceTiming[];
  median: { count: number; firstAudioMs: number | null; pc: number | null; vega: number | null };
}

export type VoiceState = "idle" | "listening" | "hearing" | "thinking" | "speaking";

export interface VoiceSnapshot {
  state: VoiceState;
  conversationId: string | null;
  /** 返事の書きかけ（本体が知らせる。終わったら会話を読み直す） */
  partial: string;
  error: string;
  /** やりとりが終わる・聞き取るたびに増える（会話を読み直す合図） */
  version: number;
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

let snap: VoiceSnapshot = { state: "idle", conversationId: null, partial: "", error: "", version: 0 };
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

// ---------- PC（Vega の押して話すは 2026-12-02 にやめた） ----------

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
  await api("/api/voice/stop", { method: "POST" }).catch(() => undefined);
}

let lastWarm = 0;

/** 声の部品を先に起こしてもらう（画面を開いたとき。1 分に 1 回まで。切ってあれば本体が何もしない） */
export function warmVoice(force = false): void {
  const now = Date.now();
  if (!force && now - lastWarm < 60_000) return;
  lastWarm = now;
  void fetch("/api/voice/warm", { method: "POST", headers: { "X-Altair": "1" }, credentials: "same-origin" }).catch(() => undefined);
}

// ---------- 設定 ----------

export async function saveVoiceSettings(p: Partial<VoiceSettings>): Promise<VoiceSettings> {
  const r = await api<{ settings: VoiceSettings }>("/api/voice/settings", { method: "PUT", body: p });
  return r.settings;
}

/** 選んだ声で試しに読む */
export async function previewVoice(speaker: number, speed: number, volume: number): Promise<void> {
  // <audio> と blob: の URL は画面の CSP（media-src は 'self' だけ）で止まるので、Web Audio で鳴らす。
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
