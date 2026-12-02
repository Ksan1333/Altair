// 画面の上に重ねる枠（2026-12-03。リポジトリの登録・変更・新しい作業などで使う）。
// 暗い幕はタイトルバーの下だけを覆う（共通ルール）。Esc・幕を押す・「閉じる」で閉じ、開いている間は中にフォーカスを置く。
// 重ねて開いたとき（新しい作業の上に登録・変更など）は、いちばん上の枠だけが Esc に反応する（2026-12-03）。
import { useEffect, useRef, type ReactNode } from "react";

// 開いている枠の重なり順（新しく開いたものが後ろ）
const stack: symbol[] = [];

export function Modal({ title, onClose, children, wide }: { title: string; onClose: () => void; children: ReactNode; wide?: boolean }) {
  const box = useRef<HTMLDivElement>(null);
  const id = useRef<symbol>(Symbol("modal"));
  // 枠を出し入れしても Esc の聞き手を付け直さず、いちばん上かを重なり順で見る（切り替えでフォーカスが飛ばない）
  const close = useRef(onClose);
  close.current = onClose;
  useEffect(() => {
    const token = id.current;
    const before = document.activeElement as HTMLElement | null;
    stack.push(token);
    // 中に autoFocus の欄（新しい作業の名前など）があればそれを優先し、なければ枠にフォーカスを置く
    if (!box.current?.contains(document.activeElement)) box.current?.focus();
    const onKey = (e: KeyboardEvent) => {
      if (e.key !== "Escape" || stack[stack.length - 1] !== token) return;
      e.stopPropagation();
      close.current();
    };
    window.addEventListener("keydown", onKey, true);
    return () => {
      window.removeEventListener("keydown", onKey, true);
      const i = stack.lastIndexOf(token);
      if (i >= 0) stack.splice(i, 1);
      before?.focus?.();
    };
  }, []);
  return (
    <div className="modal-scrim" onMouseDown={(e) => e.target === e.currentTarget && onClose()}>
      <div ref={box} className={`modal${wide ? " modal-wide" : ""}`} role="dialog" aria-modal="true" aria-label={title} tabIndex={-1}>
        <header className="modal-head">
          <h2>{title}</h2>
          <button type="button" className="btn" onClick={onClose}>
            閉じる
          </button>
        </header>
        <div className="modal-body">{children}</div>
      </div>
    </div>
  );
}
