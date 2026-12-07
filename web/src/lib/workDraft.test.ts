import { afterEach, describe, expect, it } from "vitest";
import { setWorkDraft, takeWorkDraft, usesPaidModel } from "./workDraft";

describe("takeWorkDraft", () => {
  afterEach(() => {
    takeWorkDraft(undefined);
    takeWorkDraft("c1");
  });
  it("あての会話のときだけ 1 回受け取れる", () => {
    setWorkDraft({ goal: "直して", conversationId: "c1" });
    expect(takeWorkDraft(undefined)).toBeNull();
    expect(takeWorkDraft("c1")?.goal).toBe("直して");
    expect(takeWorkDraft("c1")).toBeNull();
  });
  it("会話を決めていない下書きは新しい会話あて", () => {
    setWorkDraft({ goal: "", repoId: "r1" });
    expect(takeWorkDraft(undefined)?.repoId).toBe("r1");
  });
});

describe("usesPaidModel", () => {
  it("ローカルだけのリポジトリと、この PC のモデルは 0 円", () => {
    expect(usesPaidModel("local", "")).toBe(false);
    expect(usesPaidModel("open", "local/qwen3")).toBe(false);
  });
  it("ほかは有料のモデルを使う", () => {
    expect(usesPaidModel("open", "")).toBe(true);
    expect(usesPaidModel("no_retention", "")).toBe(true);
  });
});
