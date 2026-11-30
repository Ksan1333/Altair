import { describe, expect, it } from "vitest";
import { BELL_PARTIALS, CRYSTAL_PARTIALS, CRYSTAL_SCALE, DARK_SCALE, masterGain } from "./ambience";
import { chartGeometry, cloudDensity, makeStars, twinkle, valueNoise } from "./cosmos";

describe("背景の宇宙", () => {
  it("星は画面の広さに合わせて増え、400 で止まり、毎回同じ並びになる", () => {
    const a = makeStars(1280, 800);
    expect(a.length).toBe(Math.round((1280 * 800) / 9000));
    expect(makeStars(1280, 800)).toEqual(a);
    expect(makeStars(8000, 8000).length).toBe(400);
    for (const s of a) {
      expect(s.x).toBeGreaterThanOrEqual(0);
      expect(s.x).toBeLessThan(1);
      expect(s.r).toBeLessThanOrEqual(1.8);
    }
  });

  it("またたいても消えきらず、元の明るさを越えない", () => {
    const s = makeStars(1280, 800)[0];
    for (let t = 0; t < 30; t += 0.25) {
      expect(twinkle(s, t)).toBeGreaterThanOrEqual(s.base * 0.1 - 1e-9);
      expect(twinkle(s, t)).toBeLessThanOrEqual(s.base + 1e-9);
    }
  });

  it("星図の中心は画面の上の外にあり、弧の下の端だけが見える", () => {
    const g = chartGeometry(1280, 800);
    expect(g.cy).toBeLessThan(0);
    const lowest = g.cy + g.rings[g.rings.length - 1];
    expect(lowest).toBeGreaterThan(0);
    expect(lowest).toBeLessThan(800 * 0.6);
  });

  it("雲は 0〜1 の濃さで、濃い所と薄い所があり、毎回同じ形になる", () => {
    const vals: number[] = [];
    for (let y = 0; y < 3; y += 0.1) for (let x = 0; x < 3; x += 0.1) vals.push(cloudDensity(x, y));
    expect(Math.min(...vals)).toBeGreaterThanOrEqual(0);
    expect(Math.max(...vals)).toBeLessThanOrEqual(1);
    expect(Math.max(...vals) - Math.min(...vals)).toBeGreaterThan(0.4);
    expect(valueNoise(1.3, 2.7)).toBe(valueNoise(1.3, 2.7));
  });
});

describe("宇宙の BGM", () => {
  it("音量 0 は無音、100 で 0.9 倍、間はなめらかに増える", () => {
    expect(masterGain(0)).toBe(0);
    expect(masterGain(100)).toBeCloseTo(0.9);
    expect(masterGain(30)).toBeLessThan(masterGain(60));
    expect(masterGain(250)).toBe(masterGain(100));
    expect(masterGain(-5)).toBe(0);
  });

  it("遠い音は半音のぶつかり（A と B♭）を含み、鈴の倍音は整数倍からずれる", () => {
    expect(DARK_SCALE).toContain(220);
    expect(DARK_SCALE).toContain(233.08);
    expect(BELL_PARTIALS.slice(1).every(([r]) => !Number.isInteger(r))).toBe(true);
  });

  it("きらめきは高い明るい音で、倍音は整数倍から少しずれる", () => {
    expect(Math.min(...CRYSTAL_SCALE)).toBeGreaterThan(1000);
    expect(CRYSTAL_PARTIALS[0]).toEqual([1, 1]);
    expect(CRYSTAL_PARTIALS.slice(1).every(([r]) => !Number.isInteger(r))).toBe(true);
  });
});
