// 早見盤の作業の描き方（2026-12-06 持ち主の希望。docs/design/design-system.md の「早見盤の値」）。
// 数分で終わる作業が多いので、時刻の弧（始めた時刻から今まで）はやめた。
// - 動いている作業：まん中の太陽のまわりの軌道を星が回る（承認待ちは止まって差し色の輪）
// - 終わった作業：リポジトリごとの星座として円盤の外側に残す（終わった順に星座線で結び、終わるたびに育つ）

/** 文字から決まる 0〜1 の数（毎回同じ場所に置くため） */
export function hash01(s: string, salt = 0): number {
  let h = 2166136261 ^ salt;
  for (let i = 0; i < s.length; i++) {
    h ^= s.charCodeAt(i);
    h = Math.imul(h, 16777619);
  }
  return ((h >>> 0) % 10000) / 10000;
}

/** 軌道の半径（内側から）。太陽のボタン（mic）の外から、円盤の半分までに n 本 */
export function orbitRadii(n: number, mic: number, disc: number): number[] {
  if (n <= 0) return [];
  const inner = mic + 16;
  const outer = Math.max(inner + 8, disc * 0.44);
  if (n === 1) return [(inner + outer) / 2];
  const gap = (outer - inner) / (n - 1);
  return Array.from({ length: n }, (_, i) => inner + gap * i);
}

/** 軌道を 1 周する秒数（外の軌道ほどゆっくり。ケプラーの第 3 法則に似せる） */
export function orbitPeriod(i: number): number {
  return Math.round(40 * Math.pow(1 + i * 0.6, 1.5));
}

export interface DoneTask {
  id: string;
  title: string;
  repo: string;
  /** 終わった時刻 */
  at: number;
}

export interface ConstellationStar {
  id: string;
  title: string;
  x: number;
  y: number;
}

export interface Constellation {
  repo: string;
  stars: ConstellationStar[];
  /** 名前を置く所（星座のいちばん外の星の外） */
  label: { x: number; y: number; anchor: "start" | "end" };
}

/**
 * 終わった作業を、リポジトリごとの星座にする。最近終わったリポジトリから maxRepos まで、1 つの星座に maxStars まで（新しいもの）。
 * リポジトリごとに円盤の扇（時刻の向き）を 1 つ割り当て、その中に星を置く（毎回同じ場所）。星は終わった順に並べる（星座線をこの順に結ぶ）
 */
export function constellations(done: DoneTask[], c: number, disc: number, maxRepos: number, maxStars: number): Constellation[] {
  const byRepo = new Map<string, DoneTask[]>();
  for (const t of [...done].sort((a, b) => b.at - a.at)) {
    const list = byRepo.get(t.repo) ?? [];
    if (list.length < maxStars) list.push(t);
    byRepo.set(t.repo, list);
  }
  const repos = [...byRepo.keys()].slice(0, maxRepos).sort();
  return repos.map((repo, k) => {
    // 扇のまん中の向き（ラジアン。上から時計回り）。リポジトリの名前でずらし、数で等分する
    const width = (Math.PI * 2) / repos.length;
    const center = width * k + width * 0.5 + hash01(repo) * width * 0.2;
    const stars = (byRepo.get(repo) ?? [])
      .slice()
      .sort((a, b) => a.at - b.at)
      .map((t) => {
        const a = center + (hash01(t.id, 1) - 0.5) * width * 0.62;
        const r = disc * (0.6 + hash01(t.id, 2) * 0.28);
        return { id: t.id, title: t.title, x: c + r * Math.sin(a), y: c - r * Math.cos(a) };
      });
    const far = stars.reduce((m, s) => (Math.hypot(s.x - c, s.y - c) > Math.hypot(m.x - c, m.y - c) ? s : m), stars[0]);
    const lx = c + disc * 0.54 * Math.sin(center);
    const ly = c - disc * 0.54 * Math.cos(center);
    return { repo, stars, label: far ? { x: lx, y: ly, anchor: lx < c ? "end" : "start" } : { x: lx, y: ly, anchor: "start" } };
  });
}

/** 星座に入れる、終わった作業（何日前まで） */
export const DONE_DAYS = 7;
