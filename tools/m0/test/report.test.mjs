import test from "node:test";
import assert from "node:assert/strict";
import { summarize, formatSummary, THRESHOLDS } from "../lib/report.mjs";

const jst = (s) => new Date(`${s}+09:00`).toISOString();
const row = (start, { hit, miss, conv = "c1", peak = false, output = 10, costYen = 0.1, label = "t" }) => ({
  time: start,
  start,
  label,
  provider: "deepseek",
  model: "deepseek-flash",
  status: 200,
  conv,
  hit,
  miss,
  cacheWrite: 0,
  output,
  peak,
  costYen,
});

test("全体・時間帯・会話の間・基準との比べをまとめる", () => {
  const rows = [
    row(jst("2026-12-01T20:00:00"), { hit: 0, miss: 1000 }), // 会話の最初
    row(jst("2026-12-01T20:00:30"), { hit: 900, miss: 100 }), // 30 秒あと
    row(jst("2026-12-01T20:10:30"), { hit: 800, miss: 200 }), // 10 分あと
    row(jst("2026-12-01T11:00:00"), { hit: 950, miss: 50, conv: "c2", peak: true }),
    { time: jst("2026-12-01T21:00:00"), provider: "deepseek", status: 429, error: "rate limited" },
    { time: jst("2026-12-01T21:00:01"), provider: "deepseek", event: "cap", spentYen: 1, capYen: 1 },
    { time: jst("2026-12-01T21:00:02"), provider: "deepseek", status: 200, usage: null, aborted: true },
    { time: jst("2026-12-01T21:00:03"), provider: "deepseek", event: "unpriced", model: "deepseek-unknown" },
  ];
  const s = summarize(rows);
  assert.equal(s.total.calls, 4);
  assert.equal(s.errors, 1);
  assert.equal(s.capped, 1);
  assert.equal(s.unpriced, 1);
  assert.equal(s.unknownUsage, 1);
  assert.equal(s.band.offPeak.calls, 3);
  assert.equal(s.band.offPeak.hitRate, 1700 / 3000);
  assert.equal(s.band.peak.hitRate, 0.95);
  assert.equal(s.byGap["会話の最初"].calls, 2); // c1 と c2 の最初
  assert.equal(s.byGap["1 分未満"].calls, 1);
  assert.equal(s.byGap["5〜30 分"].calls, 1);
  assert.equal(s.afterFirst.hitRate, 1700 / 2000);
  assert.deepEqual(Object.keys(s.byDay), ["2026-12-01"]);
  assert.equal(s.verdict.offPeak.threshold, THRESHOLDS.offPeak);
  assert.equal(s.verdict.offPeak.ok, false);
  assert.equal(s.verdict.peak.ok, true);
  assert.equal(s.verdict.peak.enough, false); // 30 回未満は参考
  const text = formatSummary(s);
  assert.match(text, /空き時間帯：56\.7%／基準 76\.0% → 下回る（呼び出しが 30 回未満なので参考）/);
  assert.match(text, /混む時間帯：95\.0%／基準 91\.0% → 上回る/);
});

test("日本時間の日付で分ける（UTC の日付ではない）", () => {
  const s = summarize([row("2026-11-30T15:30:00.000Z", { hit: 1, miss: 1 }), row("2026-11-30T14:30:00.000Z", { hit: 1, miss: 1, conv: "c9" })]);
  assert.deepEqual(Object.keys(s.byDay).sort(), ["2026-11-30", "2026-12-01"]);
});

test("記録がなくても落ちない", () => {
  const s = summarize([]);
  assert.equal(s.total.hitRate, null);
  assert.match(formatSummary(s), /まだ測っていない/);
});
