import { describe, expect, it } from "vitest";
import { localTaskChoices } from "./models";
import type { ModelInfo } from "./types";

const fact = <T,>(value: T | null) => ({ value, source: "probe" as const, checkedMs: 1, confidence: "high" as const });
const model = (id: string, ctx: number, ok: boolean, location: "local" | "cloud" = "local"): ModelInfo => ({
  id,
  caps: { location, toolCalling: fact(true), vision: fact(false), contextTokens: fact(ctx) },
  derived: id.includes("altair-"),
  preparable: false,
  task: { ok, reasons: ok ? "" : "窓の長さ" },
  localOnlyTask: { ok, reasons: ok ? "" : "窓の長さ" },
  chat: { ok: true, reasons: "" },
});

describe("localTaskChoices", () => {
  it("作業に使えるローカルのモデルだけを、窓の長い順に出す", () => {
    const got = localTaskChoices(
      [model("local/qwen3:8b", 4096, false), model("local/altair-a:32k", 32768, true), model("local/altair-b:64k", 65536, true), model("deepseek/deepseek-flash", 1_000_000, true, "cloud")],
      "open",
    );
    expect(got.map((c) => c.id)).toEqual(["local/altair-b:64k", "local/altair-a:32k"]);
    expect(got[1].label).toBe("altair-a:32k（窓 32k・0 円）");
  });
});
