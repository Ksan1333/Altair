import { describe, expect, it } from "vitest";
import { GRIP_MIN, gripGeometry } from "./grip";

describe("gripGeometry", () => {
  it("中身が欄に収まっていれば出さない", () => {
    expect(gripGeometry(0, 500, 500)).toBeNull();
    expect(gripGeometry(0, 501, 500)).toBeNull();
    expect(gripGeometry(0, 100, 0)).toBeNull();
  });
  it("長さは見えている割合、位置は動かした割合", () => {
    expect(gripGeometry(0, 1000, 500)).toEqual({ top: 0, height: 250 });
    expect(gripGeometry(500, 1000, 500)).toEqual({ top: 250, height: 250 });
    expect(gripGeometry(250, 1000, 500)).toEqual({ top: 125, height: 250 });
  });
  it("とても長い会話でも、つかめる長さは残す", () => {
    const g = gripGeometry(99_500, 100_000, 500)!;
    expect(g.height).toBe(GRIP_MIN);
    expect(g.top).toBe(500 - GRIP_MIN);
  });
  it("はみ出して動かした分（弾む動き）は端で止める", () => {
    expect(gripGeometry(-20, 1000, 500)?.top).toBe(0);
    expect(gripGeometry(600, 1000, 500)?.top).toBe(250);
  });
});
