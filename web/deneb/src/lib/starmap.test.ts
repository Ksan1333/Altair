import { describe, expect, it } from "vitest";
import type { PathMessage } from "./api";
import { ALT_X, MAIN_X, firstLine, layoutStars, readingIndex } from "./starmap";

let seq = 0;
function msg(role: "user" | "assistant", content: string, opts: { model?: string; siblings?: { id: string; model?: string; preview?: string }[]; id?: string } = {}): PathMessage {
  const id = opts.id ?? `m${++seq}`;
  return {
    id,
    conversationId: "c",
    parentId: null,
    role,
    content,
    thinking: null,
    model: opts.model ?? (role === "assistant" ? "qwen3-14b" : null),
    paramsJson: null,
    promptTokens: null,
    completionTokens: null,
    tokensPerSec: null,
    durationMs: null,
    stopped: false,
    createdAt: 0,
    siblingIndex: 0,
    siblingCount: opts.siblings?.length ?? 1,
    prevSiblingId: null,
    nextSiblingId: null,
    siblings: (opts.siblings ?? []).map((s) => ({ id: s.id, model: s.model ?? null, preview: s.preview ?? "" })),
    attachments: [],
    steps: [],
  };
}

describe("layoutStars", () => {
  it("決定案と同じ位置に置く（作り直した答えと、言い直した質問が 1 つずつ）", () => {
    const list = [
      msg("user", "書き出しを 3 つ", { id: "n1" }),
      msg("assistant", "3 つ考えました", { id: "n2", siblings: [{ id: "n2b", model: "gemma3-12b" }, { id: "n2" }] }),
      msg("user", "2 つ目を不気味に", { id: "n3", siblings: [{ id: "n3b", preview: "2 つ目を長く" }, { id: "n3" }] }),
      msg("assistant", "朝の貨物船には", { id: "n4" }),
      msg("user", "3 文にして", { id: "n5" }),
      msg("assistant", "朝の貨物船には", { id: "n6" }),
    ];
    const l = layoutStars(list);
    const at = (id: string) => l.nodes.find((n) => n.id === id)!;
    expect(["n1", "n2", "n3", "n4", "n5", "n6"].map((id) => at(id).y)).toEqual([16, 96, 176, 240, 304, 368]);
    expect([at("n2b").y, at("n3b").y]).toEqual([56, 136]);
    expect([at("n2").x, at("n2b").x]).toEqual([MAIN_X, ALT_X]);
    expect([at("n2b").label, at("n2b").title]).toEqual(["別の答え", "gemma3-12b"]);
    expect([at("n3b").label, at("n3b").title]).toEqual(["直す前の質問", "2 つ目を長く"]);
    expect([at("n1").label, at("n1").title, at("n2").title]).toEqual(["質問", "書き出しを 3 つ", "qwen3-14b"]);
    expect(l.branches).toEqual([
      { fromY: 16, firstY: 56, toY: 56 },
      { fromY: 96, firstY: 136, toY: 136 },
    ]);
    expect(l.trunk).toEqual({ top: 16, bottom: 368 });
    expect([l.count, l.altCount, l.height]).toEqual([6, 2, 392]);
  });

  it("あとから言い直した質問は「直したあと」、作り直しが 2 つあれば縦に並べる", () => {
    const l = layoutStars([
      msg("user", "q", { id: "u1" }),
      msg("assistant", "a", { id: "a2", siblings: [{ id: "a1", model: "x" }, { id: "a2" }, { id: "a3", model: "y" }] }),
      msg("user", "元の質問", { id: "u2", siblings: [{ id: "u2" }, { id: "u3", preview: "新しい質問" }] }),
    ]);
    const alts = l.nodes.filter((n) => n.kind === "alt");
    expect(alts.map((n) => [n.id, n.y])).toEqual([
      ["a1", 56],
      ["a3", 96],
      ["u3", 176],
    ]);
    expect(l.nodes.find((n) => n.id === "a2")!.y).toBe(136);
    expect(alts[2].label).toBe("直したあとの質問");
  });

  it("根を言い直したときは、帯の上端から枝を出す", () => {
    const l = layoutStars([msg("user", "直した質問", { id: "r2", siblings: [{ id: "r1", preview: "最初の質問" }, { id: "r2" }] }), msg("assistant", "a")]);
    expect(l.nodes.map((n) => [n.id, n.y])).toEqual([
      ["r1", 16],
      ["r2", 56],
      [l.nodes[2].id, 120],
    ]);
    expect(l.branches).toEqual([{ fromY: 4, firstY: 16, toY: 16 }]);
    expect(l.trunk).toEqual({ top: 4, bottom: 120 });
  });

  it("発言がなければ何も置かない", () => {
    const l = layoutStars([]);
    expect([l.nodes.length, l.trunk, l.height]).toEqual([0, null, 0]);
  });
});

describe("firstLine", () => {
  it("思考を飛ばし、最初の 1 行を短く取る", () => {
    expect(firstLine("\n  2 つ目を、もっと  不気味にして。\n次")).toBe("2 つ目を、もっと 不気味にして。");
    expect(firstLine("<think>考える</think>\n答え")).toBe("答え");
    expect(firstLine("あいうえおかきくけこ", 4)).toBe("あいうえ…");
  });
});

describe("readingIndex", () => {
  it("上から 35% の線より上に頭が出ている最後の発言", () => {
    expect(readingIndex([-500, -10, 200, 900], 1000, false)).toBe(2);
    expect(readingIndex([100, 600], 1000, false)).toBe(0);
    expect(readingIndex([-500, -10, 200, 900], 1000, true)).toBe(3);
    expect(readingIndex([], 1000, false)).toBe(-1);
  });
});
