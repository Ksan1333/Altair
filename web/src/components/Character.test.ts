import { describe, expect, it } from "vitest";
import { mouthFrame, starPoints } from "./Character";

describe("右下の案内役", () => {
  it("声の大きさで口の差分を選ぶ", () => {
    expect(mouthFrame(0)).toBe("closed");
    expect(mouthFrame(0.14)).toBe("closed");
    expect(mouthFrame(0.3)).toBe("half");
    expect(mouthFrame(0.9)).toBe("open");
  });
  it("星は 10 の頂点で、いちばん上が真上", () => {
    const pts = starPoints(100, 100, 50, 25).split(" ");
    expect(pts).toHaveLength(10);
    expect(pts[0]).toBe("100.0,50.0");
  });
});
