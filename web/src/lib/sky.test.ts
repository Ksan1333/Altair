import { describe, expect, it } from "vitest";
import { constellations, hash01, orbitPeriod, orbitRadii } from "./sky";

describe("早見盤の作業の描き方", () => {
  it("軌道は太陽の外から円盤の半分までに並び、外ほどゆっくり回る", () => {
    const r = orbitRadii(3, 48, 228);
    expect(r[0]).toBe(64);
    expect(r[2]).toBeCloseTo(228 * 0.44);
    expect(orbitRadii(0, 48, 228)).toEqual([]);
    expect(orbitPeriod(2)).toBeGreaterThan(orbitPeriod(0));
  });
  it("終わった作業はリポジトリごとの星座になり、終わった順に結ぶ", () => {
    const done = [
      { id: "a", title: "A", repo: "lib", at: 3 },
      { id: "b", title: "B", repo: "app", at: 2 },
      { id: "c", title: "C", repo: "lib", at: 1 },
      { id: "d", title: "D", repo: "lib", at: 4 },
    ];
    const cs = constellations(done, 200, 180, 4, 2);
    expect(cs.map((x) => x.repo)).toEqual(["app", "lib"]);
    // 1 つの星座は新しい 2 つまで、終わった順
    expect(cs[1].stars.map((s) => s.id)).toEqual(["a", "d"]);
    // 星は円盤の外側（中心から 60〜88%）に置く。毎回同じ場所
    for (const s of cs.flatMap((x) => x.stars)) {
      const d = Math.hypot(s.x - 200, s.y - 200);
      expect(d).toBeGreaterThanOrEqual(180 * 0.6 - 0.01);
      expect(d).toBeLessThanOrEqual(180 * 0.88 + 0.01);
    }
    expect(constellations(done, 200, 180, 4, 2)).toEqual(cs);
    expect(hash01("x")).toBe(hash01("x"));
    // リポジトリの数を絞る（最近終わったものから）
    expect(constellations(done, 200, 180, 1, 8).map((x) => x.repo)).toEqual(["lib"]);
  });
});
