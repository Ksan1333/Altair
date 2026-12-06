import { describe, expect, it } from "vitest";
import { charCount, memoriesInPrompt } from "./memory";

describe("会話に渡るメモリ", () => {
  it("新しいものから上限に収まるところまで数える", () => {
    const list = [{ content: "あ".repeat(7) }, { content: "い".repeat(7) }, { content: "う".repeat(7) }];
    // 1 件 10 字ぶん（7 + 3）
    expect(memoriesInPrompt(list, 30)).toBe(3);
    expect(memoriesInPrompt(list, 29)).toBe(2);
    expect(memoriesInPrompt(list, 9)).toBe(0);
    expect(memoriesInPrompt([], 30)).toBe(0);
  });

  it("収まらないものがあれば、その先は小さくても渡さない", () => {
    const list = [{ content: "短い" }, { content: "x".repeat(100) }, { content: "短い" }];
    expect(memoriesInPrompt(list, 50)).toBe(1);
  });

  it("絵文字なども 1 字として数える", () => {
    expect(charCount("😀あa")).toBe(3);
  });
});
