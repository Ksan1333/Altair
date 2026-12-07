import { describe, expect, it } from "vitest";
import { parseRoute, routeHash } from "../lib/route";
import { dayOf, hasRecord, monthCells, preview, weightPoints } from "./Calendar";
import { frameHash } from "./Kurashi";

describe("カレンダー", () => {
  it("2026 年 12 月は火曜はじまりの 31 日で、マスは 7 の倍数", () => {
    const c = monthCells(2026, 11);
    expect(c.slice(0, 3)).toEqual([null, null, "2026-12-01"]);
    expect(c.filter(Boolean)).toHaveLength(31);
    expect(c.length % 7).toBe(0);
  });
  it("日本の日付で数える・空の記録は記録なし", () => {
    expect(dayOf(Date.UTC(2026, 11, 6, 15, 30))).toBe("2026-12-07");
    expect(hasRecord({ meals: { lunch: " " }, checks: { lunch: false } })).toBe(false);
    expect(hasRecord({ weight: 70.1 })).toBe(true);
  });
  it("Kurashi の画面は日付とタブで開き、知らないものは今日", () => {
    expect(frameHash("2026-12-05")).toBe("#today/2026-12-05");
    expect(frameHash("guide")).toBe("#guide");
    expect(frameHash("<x>")).toBe("");
    expect(parseRoute("#/kurashi/guide")).toEqual({ name: "kurashi", at: "guide" });
    expect(routeHash({ name: "kurashi", at: "2026-12-05" })).toBe("#/kurashi/2026-12-05");
    expect(parseRoute("#/spend")).toEqual({ name: "calendar" });
    expect(parseRoute("#/settings/tools")).toEqual({ name: "tools" });
  });
});

describe("会話の先頭の文", () => {
  it("アーティファクトの印を外す", () => {
    expect(preview("直しました。⟦artifact:01a2:8:2⟧ ⟦artifact:0")).toBe("直しました。");
  });
});

describe("体重の推移", () => {
  it("選んだ日までの 30 日の、体重のある日だけを古い順に", () => {
    const days = { "2026-11-07": { weight: 71 }, "2026-11-08": { weight: 70.8 }, "2026-12-01": { meals: { lunch: "x" } }, "2026-12-07": { weight: 70.2 } };
    expect(weightPoints(days, "2026-12-07")).toEqual([
      { day: "2026-11-08", w: 70.8 },
      { day: "2026-12-07", w: 70.2 },
    ]);
  });
});
