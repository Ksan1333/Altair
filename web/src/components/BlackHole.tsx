// 設定の画面に現れるブラックホール（design-system.md の「ブラックホール」）。押すと、ブラックホールの向こうの歪んだ宇宙を
// 画面いっぱいに開き、セイレーンの歌を流す（設定の BGM が入っているときだけ。流す間は BGM を止める）。
// 閉じるのは「戻る」・Esc・もう一度ブラックホールの中心を押す。
import { useEffect, useRef, useState, type CSSProperties, type MouseEvent } from "react";
import { startVoid } from "../lib/blackhole";
import { useLive } from "../lib/live";
import { Siren } from "../lib/siren";

/** 小さなブラックホール（押せる）。黒い円・光子の輪・回る円盤の線 */
function drawMini(c: HTMLCanvasElement, t: number) {
  const g = c.getContext("2d");
  if (!g) return;
  const dpr = Math.min(2, window.devicePixelRatio || 1);
  const size = c.clientWidth || 56;
  if (c.width !== Math.round(size * dpr)) {
    c.width = c.height = Math.round(size * dpr);
  }
  g.setTransform(dpr, 0, 0, dpr, 0, 0);
  g.clearRect(0, 0, size, size);
  const cs = getComputedStyle(c);
  const ring = cs.getPropertyValue("--void-ring").trim() || "#F2E4C6";
  const base = cs.getPropertyValue("--void-base").trim() || "#02030A";
  const r = size / 2;
  const s = size * 0.2;
  g.fillStyle = base;
  g.beginPath();
  g.arc(r, r, r - 1, 0, Math.PI * 2);
  g.fill();
  g.strokeStyle = ring;
  g.lineWidth = 1.5;
  g.globalAlpha = 0.95;
  g.beginPath();
  g.arc(r, r, s * 1.05, 0, Math.PI * 2);
  g.stroke();
  g.save();
  g.translate(r, r);
  g.rotate(-0.25);
  g.lineWidth = 1;
  for (let k = 0; k < 3; k++) {
    g.globalAlpha = 0.8 - k * 0.2;
    g.setLineDash([6 + k * 2, 4 + k]);
    g.lineDashOffset = -t * 12 * (1 + k * 0.3);
    g.beginPath();
    g.ellipse(0, 0, s * (1.7 + k * 0.35), s * (0.35 + k * 0.06), 0, 0, Math.PI * 2);
    g.stroke();
  }
  g.globalAlpha = 0.6;
  g.setLineDash([5, 4]);
  g.lineDashOffset = t * 10;
  g.beginPath();
  g.ellipse(0, 0, s * 1.3, s * 1.22, 0, Math.PI, Math.PI * 2);
  g.stroke();
  g.restore();
  // 黒い影を、円盤の上から重ねて手前の線だけ残す
  g.fillStyle = base;
  g.globalAlpha = 1;
  g.setLineDash([]);
  g.beginPath();
  g.arc(r, r, s, Math.PI * 1.02, Math.PI * 1.98);
  g.fill();
}

export function BlackHole() {
  const live = useLive();
  const [open, setOpen] = useState(false);
  const button = useRef<HTMLButtonElement>(null);
  const mini = useRef<HTMLCanvasElement>(null);
  const from = useRef({ x: 0, y: 0 });
  const motion = live.look.motion;

  // 小さなブラックホールの円盤をゆっくり回す
  useEffect(() => {
    const c = mini.current;
    if (!c) return;
    const reduce = window.matchMedia?.("(prefers-reduced-motion: reduce)").matches;
    if (!motion || reduce) {
      drawMini(c, 0);
      return;
    }
    let raf = 0;
    let last = 0;
    const t0 = performance.now();
    const loop = (now: number) => {
      raf = requestAnimationFrame(loop);
      if (document.hidden || now - last < 50) return;
      last = now;
      drawMini(c, (now - t0) / 1000);
    };
    raf = requestAnimationFrame(loop);
    return () => cancelAnimationFrame(raf);
  }, [motion]);

  const show = () => {
    const r = button.current?.getBoundingClientRect();
    if (r) from.current = { x: r.left + r.width / 2, y: r.top + r.height / 2 };
    setOpen(true);
  };
  const close = () => {
    setOpen(false);
    window.setTimeout(() => button.current?.focus(), 0);
  };

  return (
    <>
      <button ref={button} type="button" className="blackhole" onClick={show} aria-label="ブラックホールをのぞく" title="ブラックホールをのぞく">
        <canvas ref={mini} aria-hidden="true" />
      </button>
      {open && <VoidView onClose={close} from={from.current} moving={motion} sound={live.look.sound} volume={live.look.volume} />}
    </>
  );
}

function VoidView({ onClose, from, moving, sound, volume }: { onClose: () => void; from: { x: number; y: number }; moving: boolean; sound: boolean; volume: number }) {
  const canvas = useRef<HTMLCanvasElement>(null);
  const back = useRef<HTMLButtonElement>(null);
  const vol = useRef(volume);
  vol.current = volume;

  useEffect(() => {
    if (!canvas.current) return;
    const h = startVoid(canvas.current, moving);
    back.current?.focus();
    return () => h.stop();
  }, [moving]);

  // 歌：流す間は BGM を止める（useAmbience が altair:siren を聞く）
  useEffect(() => {
    if (!sound || vol.current <= 0) return;
    const s = new Siren();
    s.play(vol.current);
    window.dispatchEvent(new CustomEvent("altair:siren", { detail: true }));
    return () => {
      s.stop();
      window.dispatchEvent(new CustomEvent("altair:siren", { detail: false }));
    };
  }, [sound]);

  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape") {
        e.preventDefault();
        onClose();
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [onClose]);

  // 中心（影）を押しても閉じる
  const onCanvas = (e: MouseEvent<HTMLCanvasElement>) => {
    const r = e.currentTarget.getBoundingClientRect();
    const d = Math.hypot(e.clientX - r.left - r.width / 2, e.clientY - r.top - r.height / 2);
    if (d < Math.min(r.width, r.height) * 0.16) onClose();
  };

  return (
    <div
      className="void"
      role="dialog"
      aria-modal="true"
      aria-label="ブラックホールの向こう"
      style={{ "--from-x": `${from.x}px`, "--from-y": `${from.y}px` } as CSSProperties}
    >
      <canvas ref={canvas} className="void-canvas" onClick={onCanvas} aria-hidden="true" />
      <p className="void-caption">ブラックホールの向こう　光が曲がり、裏側の空が輪になって見えています</p>
      <button ref={back} type="button" className="void-back" onClick={onClose}>
        戻る
      </button>
    </div>
  );
}
