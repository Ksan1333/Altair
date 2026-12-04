import { beforeEach, describe, expect, it } from "vitest";
import { clearSplit, editParts, runSplit, shouldSplit, splitSnapshot, titleFromGoal } from "./split";

const input = {
  repoId: "repo-1",
  goal: "いくつもの頼みを一度に書いた",
  title: "分けて頼む",
  limitYen: "",
  limitMin: "",
  conversationId: "",
};

function reply(status: number, body: string) {
  return async () => new Response(body, { status });
}

describe("分ける途中の状態を画面の外で持つ（画面を移っても消えない）", () => {
  beforeEach(() => clearSplit());

  it("分けた結果は残り、直した中身も残り、閉じると消える", async () => {
    await runSplit(input, reply(200, JSON.stringify({ parts: [{ title: "A", goal: "a" }, { title: "B", goal: "b" }], notes: "C は作業にしない" })));
    // 部品（画面）が消えても、状態はここに残っている
    expect(splitSnapshot()).toMatchObject({ active: true, splitting: false, notes: "C は作業にしない" });
    expect(splitSnapshot().parts).toHaveLength(2);

    editParts([{ title: "A2", goal: "a2" }]);
    expect(splitSnapshot().parts).toEqual([{ title: "A2", goal: "a2" }]);

    clearSplit();
    expect(splitSnapshot()).toMatchObject({ active: false, splitting: false, parts: null });
  });

  it("分けている途中で閉じると、遅れて来た結果は捨てる", async () => {
    let resolve!: (r: Response) => void;
    const pending = new Promise<Response>((r) => {
      resolve = r;
    });
    const running = runSplit(input, () => pending);
    expect(splitSnapshot()).toMatchObject({ active: true, splitting: true });

    clearSplit();
    resolve(new Response(JSON.stringify({ parts: [{ title: "A", goal: "a" }], notes: "" }), { status: 200 }));
    await running;
    expect(splitSnapshot()).toMatchObject({ active: false, splitting: false, parts: null });
  });
});

describe("作業の名前を空で頼んだとき", () => {
  it("頼むことの最初の行から題名を付ける", () => {
    expect(titleFromGoal("README の誤字を直す")).toBe("README の誤字を直す");
    expect(titleFromGoal("\n  おはよう\n二行目")).toBe("おはよう");
    expect(titleFromGoal("あ".repeat(40))).toBe(`${"あ".repeat(30)}…`);
    expect(titleFromGoal("  \n ")).toBe("");
  });
});

describe("頼むときに自動で分けるか", () => {
  it("短い 1 行の頼みは分けず、長い頼みと何行もある頼みは分ける", () => {
    expect(shouldSplit("README の誤字を直す")).toBe(false);
    expect(shouldSplit("  ")).toBe(false);
    expect(shouldSplit("あ".repeat(60))).toBe(true);
    expect(shouldSplit("一覧を日にちで分ける\n行のどこを押しても開く")).toBe(true);
    expect(shouldSplit("一覧を日にちで分ける\n\n  ")).toBe(false);
  });
});
