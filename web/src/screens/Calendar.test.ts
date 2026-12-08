import { describe, expect, it } from "vitest";
import { parseRoute } from "../lib/route";
import { dayOf, hasRecord, monthCells, preview, weightPoints } from "./Calendar";
import { buildDay } from "./KurashiForm";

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
    expect(parseRoute("#/kurashi/guide")).toEqual({ name: "knowledge", tab: "guide" });
    expect(parseRoute("#/kurashi/2026-12-05")).toEqual({ name: "calendar" });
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

describe("Kurashi で書く", () => {
  it("空の欄は持たず、写真と TODO は残す", () => {
    const base = { photos: { lunch: "p.jpg" }, todos: [{ text: "架空の用事", done: false }], meals: { breakfast: "前の朝食" } };
    const d = buildDay(base, { weight: "70.46", meals: { breakfast: "", lunch: "架空の定食" }, checks: { lunch: true, gym: false }, nums: { steps: "7200", x: "" }, ex: [{ name: "スクワット", sets: 3 }, { name: " " }], memo: " 架空のメモ ", cheat: false });
    expect(d).toMatchObject({ weight: 70.5, meals: { lunch: "架空の定食" }, checks: { lunch: true }, nums: { steps: 7200 }, ex: [{ name: "スクワット", sets: 3 }], memo: "架空のメモ", photos: { lunch: "p.jpg" } });
    expect(d.todos).toHaveLength(1);
    expect(buildDay(undefined, { weight: "", meals: {}, checks: {}, nums: {}, ex: [], memo: "", cheat: false }).weight).toBeNull();
  });
});

import { todayJst } from "./KurashiForm";
describe("知らせから入力する日", () => {
  it("日本時間の日付にする", () => {
    expect(todayJst(Date.UTC(2026, 11, 7, 15, 30))).toBe("2026-12-08");
    expect(todayJst(Date.UTC(2026, 11, 7, 14, 59))).toBe("2026-12-07");
  });
});
