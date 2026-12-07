// 会話の右の「つまみ」（2026-12-07 ユーザーの希望「ChatGPT や Grok みたいに横につまみみたいなのを置いて、スクロールできるようにしてほしい」）。
// 会話の中身だけを流す欄の右に、細い溝と丸いつまみを重ねる。つまみはつかんで動かせ、溝を押すとその位置へ飛ぶ。
// 中身が欄に収まっているときは出さない。ホイール・キーボード（PageUp など）・指での動きはそのまま使える（ふつうのスクロールバーだけを隠す）。
import { useEffect, useRef, useState, type PointerEvent as ReactPointerEvent, type RefObject } from "react";
import { gripGeometry } from "../lib/grip";

export function ScrollGrip({ target }: { target: RefObject<HTMLElement | null> }) {
  const [g, setG] = useState<{ top: number; height: number } | null>(null);
  const [dragging, setDragging] = useState(false);
  const drag = useRef<{ y: number; scrollTop: number } | null>(null);

  useEffect(() => {
    const el = target.current;
    if (!el) return;
    let raf = 0;
    const measure = () => {
      raf = 0;
      setG(gripGeometry(el.scrollTop, el.scrollHeight, el.clientHeight));
    };
    const later = () => {
      if (!raf) raf = requestAnimationFrame(measure);
    };
    measure();
    el.addEventListener("scroll", later, { passive: true });
    // 欄の大きさが変わったとき（窓・送る欄の高さ）と、中身が増えたとき（返事が流れてくる）に測り直す
    const ro = new ResizeObserver(later);
    ro.observe(el);
    const mo = new MutationObserver(later);
    mo.observe(el, { childList: true, subtree: true, characterData: true });
    return () => {
      el.removeEventListener("scroll", later);
      ro.disconnect();
      mo.disconnect();
      if (raf) cancelAnimationFrame(raf);
    };
  }, [target]);

  if (!g) return null;
  const el = target.current;

  const onThumbDown = (e: ReactPointerEvent<HTMLDivElement>) => {
    if (!el || e.button !== 0) return;
    e.preventDefault();
    e.stopPropagation();
    e.currentTarget.setPointerCapture(e.pointerId);
    drag.current = { y: e.clientY, scrollTop: el.scrollTop };
    setDragging(true);
  };
  const onThumbMove = (e: ReactPointerEvent<HTMLDivElement>) => {
    const d = drag.current;
    if (!el || !d) return;
    // つまみが動ける長さと、中身が動ける長さの比で動かす
    const room = el.clientHeight - g.height;
    if (room <= 0) return;
    el.scrollTop = d.scrollTop + ((e.clientY - d.y) * (el.scrollHeight - el.clientHeight)) / room;
  };
  const onThumbUp = () => {
    drag.current = null;
    setDragging(false);
  };
  // 溝を押したら、つまみの真ん中がそこに来るように飛ぶ
  const onTrackDown = (e: ReactPointerEvent<HTMLDivElement>) => {
    if (!el || e.button !== 0) return;
    const r = e.currentTarget.getBoundingClientRect();
    const room = el.clientHeight - g.height;
    if (room <= 0) return;
    const at = Math.min(Math.max(e.clientY - r.top - g.height / 2, 0), room);
    el.scrollTo({ top: (at / room) * (el.scrollHeight - el.clientHeight), behavior: "smooth" });
  };

  return (
    <div className={`grip${dragging ? " dragging" : ""}`} onPointerDown={onTrackDown} aria-hidden="true">
      <div className="grip-thumb" style={{ top: g.top, height: g.height }} onPointerDown={onThumbDown} onPointerMove={onThumbMove} onPointerUp={onThumbUp} onPointerCancel={onThumbUp} />
    </div>
  );
}
