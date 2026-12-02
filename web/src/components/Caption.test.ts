import { describe, expect, it } from "vitest";
import type { ChatMessage } from "../lib/chat";
import { bubblesOf } from "./Caption";

const m = (id: number, role: "user" | "assistant", text: string, status: ChatMessage["status"] = "ok"): ChatMessage => ({ id, conversationId: "c", role, text, createdMs: 0, model: null, usd: null, yen: null, status });

describe("声のやりとりの吹き出し", () => {
  it("直近の 2 往復と、いま作っている返事・聞いている印", () => {
    const msgs = [m(1, "user", "a"), m(2, "assistant", "b"), m(3, "user", "c"), m(4, "assistant", "d"), m(5, "user", "e"), m(6, "assistant", "f"), m(7, "assistant", "失敗", "error")];
    expect(bubblesOf(msgs, "", false).map((b) => b.text)).toEqual(["c", "d", "e", "f"]);
    // 作っている返事（アーティファクトの中身は出さない）
    const live = bubblesOf(msgs, '作ります\n<artifact title="画面">\n<div>', false);
    expect(live[live.length - 1]).toEqual({ who: "altair", text: "作ります\n［画面を書いています…］", key: "live" });
    // 記録に入った返事と同じなら重ねない。聞いている間は自分の「…」
    expect(bubblesOf([m(1, "user", "a"), m(2, "assistant", "b")], "b", true).map((b) => `${b.who}:${b.text}`)).toEqual(["me:a", "altair:b", "me:…"]);
  });

  it("作業の報告のときは報告とそれへの答えだけ、報告のあとのやりとりではそのやりとりだけを出す", () => {
    const old = [m(1, "user", "前の話"), m(2, "assistant", "前の答え")];
    // 報告を読み上げている間：前の会話は出さない（2026-12-02 の指摘）
    const report = [...old, m(3, "assistant", "作業が終わりました", "notice")];
    expect(bubblesOf(report, "作業が終わりました", false).map((b) => b.text)).toEqual(["作業が終わりました"]);
    // 報告への答え（承認など）も報告の続き
    const answered = [...report, m(4, "user", "許可", "notice"), m(5, "assistant", "許可しました", "notice")];
    expect(bubblesOf(answered, "", false).map((b) => b.text)).toEqual(["作業が終わりました", "許可", "許可しました"]);
    // そのあと話しかけたら、報告は出さず新しいやりとりだけ
    expect(bubblesOf([...answered, m(6, "user", "ありがとう")], "", false).map((b) => b.text)).toEqual(["ありがとう"]);
  });
});
