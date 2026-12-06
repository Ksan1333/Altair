import { describe, expect, it } from "vitest";
import { clampSidebar, estimateTokens } from "./text";
import {
  contextUsage,
  createBatcher,
  formatBytes,
  formatCount,
  formatDuration,
  parseOptionalNumber,
  parseTags,
  splitThink,
  trashDaysLeft,
} from "./text";

describe("clampSidebar", () => {
  it("範囲に収めて整数にする", () => {
    expect(clampSidebar(300.4)).toBe(300);
    expect(clampSidebar(10)).toBe(180);
    expect(clampSidebar(9999)).toBe(520);
  });
  it("数でないものは使わない", () => {
    expect(clampSidebar(Number.NaN)).toBeNull();
  });
});

describe("splitThink", () => {
  it("思考がなければそのまま", () => {
    expect(splitThink("答え")).toEqual({ thinking: "", answer: "答え", open: false });
  });
  it("閉じた思考を分ける", () => {
    expect(splitThink("<think>考え</think>\n\n答え")).toEqual({ thinking: "考え", answer: "答え", open: false });
  });
  it("閉じていなければ思考の途中", () => {
    expect(splitThink("<think>考え中")).toEqual({ thinking: "考え中", answer: "", open: true });
  });
  it("複数あってもよい", () => {
    expect(splitThink("<think>a</think>b<think>c</think>d")).toEqual({ thinking: "a\nc", answer: "bd", open: false });
  });
});

describe("書式", () => {
  it("サイズ", () => {
    expect(formatBytes(6.1 * 1024 ** 3)).toBe("6.1 GB");
    expect(formatBytes(500 * 1024 ** 2)).toBe("500 MB");
  });
  it("数", () => {
    expect(formatCount(950)).toBe("950");
    expect(formatCount(3200)).toBe("3.2k");
    expect(formatCount(6_069_455)).toBe("6.1M");
  });
  it("時間", () => {
    expect(formatDuration(350)).toBe("350ms");
    expect(formatDuration(2500)).toBe("2.5秒");
    expect(formatDuration(125_000)).toBe("2分5秒");
  });
  it("ゴミ箱の残り日数", () => {
    const day = 86_400_000;
    expect(trashDaysLeft(0, 0)).toBe(30);
    expect(trashDaysLeft(0, 29.5 * day)).toBe(1);
    expect(trashDaysLeft(0, 40 * day)).toBe(0);
  });
});

describe("contextUsage", () => {
  it("最新の統計のある応答を使う", () => {
    expect(
      contextUsage([
        { promptTokens: 10, completionTokens: 5 },
        { promptTokens: null, completionTokens: null },
        { promptTokens: 100, completionTokens: 20 },
        { promptTokens: null, completionTokens: null },
      ]),
    ).toBe(120);
  });
  it("なければ null", () => {
    expect(contextUsage([])).toBeNull();
    expect(contextUsage([{ promptTokens: 0, completionTokens: 3 }])).toBeNull();
  });
});

describe("入力の読み取り", () => {
  it("数値", () => {
    expect(parseOptionalNumber("")).toBeNull();
    expect(parseOptionalNumber(" 0.7 ")).toBe(0.7);
    expect(parseOptionalNumber("0")).toBe(0);
    expect(parseOptionalNumber("abc")).toBeNull();
  });
  it("タグ", () => {
    expect(parseTags("検証、日本語, 検証  長文")).toEqual(["検証", "日本語", "長文"]);
    expect(parseTags("  ")).toEqual([]);
  });
});

describe("createBatcher", () => {
  it("次の描画までをまとめて 1 回で渡す", () => {
    const out: string[] = [];
    const queue: (() => void)[] = [];
    const b = createBatcher((t) => out.push(t), (cb) => queue.push(cb));
    b.push("こ");
    b.push("ん");
    expect(queue.length).toBe(1);
    expect(out).toEqual([]);
    queue.shift()!();
    expect(out).toEqual(["こん"]);
    b.push("に");
    expect(queue.length).toBe(1);
  });
  it("drain で取りこぼさない", () => {
    const out: string[] = [];
    const queue: (() => void)[] = [];
    const b = createBatcher((t) => out.push(t), (cb) => queue.push(cb));
    b.push("最後");
    b.drain();
    expect(out).toEqual(["最後"]);
    queue.shift()!();
    expect(out).toEqual(["最後"]);
  });
});

describe("estimateTokens", () => {
  it("日本語は 1 文字およそ 0.5 トークンで見積もる", () => {
    // 実機で 5,021 トークンだった文章
    const filler = "これは文脈の長さを調べるための試験用の文章です。内容に特別な意味はありません。".repeat(250);
    const n = estimateTokens(filler);
    expect(n).toBeGreaterThan(5021 * 0.8);
    expect(n).toBeLessThan(5021 * 1.2);
  });
  it("空なら 0、英数字は日本語より少なく見積もる", () => {
    expect(estimateTokens("")).toBe(0);
    expect(estimateTokens("abcdefghij")).toBeLessThan(estimateTokens("あいうえおかきくけこ"));
  });
});
