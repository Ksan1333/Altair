// アイコン。Windows に入っている Segoe Fluent Icons（Windows 10 では Segoe MDL2 Assets）の文字を使う。
// 外から読み込まないので、通信も依存パッケージも増えない。文字は読み上げないよう aria-hidden にする。
const GLYPHS = {
  chat: "",
  compare: "",
  memory: "",
  models: "",
  presets: "",
  bench: "",
  back: "",
  settings: "",
  add: "",
  search: "",
  attach: "",
  send: "",
  stop: "",
  copy: "",
  regenerate: "",
  share: "",
  edit: "",
  pin: "",
  pinned: "",
  unpin: "",
  archive: "",
  trash: "",
  more: "",
  close: "",
  chevronDown: "",
  chevronRight: "",
  chevronLeft: "",
  handoff: "",
  export: "",
  download: "",
  upload: "",
  tag: "",
  rename: "",
  temporary: "",
  info: "",
  warning: "",
  error: "",
  check: "",
  checkCircle: "",
  file: "",
  pdf: "",
  image: "",
  lock: "",
  restore: "",
  folder: "",
  sun: "",
  moon: "",
  monitor: "",
  play: "",
  code: "",
  globe: "",
} as const;

export type IconName = keyof typeof GLYPHS;

export function Icon({ name, className }: { name: IconName; className?: string }) {
  return (
    <span className={className ? `icon ${className}` : "icon"} aria-hidden="true">
      {GLYPHS[name]}
    </span>
  );
}
