// 右下のキャラクターの口の差分を、VOICEVOX の立ち絵（portrait.png）から作る（2026-12-02 ユーザーの希望
// 「絵の上に口が乗っていて気持ち悪い。差分を変える形で」）。立ち絵には口の差分がないので、
// 口の線より下（下唇・あご）を縦にずらして開け閉めする：下へずらすと開き（すき間は口の中の色）、上へ詰めると閉じる。
// 色を描き足すのは開いたすき間だけで、ほかは元の絵の画素を動かすだけなので、絵の色と線のまま開け閉めできる。

export interface Raster {
  width: number;
  height: number;
  data: Uint8ClampedArray;
}

export interface MouthSpec {
  /** 口の真ん中（x）と半分の幅（画素） */
  cx: number;
  hw: number;
  /** 口の線を探す縦の範囲（この中でいちばん暗い所を線とみなす）。lineAt を渡したときは使わない */
  find: [number, number];
  /** 線の高さを決める（ひまりのように開いた口を閉じるときは、上唇の下の行を渡す） */
  lineAt?: number;
  /** 口の線を点で渡す（x と、線の行）。間はまっすぐつなぐ */
  linePts?: [number, number][];
  /** ずらす量を全幅で保つ行数と、そのあと 0 に戻るまでの行数 */
  hold: number;
  fall: number;
  /** 横の形：1 - |u|^shape（大きいほど端までしっかり動く） */
  shape: number;
  /** 差分ごとのずらす量（画素。+ で開く、- で閉じる） */
  frames: { closed: number; half: number; open: number };
}

export type MouthFrame = keyof MouthSpec["frames"];

/** 選べる声の口（portrait.png の画素。2026-12-02 に 16 倍に拡大して測った） */
export const MOUTHS: Record<number, MouthSpec> = {
  // 冥鳴ひまり：元の絵は小さく開いた口（上唇 75〜76 行、口の中 77〜80 行）。閉じは口の中を詰める
  14: { cx: 174.5, hw: 5, find: [74, 81], lineAt: 77, hold: 4, fall: 4, shape: 4, frames: { closed: -3, half: -1.5, open: 0.6 } },
  // 麒ヶ島宗麟：元の絵は閉じた口（80 行あたりの細い線）。開きは線の下をずらす
  53: { cx: 133, hw: 6.5, find: [77, 83], linePts: [[126, 80], [133, 80], [140, 79]], hold: 2, fall: 6, shape: 2, frames: { closed: 0, half: 1.6, open: 3.2 } },
};

const lum = (d: Uint8ClampedArray, i: number) => 0.2126 * d[i] + 0.7152 * d[i + 1] + 0.0722 * d[i + 2];

/** 口の線の行（列ごと）。いちばん暗い画素の行 */
export function mouthLine(src: Raster, spec: MouthSpec, x: number): number {
  if (spec.lineAt != null) return spec.lineAt;
  const pts = spec.linePts;
  if (pts && pts.length) {
    if (x <= pts[0][0]) return Math.round(pts[0][1]) + 1;
    for (let i = 1; i < pts.length; i++) {
      const [ax, ay] = pts[i - 1];
      const [bx, by] = pts[i];
      if (x <= bx) return Math.round(ay + ((by - ay) * (x - ax)) / (bx - ax)) + 1;
    }
    return Math.round(pts[pts.length - 1][1]) + 1;
  }
  let best = spec.find[0];
  let low = Infinity;
  for (let y = spec.find[0]; y <= spec.find[1]; y++) {
    const v = lum(src.data, (y * src.width + x) * 4);
    if (v < low) {
      low = v;
      best = y;
    }
  }
  // 線の 1 行下から動かす（線そのものは上唇として残す）
  return best + 1;
}

/** 差分を 1 枚作る（元の絵は変えない） */
export function mouthFrame(src: Raster, spec: MouthSpec, amount: number): Raster {
  const { width, height, data } = src;
  const out = new Uint8ClampedArray(data);
  if (amount === 0) return { width, height, data: out };
  const x0 = Math.max(0, Math.floor(spec.cx - spec.hw));
  const x1 = Math.min(width - 1, Math.ceil(spec.cx + spec.hw));
  // 口の中の色：線のいちばん暗い画素をさらに暗くしたもの
  let inner: [number, number, number] = [60, 24, 30];
  {
    let low = Infinity;
    for (let x = x0; x <= x1; x++) {
      const y = mouthLine(src, spec, x) - 1;
      const i = (y * width + x) * 4;
      const v = lum(data, i);
      if (v < low) {
        low = v;
        inner = [data[i] * 0.55, data[i + 1] * 0.42, data[i + 2] * 0.45];
      }
    }
  }
  const px = (x: number, y: number, ym: number, c: number) => {
    if (y < ym) return c < 3 ? inner[c] : 255;
    const yy = Math.min(height - 1, Math.max(0, y));
    return data[(yy * width + x) * 4 + c];
  };
  for (let x = x0; x <= x1; x++) {
    const u = (x - spec.cx) / spec.hw;
    const d = amount * Math.max(0, 1 - Math.abs(u) ** spec.shape);
    if (Math.abs(d) < 0.05) continue;
    const ym = mouthLine(src, spec, x);
    const end = ym + spec.hold + spec.fall + Math.ceil(Math.abs(d)) + 1;
    for (let y = ym; y <= Math.min(height - 1, end); y++) {
      const t = y - ym;
      const g = t <= spec.hold ? 1 : Math.max(0, 1 - (t - spec.hold) / spec.fall);
      const sy = y - d * g;
      const a = Math.floor(sy);
      const f = sy - a;
      const o = (y * width + x) * 4;
      for (let c = 0; c < 4; c++) out[o + c] = px(x, a, ym, c) * (1 - f) + px(x, a + 1, ym, c) * f;
    }
  }
  return { width, height, data: out };
}

/** 3 つの差分をまとめて作る */
export function mouthFrames(src: Raster, speaker: number): Record<MouthFrame, Raster> | null {
  const spec = MOUTHS[speaker];
  if (!spec) return null;
  return {
    closed: mouthFrame(src, spec, spec.frames.closed),
    half: mouthFrame(src, spec, spec.frames.half),
    open: mouthFrame(src, spec, spec.frames.open),
  };
}

/** 声の大きさ（0〜1）から口の差分を選ぶ */
export function pickMouth(level: number): MouthFrame {
  if (level < 0.15) return "closed";
  if (level < 0.5) return "half";
  return "open";
}
