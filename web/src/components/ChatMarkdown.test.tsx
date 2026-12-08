import { describe, expect, it } from "vitest";
import { renderToStaticMarkup } from "react-dom/server";
import { ChatMarkdown } from "./ChatMarkdown";

describe("会話の返事の Markdown", () => {
  it("見出し・太字・表・リンクを描き、生の HTML は描かない", () => {
    const html = renderToStaticMarkup(
      <ChatMarkdown text={"## おすすめ\n\n**[製品A]** がよい\n\n| 名前 | 値段 |\n|---|---|\n| [製品A] | 1 万円 |\n\n[出典](https://example.com)\n\n<script>alert(1)</script>"} />,
    );
    expect(html).toContain("<h2>おすすめ</h2>");
    expect(html).toContain("<strong>[製品A]</strong>");
    expect(html).toContain("<table>");
    expect(html).toContain('target="_blank"');
    expect(html).not.toContain("<script>");
  });
});
