// ブラックホールの向こうの宇宙（design-system.md の「ブラックホール」）。設定の画面のブラックホールを押すと開く。
// 重力レンズ：画面の点ごとに、光がブラックホールの近くで曲げられて届いた元の場所を計算し（細いレンズの式 β = θ − θE²/θ）、
// 後ろの星空の絵から色を拾う。アインシュタインの輪の内側には、反対側の空が裏返って映る。影（事象の地平線）の中は真っ黒。
// 回るブラックホールに引きずられるように、中心に近いほど向きをねじる。後ろの空はゆっくり流れ、ポインターでのぞく向きが少し変わる。
// 影の縁の光子の輪と、傾いた降着円盤（手前の半分と、レンズで影の上に回り込んだ後ろの半分）は細い線で描く。光る影・ぼかしは使わない。
// 色は tokens.css の --void-* から読む（明るい表示でも暗い宇宙）。
import { cloudDensity, makeStars, seeded } from "./cosmos";

export interface LensMap {
  /** 低い解像度の幅と高さ */
  w: number;
  h: number;
  /** 点ごとの、元の空での中心からのずれ（px）。影の中は NaN */
  sx: Float32Array;
  sy: Float32Array;
}

/** 影の半径（アインシュタインの輪の半径に対する比） */
export const SHADOW_RATIO = 0.55;

/**
 * 重力レンズの対応表を作る。cx・cy は中心、ring はアインシュタインの輪の半径（どれも低い解像度の px）。
 * swirl は回転によるねじれの強さ（中心に近いほど 1/θ² でねじる）
 */
export function lensMap(w: number, h: number, cx: number, cy: number, ring: number, swirl = 0.35): LensMap {
  const sx = new Float32Array(w * h);
  const sy = new Float32Array(w * h);
  const shadow = ring * SHADOW_RATIO;
  for (let y = 0; y < h; y++) {
    for (let x = 0; x < w; x++) {
      const i = y * w + x;
      const dx = x + 0.5 - cx;
      const dy = y + 0.5 - cy;
      const d = Math.hypot(dx, dy);
      if (d < shadow) {
        sx[i] = NaN;
        sy[i] = NaN;
        continue;
      }
      const theta = d / ring;
      const beta = theta - 1 / theta;
      const ang = Math.atan2(dy, dx) + swirl / (theta * theta);
      sx[i] = Math.cos(ang) * beta * ring;
      sy[i] = Math.sin(ang) * beta * ring;
    }
  }
  return { w, h, sx, sy };
}

interface VoidColors {
  base: string;
  cloud: string;
  cloud2: string;
  star: string;
  ring: string;
}

function readVoid(el: Element): VoidColors {
  const cs = getComputedStyle(el);
  const v = (name: string, fallback: string) => cs.getPropertyValue(name).trim() || fallback;
  return {
    base: v("--void-base", "#02030A"),
    cloud: v("--void-cloud", "#1B2A6B"),
    cloud2: v("--void-cloud-2", "#3B2466"),
    star: v("--void-star", "#E9EDF5"),
    ring: v("--void-ring", "#F2E4C6"),
  };
}

/** 後ろの星空（横につながる絵）。雲 2 色と星 */
function makeSky(w: number, h: number, c: VoidColors): ImageData | null {
  const cv = document.createElement("canvas");
  cv.width = w;
  cv.height = h;
  const g = cv.getContext("2d");
  if (!g) return null;
  g.fillStyle = c.base;
  g.fillRect(0, 0, w, h);
  const cell = 4;
  const per = 4; // 横に 1 周する雑音の長さ
  for (const [color, seed, k] of [
    [c.cloud, 11, 0.9],
    [c.cloud2, 53, 0.6],
  ] as const) {
    g.fillStyle = color;
    for (let y = 0; y < h; y += cell) {
      for (let x = 0; x < w; x += cell) {
        const u = (x / w) * per;
        const v = (y / h) * 3;
        // 横につながるよう、1 周ずらした雑音と混ぜる
        const m = x / w;
        const dens = cloudDensity(u, v, seed) * (1 - m) + cloudDensity(u + per, v, seed) * m;
        g.globalAlpha = dens * k;
        g.fillRect(x, y, cell, cell);
      }
    }
  }
  // 天の川のような帯：横に 1 周する波の形に、雑音でむらを付けた星の色を薄く重ねる（レンズで曲がるのが見えるように）
  const bandY = (x: number) => h * (0.5 + 0.18 * Math.sin((x / w) * Math.PI * 2));
  g.fillStyle = c.star;
  for (let y = 0; y < h; y += cell) {
    for (let x = 0; x < w; x += cell) {
      const d = (y - bandY(x)) / (h * 0.11);
      const m = x / w;
      const n = cloudDensity((x / w) * 6, (y / h) * 4, 71) * (1 - m) + cloudDensity((x / w) * 6 + 6, (y / h) * 4, 71) * m;
      g.globalAlpha = Math.exp(-d * d) * (0.12 + 0.3 * n);
      g.fillRect(x, y, cell, cell);
    }
  }
  // 星：多く、帯の近くほど多い
  const rnd = seeded(5);
  const n = Math.round((w * h) / 500);
  const dot = (x: number, y: number, r: number) => {
    for (const ox of [0, -w, w]) {
      g.beginPath();
      g.arc(x + ox, y, r, 0, Math.PI * 2);
      g.fill();
    }
  };
  for (let i = 0; i < n; i++) {
    const x = rnd() * w;
    const inBand = rnd() < 0.5;
    const y = inBand ? bandY(x) + (rnd() + rnd() + rnd() - 1.5) * h * 0.12 : rnd() * h;
    g.globalAlpha = 0.35 + rnd() * 0.5;
    dot(x, y, 0.4 + rnd() * 0.5);
  }
  for (const s of makeStars(w, h, 13)) {
    g.globalAlpha = s.base;
    dot(s.x * w, s.y * h, s.r * (rnd() < 0.15 ? 1.6 : 1.1));
  }
  return g.getImageData(0, 0, w, h);
}

export interface VoidHandle {
  stop(): void;
  /** 鍵が落ちていく：画面の (x, y)（canvas の中の px）から光の粒が渦を巻いて影へ吸い込まれる */
  swallow(x: number, y: number): void;
}

/** 吸い込まれる粒の位置。k は 0（入れた所）→ 1（影の中）。渦を 1.5 周しながら近づく */
export function swallowAt(x0: number, y0: number, cx: number, cy: number, k: number) {
  const r0 = Math.hypot(x0 - cx, y0 - cy);
  const a0 = Math.atan2(y0 - cy, x0 - cx);
  const e = k * k;
  const r = r0 * (1 - e);
  const a = a0 + e * Math.PI * 3;
  return { x: cx + Math.cos(a) * r, y: cy + Math.sin(a) * r };
}

/** 粒が吸い込まれるのにかかる秒数 */
export const SWALLOW_S = 1.8;

/** canvas にブラックホールの向こうを描き始める。moving が false なら止まった 1 枚 */
export function startVoid(canvas: HTMLCanvasElement, moving: boolean): VoidHandle {
  const ctx = canvas.getContext("2d");
  const low = document.createElement("canvas");
  const lctx = low.getContext("2d");
  let colors = readVoid(canvas);
  let w = 0;
  let h = 0;
  let lw = 0;
  let lh = 0;
  let map: LensMap | null = null;
  let sky: Uint32Array | null = null;
  let skyW = 0;
  let skyH = 0;
  let frame: ImageData | null = null;
  let shadowPx = 0;
  let raf = 0;
  let last = 0;
  const t0 = performance.now();
  // ポインターでのぞく向き（-1〜1）。なめらかに追う
  const look = { x: 0, y: 0, tx: 0, ty: 0 };
  // 落ちていく鍵（入れた所と、入れた時刻（秒））
  const swallowed: { x: number; y: number; at: number }[] = [];
  // 影の中の色
  let black = 0xff000000;

  const parse = (hex: string) => {
    const m = /^#([0-9a-f]{6})$/i.exec(hex);
    const n = m ? parseInt(m[1], 16) : 0;
    // ImageData は RGBA の順（リトルエンディアンでは ABGR の 32 ビット）
    return 0xff000000 | ((n & 0xff) << 16) | (n & 0xff00) | ((n >> 16) & 0xff);
  };

  const resize = () => {
    const dpr = Math.min(2, window.devicePixelRatio || 1);
    const r = canvas.getBoundingClientRect();
    w = Math.max(1, r.width);
    h = Math.max(1, r.height);
    canvas.width = Math.round(w * dpr);
    canvas.height = Math.round(h * dpr);
    ctx?.setTransform(dpr, 0, 0, dpr, 0, 0);
    // 計算は半分の解像度で行い、なめらかに引き伸ばす
    lw = Math.max(2, Math.round(w / 2));
    lh = Math.max(2, Math.round(h / 2));
    low.width = lw;
    low.height = lh;
    const ring = Math.min(lw, lh) * 0.3;
    shadowPx = ring * SHADOW_RATIO * 2;
    map = lensMap(lw, lh, lw / 2, lh / 2, ring);
    skyW = lw * 2;
    skyH = Math.round(lh * 1.8);
    const img = makeSky(skyW, skyH, colors);
    sky = img ? new Uint32Array(img.data.buffer.slice(0)) : null;
    frame = lctx ? lctx.createImageData(lw, lh) : null;
    black = parse(colors.base);
  };

  const draw = (now: number, still: boolean) => {
    if (!ctx || !lctx || !map || !sky || !frame) return;
    const t = still ? 0 : (now - t0) / 1000;
    look.x += (look.tx - look.x) * 0.06;
    look.y += (look.ty - look.y) * 0.06;
    const out = new Uint32Array(frame.data.buffer);
    // 後ろの空はゆっくり右から左へ流れる
    const ox = skyW / 2 + t * 6 + look.x * skyW * 0.08;
    const oy = skyH / 2 + look.y * skyH * 0.12;
    const { sx, sy } = map;
    for (let i = 0; i < out.length; i++) {
      const a = sx[i];
      if (a !== a) {
        out[i] = black;
        continue;
      }
      let X = Math.floor(ox + a) % skyW;
      if (X < 0) X += skyW;
      let Y = Math.floor(oy + sy[i]);
      // 上下にはみ出したら折り返す
      Y = ((Y % (skyH * 2)) + skyH * 2) % (skyH * 2);
      if (Y >= skyH) Y = skyH * 2 - 1 - Y;
      out[i] = sky[Y * skyW + X];
    }
    lctx.putImageData(frame, 0, 0);
    ctx.globalAlpha = 1;
    ctx.imageSmoothingEnabled = true;
    ctx.imageSmoothingQuality = "high";
    ctx.drawImage(low, 0, 0, w, h);

    // 光子の輪と降着円盤（細い線だけ）
    const cx = w / 2;
    const cy = h / 2;
    const s = shadowPx;
    ctx.strokeStyle = colors.ring;
    ctx.lineWidth = 1.5;
    ctx.globalAlpha = 0.95;
    ctx.beginPath();
    ctx.arc(cx, cy, s * 1.03, 0, Math.PI * 2);
    ctx.stroke();
    ctx.lineWidth = 1;
    ctx.globalAlpha = 0.4;
    ctx.beginPath();
    ctx.arc(cx, cy, s * 1.1, 0, Math.PI * 2);
    ctx.stroke();

    const tilt = -0.12;
    const spin = t * 30;
    // 後ろの半分は影の上へ回り込んで見える（レンズで曲がった像）
    ctx.save();
    ctx.translate(cx, cy);
    ctx.rotate(tilt);
    for (let k = 0; k < 4; k++) {
      ctx.globalAlpha = 0.55 - k * 0.1;
      ctx.setLineDash([18 + k * 6, 10 + k * 4]);
      ctx.lineDashOffset = -spin * (1 + k * 0.2);
      ctx.beginPath();
      ctx.ellipse(0, 0, s * (1.25 + k * 0.08), s * (1.18 + k * 0.07), 0, Math.PI, Math.PI * 2);
      ctx.stroke();
    }
    // 手前の円盤：平たい楕円。後ろ側（上の半分）は影に隠れるので、影の外だけ描く
    for (let k = 0; k < 6; k++) {
      const rx = s * (1.7 + k * 0.32);
      const ry = rx * 0.16;
      ctx.globalAlpha = 0.75 - k * 0.1;
      ctx.lineWidth = k < 2 ? 1.5 : 1;
      ctx.setLineDash([24 + k * 8, 12 + k * 5]);
      ctx.lineDashOffset = -spin * (1.4 - k * 0.15);
      ctx.beginPath();
      ctx.ellipse(0, 0, rx, ry, 0, 0, Math.PI);
      ctx.stroke();
      ctx.save();
      ctx.beginPath();
      ctx.rect(-rx * 1.2, -ry * 2, rx * 2.4, ry * 2);
      ctx.arc(0, 0, s * 1.02, 0, Math.PI * 2, true);
      ctx.clip("evenodd");
      ctx.beginPath();
      ctx.ellipse(0, 0, rx, ry, 0, Math.PI, Math.PI * 2);
      ctx.stroke();
      ctx.restore();
    }
    ctx.restore();
    ctx.setLineDash([]);

    // 落ちていく鍵：尾を引く光の粒が、渦を巻いて影へ。影の縁を越えたら消える
    const nowS = now / 1000;
    for (let i = swallowed.length - 1; i >= 0; i--) {
      const p = swallowed[i];
      const k = (nowS - p.at) / SWALLOW_S;
      if (k >= 1) {
        swallowed.splice(i, 1);
        continue;
      }
      ctx.fillStyle = colors.ring;
      for (let j = 0; j < 10; j++) {
        const kk = Math.max(0, k - j * 0.015);
        const q = swallowAt(p.x, p.y, cx, cy, kk);
        if (Math.hypot(q.x - cx, q.y - cy) < s) continue;
        ctx.globalAlpha = (1 - j / 10) * (1 - kk * 0.4);
        ctx.beginPath();
        ctx.arc(q.x, q.y, 3 - j * 0.22, 0, Math.PI * 2);
        ctx.fill();
      }
    }
    ctx.globalAlpha = 1;
  };

  const reduce = window.matchMedia?.("(prefers-reduced-motion: reduce)");
  const still = () => !moving || reduce?.matches === true;
  const loop = (now: number) => {
    raf = requestAnimationFrame(loop);
    if (document.hidden || now - last < 33) return;
    last = now;
    draw(now, false);
  };
  const onMove = (e: PointerEvent) => {
    look.tx = Math.max(-1, Math.min(1, (e.clientX / window.innerWidth) * 2 - 1));
    look.ty = Math.max(-1, Math.min(1, (e.clientY / window.innerHeight) * 2 - 1));
  };
  const onResize = () => {
    colors = readVoid(canvas);
    resize();
    if (still()) draw(performance.now(), true);
  };
  window.addEventListener("pointermove", onMove);
  window.addEventListener("resize", onResize);
  resize();
  if (still()) draw(performance.now(), true);
  else raf = requestAnimationFrame(loop);

  return {
    swallow(x, y) {
      // 止まった絵のときは動かさない
      if (still()) return;
      swallowed.push({ x, y, at: performance.now() / 1000 });
    },
    stop() {
      cancelAnimationFrame(raf);
      window.removeEventListener("pointermove", onMove);
      window.removeEventListener("resize", onResize);
    },
  };
}
