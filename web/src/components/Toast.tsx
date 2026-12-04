// 下に出る短い知らせ。「元に戻す」を押せば戻す。既定は 6 秒で消え、消えたときに done を呼ぶ。
// 返した答えは取り消せないため、取り消せるのは「元に戻す」を出しているあいだだけ（design-system.md「作業の詳しい画面」）。
import { createContext, useCallback, useContext, useEffect, useRef, useState, type ReactNode } from "react";

interface ToastItem {
  id: number;
  text: string;
  /** 出しておく時間（ミリ秒。省略すると 6 秒） */
  ms?: number;
  /** 時間がたって、元に戻さなかったとき */
  done?: () => void;
  /** 元に戻したとき（なければ「元に戻す」を出さない） */
  undo?: () => void;
}

type Show = (t: Omit<ToastItem, "id">) => void;
const Ctx = createContext<Show>(() => {});

export const useToast = () => useContext(Ctx);

const LIFE_MS = 6000;

export function ToastHost({ children }: { children: ReactNode }) {
  const [item, setItem] = useState<ToastItem | null>(null);
  const timer = useRef<number | undefined>(undefined);
  const seq = useRef(0);
  const current = useRef<ToastItem | null>(null);

  const finish = useCallback((run: boolean) => {
    window.clearTimeout(timer.current);
    const it = current.current;
    current.current = null;
    setItem(null);
    if (run) it?.done?.();
  }, []);

  const show: Show = useCallback(
    (t) => {
      // 前の知らせは、そのまま決める
      if (current.current) finish(true);
      const it = { ...t, id: ++seq.current };
      current.current = it;
      setItem(it);
      timer.current = window.setTimeout(() => finish(true), t.ms ?? LIFE_MS);
    },
    [finish],
  );

  // 画面を閉じる前に、待っている答えを返す
  useEffect(() => {
    const flush = () => finish(true);
    window.addEventListener("pagehide", flush);
    return () => window.removeEventListener("pagehide", flush);
  }, [finish]);

  return (
    <Ctx.Provider value={show}>
      {children}
      <div className="toast-area" role="status" aria-live="polite">
        {item && (
          <div className="toast" key={item.id}>
            <span>{item.text}</span>
            {item.undo && (
              <button
                type="button"
                className="toast-undo"
                onClick={() => {
                  const it = current.current;
                  window.clearTimeout(timer.current);
                  current.current = null;
                  setItem(null);
                  it?.undo?.();
                }}
              >
                元に戻す
              </button>
            )}
          </div>
        )}
      </div>
    </Ctx.Provider>
  );
}
