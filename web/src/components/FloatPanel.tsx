// 会話と作業の右上の浮いた枠（2026-12-08 ユーザーの希望「Claude の会話画面みたいに右上に作った物とか会話情報のフローティングエリア」
// 「拡大することもでき、拡大したら会話の領域を左に寄せ、狭めて 2 カラム表示にする」）。
// 畳んでいるときは右上の小さな枠（compact）、広げると右の列（children）を出す。中身は呼ぶ側が決める
import type { ReactNode } from "react";
import { Icon } from "./Icon";

export function FloatHost({ main, panel, wide, show }: { main: ReactNode; panel: ReactNode; wide: boolean; show: boolean }) {
  return (
    <div className={`float-host${show ? (wide ? " wide" : " floating") : ""}`}>
      <div className="float-main">{main}</div>
      {show && panel}
    </div>
  );
}

export function FloatPanel({
  title,
  wide,
  onToggle,
  compact,
  children,
}: {
  title: string;
  wide: boolean;
  onToggle: () => void;
  /** 畳んでいるときの中身（短く） */
  compact: ReactNode;
  /** 広げたときの中身 */
  children: ReactNode;
}) {
  return (
    <aside className={`float-panel${wide ? " wide" : ""}`} aria-label={title}>
      <div className="float-head">
        <span className="strong">{title}</span>
        <button type="button" className="btn icon ghost" onClick={onToggle} aria-label={wide ? "畳む" : "広げる"} title={wide ? "畳む（会話を広く）" : "広げる（右の列に出す）"}>
          <Icon name={wide ? "forward" : "back"} size={16} />
        </button>
      </div>
      <div className="float-body">{wide ? children : compact}</div>
    </aside>
  );
}
