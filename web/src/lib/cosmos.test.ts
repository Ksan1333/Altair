import { describe, expect, it } from "vitest";
import { BELL_PARTIALS, CRYSTAL_PARTIALS, CRYSTAL_SCALE, DARK_SCALE, masterGain } from "./ambience";
import { CRATERS, SPIN_EVERY_S, SPIN_TAKES_S, chartGeometry, cloudDensity, floaterAt, makeFloaters, makeNeedles, makeStars, makeStreaks, moonGeometry, needleAngle, spinProgress, twinkle, valueNoise } from "./cosmos";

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

  it("針はゆっくり揺れる 6 本と回る 1 本。ゆっくりの針は揺れ幅を越えず、とびはねない", () => {
    const ns = makeNeedles();
    const slow = ns.filter((n) => !n.spin);
    expect(slow.length).toBe(6);
    expect(ns.filter((n) => n.spin).length).toBe(1);
    for (const n of slow) {
      expect(Math.abs(n.base)).toBeLessThan(0.7);
      let lo = Infinity;
      let hi = -Infinity;
      for (let t = 0; t < 120; t += 0.05) {
        const a = needleAngle(n, t);
        lo = Math.min(lo, a);
        hi = Math.max(hi, a);
        expect(Math.abs(a - n.base)).toBeLessThanOrEqual(n.swing + 0.005);
        // 1/30 秒（1 こま）でとびはねない
        expect(Math.abs(needleAngle(n, t + 1 / 30) - a)).toBeLessThan(0.05);
      }
      expect(hi - lo).toBeGreaterThan(n.swing * 0.3);
    }
  });

  it("回る針は 9 秒ごとに 1.4 秒で 1 回転し、止まった絵の時刻では回っていない", () => {
    const n = makeNeedles().find((x) => x.spin)!;
    expect(spinProgress(37)).toBe(-1);
    // 回り始めを探し、そこから 1 回転するまでを見る
    const start = 4.5;
    expect(spinProgress(start)).toBeCloseTo(0, 6);
    expect(spinProgress(start - 0.01)).toBe(-1);
    expect(spinProgress(start + SPIN_EVERY_S)).toBeCloseTo(0, 6);
    const before = needleAngle(n, start - 0.01);
    const after = needleAngle(n, start + SPIN_TAKES_S + 0.01);
    // 回り終えると、向きは 1 回転ぶん進んでから元に戻り、揺れの範囲に収まる
    expect(Math.abs(after - before)).toBeLessThan(0.1);
    let max = 0;
    for (let t = start; t < start + SPIN_TAKES_S; t += 1 / 30) {
      max = Math.max(max, needleAngle(n, t) - n.base);
      // 1 こまで回るのは 1 回転の 1/12 まで（コマ送りに見えない）
      // （回り終えて 0 に戻るのは 2π と同じ向きなので、1 回転ぶんの差は見ない）
      const d = needleAngle(n, t + 1 / 30) - needleAngle(n, t);
      const wrapped = Math.abs(((d + Math.PI) % (Math.PI * 2) + Math.PI * 2) % (Math.PI * 2) - Math.PI);
      expect(wrapped).toBeLessThan(Math.PI / 6);
    }
    expect(max).toBeGreaterThan(Math.PI * 1.8);
  });

  it("かすれた線は 5 本で、毎回同じ形になる", () => {
    const a = makeStreaks();
    expect(a.length).toBe(5);
    expect(a).toEqual(makeStreaks());
    for (const s of a) expect(s.alpha).toBeLessThanOrEqual(0.4);
  });

  it("昼の月は左下の画面の中にあり、わずかにしか動かない", () => {
    for (const [w, h] of [
      [1280, 800],
      [390, 844],
    ]) {
      for (let t = 0; t < 240; t += 5) {
        const m = moonGeometry(w, h, t);
        expect(m.x - m.r).toBeGreaterThan(0);
        expect(m.x + m.r).toBeLessThan(w);
        expect(m.y - m.r).toBeGreaterThan(0);
        expect(m.y + m.r).toBeLessThan(h);
        expect(m.x).toBeLessThan(w * 0.25);
        expect(Math.abs(m.y - h * 0.64)).toBeLessThanOrEqual(6);
      }
    }
    for (const [x, y, r] of CRATERS) expect(Math.hypot(x, y) + r).toBeLessThan(1);
  });

  it("近くの星は上へ浮かび、上で消えたら下から出る", () => {
    const fs = makeFloaters(1280, 800);
    expect(fs.length).toBe(Math.round((1280 * 800) / 40000));
    const f = fs[0];
    const a = floaterAt(f, 0, 1280, 800);
    const b = floaterAt(f, 1, 1280, 800);
    if (a.y > 0) expect(b.y).toBeLessThan(a.y);
    for (let t = 0; t < 600; t += 7) {
      const p = floaterAt(f, t, 1280, 800);
      expect(p.y).toBeGreaterThanOrEqual(-10);
      expect(p.y).toBeLessThanOrEqual(810);
    }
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
