// サイドバーと本体の間の、幅を変えるつまみ。ドラッグのほか、矢印キーでも動かせる。ダブルクリックで既定に戻す。
import { useCallback, useState } from "react";
import { clampSidebar, SIDEBAR_MAX, SIDEBAR_MIN } from "../lib/text";

const KEY = "iori.sidebarWidth";
const DEFAULT_WIDTH = 272;

/** 幅の状態。未指定（null）の間は CSS の既定の幅を使う。保存は画面の好みなので localStorage に置く */
export function useSidebarWidth() {
  const [width, setWidth] = useState<number | null>(() => {
    try {
      const saved = localStorage.getItem(KEY);
      return saved === null ? null : clampSidebar(Number(saved));
    } catch {
      return null;
    }
  });
  const update = useCallback((next: number | null) => {
    setWidth(next);
    try {
      if (next === null) localStorage.removeItem(KEY);
      else localStorage.setItem(KEY, String(next));
    } catch {
      // 保存できなくても、今の幅は使える
    }
  }, []);
  return [width, update] as const;
}

export function SidebarResizer({ width, hidden, onChange }: { width: number | null; hidden?: boolean; onChange: (w: number | null) => void }) {
  const [dragging, setDragging] = useState(false);
  const set = (w: number) => {
    const next = clampSidebar(w);
    if (next !== null) onChange(next);
  };
  // 左端のナビの分だけずれているので、すぐ左にあるサイドバーの位置から測る
  const sidebarRect = (el: HTMLElement) => (el.previousElementSibling ?? el).getBoundingClientRect();
  return (
    <div
      hidden={hidden}
      className={dragging ? "resizer active" : "resizer"}
      role="separator"
      aria-orientation="vertical"
      aria-label="サイドバーの幅"
      aria-valuemin={SIDEBAR_MIN}
      aria-valuemax={SIDEBAR_MAX}
      aria-valuenow={width ?? DEFAULT_WIDTH}
      tabIndex={0}
      onPointerDown={(e) => {
        if (e.button !== 0) return;
        e.preventDefault();
        e.currentTarget.setPointerCapture(e.pointerId);
        setDragging(true);
      }}
      onPointerMove={(e) => {
        if (dragging) set(e.clientX - sidebarRect(e.currentTarget).left);
      }}
      onPointerUp={() => setDragging(false)}
      onPointerCancel={() => setDragging(false)}
      onDoubleClick={() => onChange(null)}
      onKeyDown={(e) => {
        const current = sidebarRect(e.currentTarget).width;
        if (e.key === "ArrowLeft") set(current - 16);
        else if (e.key === "ArrowRight") set(current + 16);
        else if (e.key === "Home") onChange(null);
        else return;
        e.preventDefault();
      }}
    />
  );
}
