import { describe, expect, it } from "vitest";
import { moveStep, toggleRepoOff, type Step } from "./StepsSettings";

const s = (id: string): Step => ({ id, name: id, stage: "end", kind: "agent", action: "", text: "x", enabled: true });

describe("決まった手順", () => {
  it("並べ替える（端では動かさない）", () => {
    const list = [s("a"), s("b"), s("c")];
    expect(moveStep(list, 1, -1).map((x) => x.id)).toEqual(["b", "a", "c"]);
    expect(moveStep(list, 2, 1)).toBe(list);
  });
  it("リポジトリごとに外す・戻す", () => {
    const off = toggleRepoOff({}, "r1", "a");
    expect(off).toEqual({ r1: ["a"] });
    expect(toggleRepoOff(off, "r1", "a")).toEqual({});
  });
});
