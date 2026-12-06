// 画面の共通の形: ページの見出し、区切り（見出し付きのまとまり）、設定の行、スイッチ、セグメント、検索欄。
import { forwardRef, useRef, type KeyboardEvent, type ReactNode } from "react";
import { Icon, type IconName } from "./Icon";

export function PageHead({ title, desc, children }: { title: string; desc?: ReactNode; children?: ReactNode }) {
  return (
    <header className="page-head">
      <div className="page-head-text">
        <h1 className="page-title">{title}</h1>
        {desc && <p className="page-desc">{desc}</p>}
      </div>
      {children && <div className="page-actions">{children}</div>}
    </header>
  );
}

export function Section({ title, actions, children }: { title?: ReactNode; actions?: ReactNode; children: ReactNode }) {
  return (
    <section className="section">
      {(title || actions) && (
        <div className="section-head">
          {title && <h2 className="section-title">{title}</h2>}
          {actions && <div className="section-actions">{actions}</div>}
        </div>
      )}
      {children}
    </section>
  );
}

/** Windows の設定のような 1 行。左に名前と説明、右に操作。`stack` なら操作を下に置く */
export function SettingRow({
  title,
  desc,
  icon,
  tone,
  stack,
  children,
}: {
  title: ReactNode;
  desc?: ReactNode;
  icon?: IconName;
  /** アイコンの色（接続できた・できないなど） */
  tone?: "good" | "warn" | "bad";
  stack?: boolean;
  children?: ReactNode;
}) {
  return (
    <div className={stack ? "setting vertical" : "setting"}>
      {icon && <Icon name={icon} className={tone ? `setting-icon ${tone}` : "setting-icon"} />}
      <div className="setting-main">
        <div className="setting-title">{title}</div>
        {desc && <div className="setting-desc">{desc}</div>}
      </div>
      {children && <div className="setting-control">{children}</div>}
    </div>
  );
}

/** 行全体を押して切り替えられるスイッチの行 */
export function SwitchRow({
  title,
  desc,
  checked,
  disabled,
  onChange,
}: {
  title: string;
  desc?: ReactNode;
  checked: boolean;
  disabled?: boolean;
  onChange: (checked: boolean) => void;
}) {
  return (
    <label className={disabled ? "setting clickable disabled" : "setting clickable"}>
      <div className="setting-main">
        <div className="setting-title">{title}</div>
        {desc && <div className="setting-desc">{desc}</div>}
      </div>
      <div className="setting-control">
        <span className="switch-state" aria-hidden="true">
          {checked ? "オン" : "オフ"}
        </span>
        <input type="checkbox" role="switch" className="switch" checked={checked} disabled={disabled} onChange={(e) => onChange(e.target.checked)} />
      </div>
    </label>
  );
}

export interface SegmentOption<T extends string> {
  value: T;
  label: string;
  icon?: IconName;
}

/**
 * いくつかから 1 つを選ぶ切り替え。左右の矢印キーでも選べる。
 * `tabs` は、選んだものの下に差し色の短い棒を出すタブの見た目（会話の一覧の「会話・アーカイブ・ゴミ箱」）
 */
export function Segmented<T extends string>({
  label,
  value,
  options,
  onChange,
  tabs,
}: {
  label: string;
  value: T;
  options: SegmentOption<T>[];
  onChange: (v: T) => void;
  tabs?: boolean;
}) {
  const ref = useRef<HTMLDivElement>(null);
  function onKeyDown(e: KeyboardEvent) {
    const i = options.findIndex((o) => o.value === value);
    let next = i;
    if (e.key === "ArrowRight" || e.key === "ArrowDown") next = (i + 1) % options.length;
    else if (e.key === "ArrowLeft" || e.key === "ArrowUp") next = (i - 1 + options.length) % options.length;
    else if (e.key === "Home") next = 0;
    else if (e.key === "End") next = options.length - 1;
    else return;
    e.preventDefault();
    onChange(options[next].value);
    ref.current?.querySelectorAll<HTMLButtonElement>('[role="radio"]')[next]?.focus();
  }
  return (
    <div ref={ref} className={tabs ? "segmented tabs" : "segmented"} role="radiogroup" aria-label={label} onKeyDown={onKeyDown}>
      {options.map((o) => (
        <button
          key={o.value}
          type="button"
          role="radio"
          aria-checked={value === o.value}
          tabIndex={value === o.value ? 0 : -1}
          className="seg"
          onClick={() => onChange(o.value)}
        >
          {o.icon && <Icon name={o.icon} />}
          {o.label}
        </button>
      ))}
    </div>
  );
}

interface SearchProps {
  value: string;
  onChange: (v: string) => void;
  placeholder: string;
  label: string;
  className?: string;
}

/** 虫めがねと、消すボタンの付いた検索欄。Esc でも消せる */
export const SearchField = forwardRef<HTMLInputElement, SearchProps>(function SearchField({ value, onChange, placeholder, label, className }, ref) {
  return (
    <div className={className ? `search-field ${className}` : "search-field"}>
      <Icon name="search" className="search-icon" />
      <input
        ref={ref}
        className="input"
        type="search"
        placeholder={placeholder}
        aria-label={label}
        value={value}
        onChange={(e) => onChange(e.target.value)}
        onKeyDown={(e) => {
          if (e.key === "Escape" && value) {
            e.stopPropagation();
            onChange("");
          }
        }}
      />
      {value && (
        <button type="button" className="search-clear" aria-label="検索を消す" title="消す" onClick={() => onChange("")}>
          <Icon name="close" />
        </button>
      )}
    </div>
  );
});
