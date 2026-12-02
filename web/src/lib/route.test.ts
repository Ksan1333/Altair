import { describe, expect, it } from "vitest";
import { navKey, parseRoute, routeHash, type Route } from "./route";

describe("画面の道", () => {
  it("行って戻せる", () => {
    const routes: Route[] = [
      { name: "home" },
      { name: "chat" },
      { name: "chat", id: "c-1" },
      { name: "work" },
      { name: "work-detail", id: "01a2-b3" },
      { name: "spend" },
      { name: "memory" },
      { name: "settings" },
      { name: "settings", section: "devices" },
      { name: "more" },
    ];
    for (const r of routes) expect(parseRoute(routeHash(r))).toEqual(r);
  });

  it("知らない道と空はホーム", () => {
    expect(parseRoute("")).toEqual({ name: "home" });
    expect(parseRoute("#/nope")).toEqual({ name: "home" });
    // タスクの画面は 2026-12-02 にやめた（前の知らせの道 #/tasks はホームを開く）
    expect(parseRoute("#/tasks")).toEqual({ name: "home" });
    expect(parseRoute("#/settings/nope")).toEqual({ name: "settings" });
    // 知らせは別の画面。前の道からも開ける
    expect(parseRoute("#/notices")).toEqual({ name: "notices" });
    expect(parseRoute("#/settings/notify")).toEqual({ name: "notices" });
    expect(navKey({ name: "notices" }, false)).toBe("notices");
    expect(navKey({ name: "notices" }, true)).toBe("more");
    expect(parseRoute("#/tech")).toEqual({ name: "tech" });
    expect(navKey({ name: "tech" }, false)).toBe("tech");
    expect(navKey({ name: "tech" }, true)).toBe("more");
  });

  it("作業の詳しい画面は「作業」、Vega では記憶・設定は「その他」を選んだ形", () => {
    expect(navKey({ name: "work-detail", id: "x" }, false)).toBe("work");
    expect(navKey({ name: "memory" }, true)).toBe("more");
    expect(navKey({ name: "settings", section: "look" }, true)).toBe("more");
    expect(navKey({ name: "spend" }, true)).toBe("spend");
  });
});
