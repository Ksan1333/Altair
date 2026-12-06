// 会話の一覧を「ピン留め・今日・昨日・過去 7 日間・それ以前」に分ける（Vitest で確かめる）。

export type DateGroup = "pinned" | "today" | "yesterday" | "week" | "older";

export const GROUP_LABEL: Record<DateGroup, string> = {
  pinned: "ピン留め",
  today: "今日",
  yesterday: "昨日",
  week: "過去 7 日間",
  older: "それ以前",
};

const ORDER: DateGroup[] = ["pinned", "today", "yesterday", "week", "older"];

/** その日の 0 時（端末の時刻で）。`daysBack` 日前の 0 時も出せる */
function startOfDay(ms: number, daysBack = 0): number {
  const d = new Date(ms);
  d.setHours(0, 0, 0, 0);
  d.setDate(d.getDate() - daysBack);
  return d.getTime();
}

export function dateGroup(updatedAt: number, now: number): Exclude<DateGroup, "pinned"> {
  if (updatedAt >= startOfDay(now)) return "today";
  if (updatedAt >= startOfDay(now, 1)) return "yesterday";
  // 今日を入れて 7 日分
  if (updatedAt >= startOfDay(now, 6)) return "week";
  return "older";
}

/** 並び順は保ったまま見出しごとに分ける。ピン留めは日付にかかわらず先頭にまとめる */
export function groupConversations<T extends { pinned: boolean; updatedAt: number }>(list: T[], now: number): { group: DateGroup; items: T[] }[] {
  const map = new Map<DateGroup, T[]>();
  for (const c of list) {
    const g: DateGroup = c.pinned ? "pinned" : dateGroup(c.updatedAt, now);
    const items = map.get(g);
    if (items) items.push(c);
    else map.set(g, [c]);
  }
  return ORDER.filter((g) => map.has(g)).map((g) => ({ group: g, items: map.get(g)! }));
}

/** 一覧に添える短い日時。今日は時刻、今年は月日、それより前は年月日 */
export function shortWhen(ms: number, now: number): string {
  const d = new Date(ms);
  if (ms >= startOfDay(now)) return `${String(d.getHours()).padStart(2, "0")}:${String(d.getMinutes()).padStart(2, "0")}`;
  if (d.getFullYear() === new Date(now).getFullYear()) return `${d.getMonth() + 1}/${d.getDate()}`;
  return `${d.getFullYear()}/${d.getMonth() + 1}/${d.getDate()}`;
}
