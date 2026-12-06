import { describe, expect, it } from "vitest";
import { baseName, classify, decodeText, extOf, fitSize, formatSize, imageMime, joinPages, joinTextItems, tidyText } from "./attach";

describe("種類の判定", () => {
  it("拡張子と MIME から決める", () => {
    expect(classify("写真.JPG")).toBe("image");
    expect(classify("clip", "image/png")).toBe("image");
    expect(classify("資料.pdf")).toBe("pdf");
    expect(classify("メモ.md")).toBe("text");
    expect(classify("main.rs")).toBe("text");
    expect(classify("x", "text/plain")).toBe("text");
    expect(classify("動画.mp4")).toBeNull();
    expect(classify("README")).toBeNull();
    expect(classify("a.svg", "image/svg+xml")).toBeNull();
  });

  it("パスと拡張子を切り出す", () => {
    expect(baseName("C:\\Users\\me\\資料\\報告.pdf")).toBe("報告.pdf");
    expect(baseName("/home/me/a.txt")).toBe("a.txt");
    expect(extOf("C:\\dir.v2\\README")).toBe("");
    expect(extOf(".gitignore")).toBe("");
    expect(extOf("a.tar.GZ")).toBe("gz");
    expect(imageMime("a.jpeg")).toBe("image/jpeg");
    expect(imageMime("a.bin", "image/png")).toBe("image/png");
  });
});

describe("文字コード", () => {
  const enc = (s: string) => new TextEncoder().encode(s);

  it("UTF-8 と BOM つきを読む", () => {
    expect(decodeText(enc("こんにちは"))).toBe("こんにちは");
    expect(decodeText(new Uint8Array([0xef, 0xbb, 0xbf, ...enc("BOM付き")]))).toBe("BOM付き");
    expect(decodeText(new Uint8Array([0xff, 0xfe, 0x42, 0x30]))).toBe("あ");
  });

  it("UTF-8 で読めなければ Shift_JIS として読む", () => {
    // 「日本語テスト」の Shift_JIS
    const sjis = new Uint8Array([0x93, 0xfa, 0x96, 0x7b, 0x8c, 0xea, 0x83, 0x65, 0x83, 0x58, 0x83, 0x67]);
    expect(decodeText(sjis)).toBe("日本語テスト");
  });

  it("NUL を含むものは文字のファイルとみなさない", () => {
    expect(decodeText(new Uint8Array([0x89, 0x50, 0x4e, 0x47, 0x00, 0x01]))).toBeNull();
  });

  it("改行を揃えて前後の空行を除く", () => {
    expect(tidyText("\r\n\n本文\r\n2行目\r\n\n")).toBe("本文\n2行目");
  });
});

describe("画像の大きさ", () => {
  it("長い辺を上限に収め、大きくはしない", () => {
    expect(fitSize(3200, 1600, 1600)).toEqual({ width: 1600, height: 800 });
    expect(fitSize(900, 2700, 1600)).toEqual({ width: 533, height: 1600 });
    expect(fitSize(800, 600, 1600)).toEqual({ width: 800, height: 600 });
    expect(fitSize(0, 0, 100)).toEqual({ width: 1, height: 1 });
  });

  it("大きさを読みやすく", () => {
    expect(formatSize(512)).toBe("512 B");
    expect(formatSize(2048)).toBe("2 KB");
    expect(formatSize(3.5 * 1024 * 1024)).toBe("3.5 MB");
  });
});

describe("PDF の文字", () => {
  it("行の終わりで改行する", () => {
    const items = [{ str: "第1章 " , hasEOL: false }, { str: "はじめに", hasEOL: true }, { type: "beginMarkedContent" }, { str: "本文です", hasEOL: false }];
    expect(joinTextItems(items)).toBe("第1章 はじめに\n本文です");
  });

  it("2 ページ以上ならページの区切りを入れる", () => {
    expect(joinPages(["1枚だけ"])).toBe("1枚だけ");
    expect(joinPages([])).toBe("");
    expect(joinPages(["表紙", "  ", "本文"])).toBe("--- 1 ページ ---\n表紙\n\n--- 3 ページ ---\n本文");
  });
});
