// 作業の段階（計画・実行・確認・取り込み）を星座線で示す（design-system.md「作業の段階」）。
import { isWaiting, stageOf, statusLabel } from "../lib/format";

const NAMES = ["計画", "実行", "確認", "取り込み"];

export function Stage({ status, why, big = false, showLabel = true }: { status: string; why?: string; big?: boolean; showLabel?: boolean }) {
  const at = stageOf(status, why);
  const gap = big ? 160 : 24;
  const r = big ? 6 : 4;
  const ring = big ? 12 : 7;
  const pad = ring + 2;
  const width = gap * 3 + pad * 2;
  const height = pad * 2;
  const stopped = status === "canceled" || status === "failed" || status === "interrupted";
  const label = statusLabel(status);
  const desc = `段階：${at >= 4 ? "すべて済み" : at < 0 ? "まだ始まっていません" : `${NAMES[at]}（${label}）`}`;
  return (
    <span className={`stage${big ? " big" : ""}`}>
      <svg width={width} height={height} viewBox={`0 0 ${width} ${height}`} role="img" aria-label={desc}>
        {[0, 1, 2].map((i) => (
          <line
            key={i}
            x1={pad + i * gap + r}
            x2={pad + (i + 1) * gap - r}
            y1={pad}
            y2={pad}
            className={i + 1 <= at && at >= 1 && i < at ? "seg done" : "seg"}
            strokeWidth={big ? 2 : 1}
          />
        ))}
        {[0, 1, 2, 3].map((i) => {
          const cx = pad + i * gap;
          const done = i < at || at >= 4;
          const now = i === at && at < 4;
          return (
            <g key={i}>
              <title>{NAMES[i]}</title>
              {now && !stopped && <circle cx={cx} cy={pad} r={ring} className="ring" />}
              <circle cx={cx} cy={pad} r={r} className={done ? "pt done" : now ? (stopped ? "pt done" : "pt now") : "pt todo"} />
            </g>
          );
        })}
      </svg>
      {showLabel && <span className={`stage-label${isWaiting(status) ? " wait" : status === "failed" ? " bad" : status === "done" ? " good" : ""}`}>{label}</span>}
    </span>
  );
}

export function StageNames({ status, why, times }: { status: string; why?: string; times: (string | undefined)[] }) {
  const at = stageOf(status, why);
  return (
    <div className="stage-names">
      {NAMES.map((n, i) => (
        <div key={n} className={i === at ? "on" : undefined}>
          <span>{n}</span>
          <span className="sub">{times[i] ?? (i < at || at >= 4 ? "済み" : "まだ")}</span>
        </div>
      ))}
    </div>
  );
}
