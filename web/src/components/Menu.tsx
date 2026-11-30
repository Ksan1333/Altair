// 行の操作のメニュー。PC は右クリックの位置に、Vega は長押しで下から出す（design-system.md「行の操作」）。
// Esc・外を押すと閉じる。上下の矢印で選び、Enter で押す。
import { useEffect, useRef, useState, type KeyboardEvent, type MouseEvent, type PointerEvent } from "react";

export interface MenuItem {
  label: string;
  onSelect: () => void;
  danger?: boolean;
  disabled?: boolean;
}

export interface MenuState {
  x: number;
  y: number;
  title: string;
  items: MenuItem[];
}

export function useMenu() {
  const [menu, setMenu] = useState<MenuState | null>(null);
  const press = useRef<number | undefined>(undefined);
  const longPressed = useRef(false);

  /** 行に付けるもの（右クリックと長押し） */
  const bind = (title: string, items: () => MenuItem[]) => ({
    onContextMenu: (e: MouseEvent) => {
      e.preventDefault();
      setMenu({ x: e.clientX, y: e.clientY, title, items: items() });
    },
    onPointerDown: (e: PointerEvent) => {
      if (e.pointerType !== "touch") return;
      longPressed.current = false;
      const { clientX: x, clientY: y } = e;
      press.current = window.setTimeout(() => {
        longPressed.current = true;
        setMenu({ x, y, title, items: items() });
      }, 500);
    },
    onPointerUp: () => window.clearTimeout(press.current),
    onPointerLeave: () => window.clearTimeout(press.current),
    onPointerCancel: () => window.clearTimeout(press.current),
    /** 長押しのあとのタップを、開く操作にしない */
    onClickCapture: (e: MouseEvent) => {
      if (longPressed.current) {
        e.preventDefault();
        e.stopPropagation();
        longPressed.current = false;
      }
    },
  });

  return { menu, setMenu, bind };
}

export function Menu({ menu, onClose, sheet }: { menu: MenuState | null; onClose: () => void; sheet: boolean }) {
  const ref = useRef<HTMLDivElement>(null);
  useEffect(() => {
    if (!menu) return;
    const first = ref.current?.querySelector<HTMLButtonElement>("button:not(:disabled)");
    first?.focus();
    const away = (e: Event) => {
      if (ref.current && e.target instanceof Node && !ref.current.contains(e.target)) onClose();
    };
    window.addEventListener("mousedown", away);
    window.addEventListener("resize", onClose);
    return () => {
      window.removeEventListener("mousedown", away);
      window.removeEventListener("resize", onClose);
    };
  }, [menu, onClose]);
  if (!menu) return null;

  const keys = (e: KeyboardEvent) => {
    const buttons = [...(ref.current?.querySelectorAll<HTMLButtonElement>("button:not(:disabled)") ?? [])];
    const i = buttons.indexOf(document.activeElement as HTMLButtonElement);
    if (e.key === "Escape") onClose();
    else if (e.key === "ArrowDown") buttons[(i + 1) % buttons.length]?.focus();
    else if (e.key === "ArrowUp") buttons[(i - 1 + buttons.length) % buttons.length]?.focus();
    else return;
    e.preventDefault();
  };
  const list = (
    <div ref={ref} className={sheet ? "sheet" : "menu"} role="menu" aria-label={menu.title} onKeyDown={keys} style={sheet ? undefined : { left: Math.min(menu.x, window.innerWidth - 248), top: Math.min(menu.y, window.innerHeight - 40 * menu.items.length - 16) }}>
      {sheet && <p className="sheet-title">{menu.title}</p>}
      {menu.items.map((it) => (
        <button
          key={it.label}
          type="button"
          role="menuitem"
          className={`menu-item${it.danger ? " danger" : ""}`}
          disabled={it.disabled}
          onClick={() => {
            onClose();
            it.onSelect();
          }}
        >
          {it.label}
        </button>
      ))}
    </div>
  );
  return sheet ? <div className="scrim">{list}</div> : list;
}
