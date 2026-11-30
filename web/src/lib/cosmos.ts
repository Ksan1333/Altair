// 背景の宇宙（design-system.md の「背景の宇宙」）。画面の後ろの canvas に、とても薄く描く：
//   ・フィルムのような細かいざらつき（8 回／秒で入れ替わる）
//   ・丸い点の星が、それぞれの速さでゆっくりまたたき、ゆっくり横へ流れる
//   ・上の端から覗く細い線の星図（同じ中心の円と放射状の線）が、10 分で 1 周する
//   ・ごくまれに、ひっかき傷のような細い線が一瞬出る
// 光の玉・ぼかし・グラデーション・光る影は使わない（avoid-list）。星は丸い点だけ。色は tokens.css の変数から読む。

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

/** 画面の広さに合わせた星（9000 px² に 1 つ。多すぎないよう 400 まで） */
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

/** 星の明るさ（0〜1）。ゆっくり上下し、消えきらない */
export function twinkle(s: Star, t: number): number {
  return s.base * (0.55 + 0.45 * Math.sin(s.phase + t * s.hz * Math.PI * 2));
}

/** 星図の形（中心と半径は画面の大きさから決める）。中心は画面の上の外にあり、弧と線の下のほうだけが見える */
export function chartGeometry(width: number, height: number) {
  const unit = Math.max(width, height);
  return {
    cx: width * 0.5,
    cy: -unit * 0.3,
    rings: [0.42, 0.47, 0.6].map((k) => unit * k),
    /** 放射状の線の数と、線が届く外の半径 */
    spokes: 24,
    outer: unit * 1.6,
  };
}

/** 星図が 1 周する秒数 */
export const CHART_PERIOD_S = 600;

interface Colors {
  star: string;
  line: string;
  grain: string;
  cloud: string;
  dark: boolean;
}

function readColors(): Colors {
  const cs = getComputedStyle(document.documentElement);
  const v = (name: string, fallback: string) => cs.getPropertyValue(name).trim() || fallback;
  const dark = document.documentElement.getAttribute("data-theme") !== "light";
  return {
    star: v("--text", "#E9EDF5"),
    line: v(dark ? "--text" : "--border", "#E9EDF5"),
    cloud: v("--cosmos-cloud", "#1F3370"),
    grain: v("--text", "#E9EDF5"),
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

/** 雲の濃さ（0〜1）。大きさの違う雑音を 4 つ重ね、上のほうは少し暗くする（見本の夜空のように） */
export function cloudDensity(x: number, y: number): number {
  let v = 0;
  let amp = 0.5;
  let f = 1;
  for (let o = 0; o < 4; o++) {
    v += valueNoise(x * f, y * f, 11 + o) * amp;
    amp /= 2;
    f *= 2.1;
  }
  const shaped = Math.min(1, Math.max(0, (v - 0.28) / 0.5));
  return shaped * (0.55 + 0.45 * Math.min(1, Math.max(0, y / 3)));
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
  stop(): void;
}

/** canvas に背景を描き始める。prefers-reduced-motion のときは動かさない */
export function startCosmos(canvas: HTMLCanvasElement, moving: boolean): CosmosHandle {
  const ctx = canvas.getContext("2d");
  const reduce = window.matchMedia?.("(prefers-reduced-motion: reduce)");
  let want = moving;
  let colors = readColors();
  let grain = makeGrain(colors.grain);
  let stars: Star[] = [];
  let nebula: HTMLCanvasElement | null = null;
  let w = 0;
  let h = 0;
  let raf = 0;
  let last = 0;
  let scratch: { x: number; until: number; tilt: number } | null = null;
  let nextScratch = performance.now() + 8000;
  const t0 = performance.now();

  const resize = () => {
    const dpr = Math.min(2, window.devicePixelRatio || 1);
    w = window.innerWidth;
    h = window.innerHeight;
    canvas.width = Math.round(w * dpr);
    canvas.height = Math.round(h * dpr);
    ctx?.setTransform(dpr, 0, 0, dpr, 0, 0);
    stars = makeStars(w, h);
    nebula = makeNebula(w, h, colors.cloud);
  };

  const draw = (now: number, still: boolean) => {
    if (!ctx) return;
    const t = still ? 0 : (now - t0) / 1000;
    ctx.clearRect(0, 0, w, h);
    // 明るい表示では、星も線もさらに薄くする（地が明るいので目立ちやすい）
    const k = colors.dark ? 1 : 0.45;

    // 雲：引き伸ばして柔らかくし、90 秒ほどの周期でゆっくり左右に揺れる
    if (nebula) {
      const ox = 32 + 32 * Math.sin((t / 90) * Math.PI * 2);
      ctx.globalAlpha = colors.dark ? 1 : 0.7;
      ctx.imageSmoothingEnabled = true;
      ctx.imageSmoothingQuality = "high";
      ctx.drawImage(nebula, -ox, 0, nebula.width * 8, nebula.height * 8);
    }

    // 星図：同じ中心の円と放射状の線。ゆっくり回る
    const g = chartGeometry(w, h);
    const turn = ((t % CHART_PERIOD_S) / CHART_PERIOD_S) * Math.PI * 2;
    ctx.strokeStyle = colors.line;
    ctx.lineWidth = 1;
    ctx.globalAlpha = 0.55 * k;
    for (const r of g.rings) {
      ctx.beginPath();
      ctx.arc(g.cx, g.cy, r, 0, Math.PI * 2);
      ctx.stroke();
    }
    ctx.globalAlpha = 0.32 * k;
    ctx.beginPath();
    for (let i = 0; i < g.spokes; i++) {
      const a = turn + (i / g.spokes) * Math.PI * 2;
      const from = g.rings[0];
      const to = i % 3 === 0 ? g.outer : g.rings[2];
      ctx.moveTo(g.cx + Math.cos(a) * from, g.cy + Math.sin(a) * from);
      ctx.lineTo(g.cx + Math.cos(a) * to, g.cy + Math.sin(a) * to);
    }
    ctx.stroke();
    // 円の上の小さな点（星図の目盛り）
    ctx.fillStyle = colors.line;
    ctx.globalAlpha = 0.7 * k;
    for (let i = 0; i < 12; i++) {
      const a = -turn * 0.5 + (i / 12) * Math.PI * 2;
      const r = g.rings[1];
      ctx.beginPath();
      ctx.arc(g.cx + Math.cos(a) * r, g.cy + Math.sin(a) * r, 1.6, 0, Math.PI * 2);
      ctx.fill();
    }

    // 星：丸い点。ゆっくり左へ流れる（1 分で画面の 1/40 ほど）
    ctx.fillStyle = colors.star;
    const drift = (t / 60 / 40) % 1;
    for (const s of stars) {
      const x = (((s.x - drift) % 1) + 1) % 1;
      ctx.globalAlpha = (still ? s.base * 0.8 : twinkle(s, t)) * k;
      ctx.beginPath();
      ctx.arc(x * w, s.y * h, s.r, 0, Math.PI * 2);
      ctx.fill();
    }

    // ざらつき：板を並べる。動くときは板とずれを入れ替える
    const frame = still ? 0 : Math.floor(t * 8);
    const tile = grain[frame % grain.length];
    const pat = ctx.createPattern(tile, "repeat");
    if (pat) {
      const ox = still ? 0 : (frame * 37) % 128;
      const oy = still ? 0 : (frame * 61) % 128;
      ctx.save();
      ctx.translate(-ox, -oy);
      ctx.globalAlpha = (colors.dark ? 0.1 : 0.04);
      ctx.fillStyle = pat;
      ctx.fillRect(0, 0, w + 128, h + 128);
      ctx.restore();
    }

    // ひっかき傷：ごくまれに、細い線が 0.2 秒だけ
    if (!still) {
      if (!scratch && now > nextScratch) {
        scratch = { x: Math.random() * w, until: now + 350, tilt: (Math.random() - 0.5) * 0.06 };
        nextScratch = now + 4000 + Math.random() * 8000;
      }
      if (scratch) {
        if (now > scratch.until) scratch = null;
        else {
          ctx.strokeStyle = colors.grain;
          ctx.globalAlpha = 0.22 * k;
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
    grain = makeGrain(colors.grain);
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
    stop() {
      cancelAnimationFrame(raf);
      watch.disconnect();
      window.removeEventListener("resize", onResize);
      reduce?.removeEventListener("change", restart);
    },
  };
}
