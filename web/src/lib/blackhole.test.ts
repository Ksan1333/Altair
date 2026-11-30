import { describe, expect, it } from "vitest";
import { SHADOW_RATIO, lensMap } from "./blackhole";
import { BEAT_S, D_AEOLIAN, PHRASES, SONG, VOWELS, diatonicShift, midiToHz, songBeats } from "./siren";

describe("ブラックホールの向こう", () => {
  const w = 200;
  const h = 120;
  const ring = 30;
  const m = lensMap(w, h, w / 2, h / 2, ring, 0);
  const at = (x: number, y: number) => {
    const i = Math.floor(y) * w + Math.floor(x);
    return { sx: m.sx[i], sy: m.sy[i] };
  };

  it("影の中は空を映さない", () => {
    const c = at(w / 2, h / 2);
    expect(Number.isNaN(c.sx)).toBe(true);
    const edge = at(w / 2 + ring * SHADOW_RATIO - 2, h / 2);
    expect(Number.isNaN(edge.sx)).toBe(true);
  });

  it("アインシュタインの輪の上は、ブラックホールの真後ろの空を映す", () => {
    const p = at(w / 2 + ring, h / 2);
    expect(Math.hypot(p.sx, p.sy)).toBeLessThan(2);
  });

  it("輪の内側は反対側の空が裏返って映り、遠くはほとんど曲がらない", () => {
    const inner = at(w / 2 + ring * 0.75, h / 2);
    expect(inner.sx).toBeLessThan(0);
    const far = at(w / 2 + 95, h / 2);
    const d = 95 - 0.5 + 0.5;
    // 遠くのずれは θE²/θ ぶんだけ（輪の半径の 1/3 ほど）
    expect(far.sx).toBeGreaterThan(d - ring);
    expect(far.sx).toBeLessThan(d);
  });

  it("回るねじれは中心に近いほど強い", () => {
    const tw = lensMap(w, h, w / 2, h / 2, ring, 0.35);
    const angle = (mm: typeof m, x: number) => {
      const i = Math.floor(h / 2) * w + Math.floor(x);
      return Math.atan2(mm.sy[i], mm.sx[i]);
    };
    const near = Math.abs(angle(tw, w / 2 + ring * 1.3) - angle(m, w / 2 + ring * 1.3));
    const far = Math.abs(angle(tw, w / 2 + 95) - angle(m, w / 2 + 95));
    expect(near).toBeGreaterThan(far * 3);
  });
});

describe("セイレーンの歌", () => {
  const all = SONG.flatMap((s) => PHRASES[s.phrase].map(([n]) => n));

  it("旋律は D のエオリアの音だけで、女声の高さ（A3〜G5）に収まる", () => {
    for (const n of all) {
      expect(D_AEOLIAN).toContain(n % 12);
      expect(n).toBeGreaterThanOrEqual(57);
      expect(n).toBeLessThanOrEqual(79);
    }
  });

  it("フレーズは D か A で終わる", () => {
    for (const p of Object.values(PHRASES)) expect([2, 9]).toContain(p[p.length - 1][0] % 12);
  });

  it("3 度下の声も音階の中にあり、元の音より 3〜4 半音低い", () => {
    for (const n of all) {
      const low = diatonicShift(n, -2);
      expect(D_AEOLIAN).toContain(((low % 12) + 12) % 12);
      expect(n - low).toBeGreaterThanOrEqual(3);
      expect(n - low).toBeLessThanOrEqual(4);
    }
    expect(diatonicShift(62, 1)).toBe(64);
    expect(diatonicShift(72, 1)).toBe(74);
  });

  it("1 回分は 40〜50 秒で、音の高さは正しく、母音は 3 つ", () => {
    const s = songBeats() * BEAT_S;
    expect(s).toBeGreaterThan(40);
    expect(s).toBeLessThan(50);
    expect(midiToHz(69)).toBeCloseTo(440, 6);
    expect(midiToHz(62)).toBeCloseTo(293.66, 1);
    expect(Object.keys(VOWELS)).toEqual(["a", "o", "u"]);
  });
});
