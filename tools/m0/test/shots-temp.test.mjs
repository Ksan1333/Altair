import test from "node:test";
import assert from "node:assert/strict";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { tempBase, newTempDir, removeDirBestEffort } from "../lib/shots-temp.mjs";

test("一時フォルダーは worktree の tools/out/.tmp に作る", () => {
  assert.equal(tempBase("/work/wt/repo"), path.join("/work/wt/repo", "tools", "out", ".tmp"));
});

test("親を作って、重ならない名前の一時フォルダーを作る", () => {
  const root = fs.mkdtempSync(path.join(os.tmpdir(), "shots-temp-test-"));
  try {
    const base = tempBase(root);
    const a = newTempDir(base, "data-");
    const b = newTempDir(base, "data-");
    assert.ok(fs.statSync(a).isDirectory());
    assert.ok(fs.statSync(b).isDirectory());
    assert.notEqual(a, b);
    assert.equal(path.dirname(a), base);
  } finally {
    fs.rmSync(root, { recursive: true, force: true });
  }
});

test("消せないフォルダーでも落ちず、警告だけ出す", () => {
  const warnings = [];
  const result = removeDirBestEffort(
    "somewhere",
    (m) => warnings.push(m),
    () => {
      const e = new Error("使用中");
      e.code = "EPERM";
      throw e;
    },
  );
  assert.equal(result, false);
  assert.equal(warnings.length, 1);
  assert.match(warnings[0], /消せません/);
});

test("無いフォルダーは消せたことにする", () => {
  const result = removeDirBestEffort(
    "somewhere",
    () => assert.fail("警告を出さない"),
    () => {
      const e = new Error("無い");
      e.code = "ENOENT";
      throw e;
    },
  );
  assert.equal(result, true);
});

test("実在するフォルダーを消せる", () => {
  const root = fs.mkdtempSync(path.join(os.tmpdir(), "shots-temp-test-"));
  const dir = newTempDir(root, "d-");
  assert.equal(removeDirBestEffort(dir), true);
  assert.equal(fs.existsSync(dir), false);
  fs.rmSync(root, { recursive: true, force: true });
});
