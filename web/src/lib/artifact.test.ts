import { describe, expect, it } from "vitest";
import { captionText, fileName, kindLabel, lastMark, segments, stripRuby } from "./artifact";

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
      { type: "draft", title: "ログイン画面", kind: "html", lines: 2, closed: false, edit: false },
    ]);
    // 開きの印の途中
    expect(segments("作ります。<artifact tit")).toEqual([
      { type: "text", text: "作ります。" },
      { type: "draft", title: "", kind: "html", lines: 0, closed: false, edit: false },
    ]);
    // 閉じたあとの文は出す。種類がなくても中身が svg なら svg
    expect(segments("<artifact title='星'>\n<svg viewBox=\"0 0 1 1\"/>\n</artifact>\nどうぞ")).toEqual([
      { type: "draft", title: "星", kind: "svg", lines: 1, closed: true, edit: false },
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

describe("新しい種類と一部だけ直す", () => {
  it("React・文書・図の種類と、直している途中を見分ける", () => {
    const s = segments('<artifact title="画面" mode="edit">\n<<<<<<< 前\nx');
    expect(s).toEqual([{ type: "draft", title: "画面", kind: "html", lines: 2, closed: false, edit: true }]);
    expect((segments('<artifact title="a" kind="tsx">\nexport default 1')[0] as { kind: string }).kind).toBe("react");
    expect(kindLabel("markdown")).toBe("文書");
    expect(fileName("手順", "markdown", 2)).toBe("手順-v2.md");
    expect(fileName("部品", "react", 1)).toBe("部品-v1.jsx");
  });
});

describe("字幕の文", () => {
  it("アーティファクトの中身を出さない", () => {
    expect(captionText('作ります。\n<artifact title="画面">\n<div>長い中身</div>')).toBe("作ります。\n［画面を書いています…］");
    expect(captionText("できました。\n⟦artifact:a:1⟧")).toBe("できました。\n［アーティファクトを画面に出しました］");
  });
});

describe("英語の名前の読み", () => {
  it("画面では《読み》を隠す", () => {
    expect(stripRuby("Keychron《キークロン》 K2 と HHKB《エイチエイチケービー》")).toBe("Keychron K2 と HHKB");
    expect(stripRuby("日本語《にほんご》")).toBe("日本語《にほんご》");
  });
});

import { fitsInline } from "../components/ArtifactPanel";
describe("会話の中に出す大きさ", () => {
  it("窓の半分までならその場に出す", () => {
    expect(fitsInline(400, 800)).toBe(true);
    expect(fitsInline(401, 800)).toBe(false);
    expect(fitsInline(0, 800)).toBe(false);
  });
});
