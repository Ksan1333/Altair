import { describe, expect, it } from "vitest";
import { groupShots } from "./shots";
import type { TaskShotInfo } from "./types";

const shot = (name: string, surface: "pc" | "vega"): TaskShotInfo => ({
  id: name,
  name,
  screen: "work-detail",
  surface,
  createdMs: 0,
});

describe("groupShots", () => {
  it("PC を先、Vega を後にして、それぞれ名前の順にする", () => {
    const groups = groupShots([
      shot("vega-work", "vega"),
      shot("pc-work-z", "pc"),
      shot("pc-work-a", "pc"),
    ]);
    expect(groups.map((g) => g.surface)).toEqual(["pc", "vega"]);
    expect(groups[0].shots.map((s) => s.name)).toEqual(["pc-work-a", "pc-work-z"]);
    expect(groups[1].shots.map((s) => s.name)).toEqual(["vega-work"]);
  });

  it("無い面は出さない", () => {
    expect(groupShots([shot("vega-work", "vega")]).map((g) => g.surface)).toEqual(["vega"]);
    expect(groupShots(undefined)).toEqual([]);
  });
});
