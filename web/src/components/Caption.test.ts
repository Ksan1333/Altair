import { describe, expect, it } from "vitest";
import type { ChatMessage } from "../lib/chat";
import { bubblesOf } from "./Caption";

const m = (id: number, role: "user" | "assistant", text: string, status: ChatMessage["status"] = "ok"): ChatMessage => ({ id, conversationId: "c", role, text, createdMs: 0, model: null, usd: null, yen: null, status });

describe("声のやりとりの吹き出し", () => {
  it("直近の 2 往復と、いま作っている返事・聞いている印", () => {
    const msgs = [m(1, "user", "a"), m(2, "assistant", "b"), m(3, "user", "c"), m(4, "assistant", "d"), m(5, "user", "e"), m(6, "assistant", "知らせ", "notice")];
    expect(bubblesOf(msgs, "", false).map((b) => b.text)).toEqual(["b", "c", "d", "e"]);
    // 作っている返事（アーティファクトの中身は出さない）
    const live = bubblesOf(msgs, '作ります\n<artifact title="画面">\n<div>', false);
    expect(live[live.length - 1]).toEqual({ who: "altair", text: "作ります\n［画面を書いています…］", key: "live" });
    // 記録に入った返事と同じなら重ねない。聞いている間は自分の「…」
    expect(bubblesOf([m(1, "user", "a"), m(2, "assistant", "b")], "b", true).map((b) => `${b.who}:${b.text}`)).toEqual(["me:a", "altair:b", "me:…"]);
  });
});
