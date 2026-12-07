import { describe, expect, it } from "vitest";
import { DEFAULT_LOOK, lookAttributes, parseLook, resolvePalette, resolveTheme } from "./look";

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

  it("昼の星図は明るい、青焼きは暗い表示の決まりに乗せ、色の組を別に付ける", () => {
    expect(resolveTheme("chart", true)).toBe("light");
    expect(resolveTheme("blueprint", false)).toBe("dark");
    expect(resolvePalette("chart")).toBe("chart");
    expect(resolvePalette("blueprint")).toBe("blueprint");
    expect(resolvePalette("system")).toBe("sky");
    expect(parseLook({ theme: "blueprint" }).theme).toBe("blueprint");
    expect(lookAttributes({ ...DEFAULT_LOOK, theme: "blueprint" }, false)).toMatchObject({ "data-theme": "dark", "data-palette": "blueprint" });
  });

  it("tokens.css の 5 つの属性にする", () => {
    expect(lookAttributes({ ...DEFAULT_LOOK, home: "simple", icon: "C", theme: "system" }, false)).toEqual({
      "data-style": "simple",
      "data-theme": "light",
      "data-surface": "altair",
      "data-icon": "C",
      "data-palette": "sky",
    });
  });
});
