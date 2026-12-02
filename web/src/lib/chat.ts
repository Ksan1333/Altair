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
export async function say(body: { conversationId?: string; text: string; model?: string }, onEvent: (e: ChatEvent) => void, signal?: AbortSignal): Promise<void> {
  let res: Response;
  try {
    res = await fetch("/api/chat", {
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
