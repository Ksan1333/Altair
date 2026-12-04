import type { TaskShotInfo } from "./types";

/** 画面の撮影を PC と Vega に分ける（PC を先、それぞれ名前の順。取り込みの承認待ちで見せる） */
export interface ShotGroup {
  surface: "pc" | "vega";
  shots: TaskShotInfo[];
}

export function groupShots(shots: TaskShotInfo[] | undefined): ShotGroup[] {
  const all = shots ?? [];
  const byName = (a: TaskShotInfo, b: TaskShotInfo) => a.name.localeCompare(b.name);
  const groups: ShotGroup[] = [
    { surface: "pc", shots: all.filter((s) => s.surface === "pc").sort(byName) },
    { surface: "vega", shots: all.filter((s) => s.surface === "vega").sort(byName) },
  ];
  return groups.filter((g) => g.shots.length > 0);
}
