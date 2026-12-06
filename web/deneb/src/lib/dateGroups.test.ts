import { describe, expect, it } from "vitest";
import { dateGroup, groupConversations, shortWhen } from "./dateGroups";

// 端末の時刻で組み立てるので、どのタイムゾーンで走らせても同じ結果になる
const at = (y: number, mo: number, d: number, h = 12, mi = 0) => new Date(y, mo - 1, d, h, mi).getTime();
const NOW = at(2026, 11, 15, 9, 30);

describe("dateGroup", () => {
  it("今日・昨日・過去 7 日間・それ以前に分ける", () => {
    expect(dateGroup(at(2026, 11, 15, 0, 0), NOW)).toBe("today");
    expect(dateGroup(at(2026, 11, 14, 23, 59), NOW)).toBe("yesterday");
    expect(dateGroup(at(2026, 11, 14, 0, 0), NOW)).toBe("yesterday");
    expect(dateGroup(at(2026, 11, 13, 23, 0), NOW)).toBe("week");
    expect(dateGroup(at(2026, 11, 9, 0, 0), NOW)).toBe("week");
    expect(dateGroup(at(2026, 11, 8, 23, 59), NOW)).toBe("older");
  });

  it("月や年をまたいでも数える", () => {
    const newYear = at(2027, 1, 1, 8, 0);
    expect(dateGroup(at(2026, 12, 31, 22, 0), newYear)).toBe("yesterday");
    expect(dateGroup(at(2026, 12, 27, 10, 0), newYear)).toBe("week");
    expect(dateGroup(at(2026, 12, 25, 10, 0), newYear)).toBe("older");
  });
});

describe("groupConversations", () => {
  it("並び順を保ったまま見出しごとにまとめ、ピン留めは先頭にする", () => {
    const list = [
      { id: "a", pinned: false, updatedAt: at(2026, 11, 15, 9, 0) },
      { id: "b", pinned: true, updatedAt: at(2026, 10, 1) },
      { id: "c", pinned: false, updatedAt: at(2026, 11, 15, 8, 0) },
      { id: "d", pinned: false, updatedAt: at(2026, 11, 2) },
      { id: "e", pinned: false, updatedAt: at(2026, 11, 14) },
    ];
    const groups = groupConversations(list, NOW).map((g) => [g.group, g.items.map((c) => c.id)]);
    expect(groups).toEqual([
      ["pinned", ["b"]],
      ["today", ["a", "c"]],
      ["yesterday", ["e"]],
      ["older", ["d"]],
    ]);
  });

  it("空なら見出しも出さない", () => {
    expect(groupConversations([], NOW)).toEqual([]);
  });
});

describe("shortWhen", () => {
  it("今日は時刻、今年は月日、それより前は年月日", () => {
    expect(shortWhen(at(2026, 11, 15, 7, 5), NOW)).toBe("07:05");
    expect(shortWhen(at(2026, 11, 14, 23, 0), NOW)).toBe("11/14");
    expect(shortWhen(at(2025, 3, 2), NOW)).toBe("2025/3/2");
  });
});
