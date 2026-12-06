// 会話の星図（設定の「会話の見た目」が星図のとき、会話の一覧と本文の間に出す夜空の帯）。
// 今たどっている枝の発言を星で縦に並べ、作り直した答え・言い直した質問は横へずらした星で置く。
// 星を押すとその発言へ移り、ほかの枝の星を押すとその枝に切り替える。星と名前は 1 つのボタン（Tab で選べる）。
import { memo, useEffect, useMemo, useRef } from "react";
import type { PathMessage } from "../lib/api";
import { ALT_X, MAIN_X, TOP, layoutStars, type BranchLine, type StarNode } from "../lib/starmap";

interface Props {
  messages: PathMessage[];
  /** 読んでいる発言（本文の送り位置から決める。押した星もここになる） */
  readingId: string | null;
  /** 生成中・要約中は、枝を切り替えさせない */
  busy: boolean;
  onPick: (id: string) => void;
  onSwitch: (id: string) => void;
}

const WIDTH = 176;

/**
 * ほかの枝への線。親の星の名前（星の下の 2 行目）に重ならないよう、少し下から斜めに出して、ほかの枝の星を縦につなぐ。
 * 根を言い直したとき（親の星がなく、帯の上端から出す）は、上端から最初の星へ斜めに下りる
 */
function branchPath(b: BranchLine): string {
  if (b.fromY < TOP) return `M${MAIN_X} ${b.fromY}L${ALT_X} ${b.firstY}V${b.toY}`;
  return `M${MAIN_X} ${b.fromY + 12}L${ALT_X} ${b.fromY + 34}V${b.toY}`;
}

export const StarMap = memo(function StarMap({ messages, readingId, busy, onPick, onSwitch }: Props) {
  const layout = useMemo(() => layoutStars(messages), [messages]);
  const scrollRef = useRef<HTMLDivElement>(null);
  const reading = layout.nodes.find((n) => n.kind === "main" && n.id === readingId) ?? null;

  // 読んでいる星が帯の外へ出たら、帯を送って見せる
  useEffect(() => {
    const box = scrollRef.current;
    if (!box || !reading) return;
    const field = box.querySelector<HTMLElement>(".star-field");
    const top = (field?.offsetTop ?? 0) + reading.y;
    if (top < box.scrollTop + 24 || top > box.scrollTop + box.clientHeight - 48) {
      box.scrollTop = Math.max(0, top - box.clientHeight / 2);
    }
  }, [reading]);

  const label = (n: StarNode) => {
    const on = n.kind === "main" && n.id === readingId;
    return (
      <button
        key={`${n.kind}-${n.id}`}
        type="button"
        className={`star-label ${n.kind}${on ? " reading" : ""}`}
        style={{ top: n.y - 19, left: n.kind === "main" ? MAIN_X + 10 : ALT_X + 8 }}
        aria-current={on ? "true" : undefined}
        disabled={n.kind === "alt" && busy}
        title={n.kind === "alt" ? "この枝に切り替える" : "この発言へ移る"}
        onClick={() => (n.kind === "alt" ? onSwitch(n.id) : onPick(n.id))}
      >
        <span className="star-kind">
          {n.label}
          {on && "（読んでいる）"}
        </span>
        <span className="star-title">{n.title}</span>
      </button>
    );
  };

  return (
    <nav className="starmap" aria-label="会話の星図">
      <div ref={scrollRef} className="starmap-scroll">
        <div className="starmap-head">
          <h2 className="starmap-title">会話の星図</h2>
          <p className="starmap-sub">{layout.count === 0 ? "発言はまだありません" : `発言 ${layout.count} つ、枝 ${layout.altCount} つ`}</p>
        </div>
        {layout.count > 0 && (
          <>
            <div className="star-field" style={{ height: layout.height }}>
              <svg className="star-lines" width={WIDTH} height={layout.height} viewBox={`0 0 ${WIDTH} ${layout.height}`} aria-hidden="true">
                {layout.trunk && <path className="trunk" d={`M${MAIN_X} ${layout.trunk.top}V${layout.trunk.bottom}`} />}
                {layout.branches.map((b) => (
                  <path key={`${b.fromY}-${b.toY}`} className="branch-line" d={branchPath(b)} />
                ))}
                {layout.nodes.map((n) => {
                  const on = n.kind === "main" && n.id === readingId;
                  const cls = n.kind === "alt" ? "star alt" : `star ${n.role}${on ? " reading" : ""}`;
                  return (
                    <g key={`${n.kind}-${n.id}`} className={cls}>
                      {on && <circle className="star-ring" cx={n.x} cy={n.y} r={9} />}
                      <circle className="star-dot" cx={n.x} cy={n.y} r={5} />
                    </g>
                  );
                })}
              </svg>
              {layout.nodes.map(label)}
            </div>
            <ul className="starmap-legend" aria-label="星の見方">
              <li>
                <svg width="10" height="10" aria-hidden="true">
                  <circle className="legend-answer" cx="5" cy="5" r="4" />
                </svg>
                答え
              </li>
              <li>
                <svg width="10" height="10" aria-hidden="true">
                  <circle className="legend-question" cx="5" cy="5" r="3.5" />
                </svg>
                質問
              </li>
              <li>
                <svg width="10" height="10" aria-hidden="true">
                  <circle className="legend-alt" cx="5" cy="5" r="3.5" />
                </svg>
                ほかの枝
              </li>
            </ul>
            <p className="starmap-hint">星を押すと、その発言へ移ります。ほかの枝の星を押すと、その枝に切り替えます</p>
          </>
        )}
      </div>
    </nav>
  );
});
