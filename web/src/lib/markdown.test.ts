import { describe, expect, it } from "vitest";
import { parseBlocks, parseInline } from "./markdown";

describe("計画の Markdown", () => {
  it("見出し・番号の手順・箇条書き・コードの塊に分ける", () => {
    const src = [
      "## 計画（まだファイルは変更しません）",
      "",
      "### 1. 変えるファイル",
      "- `README.md` のみ（最後に 1 行追加）",
      "",
      "1. 末尾に空行を入れ、次の 1 行を追記する。",
      "   ```",
      "   Altair で編集した",
      "   ```",
      "2. `git add README.md` → `git commit`",
      "",
      "見出しは付けない予定です。",
    ].join("\n");
    expect(parseBlocks(src)).toEqual([
      { type: "h", level: 2, text: "計画（まだファイルは変更しません）" },
      { type: "h", level: 3, text: "1. 変えるファイル" },
      { type: "ul", items: ["`README.md` のみ（最後に 1 行追加）"] },
      { type: "ol", items: ["末尾に空行を入れ、次の 1 行を追記する。"], start: 1 },
      { type: "code", text: "Altair で編集した" },
      { type: "ol", items: ["`git add README.md` → `git commit`"], start: 2 },
      { type: "p", text: "見出しは付けない予定です。" },
    ]);
  });

  it("行の中のコードと太字を分け、HTML の記号はそのまま文字にする", () => {
    expect(parseInline("`npm run check` を **必ず** 流す <b>")).toEqual([
      { type: "code", text: "npm run check" },
      { type: "text", text: " を " },
      { type: "bold", text: "必ず" },
      { type: "text", text: " 流す <b>" },
    ]);
  });
});
