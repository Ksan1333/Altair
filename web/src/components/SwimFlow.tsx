// 技術の流れの図（2026-12-08 持ち主「技術の説明が全然わかりにくいので図示して。必要ならサービスのアイコンも」）。
// 「あなた」「この PC（Altair）」「外のサービス」の 3 つの列に、番号つきの箱を上から順に置き、矢印でつなぐ。
// どこで何が起きて、どこで PC の外へ出るかが列で分かる。記号は会社のロゴではなく、役目の記号（モデル・検索・git など）
export interface FlowStep {
  t: string;
  s?: string;
  out?: boolean;
}

type Lane = 0 | 1 | 2;

const YOU = /^(ひとこと|頼み|画面|あなた|マイク|スピーカー|作業を頼む|会話|PC の通知|報告書|お知らせ|声らしい音)/;

export function laneOf(s: FlowStep): Lane {
  if (s.out) return 2;
  return YOU.test(s.t) ? 0 : 1;
}

/** 役目の記号（16px の線の絵） */
const PATHS: Record<string, string> = {
  model: "M10 2.5l1.8 4.7 4.7 1.8-4.7 1.8L10 15.5l-1.8-4.7L3.5 9l4.7-1.8z",
  search: "M8.5 3.5a5 5 0 1 0 0 10 5 5 0 0 0 0-10zM12.2 12.2l4.3 4.3",
  git: "M6 4v12M6 8a4 4 0 0 0 4 4h2M14 12a2 2 0 1 0 0 .01M6 4a1.5 1.5 0 1 0 0 .01M6 16a1.5 1.5 0 1 0 0 .01",
  code: "M7 6l-4 4 4 4M13 6l4 4-4 4",
  db: "M4 5c0-1.1 2.7-2 6-2s6 .9 6 2-2.7 2-6 2-6-.9-6-2zM4 5v10c0 1.1 2.7 2 6 2s6-.9 6-2V5M4 10c0 1.1 2.7 2 6 2s6-.9 6-2",
  mic: "M10 3a2.5 2.5 0 0 0-2.5 2.5v4a2.5 2.5 0 0 0 5 0v-4A2.5 2.5 0 0 0 10 3zM5.5 9.5a4.5 4.5 0 0 0 9 0M10 14v3",
  speaker: "M4 8h3l4-3v10l-4-3H4zM14 7.5a3.5 3.5 0 0 1 0 5",
  person: "M10 4a3 3 0 1 0 0 6 3 3 0 0 0 0-6zM4 17c.8-3 3.2-4.5 6-4.5s5.2 1.5 6 4.5",
  bell: "M6 13V9a4 4 0 0 1 8 0v4l1.5 2h-11zM8.5 17h3",
  gear: "M10 7.5a2.5 2.5 0 1 0 0 5 2.5 2.5 0 0 0 0-5zM10 2.5v2M10 15.5v2M2.5 10h2M15.5 10h2M4.7 4.7l1.4 1.4M13.9 13.9l1.4 1.4M4.7 15.3l1.4-1.4M13.9 6.1l1.4-1.4",
};

export function iconOf(s: FlowStep): keyof typeof PATHS {
  const t = s.t;
  if (/Tavily|調べる/.test(t)) return "search";
  if (/取り込み|GitHub/.test(t)) return "git";
  if (/OpenCode|worktree|確認のコマンド/.test(t)) return "code";
  if (s.out) return "model";
  if (/DB|残す/.test(t)) return "db";
  if (/マイク|聞き取る|文字にする/.test(t)) return "mic";
  if (/スピーカー|声にする|声らしい/.test(t)) return "speaker";
  if (/通知|お知らせ/.test(t)) return "bell";
  if (laneOf(s) === 0) return "person";
  return "gear";
}

const ROW = 92;
const BOX = 72;
const LANES = ["あなた", "この PC（Altair）", "外のサービス"];

export function SwimFlow({ name, steps }: { name: string; steps: FlowStep[] }) {
  const lanes = steps.map(laneOf);
  const center = (l: Lane) => `${l * 33.333 + 16.667}%`;
  const h = steps.length * ROW;
  return (
    <figure className="swim">
      <figcaption>{name}</figcaption>
      <div className="swim-lanes" aria-hidden="true">
        {LANES.map((l, i) => (
          <span key={l} className={i === 2 ? "swim-lane out" : "swim-lane"}>
            {l}
          </span>
        ))}
      </div>
      <div className="swim-body" style={{ height: h }}>
        <svg className="swim-arrows" width="100%" height={h} aria-hidden="true">
          <defs>
            <marker id="swim-head" viewBox="0 0 10 10" refX="9" refY="5" markerWidth="7" markerHeight="7" orient="auto-start-reverse">
              <path d="M0 0L10 5L0 10z" className="swim-head" />
            </marker>
          </defs>
          {steps.slice(1).map((_, i) => (
            <line key={i} x1={center(lanes[i])} y1={i * ROW + BOX} x2={center(lanes[i + 1])} y2={(i + 1) * ROW} className="swim-line" markerEnd="url(#swim-head)" />
          ))}
        </svg>
        <ol className="swim-steps">
          {steps.map((s, i) => (
            <li
              key={`${i}-${s.t}`}
              className={`swim-box lane-${lanes[i]}`}
              style={{ top: i * ROW, left: `calc(${lanes[i] * 33.333}% + 8px)`, height: BOX }}
              title={s.s ? `${s.t}：${s.s}` : s.t}
            >
              <span className="swim-no">{i + 1}</span>
              <svg className="swim-icon" width="18" height="18" viewBox="0 0 20 20" aria-hidden="true">
                <path d={PATHS[iconOf(s)]} />
              </svg>
              <span className="swim-text">
                <span className="strong">{s.t}</span>
                {s.s && <span className="swim-sub">{s.s}</span>}
              </span>
            </li>
          ))}
        </ol>
      </div>
    </figure>
  );
}
