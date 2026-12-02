import { describe, expect, it } from "vitest";
import { fileName, lastMark, segments } from "./artifact";

describe("アーティファクトの印", () => {
  it("残した返事の印をカードに分ける", () => {
    expect(segments("案です。\n⟦artifact:a1:2⟧\n色は変えられます。")).toEqual([
      { type: "text", text: "案です。\n" },
      { type: "artifact", id: "a1", version: 2 },
      { type: "text", text: "\n色は変えられます。" },
    ]);
    expect(segments("ふつうの返事")).toEqual([{ type: "text", text: "ふつうの返事" }]);
    expect(lastMark("⟦artifact:a:1⟧ と ⟦artifact:b:3⟧")).toEqual({ id: "b", version: 3 });
    expect(lastMark("なし")).toBeNull();
  });

  it("書いている途中は中身の代わりに題名と行の数を出す", () => {
    expect(segments('作ります。\n<artifact title="ログイン画面" kind="html">\n<div>\n<p>a</p>\n')).toEqual([
      { type: "text", text: "作ります。\n" },
      { type: "draft", title: "ログイン画面", kind: "html", lines: 2, closed: false },
    ]);
    // 開きの印の途中
    expect(segments("作ります。<artifact tit")).toEqual([
      { type: "text", text: "作ります。" },
      { type: "draft", title: "", kind: "html", lines: 0, closed: false },
    ]);
    // 閉じたあとの文は出す。種類がなくても中身が svg なら svg
    expect(segments("<artifact title='星'>\n<svg viewBox=\"0 0 1 1\"/>\n</artifact>\nどうぞ")).toEqual([
      { type: "draft", title: "星", kind: "svg", lines: 1, closed: true },
      { type: "text", text: "\nどうぞ" },
    ]);
    // 似た言葉は印にしない
    expect(segments("<artifacts> の話")).toEqual([{ type: "text", text: "<artifacts> の話" }]);
  });

  it("保存するファイルの名前", () => {
    expect(fileName('ログイン/画面:"案"', "html", 2)).toBe("ログイン画面案-v2.html");
    expect(fileName("  ", "svg", 1)).toBe("artifact-v1.svg");
  });
});
