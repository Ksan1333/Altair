// 背景の空（design-system.md の「背景の宇宙」）。画面の後ろの canvas に描く。
// 暗い表示は夜の宇宙（見本はユーザーが渡した夜空の写真）：
//   ・地：写真の青（--cosmos-base）に、少し明るい青の雲（--cosmos-cloud）を雑音の塊で重ねる。下のほうが明るい
//   ・星図：上の端の外に中心がある同じ中心の円（10 分で 1 周する目盛りの点つき）
//   ・針：その中心から伸びる白い針。ゆっくり揺れる 6 本と、ときどき素早く 1 回転する 1 本
//   ・かすれた線：途切れ途切れで濃さにむらのある細い線が、ゆっくり流れる
//   ・星：遠くの星はまたたきながらゆっくり流れ、近くの星は少し大きく、ゆらゆらと上へ浮かんでいく
//   ・フィルムのような細かいざらつきと、ときどき一瞬出るひっかき傷
// 明るい表示は昼の空に浮かぶ月：淡い空色の地に白い雲、左下に昼の月（欠けた面は空の色が透ける）。
//   星は出さず、星図・針・かすれた線は淡い青灰色（--cosmos-ink）で描く。
// 光の玉・ぼかし・光る影は使わない（avoid-list。ユーザーも「入れない」を選んだ）。色は tokens.css の変数から読む。

export interface Star {
  /** 0〜1 の位置（画面の幅と高さに対して） */
  x: number;
  y: number;
  /** 半径（CSS px） */
  r: number;
  /** 明るさのもと（0〜1） */
  base: number;
  /** またたきの速さ（回／秒）とずれ */
  hz: number;
  phase: number;
}

/** 浮かぶ星（近くの星） */
export interface Floater {
  x: number;
  y: number;
  r: number;
  base: number;
  /** 上へ浮かぶ速さ（px／秒） */
  rise: number;
  /** 左右のゆれの幅（px）と速さ（回／秒）とずれ */
  sway: number;
  swayHz: number;
  phase: number;
}

/** 針 */
export interface Needle {
  /** 真下から見た向きのもと（ラジアン。右が正） */
  base: number;
  /** ランダムに揺れる幅（ラジアン）と、向きを変える速さ（回／秒） */
  swing: number;
  rate: number;
  /** 長さ（星図の大きさに対する比） */
  length: number;
  width: number;
  alpha: number;
  /** 先に点があるか */
  tip: boolean;
  seed: number;
}

/** かすれた線（0〜1 の位置で始まりと終わり） */
export interface Streak {
  x0: number;
  y0: number;
  x1: number;
  y1: number;
  /** 濃さのもと */
  alpha: number;
  /** 横へ流れる速さ（px／秒） */
  drift: number;
  seed: number;
}

/** 毎回同じ並びにする小さな乱数（見るたびに星が飛ばないように） */
export function seeded(seed: number): () => number {
  let s = seed >>> 0 || 1;
  return () => {
    s ^= s << 13;
    s ^= s >>> 17;
    s ^= s << 5;
    return (s >>> 0) / 4294967296;
  };
}

/** 遠くの星（9000 px² に 1 つ。多すぎないよう 400 まで） */
export function makeStars(width: number, height: number, seed = 7): Star[] {
  const rnd = seeded(seed);
  const n = Math.min(400, Math.round((width * height) / 9000));
  return Array.from({ length: n }, () => {
    const bright = rnd() < 0.08;
    return {
      x: rnd(),
      y: rnd(),
      r: bright ? 1.2 + rnd() * 0.6 : 0.6 + rnd() * 0.5,
      base: bright ? 0.85 + rnd() * 0.15 : 0.35 + rnd() * 0.4,
      hz: 0.05 + rnd() * 0.25,
      phase: rnd() * Math.PI * 2,
    };
  });
}

/** 浮かぶ近くの星（40000 px² に 1 つ。6〜60） */
export function makeFloaters(width: number, height: number, seed = 23): Floater[] {
  const rnd = seeded(seed);
  const n = Math.min(60, Math.max(6, Math.round((width * height) / 40000)));
  return Array.from({ length: n }, () => ({
    x: rnd(),
    y: rnd(),
    r: 1.3 + rnd() * 0.9,
    base: 0.55 + rnd() * 0.4,
    rise: 3 + rnd() * 6,
    sway: 4 + rnd() * 10,
    swayHz: 0.03 + rnd() * 0.07,
    phase: rnd() * Math.PI * 2,
  }));
}

/** 針：ゆっくり揺れる 6 本。下向きに扇のように広がる */
export function makeNeedles(seed = 41, slow = 6): Needle[] {
  const rnd = seeded(seed);
  const out: Needle[] = [];
  for (let i = 0; i < slow; i++) {
    out.push({
      base: ((i + 0.5) / slow - 0.5) * 1.1 + (rnd() - 0.5) * 0.12,
      swing: 0.04 + rnd() * 0.12,
      rate: 0.08 + rnd() * 0.22,
      length: 0.65 + rnd() * 0.8,
      width: 0.9 + rnd() * 0.8,
      alpha: 0.35 + rnd() * 0.4,
      tip: rnd() < 0.5,
      seed: 100 + i,
    });
  }
  return out;
}

/** かすれた線（5 本）。縦長のひっかきと、斜めの長い線を混ぜる */
export function makeStreaks(seed = 77, count = 5): Streak[] {
  const rnd = seeded(seed);
  return Array.from({ length: count }, (_, i) => {
    const vertical = i % 2 === 0;
    const x0 = rnd();
    const y0 = vertical ? -0.05 : rnd() * 0.6;
    const len = 0.5 + rnd() * 0.6;
    const ang = vertical ? Math.PI / 2 + (rnd() - 0.5) * 0.25 : (rnd() - 0.5) * 1.4 + (rnd() < 0.5 ? 0.4 : -0.4);
    return {
      x0,
      y0,
      x1: x0 + Math.cos(ang) * len,
      y1: y0 + Math.sin(ang) * len,
      alpha: 0.18 + rnd() * 0.22,
      drift: (rnd() - 0.5) * 4,
      seed: 300 + i,
    };
  });
}

/** 0〜1 の値のなめらかな雑音（格子の点に乱数を置き、間をなめらかにつなぐ）。毎回同じ形 */
export function valueNoise(x: number, y: number, seed = 11): number {
  const hash = (i: number, j: number) => {
    let n = (i * 374761393 + j * 668265263 + seed * 982451653) | 0;
    n = Math.imul(n ^ (n >>> 13), 1274126177);
    return ((n ^ (n >>> 16)) >>> 0) / 4294967296;
  };
  const xi = Math.floor(x);
  const yi = Math.floor(y);
  const fx = x - xi;
  const fy = y - yi;
  const sx = fx * fx * (3 - 2 * fx);
  const sy = fy * fy * (3 - 2 * fy);
  const a = hash(xi, yi) + (hash(xi + 1, yi) - hash(xi, yi)) * sx;
  const b = hash(xi, yi + 1) + (hash(xi + 1, yi + 1) - hash(xi, yi + 1)) * sx;
  return a + (b - a) * sy;
}

/**
 * 針の向き（真下から、ラジアン）。なめらかな乱数で決まった向きへ寄り、その上で小さく震える
 */
export function needleAngle(n: Needle, t: number, energy = 0): number {
  const wander = (valueNoise(t * n.rate, 0.5, n.seed) - 0.5) * 2 * n.swing;
  const tremor = Math.sin(t * (2.1 + n.rate * 6) + n.seed) * 0.004;
  if (energy <= 0) return n.base + wander + tremor;
  // 声のやりとりの間は活発に：速い揺れを重ね、震えも大きくする（energy は 0〜1。なめらかに上げ下げするので跳ばない）
  const e = Math.min(1, energy);
  const busy = (valueNoise(t * (0.9 + n.rate * 4), 2.5, n.seed) - 0.5) * 2 * (0.08 + n.swing);
  const shiver = Math.sin(t * (7 + n.rate * 20) + n.seed * 3) * 0.012;
  return n.base + wander + tremor + e * (busy + shiver);
}

/** 星の明るさ（0〜1）。ゆっくり上下し、消えきらない */
export function twinkle(s: Star, t: number): number {
  return s.base * (0.55 + 0.45 * Math.sin(s.phase + t * s.hz * Math.PI * 2));
}

/** 浮かぶ星の位置（px）。下から上へ浮かび、上で消えたら下から出る */
export function floaterAt(f: Floater, t: number, width: number, height: number): { x: number; y: number } {
  const span = height + 20;
  const y = ((((f.y * span - f.rise * t) % span) + span) % span) - 10;
  const x = f.x * width + Math.sin(f.phase + t * f.swayHz * Math.PI * 2) * f.sway;
  return { x, y };
}

/** 星図の形（中心と半径は画面の大きさから決める）。中心は画面の上の外にあり、弧と針の下のほうだけが見える */
export function chartGeometry(width: number, height: number) {
  const unit = Math.max(width, height);
  return {
    cx: width / 2,
    cy: -unit * 0.3,
    rings: [0.42, 0.47, 0.6].map((k) => unit * k),
    unit,
  };
}

/** 昼の月の位置と大きさ（px）。左下（PC では左のナビの下の空いた所）に浮かび、2 分ほどの周期でわずかに上下する */
export function moonGeometry(width: number, height: number, t: number) {
  const r = Math.max(28, Math.min(width, height) * 0.085);
  return { x: Math.max(r + 8, width * 0.09), y: height * 0.64 + Math.sin((t / 120) * Math.PI * 2) * 6, r };
}

/** 月のクレーター（月の半径に対する位置と大きさ） */
export const CRATERS: [number, number, number][] = [
  [0.28, -0.3, 0.2],
  [-0.1, 0.25, 0.16],
  [0.4, 0.35, 0.12],
  [0.05, -0.05, 0.09],
  [0.55, -0.02, 0.08],
  [-0.2, -0.45, 0.07],
];

/** 星図の目盛りが 1 周する秒数 */
export const CHART_PERIOD_S = 600;

/** 雲の濃さ（0〜1）。大きさの違う雑音を 4 つ重ね、上のほうは少し薄くする */
export function cloudDensity(x: number, y: number, seed = 11): number {
  let v = 0;
  let amp = 0.5;
  let f = 1;
  for (let o = 0; o < 4; o++) {
    v += valueNoise(x * f, y * f, seed + o) * amp;
    amp /= 2;
    f *= 2.1;
  }
  const shaped = Math.min(1, Math.max(0, (v - 0.22) / 0.5));
  return shaped * (0.45 + 0.55 * Math.min(1, Math.max(0, y / 3)));
}

interface Colors {
  base: string;
  cloud: string;
  ink: string;
  moon: string;
  crater: string;
  dark: boolean;
}

function readColors(): Colors {
  const cs = getComputedStyle(document.documentElement);
  const v = (name: string, fallback: string) => cs.getPropertyValue(name).trim() || fallback;
  const dark = document.documentElement.getAttribute("data-theme") !== "light";
  return {
    base: v("--cosmos-base", "#0A1233"),
    cloud: v("--cosmos-cloud", "#18265A"),
    // 暗い表示は白っぽい文字の色、明るい表示は空に見える淡い青灰色
    ink: dark ? v("--text", "#E9EDF5") : v("--cosmos-ink", "#A3B8D2"),
    moon: v("--cosmos-moon", "#FBFCFE"),
    crater: v("--cosmos-crater", "#B9CBE0"),
    dark,
  };
}

/** ざらつきの板（4 枚を入れ替える） */
function makeGrain(color: string, count = 4, size = 128): HTMLCanvasElement[] {
  const rnd = seeded(31);
  return Array.from({ length: count }, () => {
    const c = document.createElement("canvas");
    c.width = c.height = size;
    const g = c.getContext("2d");
    if (!g) return c;
    g.fillStyle = color;
    for (let i = 0; i < size * size * 0.06; i++) {
      g.globalAlpha = 0.25 + rnd() * 0.75;
      g.fillRect(Math.floor(rnd() * size), Math.floor(rnd() * size), 1, 1);
    }
    return c;
  });
}

/** 雲の絵（低い解像度で作り、描くときになめらかに引き伸ばす）。色は --cosmos-cloud の 1 色で、濃さだけ変える */
function makeNebula(w: number, h: number, color: string): HTMLCanvasElement {
  const cell = 8;
  const c = document.createElement("canvas");
  c.width = Math.max(2, Math.ceil(w / cell) + 8);
  c.height = Math.max(2, Math.ceil(h / cell) + 2);
  const g = c.getContext("2d");
  if (!g) return c;
  g.fillStyle = color;
  // 雲の模様の大きさ：画面のおよそ 1/3 の大きさの塊
  const scale = 3 / Math.max(c.width, c.height);
  for (let y = 0; y < c.height; y++) {
    for (let x = 0; x < c.width; x++) {
      g.globalAlpha = cloudDensity(x * scale, (y / c.height) * 3);
      g.fillRect(x, y, 1, 1);
    }
  }
  return c;
}

export interface CosmosHandle {
  /** 動かすか（false なら止まった 1 枚を描く） */
  setMoving(moving: boolean): void;
  /** 声のやりとりの勢い（0〜1）。針の揺れが活発になる */
  setEnergy(target: number): void;
  /** 呼びかけられた：針を一度大きく揺らす */
  kick(): void;
  stop(): void;
}

const lerp = (a: number, b: number, k: number) => a + (b - a) * k;

/** canvas に背景を描き始める。prefers-reduced-motion のときは動かさない */
export function startCosmos(canvas: HTMLCanvasElement, moving: boolean): CosmosHandle {
  const ctx = canvas.getContext("2d");
  const reduce = window.matchMedia?.("(prefers-reduced-motion: reduce)");
  let want = moving;
  let colors = readColors();
  let grain = makeGrain(colors.ink);
  let stars: Star[] = [];
  let floaters: Floater[] = [];
  let nebula: HTMLCanvasElement | null = null;
  const needles = makeNeedles();
  const streaks = makeStreaks();
  let w = 0;
  let h = 0;
  let raf = 0;
  let last = 0;
  let scratch: { x: number; until: number; tilt: number } | null = null;
  let nextScratch = performance.now() + 6000;
  const t0 = performance.now();
  // 針の勢い：目標へ 1 秒ほどで寄せる。呼びかけの一揺れは 1.2 秒で消える
  let energy = 0;
  let energyTarget = 0;
  let kickAt = -1e9;
  let lastDraw = performance.now();

  const resize = () => {
    const dpr = Math.min(2, window.devicePixelRatio || 1);
    w = window.innerWidth;
    h = window.innerHeight;
    canvas.width = Math.round(w * dpr);
    canvas.height = Math.round(h * dpr);
    ctx?.setTransform(dpr, 0, 0, dpr, 0, 0);
    stars = makeStars(w, h);
    floaters = makeFloaters(w, h);
    nebula = makeNebula(w, h, colors.cloud);
  };

  const dot = (x: number, y: number, r: number) => {
    if (!ctx) return;
    ctx.beginPath();
    ctx.arc(x, y, r, 0, Math.PI * 2);
    ctx.fill();
  };

  /** かすれた線：短い区切りごとに濃さを変え、ところどころ途切れさせる */
  const streak = (s: Streak, t: number) => {
    if (!ctx) return;
    const off = ((s.drift * t) % w) / w;
    const x0 = (s.x0 + off) * w;
    const y0 = s.y0 * h;
    const x1 = (s.x1 + off) * w;
    const y1 = s.y1 * h;
    const len = Math.hypot(x1 - x0, y1 - y0);
    const steps = Math.max(2, Math.floor(len / 5));
    const flick = 0.75 + 0.25 * Math.sin(t * 0.7 + s.seed);
    ctx.lineWidth = 0.8;
    for (let i = 0; i < steps; i++) {
      const v = valueNoise(i * 0.35, 0.5, s.seed);
      if (v < 0.38) continue;
      const a = i / steps;
      const b = (i + 0.8) / steps;
      const j = (valueNoise(i * 0.9, 1.5, s.seed) - 0.5) * 1.2;
      ctx.globalAlpha = s.alpha * flick * (v - 0.3) * 1.4;
      ctx.beginPath();
      ctx.moveTo(lerp(x0, x1, a) + j, lerp(y0, y1, a));
      ctx.lineTo(lerp(x0, x1, b) + j, lerp(y0, y1, b));
      ctx.stroke();
    }
    ctx.lineWidth = 1;
  };

  /** 昼の月：白い円にクレーター。欠けた面には空の色を重ね、少し透けて見えるようにする */
  const moon = (t: number) => {
    if (!ctx) return;
    const m = moonGeometry(w, h, t);
    ctx.save();
    ctx.beginPath();
    ctx.arc(m.x, m.y, m.r, 0, Math.PI * 2);
    ctx.clip();
    ctx.globalAlpha = 0.92;
    ctx.fillStyle = colors.moon;
    ctx.fillRect(m.x - m.r, m.y - m.r, m.r * 2, m.r * 2);
    ctx.fillStyle = colors.crater;
    ctx.globalAlpha = 0.7;
    for (const [cx, cy, cr] of CRATERS) dot(m.x + cx * m.r, m.y + cy * m.r, cr * m.r);
    // 欠けた面（左から）：空の色が透ける
    ctx.globalAlpha = 0.7;
    ctx.fillStyle = colors.base;
    dot(m.x - m.r * 0.62, m.y + m.r * 0.18, m.r * 1.02);
    ctx.restore();
    // 縁：欠けた側もうっすら、照らされた側ははっきり
    ctx.strokeStyle = colors.crater;
    ctx.lineWidth = 1;
    ctx.globalAlpha = 0.35;
    ctx.beginPath();
    ctx.arc(m.x, m.y, m.r, 0, Math.PI * 2);
    ctx.stroke();
    ctx.globalAlpha = 0.9;
    ctx.lineWidth = 1.5;
    ctx.beginPath();
    ctx.arc(m.x, m.y, m.r, -Math.PI * 0.62, Math.PI * 0.32);
    ctx.stroke();
    ctx.lineWidth = 1;
  };

  const draw = (now: number, still: boolean) => {
    if (!ctx) return;
    // 止まった絵でも針が扇に開いて見えるよう、少し進めた時刻で描く
    const t = still ? 37 : (now - t0) / 1000 + 37;
    const dark = colors.dark;
    ctx.globalAlpha = 1;
    ctx.clearRect(0, 0, w, h);

    // 地と雲：雲は引き伸ばして柔らかくし、90 秒ほどの周期でゆっくり左右に揺れる
    ctx.fillStyle = colors.base;
    ctx.fillRect(0, 0, w, h);
    const ox = 32 + 32 * Math.sin((t / 90) * Math.PI * 2);
    ctx.imageSmoothingEnabled = true;
    ctx.imageSmoothingQuality = "high";
    if (nebula) {
      // 昼の雲は少し薄くし、空の青を見せる
      ctx.globalAlpha = dark ? 1 : 0.7;
      ctx.drawImage(nebula, -ox, 0, nebula.width * 8, nebula.height * 8);
    }

    if (dark) {
      // 遠くの星：またたきながら、ゆっくり左へ流れる（1 分で画面の 1/40 ほど）
      ctx.fillStyle = colors.ink;
      const drift = (t / 60 / 40) % 1;
      for (const s of stars) {
        const x = (((s.x - drift) % 1) + 1) % 1;
        ctx.globalAlpha = twinkle(s, t);
        dot(x * w, s.y * h, s.r);
      }
    } else {
      moon(t);
    }

    // かすれた線
    ctx.strokeStyle = colors.ink;
    for (const s of streaks) streak(s, t);

    // 星図：同じ中心の円と、ゆっくり回る目盛りの点
    const g = chartGeometry(w, h);
    const turn = ((t % CHART_PERIOD_S) / CHART_PERIOD_S) * Math.PI * 2;
    ctx.strokeStyle = colors.ink;
    ctx.fillStyle = colors.ink;
    ctx.lineWidth = 1;
    ctx.globalAlpha = 0.55;
    for (const r of g.rings) {
      ctx.beginPath();
      ctx.arc(g.cx, g.cy, r, 0, Math.PI * 2);
      ctx.stroke();
    }
    ctx.globalAlpha = 0.75;
    for (let i = 0; i < 12; i++) {
      const a = -turn + (i / 12) * Math.PI * 2;
      dot(g.cx + Math.cos(a) * g.rings[1], g.cy + Math.sin(a) * g.rings[1], 1.8);
    }

    // 針：内側の円から外へ。1 本ずつランダムに揺れる（声のやりとりの間は活発に）
    const dt = Math.min(0.1, (now - lastDraw) / 1000);
    lastDraw = now;
    energy += (energyTarget - energy) * Math.min(1, dt * 2.5);
    const kickLeft = Math.max(0, 1 - (now - kickAt) / 1200);
    const e = still ? 0 : Math.min(1, energy + kickLeft * 0.8);
    for (const n of needles) {
      const a = Math.PI / 2 - needleAngle(n, t, e);
      const r0 = g.rings[0];
      const to = g.unit * n.length;
      const ex = g.cx + Math.cos(a) * to;
      const ey = g.cy + Math.sin(a) * to;
      ctx.globalAlpha = n.alpha;
      ctx.lineWidth = n.width;
      ctx.beginPath();
      ctx.moveTo(g.cx + Math.cos(a) * r0, g.cy + Math.sin(a) * r0);
      ctx.lineTo(ex, ey);
      ctx.stroke();
      if (n.tip) dot(ex, ey, n.width + 1.2);
    }
    ctx.lineWidth = 1;

    if (dark) {
      // 近くの星：少し大きく、ゆらゆらと上へ浮かぶ
      for (const f of floaters) {
        const p = floaterAt(f, t, w, h);
        ctx.globalAlpha = f.base * (0.75 + 0.25 * Math.sin(f.phase * 3 + t * 0.4));
        dot(p.x, p.y, f.r);
      }
    }

    // ざらつき：板を並べる。動くときは板とずれを入れ替える
    const frame = still ? 0 : Math.floor(t * 8);
    const pat = ctx.createPattern(grain[frame % grain.length], "repeat");
    if (pat) {
      const gx = still ? 0 : (frame * 37) % 128;
      const gy = still ? 0 : (frame * 61) % 128;
      ctx.save();
      ctx.translate(-gx, -gy);
      ctx.globalAlpha = dark ? 0.1 : 0.05;
      ctx.fillStyle = pat;
      ctx.fillRect(0, 0, w + 128, h + 128);
      ctx.restore();
    }

    // ひっかき傷：ときどき、細い線が 0.35 秒だけ
    if (!still) {
      if (!scratch && now > nextScratch) {
        scratch = { x: Math.random() * w, until: now + 350, tilt: (Math.random() - 0.5) * 0.06 };
        nextScratch = now + 4000 + Math.random() * 8000;
      }
      if (scratch) {
        if (now > scratch.until) scratch = null;
        else {
          ctx.strokeStyle = colors.ink;
          ctx.globalAlpha = 0.22;
          ctx.beginPath();
          ctx.moveTo(scratch.x, 0);
          ctx.lineTo(scratch.x + scratch.tilt * h, h);
          ctx.stroke();
        }
      }
    }
    ctx.globalAlpha = 1;
  };

  const still = () => !want || reduce?.matches === true;
  const loop = (now: number) => {
    raf = requestAnimationFrame(loop);
    // 30 回／秒まで。隠れているときは描かない
    if (document.hidden || now - last < 33) return;
    last = now;
    draw(now, false);
  };
  const restart = () => {
    cancelAnimationFrame(raf);
    raf = 0;
    if (still()) draw(performance.now(), true);
    else raf = requestAnimationFrame(loop);
  };
  const onResize = () => {
    resize();
    if (still()) draw(performance.now(), true);
  };
  // 明るさ・見た目が変わったら色を読み直す
  const watch = new MutationObserver(() => {
    colors = readColors();
    grain = makeGrain(colors.ink);
    nebula = makeNebula(w, h, colors.cloud);
    if (still()) draw(performance.now(), true);
  });
  watch.observe(document.documentElement, { attributes: true, attributeFilter: ["data-theme", "data-style", "data-icon"] });
  window.addEventListener("resize", onResize);
  reduce?.addEventListener("change", restart);
  resize();
  restart();

  return {
    setMoving(m) {
      if (m === want) return;
      want = m;
      restart();
    },
    setEnergy(target) {
      energyTarget = Math.max(0, Math.min(1, target));
    },
    kick() {
      kickAt = performance.now();
    },
    stop() {
      cancelAnimationFrame(raf);
      watch.disconnect();
      window.removeEventListener("resize", onResize);
      reduce?.removeEventListener("change", restart);
    },
  };
}
