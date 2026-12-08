// 画面の中のアイコン（線の SVG。デザインの台の試作品と同じく、Segoe Fluent Icons・Material Symbols に近い形を線で描く）。
// 1 つの系統にそろえ、絵文字は使わない。色は文字の色（currentColor）に従う。

export type IconName =
  | "sky"
  | "home"
  | "chat"
  | "work"
  | "apps"
  | "tasks"
  | "spend"
  | "memory"
  | "calendar"
  | "tools"
  | "folder"
  | "knowledge"
  | "settings"
  | "more"
  | "plus"
  | "send"
  | "back"
  | "phone"
  | "trash"
  | "copy"
  | "mic"
  | "bell"
  | "pin"
  | "artifact"
  | "file"
  | "stop"
  | "search"
  | "chip"
  | "panel"
  | "forward";

const PATHS: Record<IconName, string> = {
  sky: "M10 2.5a7.5 7.5 0 1 0 0 15a7.5 7.5 0 1 0 0-15M10 10L7.5 5.5M13 8.2a.6.6 0 1 0 0 .01",
  home: "M3.5 9L10 3.5L16.5 9M5 8v8.5h3.5v-5h3v5H15V8",
  chat: "M3.5 4.5h13v9h-7l-4 3v-3h-2z",
  work: "M3 4.5h14v11H3zM6 8.5l2.5 2l-2.5 2M10.5 12.5h3.5",
  apps: "M4 4h5v5H4zM11 4h5v5h-5zM4 11h5v5H4zM11 11h5v5h-5z",
  tasks: "M3.5 6l1.5 1.5L7.5 5M3.5 12l1.5 1.5l2.5-2.5M10 6.5h6.5M10 12.5h6.5",
  spend: "M10 2.5a7.5 7.5 0 1 0 0 15a7.5 7.5 0 1 0 0-15M6.8 5.8L10 10l3.2-4.2M10 10v4.5M7 10h6M7 12.3h6",
  memory: "M5 3.5h9.5v13H5a1.5 1.5 0 0 1-1.5-1.5V5A1.5 1.5 0 0 1 5 3.5M7 7h5M7 10h5",
  calendar: "M4 5.5h12v11H4zM4 9h12M7 3.5v3M13 3.5v3",
  // ツール：フォルダー
  tools: "M3.5 6V15.5h13V7.5H9.5L8 5.5H3.5z",
  folder: "M3.5 6V15.5h13V7.5H9.5L8 5.5H3.5z",
  // 知識：開いた本
  knowledge: "M10 6.5C8.5 5 6 4.5 3.5 5v10c2.5-.5 5 0 6.5 1.5 1.5-1.5 4-2 6.5-1.5V5c-2.5-.5-5 0-6.5 1.5zM10 6.5v10",
  settings:
    "M10 7a3 3 0 1 0 0 6a3 3 0 1 0 0-6M10 2.5v2M10 15.5v2M2.5 10h2M15.5 10h2M4.7 4.7l1.4 1.4M13.9 13.9l1.4 1.4M4.7 15.3l1.4-1.4M13.9 6.1l1.4-1.4",
  more: "M5 10h.01M10 10h.01M15 10h.01",
  // 送る：上向きの矢印（Claude の送るボタンと同じ形）
  send: "M10 15.5V4.5M5 9.5l5-5 5 5",
  plus: "M10 4v12M4 10h12",
  back: "M12.5 4.5L7 10l5.5 5.5",
  phone: "M6.5 2.5h7v15h-7zM9.3 15h1.4",
  trash: "M4 5.5h12M8 5.5V3.5h4v2M5.5 5.5l.8 11h7.4l.8-11",
  copy: "M7 7h9.5v9.5H7zM4 13V3.5h9.5",
  mic: "M7.5 3.5a2.5 2.5 0 0 1 5 0v6a2.5 2.5 0 0 1-5 0zM4.5 9.5a5.5 5.5 0 0 0 11 0M10 15v2.5",
  bell: "M5 13.5V9a5 5 0 0 1 10 0v4.5l1.5 1.5h-13zM8.5 17h3",
  pin: "M7.5 3h5l-1 5l3 3H5.5l3-3zM10 11v6.5",
  artifact: "M3 4h14v12H3zM3 7.5h14M8 10.5l-2 1.5l2 1.5M12 10.5l2 1.5l-2 1.5",
  file: "M5 2.5h6.5L15 6v11.5H5zM11.5 2.5V6H15M7.5 10h5M7.5 13h5",
  stop: "M6 6h8v8H6z",
  search: "M8.5 3.5a5 5 0 1 0 0 10a5 5 0 1 0 0-10M12.2 12.2l4.3 4.3",
  panel: "M3 4h14v12H3zM8 4v12",
  forward: "M7.5 4.5L13 10l-5.5 5.5",
  chip: "M6 6h8v8H6zM8.5 8.5h3v3h-3zM8 3v3M12 3v3M8 14v3M12 14v3M3 8h3M3 12h3M14 8h3M14 12h3",
};

export function Icon({ name, size = 16, label }: { name: IconName; size?: number; label?: string }) {
  const dots = name === "more";
  return (
    <svg
      width={size}
      height={size}
      viewBox="0 0 20 20"
      fill="none"
      stroke="currentColor"
      strokeWidth={dots ? 2.6 : 1.4}
      strokeLinecap="round"
      strokeLinejoin="round"
      role={label ? "img" : undefined}
      aria-label={label}
      aria-hidden={label ? undefined : true}
      focusable="false"
    >
      <path d={PATHS[name]} />
    </svg>
  );
}
