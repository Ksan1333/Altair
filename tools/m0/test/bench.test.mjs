import test from "node:test";
import assert from "node:assert/strict";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { loadTask, buildPrompt, buildRetryPrompt, resultTable } from "../lib/bench.mjs";

const writeTask = (obj) => {
  const file = path.join(fs.mkdtempSync(path.join(os.tmpdir(), "altair-task-")), "t.json");
  fs.writeFileSync(file, JSON.stringify(obj));
  return file;
};

test("課題のファイル：足りない項目と、reference のない隠したテストを断る。既定値を入れる", () => {
  assert.throws(() => loadTask(writeTask({ id: "t1", repo: "x", base: "abc" })), /prompt・check がない/);
  assert.throws(() => loadTask(writeTask({ id: "t 1", repo: "x", base: "a", prompt: "p", check: "c" })), /英数字/);
  assert.throws(() => loadTask(writeTask({ id: "t1", repo: "x", base: "a", prompt: "p", check: "c", hiddenTests: ["t.js"] })), /reference/);
  const t = loadTask(writeTask({ id: "t1", repo: "x", base: "a", prompt: "p", check: "npm test" }));
  assert.deepEqual(t.check, ["npm test"]);
  assert.deepEqual(t.setup, []);
  assert.equal(t.capYen, 300);
  assert.equal(t.minutes, 30);
});

test("頼みの文：作業のフォルダー・使えるコマンド・確かめ方を書き、答えは書かない", () => {
  const t = { prompt: "mul を足す", allow: ["npm test"], check: ["npm test", "npm run lint"] };
  const p = buildPrompt(t, "C:\\work\\repo");
  assert.match(p, /^mul を足す/);
  assert.match(p, /作業のフォルダー（C:\\work\\repo）/);
  assert.match(p, /git status・.*・npm test/);
  assert.match(p, /npm test と npm run lint を動かす/);
  assert.match(buildRetryPrompt(t, { failed: "npm test", tail: "1 failing\n" }), /^確認（npm test）に落ちた。[\s\S]*1 failing/);
});

test("結果の表：同じ課題とモデルは最後の結果。DeepSeek か Kimi で 5 件中 3 件通れば満たす", () => {
  const r = (task, model, pass, extra = {}) => ({ task, model, pass, passOn: pass ? 1 : null, stoppedBy: null, yen: 10, minutes: 5, ...extra });
  const results = [
    r("t1", "deepseek", false),
    r("t1", "deepseek", true), // やり直して通った（最後を使う）
    r("t2", "kimi", true, { passOn: 2 }),
    r("t3", "deepseek", false, { stoppedBy: "cap" }),
    r("t3", "kimi", false, { stoppedBy: "timeout" }),
    r("t4", "deepseek", true, { testFilesChanged: ["tests/a.rs"] }),
    r("t5", "claude", true, { yen: undefined, minutes: null }),
  ];
  const t = resultTable(results);
  assert.equal(t.total, 5);
  assert.equal(t.passedCheap, 3);
  assert.equal(t.met, true);
  assert.match(t.md, /\| t1 \| ○ 1 回目（10 円・5 分） \| — \| — \|/);
  assert.match(t.md, /\| t2 \| — \| ○ 2 回目/);
  assert.match(t.md, /\| t3 \| × 上限（10 円・5 分） \| × 時間切れ/);
  assert.match(t.md, /テストを変えた/);
  assert.equal(resultTable(results.filter((x) => x.task !== "t4")).met, false);
});
