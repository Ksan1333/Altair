import { describe, expect, it } from "vitest";
import { BELL_PARTIALS, CRYSTAL_PARTIALS, CRYSTAL_SCALE, DARK_SCALE, masterGain } from "./ambience";
import { abyssParticle, chartGeometry, cloudDensity, floaterAt, makeFloaters, makeNeedles, makeStars, makeStreaks, needleAngle, sceneOf, twinkle, valueNoise } from "./cosmos";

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

  it("針はゆっくり揺れる 6 本と素早く震える 3 本で、揺れ幅を越えず、とびはねない", () => {
    const ns = makeNeedles();
    expect(ns.filter((n) => !n.fast).length).toBe(6);
    expect(ns.filter((n) => n.fast).length).toBe(3);
    const totals: { fast: boolean; moved: number }[] = [];
    for (const n of ns) {
      expect(Math.abs(n.base)).toBeLessThan(0.7);
      let lo = Infinity;
      let hi = -Infinity;
      let moved = 0;
      for (let t = 0; t < 120; t += 0.05) {
        const a = needleAngle(n, t);
        lo = Math.min(lo, a);
        hi = Math.max(hi, a);
        expect(Math.abs(a - n.base)).toBeLessThanOrEqual(n.swing + 0.013);
        // 1/30 秒（1 こま）でとびはねない
        const step = Math.abs(needleAngle(n, t + 1 / 30) - a);
        expect(step).toBeLessThan(0.05);
        moved += step;
      }
      expect(hi - lo).toBeGreaterThan(n.swing * 0.3);
      totals.push({ fast: n.fast, moved });
    }
    // 速い針は、同じ時間にゆっくりの針の 3 倍より多く動く
    const avg = (fast: boolean) => {
      const xs = totals.filter((x) => x.fast === fast).map((x) => x.moved);
      return xs.reduce((a, b) => a + b, 0) / xs.length;
    };
    expect(avg(true)).toBeGreaterThan(avg(false) * 3);
  });

  it("画面ごとに違う場所と深さを見る。ホームがいちばん浅く、ホームのほかには深淵の穴がある", () => {
    const home = sceneOf("home");
    expect(home.depth).toBe(0);
    expect(home.abyss).toBeNull();
    const names = ["chat", "work", "tasks", "spend", "settings"];
    const scenes = names.map(sceneOf);
    for (let i = 1; i < scenes.length; i++) expect(scenes[i].depth).toBeGreaterThan(scenes[i - 1].depth);
    expect(scenes.at(-1)?.depth).toBe(1);
    expect(new Set(scenes.map((s) => s.seed)).size).toBe(names.length);
    for (const s of scenes) {
      expect(s.abyss).not.toBeNull();
      expect(s.cx).toBeGreaterThanOrEqual(0.2);
      expect(s.cx).toBeLessThanOrEqual(0.8);
    }
    expect(sceneOf("work")).toEqual(sceneOf("work"));
    // 奥ほど穴は大きく、星図は小さい
    expect(scenes[4].abyss!.r).toBeGreaterThan(scenes[0].abyss!.r);
    expect(chartGeometry(1280, 800, 0.5, 1).unit).toBeLessThan(chartGeometry(1280, 800, 0.5, 0).unit);
  });

  it("かすれた線は 5 本で、画面ごとに違う形になる", () => {
    const a = makeStreaks(sceneOf("home").seed);
    const b = makeStreaks(sceneOf("work").seed);
    expect(a.length).toBe(5);
    expect(a).toEqual(makeStreaks(sceneOf("home").seed));
    expect(a[0].x0).not.toBe(b[0].x0);
    for (const s of a) expect(s.alpha).toBeLessThanOrEqual(0.4);
  });

  it("深淵の粒は外から中心へ渦を巻いて近づく", () => {
    const r = 100;
    const outer = abyssParticle(0, 48, 0, 0, 0, r);
    const later = abyssParticle(0, 48, 3, 0, 0, r);
    expect(later.frac).toBeGreaterThan(outer.frac);
    expect(Math.hypot(later.x, later.y)).toBeLessThan(Math.hypot(outer.x, outer.y));
    for (let t = 0; t < 60; t += 0.7) {
      const p = abyssParticle(5, 48, t, 0, 0, r);
      expect(Math.hypot(p.x, p.y)).toBeLessThanOrEqual(r * 2.2 + 1e-6);
    }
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
