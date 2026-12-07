// 会話の右のつまみの位置と長さ（純粋な関数。components/ScrollGrip が使う）

/** つまみのいちばん短い長さ（つかめるように） */
export const GRIP_MIN = 40;

/** 中身が欄に収まっていれば null。そうでなければ、欄の上からのつまみの位置と長さ（px） */
export function gripGeometry(scrollTop: number, scrollHeight: number, clientHeight: number): { top: number; height: number } | null {
  if (clientHeight <= 0 || scrollHeight <= clientHeight + 1) return null;
  const height = Math.min(clientHeight, Math.max(GRIP_MIN, (clientHeight * clientHeight) / scrollHeight));
  const room = clientHeight - height;
  const max = scrollHeight - clientHeight;
  const top = room * Math.min(Math.max(scrollTop / max, 0), 1);
  return { top: Math.round(top), height: Math.round(height) };
}
