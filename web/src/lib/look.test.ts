import { describe, expect, it } from "vitest";
import { DEFAULT_LOOK, lookAttributes, parseLook, resolveTheme, surfaceFromCookie } from "./look";

describe("見た目", () => {
  it("知らない値は既定に戻して読む", () => {
    expect(parseLook(null)).toEqual(DEFAULT_LOOK);
    expect(parseLook({ home: "simple", icon: "Z", theme: "dark" })).toEqual({ ...DEFAULT_LOOK, home: "simple", theme: "dark" });
    expect(DEFAULT_LOOK).toEqual({ home: "sky", icon: "B", theme: "dark", motion: true, sound: true, volume: 80 });
    expect(parseLook({ motion: false, sound: "yes", volume: 250 })).toMatchObject({ motion: false, sound: true, volume: 100 });
  });

  it("「合わせる」は Windows・端末の明るさに従い、固定ならそのまま", () => {
    expect(resolveTheme("system", true)).toBe("dark");
    expect(resolveTheme("system", false)).toBe("light");
    expect(resolveTheme("light", true)).toBe("light");
    expect(resolveTheme("dark", false)).toBe("dark");
  });

  it("持ち主の鍵の Cookie があれば PC の窓、なければ Vega", () => {
    expect(surfaceFromCookie("a=1; altair_owner=xyz")).toBe("altair");
    expect(surfaceFromCookie("altair_owner=xyz")).toBe("altair");
    expect(surfaceFromCookie("")).toBe("vega");
    expect(surfaceFromCookie("not_altair_owner=1")).toBe("vega");
  });

  it("tokens.css の 4 つの属性にする", () => {
    expect(lookAttributes({ ...DEFAULT_LOOK, home: "simple", icon: "C", theme: "system" }, "vega", false)).toEqual({
      "data-style": "simple",
      "data-theme": "light",
      "data-surface": "vega",
      "data-icon": "C",
    });
  });
});
