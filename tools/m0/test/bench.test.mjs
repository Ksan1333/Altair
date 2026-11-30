import test from "node:test";
import assert from "node:assert/strict";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { loadTask, buildPrompt, buildRetryPrompt, resultTable, counted, NOT_COUNTED, stopReason, taskFiles } from "../lib/bench.mjs";
import { balanceText } from "../lib/balance.mjs";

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

test("結果の表：課題の一覧を渡すと、結果のない課題も行にし、決まったか・まだかを分ける", () => {
  const r = (task, model, pass, stoppedBy = null) => ({ task, model, pass, passOn: pass ? 1 : null, stoppedBy });
  const ids = ["a", "b", "c", "d", "e"];
  // 2 件通り、残り 3 件は結果がない → まだ決まらない
  let t = resultTable([r("a", "deepseek", true), r("b", "kimi", true), r("z", "deepseek", true)], ids);
  assert.equal(t.total, 5);
  assert.equal(t.passedCheap, 2); // 一覧にない z は数えない
  assert.equal(t.unsettled, 3);
  assert.equal(t.met, false);
  assert.match(t.verdict, /まだ決まらない（結果のそろっていない課題が 3 件）/);
  assert.match(t.md, /\| e \| — \| — \| — \|/);
  // 残高切れは数えないので、DeepSeek・Kimi の両方が落ちていても決まっていない
  t = resultTable([r("a", "deepseek", true), r("b", "deepseek", false), r("b", "kimi", false), r("c", "deepseek", false), r("c", "kimi", false), r("d", "deepseek", false), r("d", "kimi", false, "balance")], ids);
  assert.equal(t.unsettled, 2); // d（残高切れ）と e（結果なし）
  assert.match(t.verdict, /まだ決まらない/);
  assert.match(t.md, /× 残高切れ（数えない）/);
  // 1 件しか通らず、残り 1 件が通っても 3 件に届かない → 満たさない
  t = resultTable([r("a", "deepseek", true), r("b", "deepseek", false), r("b", "kimi", false), r("c", "deepseek", false), r("c", "kimi", false), r("d", "deepseek", false), r("d", "kimi", false, "timeout")], ids);
  assert.equal(t.unsettled, 1);
  assert.match(t.verdict, /満たさない/);
  // 3 件通れば、残りがまだでも満たす
  t = resultTable([r("a", "deepseek", true), r("b", "deepseek", false), r("b", "kimi", true), r("c", "deepseek", true)], ids);
  assert.equal(t.met, true);
  assert.equal(t.verdict, "次へ進む条件を満たす");
});

test("数える結果：通ったもの、またはモデルの作業の結果として通らなかったものだけ", () => {
  assert.equal(counted(undefined), false);
  assert.equal(counted({ pass: true, stoppedBy: "balance" }), true); // 残高が尽きても、確認に通っていれば通った
  assert.equal(counted({ pass: false, stoppedBy: null }), true);
  for (const s of ["timeout", "cap", "error"]) assert.equal(counted({ pass: false, stoppedBy: s }), true, s);
  for (const s of NOT_COUNTED) assert.equal(counted({ pass: false, stoppedBy: s }), false, s);
});

test("止まり方：上流の断り・混雑・つながらないは、時間切れ・上限・失敗より先に見る", () => {
  const relay = (o = {}) => ({ fatal: null, lastStatus: 200, calls: 3, netErrors: 0, blocked: 0, ...o });
  const apiError = [{ name: "APIError" }];
  assert.equal(stopReason({ timedOut: false, relay: relay() }), null);
  assert.equal(stopReason({ timedOut: false, relay: relay(), errors: [{ name: "MessageAbortedError" }] }), null);
  assert.equal(stopReason({ timedOut: false, relay: relay(), errors: apiError }), "error");
  assert.equal(stopReason({ timedOut: false, relay: relay({ blocked: 1 }), errors: apiError }), "cap");
  assert.equal(stopReason({ timedOut: true, relay: relay() }), "timeout");
  assert.equal(stopReason({ timedOut: true, relay: relay({ fatal: { kind: "daily-limit" }, lastStatus: 429 }) }), "daily-limit");
  assert.equal(stopReason({ timedOut: false, relay: relay({ fatal: { kind: "balance" }, blocked: 1 }), errors: apiError }), "balance");
  // 429 が続くと、OpenCode は何回かやり直してから session.error で止まる（時間切れとは限らない）
  assert.equal(stopReason({ timedOut: true, relay: relay({ lastStatus: 429 }) }), "rate-limit");
  assert.equal(stopReason({ timedOut: false, relay: relay({ lastStatus: 429 }), errors: apiError }), "rate-limit");
  // つながらなくなって止まったときも、最初からでも途中からでも数えない
  assert.equal(stopReason({ timedOut: false, relay: relay({ calls: 0, netErrors: 2, lastStatus: 0 }), errors: apiError }), "network");
  assert.equal(stopReason({ timedOut: true, relay: relay({ calls: 5, netErrors: 2, lastStatus: 0 }) }), "network");
  // 途中で 429 やつながらないことがあっても、やり直して通り、止まらずに終わったなら止まり方はない
  assert.equal(stopReason({ timedOut: false, relay: relay({ netErrors: 2, lastStatus: 200 }) }), null);
});

test("課題のフォルダー：*.json を名前の順に", () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), "altair-tasks-"));
  for (const f of ["b.json", "a.json", "notes.md", "c.json"]) fs.writeFileSync(path.join(dir, f), "{}");
  assert.deepEqual(taskFiles(dir).map((f) => path.basename(f)), ["a.json", "b.json", "c.json"]);
});

test("残高の 1 行：DeepSeek と Moonshot の答えの形を読む（米ドルは円の目安も）", () => {
  assert.equal(balanceText("deepseek", { is_available: true, balance_infos: [{ currency: "USD", total_balance: "2.00" }] }, 159), "USD 2.00（約 318 円）");
  assert.equal(balanceText("deepseek", { is_available: false, balance_infos: [{ currency: "CNY", total_balance: "0.00" }] }, 159), "CNY 0.00（使えない状態）");
  assert.equal(balanceText("kimi", { data: { available_balance: 10, voucher_balance: 5, cash_balance: 5 } }, 159), "USD 10（約 1,590 円。現金 5・クーポン 5）");
  assert.equal(balanceText("kimi", {}), "残高の情報がない");
});
