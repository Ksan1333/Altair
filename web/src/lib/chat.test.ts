import { describe, expect, it } from "vitest";
import { parseSse } from "./chat";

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
