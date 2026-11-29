import test from "node:test";
import assert from "node:assert/strict";
import { isDeepSeekPeak, callCostUsd, splitUsage, hitRate, toYen } from "../lib/pricing.mjs";

// 日本時間で書いた時刻（2026-11-29 は日曜、2026-12-01 は火曜、2027-01-01 は金曜で中国の祝日）
const jst = (s) => new Date(`${s}+09:00`);

test("混む時間帯は平日の日本時間 10〜13 時と 15〜19 時（始まりを含み、終わりを含まない）", () => {
  assert.equal(isDeepSeekPeak(jst("2026-12-01T09:59")), false);
  assert.equal(isDeepSeekPeak(jst("2026-12-01T10:00")), true);
  assert.equal(isDeepSeekPeak(jst("2026-12-01T12:59")), true);
  assert.equal(isDeepSeekPeak(jst("2026-12-01T13:00")), false);
  assert.equal(isDeepSeekPeak(jst("2026-12-01T14:59")), false);
  assert.equal(isDeepSeekPeak(jst("2026-12-01T15:00")), true);
  assert.equal(isDeepSeekPeak(jst("2026-12-01T18:59")), true);
  assert.equal(isDeepSeekPeak(jst("2026-12-01T19:00")), false);
  assert.equal(isDeepSeekPeak(jst("2026-11-30T10:30")), true); // 月曜
});

test("土日と中国の祝日は一日中空き", () => {
  assert.equal(isDeepSeekPeak(jst("2026-11-29T11:00")), false); // 日曜
  assert.equal(isDeepSeekPeak(jst("2026-12-05T16:00")), false); // 土曜
  assert.equal(isDeepSeekPeak(jst("2027-01-01T11:00")), false); // 金曜・元日
  assert.equal(isDeepSeekPeak(jst("2027-01-01T11:00"), []), true); // 祝日の表がなければ混む
});

test("金額：DeepSeek は混む時間帯に 2 倍、Kimi は時間帯で変わらずキャッシュの書き込みを足す", () => {
  const m = 1e6;
  const off = callCostUsd({ model: "deepseek/deepseek-flash", hit: m, miss: m, output: m, time: jst("2026-12-01T20:00") });
  const peak = callCostUsd({ model: "deepseek/deepseek-flash", hit: m, miss: m, output: m, time: jst("2026-12-01T11:00") });
  assert.ok(Math.abs(off - 0.753) < 1e-12, String(off));
  assert.ok(Math.abs(peak - 1.506) < 1e-12, String(peak));
  const kimi = callCostUsd({ model: "moonshotai/kimi-k3.1-pro", hit: m, miss: m, cacheWrite: m, output: m, time: jst("2026-12-01T11:00") });
  assert.ok(Math.abs(kimi - 14.2) < 1e-12, String(kimi));
  assert.throws(() => callCostUsd({ model: "x/unknown", time: new Date() }), /料金表にない/);
  assert.equal(toYen(1), 159);
});

test("usage の読み方：DeepSeek と Moonshot", () => {
  assert.deepEqual(
    splitUsage({ prompt_tokens: 1000, completion_tokens: 50, prompt_cache_hit_tokens: 640, prompt_cache_miss_tokens: 360, completion_tokens_details: { reasoning_tokens: 20 } }),
    { prompt: 1000, hit: 640, miss: 360, cacheWrite: 0, output: 50, reasoning: 20 },
  );
  assert.deepEqual(splitUsage({ prompt_tokens: 1000, completion_tokens: 10, prompt_tokens_details: { cached_tokens: 600, cache_write_tokens: 300 } }), {
    prompt: 1000,
    hit: 600,
    miss: 100,
    cacheWrite: 300,
    output: 10,
    reasoning: 0,
  });
  assert.equal(splitUsage({ prompt_tokens: 500, completion_tokens: 5, cached_tokens: 200 }).hit, 200);
  assert.equal(splitUsage(null), null);
});

test("命中率", () => {
  assert.equal(hitRate({ hit: 3, miss: 1 }), 0.75);
  assert.equal(hitRate({ hit: 2, miss: 1, cacheWrite: 1 }), 0.5);
  assert.equal(hitRate({ hit: 0, miss: 0 }), null);
});
