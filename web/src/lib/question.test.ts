import { describe, expect, it } from "vitest";
import { questionFromResult, questionOptions } from "./question";

describe("questionOptions", () => {
  it("問いが 1 つのときだけ選択肢を出す", () => {
    expect(questionOptions({ questions: [{ question: "どれ？", options: [{ label: "設定" }, { label: "ホーム" }, { label: "" }] }] })).toEqual(["設定", "ホーム"]);
    expect(questionOptions({ questions: [{ options: [{ label: "A" }] }, { options: [{ label: "B" }] }] })).toEqual([]);
    expect(questionOptions({})).toEqual([]);
  });
  it("result から問いの文を取り出す", () => {
    expect(questionFromResult("エージェントが聞いています：どれ？")).toBe("どれ？");
  });
});
