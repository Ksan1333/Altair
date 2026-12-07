// 会話の API（POST /api/chat は返事を流す）。サーバーの crates/altair-core/src/server/chat.rs と対。
import { ApiError } from "./api";

export interface Conversation {
  id: string;
  title: string;
  origin: "pc" | "vega" | "voice";
  repoId: string | null;
  createdMs: number;
  updatedMs: number;
  /** ピン止めした時刻（外していれば null） */
  pinnedMs: number | null;
  /** この会話で使ったトークンの合計と金額（円）。一覧の API だけが付ける */
  tokens?: number;
  yen?: number;
  last?: { role: string; text: string; createdMs: number } | null;
}

export interface ChatMessage {
  id: number;
  conversationId: string;
  role: "user" | "assistant";
  text: string;
  createdMs: number;
  model: string | null;
  usd: number | null;
  yen: number | null;
  /** ok・error（text は理由）・stopped（途中で切れた） */
  status: "ok" | "error" | "stopped" | "notice";
}

export type ChatEvent =
  | { type: "start"; conversation: Conversation; message: ChatMessage }
  | { type: "delta"; text: string }
  | { type: "searching"; query: string }
  | { type: "thinking" }
  | { type: "confirm"; id: string; tool: string; summary: string }
  | { type: "ask"; id: string; question: string; options: string[] }
  | { type: "done"; message: ChatMessage }
  | { type: "error"; message: string };

/** 届いた分から、終わった行（`data: …` と空行）だけを読み、残りを返す */
export function parseSse<T = ChatEvent>(buffer: string): { events: T[]; rest: string } {
  const events: T[] = [];
  const blocks = buffer.split(/\r?\n\r?\n/);
  const rest = blocks.pop() ?? "";
  for (const block of blocks) {
    for (const line of block.split(/\r?\n/)) {
      if (!line.startsWith("data:")) continue;
      try {
        events.push(JSON.parse(line.slice(5).trim()) as T);
      } catch {
        // 読めない行は飛ばす
      }
    }
  }
  return { events, rest };
}

/** 話して、返事を流しながら受け取る。onEvent は届いた順に呼ぶ */
/**
 * 話して返事を流して受ける。`url` を変えると作り直し（`/api/conversations/{id}/regenerate`）にも使う。
 * `editMessageId` を付けると、そのひとことを直して送り直す（後ろの会話は消える）
 */
export async function say(
  body: { conversationId?: string; text?: string; model?: string; files?: Attached[]; editMessageId?: number; research?: boolean },
  onEvent: (e: ChatEvent) => void,
  signal?: AbortSignal,
  url = "/api/chat",
): Promise<void> {
  let res: Response;
  try {
    res = await fetch(url, {
      method: "POST",
      headers: { "X-Altair": "1", "Content-Type": "application/json" },
      body: JSON.stringify(body),
      credentials: "same-origin",
      signal,
    });
  } catch {
    throw new ApiError(0, "offline", "Altair につながりません。PC の Altair が動いているか確かめてください");
  }
  if (!res.ok || !res.body) {
    let message = `送れませんでした（${res.status}）`;
    try {
      const j = (await res.json()) as { error?: { code?: string; message?: string } };
      if (j.error?.message) message = j.error.message;
    } catch {
      // 本文が JSON でなければ、上の文のまま
    }
    throw new ApiError(res.status, "chat", message);
  }
  const reader = res.body.getReader();
  const decoder = new TextDecoder();
  let buffer = "";
  for (;;) {
    const { done, value } = await reader.read();
    if (done) break;
    buffer += decoder.decode(value, { stream: true });
    const { events, rest } = parseSse(buffer);
    buffer = rest;
    events.forEach(onEvent);
  }
  parseSse(buffer + "\n\n").events.forEach(onEvent);
}

/**
 * 会話の一覧を日にちで分ける（2026-12-02 ユーザーの希望）。最後に話した日で、今日・昨日・この 7 日・この 30 日、
 * それより前は月ごと（「2026 年 10 月」）。並びは渡した順（新しい順）のまま、空の組は出さない
 */
export function dayGroups<T extends { updatedMs: number }>(items: T[], now = Date.now()): { label: string; items: T[] }[] {
  const start = new Date(now);
  start.setHours(0, 0, 0, 0);
  const today = start.getTime();
  const day = 86_400_000;
  const labelOf = (ms: number) => {
    if (ms >= today) return "今日";
    if (ms >= today - day) return "昨日";
    if (ms >= today - 6 * day) return "この 7 日";
    if (ms >= today - 29 * day) return "この 30 日";
    const d = new Date(ms);
    return `${d.getFullYear()} 年 ${d.getMonth() + 1} 月`;
  };
  const out: { label: string; items: T[] }[] = [];
  for (const it of items) {
    const label = labelOf(it.updatedMs);
    const last = out[out.length - 1];
    if (last && last.label === label) last.items.push(it);
    else out.push({ label, items: [it] });
  }
  return out;
}

/** 送るファイル（文字のファイルだけ）。本体の chat::Attached と同じ */
export interface Attached {
  name: string;
  text: string;
  /** 画像・PDF の中身（base64）。文字のファイルにはない */
  data?: string;
  /** 送る前に見せる小さい絵（画像だけ。送らない） */
  preview?: string;
}
/** 画像 1 枚・PDF の大きさ（バイト）。本体の upload::IMAGE_MAX・PDF_MAX と同じ */
export const IMAGE_MAX = 5 * 1024 * 1024;
export const PDF_MAX = 20 * 1024 * 1024;

/** 画像か PDF か（種類と名前で見分ける。本体は中身の頭で確かめ直す） */
export function binaryKind(f: { type: string; name: string }): "image" | "pdf" | null {
  if (["image/png", "image/jpeg", "image/webp", "image/gif"].includes(f.type)) return "image";
  if (f.type === "application/pdf" || /\.pdf$/i.test(f.name)) return "pdf";
  return null;
}

/** ファイルの中身を base64 にする */
export async function toBase64(f: Blob): Promise<string> {
  const bytes = new Uint8Array(await f.arrayBuffer());
  let bin = "";
  for (let i = 0; i < bytes.length; i += 0x8000) bin += String.fromCharCode(...bytes.subarray(i, i + 0x8000));
  return btoa(bin);
}

/** ひとことの文から、付けた画像の印（`<image id="…" name="…"/>`）を抜き出す */
export function imageParts(text: string): { text: string; images: { id: string; name: string }[] } {
  const images: { id: string; name: string }[] = [];
  const rest = text.replace(/\n*<image id="([0-9a-f-]{1,40})" name="([^"\n]*)"\/>/g, (_m, id: string, name: string) => {
    images.push({ id, name });
    return "";
  });
  return { text: rest, images };
}
/** 1 回に付けられる数と、1 つの長さ（文字）。本体の chat::FILES_MAX・FILE_MAX と同じ */
export const FILES_MAX = 5;
export const FILE_MAX = 100_000;

/** 文字のファイルとして読めるか（NUL を含むものは画像などとみなす） */
export function isTextFile(text: string): boolean {
  return !text.includes("\u0000");
}

export type FilePart = { type: "text"; text: string } | { type: "file"; name: string; body: string };

/** ひとことの文を、書いた文と付けたファイル（`<file name="…">…</file>`）に分ける */
export function fileParts(text: string): FilePart[] {
  const out: FilePart[] = [];
  const re = /<file name="([^"\n]*)">\n([\s\S]*?)\n?<\/file>/g;
  let at = 0;
  for (const m of text.matchAll(re)) {
    const i = m.index ?? 0;
    if (i > at) out.push({ type: "text", text: text.slice(at, i) });
    out.push({ type: "file", name: m[1], body: m[2].replaceAll("<\\/file>", "</file>") });
    at = i + m[0].length;
  }
  if (at < text.length) out.push({ type: "text", text: text.slice(at) });
  return out;
}

/** 書き出す会話のひとこと（Markdown にする） */
export interface ExportMessage {
  role: string;
  text: string;
  createdMs: number;
}

/**
 * 会話を Markdown にする（2026-12-02）。アーティファクトの印は、渡した中身（なければ題名だけ）に戻す。
 * `bodies` は「ID:版」から（題名・種類・中身）
 */
export function toMarkdown(title: string, messages: ExportMessage[], bodies: Record<string, { title: string; kind: string; body: string }>, fmt: (ms: number) => string): string {
  const fence: Record<string, string> = { react: "jsx", markdown: "markdown", mermaid: "mermaid", svg: "svg", html: "html" };
  const out = [`# ${title}`, ""];
  for (const m of messages) {
    out.push(`## ${m.role === "user" ? "あなた" : "Altair"}（${fmt(m.createdMs)}）`, "");
    const text = m.text.replace(/⟦artifact:([^⟧:]+):(\d+)⟧/g, (_, id: string, v: string) => {
      const b = bodies[`${id}:${v}`];
      if (!b) return `（アーティファクト。版 ${v}）`;
      return `**アーティファクト「${b.title}」版 ${v}**\n\n\`\`\`\`${fence[b.kind] ?? ""}\n${b.body}\n\`\`\`\``;
    });
    out.push(text.trim(), "");
  }
  return out.join("\n");
}

/** 会話を探した結果（GET /api/conversations/search） */
export interface SearchResult {
  conversation: Conversation;
  message: { id: number; role: string; snippet: string; createdMs: number } | null;
}

/** 返事の下の「調べたところ：」の見出し（本体の search::SOURCES_HEAD・IMAGE_MARK と同じ） */
export const SOURCES_HEAD = "\n\n調べたところ：";
const IMAGE_MARK = "画像: ";

/** 返事を、本文・出典（題名と URL）・見つかった写真の URL に分ける */
export function splitSources(text: string): { body: string; sources: { title: string; url: string }[]; images: string[] } {
  const at = text.indexOf(SOURCES_HEAD);
  if (at < 0) return { body: text, sources: [], images: [] };
  const sources: { title: string; url: string }[] = [];
  const images: string[] = [];
  for (const raw of text.slice(at + SOURCES_HEAD.length).split("\n")) {
    const line = raw.replace(/^- /, "").trim();
    if (!line) continue;
    if (line.startsWith(IMAGE_MARK)) {
      const u = line.slice(IMAGE_MARK.length).trim();
      if (u.startsWith("https://")) images.push(u);
      continue;
    }
    const m = line.match(/^(.*?)\s+(https?:\/\/\S+)$/);
    if (m) sources.push({ title: m[1] || m[2], url: m[2] });
  }
  return { body: text.slice(0, at), sources, images };
}
