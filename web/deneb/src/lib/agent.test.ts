import { describe, expect, it } from "vitest";
import type { AgentStep } from "./api";
import { diffLineKind, mergeStep, startsNewRound, statusLabel, stepTarget, toolLabel } from "./agent";

function step(over: Partial<AgentStep>): AgentStep {
  return {
    id: "s",
    messageId: "m",
    round: 0,
    position: 0,
    preface: "",
    tool: "read_file",
    args: {},
    preview: null,
    result: "",
    status: "running",
    createdAt: 0,
    ...over,
  };
}

describe("道具の表示", () => {
  it("名前と対象", () => {
    expect(toolLabel("edit_file")).toBe("直す");
    expect(toolLabel("unknown")).toBe("unknown");
    expect(stepTarget(step({ tool: "run_command", args: { command: "npm test" } }))).toBe("npm test");
    expect(stepTarget(step({ tool: "read_file", args: { path: "a.ts", start_line: 10 } }))).toBe("a.ts（10〜最後 行）");
    expect(stepTarget(step({ tool: "search", args: { pattern: "foo", path: "src" } }))).toBe("「foo」（src）");
    expect(stepTarget(step({ tool: "search", args: { pattern: "foo" } }))).toBe("「foo」");
    expect(stepTarget(step({ tool: "list_dir", args: {} }))).toBe(".");
    expect(statusLabel("pending")).toBe("許可待ち");
  });

  it("差分の行の種類", () => {
    const lines = "a.txt を直します\n@@ 3 行目 @@\n  前\n- 古い\n+ 新しい".split("\n");
    expect(lines.map(diffLineKind)).toEqual(["head", "hunk", "ctx", "del", "add"]);
  });
});

describe("道具の記録の更新", () => {
  it("同じ id は置き換え、新しいものは順に並べる", () => {
    let list: AgentStep[] = [];
    list = mergeStep(list, step({ id: "b", round: 1 }));
    list = mergeStep(list, step({ id: "a", round: 0 }));
    expect(list.map((s) => s.id)).toEqual(["a", "b"]);
    list = mergeStep(list, step({ id: "a", round: 0, status: "done" }));
    expect(list.map((s) => s.status)).toEqual(["done", "running"]);
  });

  it("新しい回の始まりを見分ける", () => {
    const list = [step({ id: "a" })];
    expect(startsNewRound(list, step({ id: "b", round: 1 }))).toBe(true);
    expect(startsNewRound(list, step({ id: "a", status: "done" }))).toBe(false);
    expect(startsNewRound(list, step({ id: "c", position: 1 }))).toBe(false);
  });
});
