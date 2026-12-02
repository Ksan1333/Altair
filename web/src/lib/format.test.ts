import { describe, expect, it } from "vitest";
import { ago, deepseekBand, deepseekPeak, duration, tokens, whenLabel, yen } from "./format";

// 日本時間の日時（2026-11-30 は月曜）
const jst = (s: string) => Date.parse(`${s}+09:00`);

describe("書き方", () => {
  it("金額", () => {
    expect(yen(1284.4)).toBe("1,284 円");
    expect(yen(0)).toBe("0 円");
    expect(yen(0.18)).toBe("1 円未満");
  });

  it("時間", () => {
    expect(duration(0, 18 * 60000)).toBe("18 分");
    expect(duration(0, 65 * 60000)).toBe("1 時間 5 分");
    expect(ago(jst("2026-11-30T22:36:00"), jst("2026-11-30T22:38:00"))).toBe("2 分前");
  });
});

describe("DeepSeek の時間帯", () => {
  it("平日の 10〜13 時と 15〜19 時が混む。土日は空く", () => {
    expect(deepseekPeak(jst("2026-11-30T10:00:00"))).toBe(true);
    expect(deepseekPeak(jst("2026-11-30T12:59:00"))).toBe(true);
    expect(deepseekPeak(jst("2026-11-30T13:00:00"))).toBe(false);
    expect(deepseekPeak(jst("2026-11-30T18:30:00"))).toBe(true);
    expect(deepseekPeak(jst("2026-11-30T22:40:00"))).toBe(false);
    expect(deepseekPeak(jst("2026-12-05T11:00:00"))).toBe(false);
  });

  it("次に変わる時刻", () => {
    const now = jst("2026-11-30T22:40:00");
    const b = deepseekBand(now);
    expect(b).toEqual({ peak: false, untilMs: jst("2026-12-01T10:00:00") });
    expect(whenLabel(b.untilMs, now)).toBe("あす 10:00");
    // 金曜の夜は月曜の朝まで空く
    const fri = jst("2026-12-04T20:00:00");
    expect(whenLabel(deepseekBand(fri).untilMs, fri)).toBe("月曜 10:00");
  });
});

describe("トークンの数", () => {
  it("1 万からは万で出す", () => {
    expect(tokens(860)).toBe("860");
    expect(tokens(12_345)).toBe("1.2 万");
    expect(tokens(30_000)).toBe("3 万");
    expect(tokens(3_456_789)).toBe("346 万");
  });
});
