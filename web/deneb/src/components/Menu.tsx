// 「⋯」などのボタンと右クリックで出すメニュー。
// 矢印キー・Home・End で項目を移り、Enter で選び、Esc で閉じる。外を押す・スクロール・ウィンドウの大きさを変えると閉じる。
import { useCallback, useEffect, useLayoutEffect, useRef, useState, type KeyboardEvent, type ReactNode, type RefObject } from "react";
import { createPortal } from "react-dom";
import { Icon, type IconName } from "./Icon";

export interface MenuItem {
  key: string;
  label: string;
  icon?: IconName;
  /** 項目の下に小さく出す説明 */
  detail?: ReactNode;
  danger?: boolean;
  disabled?: boolean;
  /** 選択式の項目なら、選んでいるかどうか（チェックを付ける） */
  checked?: boolean;
  onSelect: () => void;
}

export type MenuEntry = MenuItem | "separator";

/** メニューを出す位置。ボタンの下（右端か左端にそろえる）か、右クリックした点 */
export type MenuAnchor = { kind: "rect"; rect: DOMRect; align: "start" | "end" } | { kind: "point"; x: number; y: number };

interface PopupProps {
  label: string;
  entries: MenuEntry[];
  anchor: MenuAnchor;
  /** `restoreFocus` が true なら、開いた元へフォーカスを戻す */
  onClose: (restoreFocus: boolean) => void;
  /** 開いた元の要素。ここを押しても「外を押した」ことにしない */
  owner?: RefObject<HTMLElement | null>;
  minWidth?: number;
}

const MARGIN = 8;

export function MenuPopup({ label, entries, anchor, onClose, owner, minWidth }: PopupProps) {
  const ref = useRef<HTMLDivElement>(null);
  const [pos, setPos] = useState<{ left: number; top: number } | null>(null);
  const focused = useRef(false);

  // 画面からはみ出さないところに置く（下に入らなければ上に出す）
  useLayoutEffect(() => {
    const el = ref.current;
    if (!el) return;
    const { width, height } = el.getBoundingClientRect();
    const vw = window.innerWidth;
    const vh = window.innerHeight;
    let left: number;
    let top: number;
    if (anchor.kind === "point") {
      left = anchor.x;
      top = anchor.y;
      if (left + width > vw - MARGIN) left = left - width;
      if (top + height > vh - MARGIN) top = top - height;
    } else {
      const r = anchor.rect;
      left = anchor.align === "end" ? r.right - width : r.left;
      top = r.bottom + 4;
      if (top + height > vh - MARGIN && r.top - height - 4 >= MARGIN) top = r.top - height - 4;
    }
    left = Math.min(Math.max(MARGIN, left), vw - width - MARGIN);
    top = Math.min(Math.max(MARGIN, top), vh - height - MARGIN);
    setPos({ left, top });
  }, [anchor]);

  const enabledItems = () => Array.from(ref.current?.querySelectorAll<HTMLButtonElement>('[role^="menuitem"]:not(:disabled)') ?? []);

  // 置き終わったら、選んでいる項目（なければ先頭）にフォーカスする
  useEffect(() => {
    if (!pos || focused.current) return;
    focused.current = true;
    const list = enabledItems();
    (list.find((b) => b.getAttribute("aria-checked") === "true") ?? list[0])?.focus();
  }, [pos]);

  useEffect(() => {
    const inside = (t: EventTarget | null) => t instanceof Node && (ref.current?.contains(t) || owner?.current?.contains(t));
    const onDown = (e: PointerEvent) => {
      if (!inside(e.target)) onClose(false);
    };
    const onScroll = (e: Event) => {
      if (!(e.target instanceof Node && ref.current?.contains(e.target))) onClose(false);
    };
    const onOther = () => onClose(false);
    document.addEventListener("pointerdown", onDown, true);
    window.addEventListener("scroll", onScroll, true);
    window.addEventListener("resize", onOther);
    window.addEventListener("blur", onOther);
    return () => {
      document.removeEventListener("pointerdown", onDown, true);
      window.removeEventListener("scroll", onScroll, true);
      window.removeEventListener("resize", onOther);
      window.removeEventListener("blur", onOther);
    };
  }, [onClose, owner]);

  function onKeyDown(e: KeyboardEvent) {
    const list = enabledItems();
    const i = list.indexOf(document.activeElement as HTMLButtonElement);
    let next: number;
    switch (e.key) {
      case "ArrowDown":
        next = i < 0 ? 0 : (i + 1) % list.length;
        break;
      case "ArrowUp":
        next = i < 0 ? list.length - 1 : (i - 1 + list.length) % list.length;
        break;
      case "Home":
        next = 0;
        break;
      case "End":
        next = list.length - 1;
        break;
      case "Escape":
      case "Tab":
        e.preventDefault();
        e.stopPropagation();
        onClose(true);
        return;
      default:
        return;
    }
    e.preventDefault();
    list[next]?.focus();
  }

  return createPortal(
    <div
      ref={ref}
      className="menu"
      role="menu"
      aria-label={label}
      style={{ left: pos?.left ?? 0, top: pos?.top ?? 0, minWidth, visibility: pos ? "visible" : "hidden" }}
      onKeyDown={onKeyDown}
      onContextMenu={(e) => e.preventDefault()}
    >
      {entries.map((it, i) =>
        it === "separator" ? (
          <div key={`sep${i}`} className="menu-sep" role="separator" />
        ) : (
          <button
            key={it.key}
            type="button"
            role={it.checked === undefined ? "menuitem" : "menuitemradio"}
            aria-checked={it.checked}
            tabIndex={-1}
            disabled={it.disabled}
            className={it.danger ? "menu-item danger" : "menu-item"}
            onClick={() => {
              onClose(true);
              it.onSelect();
            }}
          >
            {it.checked !== undefined ? (
              <Icon name="check" className={it.checked ? "menu-check" : "menu-check off"} />
            ) : (
              it.icon && <Icon name={it.icon} />
            )}
            <span className="menu-text">
              <span className="menu-label">{it.label}</span>
              {it.detail && <span className="menu-detail">{it.detail}</span>}
            </span>
          </button>
        ),
      )}
    </div>,
    document.body,
  );
}

interface ButtonProps {
  /** ボタンとメニューの名前（読み上げとツールチップ） */
  label: string;
  /** 開くたびに作り直せるよう、関数でも渡せる */
  entries: MenuEntry[] | (() => MenuEntry[]);
  icon?: IconName;
  className?: string;
  /** ボタンの中身（省くとアイコンだけ） */
  children?: ReactNode;
  title?: string;
  disabled?: boolean;
  align?: "start" | "end";
  minWidth?: number;
  /** メニューを開いたとき（中身の用意を始めるなど） */
  onOpen?: () => void;
}

export function MenuButton({ label, entries, icon = "more", className = "icon-btn", children, title, disabled, align = "end", minWidth, onOpen }: ButtonProps) {
  const btn = useRef<HTMLButtonElement>(null);
  const [anchor, setAnchor] = useState<MenuAnchor | null>(null);
  const openMenu = () => {
    if (!btn.current) return;
    setAnchor({ kind: "rect", rect: btn.current.getBoundingClientRect(), align });
    onOpen?.();
  };
  const close = useCallback((restore: boolean) => {
    setAnchor(null);
    if (restore) btn.current?.focus();
  }, []);
  return (
    <>
      <button
        ref={btn}
        type="button"
        className={className}
        aria-label={label}
        title={title ?? label}
        aria-haspopup="menu"
        aria-expanded={anchor !== null}
        disabled={disabled}
        onClick={() => (anchor ? setAnchor(null) : openMenu())}
        onKeyDown={(e) => {
          if ((e.key === "ArrowDown" || e.key === "ArrowUp") && !anchor) {
            e.preventDefault();
            openMenu();
          }
        }}
      >
        {children ?? <Icon name={icon} />}
      </button>
      {anchor && (
        <MenuPopup label={label} entries={typeof entries === "function" ? entries() : entries} anchor={anchor} owner={btn} onClose={close} minWidth={minWidth} />
      )}
    </>
  );
}
