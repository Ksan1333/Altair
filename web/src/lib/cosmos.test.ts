import { describe, expect, it } from "vitest";
import { BELL_PARTIALS, CRYSTAL_PARTIALS, CRYSTAL_SCALE, DARK_SCALE, masterGain } from "./ambience";
import { CRATERS, chartGeometry, cloudDensity, dayChartGeometry, daySkyGeometry, floaterAt, makeFloaters, makeNeedles, makeStars, makeStreaks, moonGeometry, needleAngle, sparkle, twinkle, valueNoise } from "./cosmos";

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

  it("針はゆっくり揺れる 6 本だけ（素早く回る針はない）。ゆっくりの針は揺れ幅を越えず、とびはねない", () => {
    const ns = makeNeedles();
    const slow = ns;
    expect(slow.length).toBe(6);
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
      // 声のやりとりの間（勢い 1）は大きく速く揺れるが、30° を超えず、1 こまでとびはねない
      let moved = 0;
      for (let t = 0; t < 60; t += 1 / 30) {
        const a = needleAngle(n, t, 1);
        const b = needleAngle(n, t + 1 / 30, 1);
        expect(Math.abs(a - n.base)).toBeLessThan(0.52);
        expect(Math.abs(b - a)).toBeLessThan(0.06);
        moved += Math.abs(b - a);
      }
      let calm = 0;
      for (let t = 0; t < 60; t += 1 / 30) calm += Math.abs(needleAngle(n, t + 1 / 30) - needleAngle(n, t));
      expect(moved).toBeGreaterThan(calm * 3);
    }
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

describe("昼の天球", () => {
  it("星図の円は天球の中心に置き、いちばん外の円まで画面に収める", () => {
    for (const [w, h, c] of [
      [1280, 800, { x: 528, y: 410 }],
      [960, 800, null],
      [390, 844, { x: 195, y: 290 }],
    ] as const) {
      const g = dayChartGeometry(w, h, c);
      expect(g.cx).toBe(c?.x ?? w / 2);
      expect(g.cy).toBe(c?.y ?? h / 2);
      const outer = g.rings[2];
      // 小さい画面でも 120px より小さくしない（そのときだけはみ出してよい）
      if (outer > 120) {
        expect(g.cx - outer).toBeGreaterThanOrEqual(0);
        expect(g.cx + outer).toBeLessThanOrEqual(w);
        expect(g.cy - outer).toBeGreaterThanOrEqual(0);
        expect(g.cy + outer).toBeLessThanOrEqual(h);
      }
      expect(g.rings[0]).toBeLessThan(g.rings[1]);
      expect(g.rings[1]).toBeLessThan(g.rings[2]);
    }
  });
});

describe("昼の空", () => {
  it("ホームではてっぺんを早見盤のまん中に置き、いちばん遠い角までを地平線にする", () => {
    const g = daySkyGeometry(1000, 800, { x: 400, y: 400 });
    expect(g.cx).toBe(400);
    expect(Math.round(g.r)).toBe(Math.round(Math.hypot(600, 400)));
    expect(g.stops[0]).toBe(0);
    expect(g.stops[g.stops.length - 1]).toBe(1);
  });
  it("ホームの外ではてっぺんを画面の上の外に置く", () => {
    const g = daySkyGeometry(1000, 800, null);
    expect(g.cx).toBe(500);
    expect(g.cy).toBeLessThan(0);
  });
});

describe("声を聞いている間のきらめき", () => {
  const stars = makeStars(1280, 800);
  it("k が 0 ならふだんのまたたきと同じ", () => {
    for (const s of stars.slice(0, 20)) expect(sparkle(s, 12.3, 0)).toEqual({ alpha: twinkle(s, 12.3), scale: 1 });
  });
  it("k が 1 なら速く大きく点滅する（1 秒の中で明るさの幅が広がる）", () => {
    const s = stars[3];
    const span = (k: number) => {
      const v = Array.from({ length: 60 }, (_, i) => sparkle(s, 10 + i / 60, k).alpha);
      return Math.max(...v) - Math.min(...v);
    };
    expect(span(1)).toBeGreaterThan(span(0) * 2);
    for (let i = 0; i < 60; i++) {
      const p = sparkle(s, 10 + i / 60, 1);
      expect(p.alpha).toBeGreaterThanOrEqual(0);
      expect(p.alpha).toBeLessThanOrEqual(1);
      expect(p.scale).toBeLessThanOrEqual(1.9 + 1e-9);
    }
  });
});
