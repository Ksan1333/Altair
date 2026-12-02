import { describe, expect, it } from "vitest";
import { binaryKind, dayGroups, imageParts, fileParts, isTextFile, parseSse, splitSources, toMarkdown } from "./chat";

describe("流れてくる返事を読む", () => {
  it("終わった塊だけを読み、途中の行は残す", () => {
    const { events, rest } = parseSse('data: {"type":"delta","text":"こん"}\n\ndata: {"type":"delta","text":"にち"}\r\n\r\ndata: {"type":"de');
    expect(events).toEqual([
      { type: "delta", text: "こん" },
      { type: "delta", text: "にち" },
    ]);
    expect(rest).toBe('data: {"type":"de');
  });

  it("読めない行と data でない行は飛ばす", () => {
    const { events } = parseSse(': keep\n\ndata: {壊れた\n\ndata: {"type":"error","message":"x"}\n\n');
    expect(events).toEqual([{ type: "error", message: "x" }]);
  });
});

describe("会話を日にちで分ける", () => {
  it("今日・昨日・この 7 日・この 30 日・月ごと", () => {
    const now = new Date(2026, 11, 2, 10, 0).getTime();
    const at = (y: number, m: number, d: number, h = 12) => ({ updatedMs: new Date(y, m, d, h).getTime() });
    const items = [at(2026, 11, 2, 9), at(2026, 11, 2, 0), at(2026, 11, 1, 23), at(2026, 10, 28), at(2026, 10, 10), at(2026, 9, 31), at(2026, 9, 1)];
    const g = dayGroups(items, now);
    expect(g.map((x) => [x.label, x.items.length])).toEqual([
      ["今日", 2],
      ["昨日", 1],
      ["この 7 日", 1],
      ["この 30 日", 1],
      ["2026 年 10 月", 2],
    ]);
    expect(dayGroups([], now)).toEqual([]);
  });
});

describe("付けたファイル", () => {
  it("書いた文とファイルに分け、中身の閉じの印を戻す", () => {
    const parts = fileParts('見て\n\n<file name="a.ts">\nlet x = 1;\n<\\/file>\n</file>\n\n<file name="b.md">\n# 見出し\n</file>');
    expect(parts).toEqual([
      { type: "text", text: "見て\n\n" },
      { type: "file", name: "a.ts", body: "let x = 1;\n</file>" },
      { type: "text", text: "\n\n" },
      { type: "file", name: "b.md", body: "# 見出し" },
    ]);
    expect(fileParts("ふつうの文")).toEqual([{ type: "text", text: "ふつうの文" }]);
  });
  it("文字のファイルか見分ける", () => {
    expect(isTextFile("abc")).toBe(true);
    expect(isTextFile("\u0000PNG")).toBe(false);
  });
});

describe("Markdown に書き出す", () => {
  it("見出し・ひとこと・アーティファクトの中身", () => {
    const md = toMarkdown(
      "設定画面の案",
      [
        { role: "user", text: "作って", createdMs: 0 },
        { role: "assistant", text: "どうぞ。\n⟦artifact:a1:2⟧\n⟦artifact:zz:1⟧", createdMs: 1 },
      ],
      { "a1:2": { title: "画面", kind: "react", body: "export default 1" } },
      (ms) => `t${ms}`,
    );
    expect(md).toContain("# 設定画面の案");
    expect(md).toContain("## あなた（t0）\n\n作って");
    expect(md).toContain("**アーティファクト「画面」版 2**");
    expect(md).toContain("````jsx\nexport default 1\n````");
    expect(md).toContain("（アーティファクト。版 1）");
  });
});

describe("調べたところ", () => {
  it("本文・出典・写真に分ける", () => {
    const t = "テンキー付きはこの 2 つです。\n\n調べたところ：\n- 比べた記事 https://a.example/x\n- 画像: https://i.example/1.jpg\n- 画像: http://i.example/2.jpg";
    expect(splitSources(t)).toEqual({ body: "テンキー付きはこの 2 つです。", sources: [{ title: "比べた記事", url: "https://a.example/x" }], images: ["https://i.example/1.jpg"] });
    expect(splitSources("ふつう")).toEqual({ body: "ふつう", sources: [], images: [] });
  });
});

describe("付けた画像", () => {
  it("印を抜き出し、種類を見分ける", () => {
    const t = 'これは何？\n\n<image id="01a2-3b" name="画面.png"/>';
    expect(imageParts(t)).toEqual({ text: "これは何？", images: [{ id: "01a2-3b", name: "画面.png" }] });
    expect(imageParts("ふつう").images).toEqual([]);
    expect(binaryKind({ type: "image/png", name: "a.png" })).toBe("image");
    expect(binaryKind({ type: "", name: "資料.PDF" })).toBe("pdf");
    expect(binaryKind({ type: "image/svg+xml", name: "a.svg" })).toBeNull();
    expect(binaryKind({ type: "text/plain", name: "a.txt" })).toBeNull();
  });
});
