import { describe, expect, it } from "vitest";
import { shouldSplit, titleFromGoal } from "./split";

describe("作業の名前を空で頼んだとき", () => {
  it("頼むことの最初の行から題名を付ける", () => {
    expect(titleFromGoal("README の誤字を直す")).toBe("README の誤字を直す");
    expect(titleFromGoal("\n  おはよう\n二行目")).toBe("おはよう");
    expect(titleFromGoal("あ".repeat(40))).toBe(`${"あ".repeat(30)}…`);
    expect(titleFromGoal("  \n ")).toBe("");
  });
});

describe("頼むときに自動で分けるか", () => {
  it("短い 1 行の頼みは分けず、長い頼みと何行もある頼みは分ける", () => {
    expect(shouldSplit("README の誤字を直す")).toBe(false);
    expect(shouldSplit("  ")).toBe(false);
    expect(shouldSplit("あ".repeat(60))).toBe(true);
    expect(shouldSplit("一覧を日にちで分ける\n行のどこを押しても開く")).toBe(true);
    expect(shouldSplit("一覧を日にちで分ける\n\n  ")).toBe(false);
  });
});
