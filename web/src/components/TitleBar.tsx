// PC の窓のいちばん上の帯（Windows のタイトルバーの代わり。Kiln・MediaShelf と同じ考え）。
// 左にアイコンと名前・戻る／進む（サイドバーの開け閉めはサイドバーの左上）（2026-12-07 に Claude の Windows 版の形にした）、真ん中に承認待ちと動いている作業の数、右に最小化・最大化・閉じる。
// 空いている所をつかむと窓を動かせ、ダブルクリックで最大化・元に戻す（どれも内蔵サーバーの /api/window から窓の側へ）。
import { useEffect, useState, type MouseEvent } from "react";
import { api } from "../lib/api";
import { Icon } from "./Icon";
import type { AppIcon } from "../lib/api";

type WindowAction = "state" | "minimize" | "toggle-maximize" | "close" | "drag";

async function windowAction(action: WindowAction): Promise<boolean | null> {
  try {
    const r = await api<{ maximized: boolean }>("/api/window", { method: "POST", body: { action } });
    return r.maximized;
  } catch {
    return null;
  }
}

export function TitleBar({
  icon,
  approvals,
  running,
  onOpenWork,
}: {
  icon: AppIcon;
  approvals: number;
  running: number;
  onOpenWork: () => void;
}) {
  const [maximized, setMaximized] = useState(false);

  useEffect(() => {
    const check = () => void windowAction("state").then((m) => m !== null && setMaximized(m));
    check();
    window.addEventListener("resize", check);
    return () => window.removeEventListener("resize", check);
  }, []);

  const grab = (e: MouseEvent<HTMLElement>) => {
    if (e.button !== 0) return;
    if (e.target instanceof Element && e.target.closest("button, a, input, select")) return;
    e.preventDefault();
    if (e.detail === 2) void windowAction("toggle-maximize").then((m) => m !== null && setMaximized(m));
    else void windowAction("drag");
  };

  const toggle = () => void windowAction("toggle-maximize").then((m) => m !== null && setMaximized(m));

  return (
    <header className="titlebar" onMouseDown={grab}>
      <div className="tb-brand">
        <img className="tb-logo" src={`/icons/altair-${icon.toLowerCase()}.svg`} width={16} height={16} alt="" />
        <span className="tb-name">Altair</span>
        <span className="tb-tools">
          <button type="button" className="tb-tool" onClick={() => history.back()} aria-label="戻る" title="戻る（Alt+←）">
            <Icon name="back" size={14} />
          </button>
          <button type="button" className="tb-tool" onClick={() => history.forward()} aria-label="進む" title="進む（Alt+→）">
            <Icon name="forward" size={14} />
          </button>
        </span>
      </div>

      <div className="tb-middle" role="status" aria-label="動いているもの">
        {approvals > 0 && (
          <button type="button" className="tb-chip wait" onClick={onOpenWork} title="承認待ちの作業を見る">
            <span className="dot" aria-hidden="true" />
            承認待ち {approvals} 件
          </button>
        )}
        {running > 0 && (
          <button type="button" className="tb-chip" onClick={onOpenWork} title="動いている作業を見る">
            <span className="dot good" aria-hidden="true" />
            動いている作業 {running} 件
          </button>
        )}
      </div>

      <div className="tb-controls">
        <button type="button" className="tb-ctl" aria-label="最小化" title="最小化" onClick={() => void windowAction("minimize")}>
          <svg width="10" height="10" viewBox="0 0 10 10" aria-hidden="true">
            <path d="M0 5.5h10" stroke="currentColor" strokeWidth="1" />
          </svg>
        </button>
        <button type="button" className="tb-ctl" aria-label={maximized ? "元に戻す" : "最大化"} title={maximized ? "元に戻す" : "最大化"} onClick={toggle}>
          {maximized ? (
            <svg width="10" height="10" viewBox="0 0 10 10" aria-hidden="true" fill="none" stroke="currentColor" strokeWidth="1">
              <path d="M2.5 2.5V.5h7v7h-2" />
              <rect x=".5" y="2.5" width="7" height="7" />
            </svg>
          ) : (
            <svg width="10" height="10" viewBox="0 0 10 10" aria-hidden="true" fill="none" stroke="currentColor" strokeWidth="1">
              <rect x=".5" y=".5" width="9" height="9" />
            </svg>
          )}
        </button>
        <button type="button" className="tb-ctl close" aria-label="閉じる（トレイに残ります）" title="閉じる（トレイに残ります）" onClick={() => void windowAction("close")}>
          <svg width="10" height="10" viewBox="0 0 10 10" aria-hidden="true">
            <path d="M.5.5l9 9M9.5.5l-9 9" stroke="currentColor" strokeWidth="1.1" />
          </svg>
        </button>
      </div>
    </header>
  );
}
