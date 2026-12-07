import { afterEach, describe, expect, it } from "vitest";
import { setWorkDraft, takeWorkDraft } from "./workDraft";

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
