import { describe, expect, it } from "vitest";
import { MOUTHS, mouthFrame, mouthFrames, mouthLine, pickMouth, type MouthSpec } from "./mouth";

/** 肌の色の 30×30 に、15 行目に暗い口の線を引いた絵 */
function face(): { width: number; height: number; data: Uint8ClampedArray } {
  const width = 30;
  const height = 30;
  const data = new Uint8ClampedArray(width * height * 4);
  for (let y = 0; y < height; y++)
    for (let x = 0; x < width; x++) {
      const i = (y * width + x) * 4;
      const line = y === 15 && x >= 10 && x <= 20;
      data.set(line ? [90, 40, 40, 255] : [230, 200, 180, 255], i);
    }
  return { width, height, data };
}
const SPEC: MouthSpec = { cx: 15, hw: 6, find: [12, 18], hold: 2, fall: 4, shape: 2, frames: { closed: 0, half: 1.5, open: 3 } };
const at = (r: { width: number; data: Uint8ClampedArray }, x: number, y: number) => Array.from(r.data.slice((y * r.width + x) * 4, (y * r.width + x) * 4 + 3));

describe("口の差分", () => {
  it("いちばん暗い行を口の線とみなし、その下から動かす", () => {
    expect(mouthLine(face(), SPEC, 15)).toBe(16);
  });
  it("開くと線の下に口の中の暗い色のすき間ができ、元の絵は変えない", () => {
    const src = face();
    const before = Array.from(src.data);
    const open = mouthFrame(src, SPEC, 3);
    expect(at(open, 15, 15)).toEqual([90, 40, 40]);
    const gap = at(open, 15, 17);
    expect(gap[0]).toBeLessThan(90);
    expect(at(open, 2, 17)).toEqual([230, 200, 180]);
    expect(Array.from(src.data)).toEqual(before);
  });
  it("閉じる差分（マイナス）は下の画素を上へ詰める", () => {
    const src = face();
    // 16〜17 行も暗くして開いた口にする
    for (const y of [16, 17]) for (let x = 10; x <= 20; x++) src.data.set([90, 40, 40, 255], (y * 30 + x) * 4);
    const closed = mouthFrame(src, { ...SPEC, lineAt: 16 }, -2);
    expect(at(closed, 15, 16)).toEqual([230, 200, 180]);
  });
  it("選べる声の両方に口の形があり、3 つの差分を作る", () => {
    expect(Object.keys(MOUTHS).sort()).toEqual(["14", "53"]);
    const f = mouthFrames(face(), 53);
    expect(f && Object.keys(f)).toEqual(["closed", "half", "open"]);
    expect(mouthFrames(face(), 3)).toBeNull();
  });
  it("声の大きさで差分を選ぶ", () => {
    expect(pickMouth(0.1)).toBe("closed");
    expect(pickMouth(0.3)).toBe("half");
    expect(pickMouth(0.8)).toBe("open");
  });
});
