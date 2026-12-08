// 技術の流れの図をシーケンス図で描く（2026-12-08 持ち主「シーケンスっぽくするなら完全にシーケンス図にして。アプリやサービスのアイコンを使用して」）。
// 上に登場するもの（あなた・Altair の部品・外のサービス）を並べ、下へ伸びる線（ライフライン）の間を、番号つきの横の矢印でつなぐ。
// 外のサービスは差し色。記号は Simple Icons のロゴ（lib/brandIcons.ts）か、役目の記号。色は画面の文字の色だけ
import { BRAND_PATHS } from "../lib/brandIcons";

export interface FlowStep {
  t: string;
  s?: string;
  out?: boolean;
}

const YOU = /^(ひとこと|頼み|画面|あなた|マイク|スピーカー|作業を頼む|会話|PC の通知|報告書|お知らせ|声らしい音)/;

/** 登場するもの（あなたの手順はまとめて「あなた」） */
export function actorOf(s: FlowStep): string {
  if (!s.out && YOU.test(s.t)) return "あなた";
  return s.t;
}

/** 役目の記号（20×20） */
const ROLE: Record<string, string> = {
  person: "M10 4a3 3 0 1 0 0 6 3 3 0 0 0 0-6zM4 17c.8-3 3.2-4.5 6-4.5s5.2 1.5 6 4.5",
  search: "M8.5 3.5a5 5 0 1 0 0 10 5 5 0 0 0 0-10zM12.2 12.2l4.3 4.3",
  mic: "M10 3a2.5 2.5 0 0 0-2.5 2.5v4a2.5 2.5 0 0 0 5 0v-4A2.5 2.5 0 0 0 10 3zM5.5 9.5a4.5 4.5 0 0 0 9 0M10 14v3",
  speaker: "M4 8h3l4-3v10l-4-3H4zM14 7.5a3.5 3.5 0 0 1 0 5",
  bell: "M6 13V9a4 4 0 0 1 8 0v4l1.5 2h-11zM8.5 17h3",
  gear: "M10 7.5a2.5 2.5 0 1 0 0 5 2.5 2.5 0 0 0 0-5zM10 2.5v2M10 15.5v2M2.5 10h2M15.5 10h2M4.7 4.7l1.4 1.4M13.9 13.9l1.4 1.4M4.7 15.3l1.4-1.4M13.9 6.1l1.4-1.4",
  model: "M10 2.5l1.8 4.7 4.7 1.8-4.7 1.8L10 15.5l-1.8-4.7L3.5 9l4.7-1.8z",
};

/** 記号：ロゴがあればロゴ（brand）、なければ役目の記号（role） */
export function iconOf(actor: string, out: boolean): { brand?: string; role?: string } {
  if (actor === "あなた") return { role: "person" };
  if (/DeepSeek/.test(actor)) return { brand: "deepseek" };
  if (/Kimi/.test(actor)) return { brand: "kimi" };
  if (/Claude/.test(actor)) return { brand: "claude" };
  if (/OpenCode/.test(actor)) return { brand: "opencode" };
  if (/取り込み|GitHub/.test(actor)) return { brand: "github" };
  if (/worktree/.test(actor)) return { brand: "git" };
  if (/DB|残す/.test(actor)) return { brand: "sqlite" };
  if (/Tavily|調べる/.test(actor)) return { role: "search" };
  if (/文字にする|聞き取る/.test(actor)) return { role: "mic" };
  if (/声にする/.test(actor)) return { role: "speaker" };
  if (/通知|お知らせ|見張る/.test(actor)) return { role: "bell" };
  return { role: out ? "model" : "gear" };
}

function Mark({ actor, out }: { actor: string; out: boolean }) {
  const ic = iconOf(actor, out);
  if (ic.brand && BRAND_PATHS[ic.brand]) {
    return (
      <svg className="seq-icon brand" width="18" height="18" viewBox="0 0 24 24" aria-hidden="true">
        <path d={BRAND_PATHS[ic.brand]} />
      </svg>
    );
  }
  return (
    <svg className="seq-icon" width="18" height="18" viewBox="0 0 20 20" aria-hidden="true">
      <path d={ROLE[ic.role ?? "gear"]} />
    </svg>
  );
}

const ROW = 56;
const HEAD = 64;

export function SeqFlow({ name, steps }: { name: string; steps: FlowStep[] }) {
  const actors: { name: string; out: boolean }[] = [];
  for (const s of steps) {
    const a = actorOf(s);
    if (!actors.some((x) => x.name === a)) actors.push({ name: a, out: !!s.out });
  }
  const col = (a: string) => actors.findIndex((x) => x.name === a);
  const w = 100 / actors.length;
  const x = (i: number) => `${i * w + w / 2}%`;
  // 矢印：手順 i から i+1 へ。字は行き先の手順
  const msgs = steps.slice(1).map((s, i) => ({ from: col(actorOf(steps[i])), to: col(actorOf(s)), step: s }));
  const h = HEAD + msgs.length * ROW + 16;
  return (
    <figure className="seq">
      <figcaption>{name}</figcaption>
      <div className="seq-body" style={{ height: h }}>
        <svg className="seq-lines" width="100%" height={h} aria-hidden="true">
          <defs>
            <marker id="seq-head" viewBox="0 0 10 10" refX="9" refY="5" markerWidth="7" markerHeight="7" orient="auto-start-reverse">
              <path d="M0 0L10 5L0 10z" className="seq-head" />
            </marker>
          </defs>
          {actors.map((a, i) => (
            <line key={a.name} x1={x(i)} y1={HEAD} x2={x(i)} y2={h} className="seq-life" />
          ))}
          {msgs.map((m, i) => {
            const y = HEAD + i * ROW + ROW - 12;
            if (m.from === m.to) {
              // 同じものの中での手順：短い折り返し
              return <path key={i} d={`M0 0`} className="seq-msg" style={{ display: "none" }} />;
            }
            return <line key={i} x1={x(m.from)} y1={y} x2={x(m.to)} y2={y} className={m.step.out ? "seq-msg out" : "seq-msg"} markerEnd="url(#seq-head)" />;
          })}
        </svg>
        <ol className="seq-actors">
          {actors.map((a, i) => (
            <li key={a.name} className={a.out ? "seq-actor out" : "seq-actor"} style={{ left: `calc(${i * w}% + 4px)`, width: `calc(${w}% - 8px)` }}>
              <Mark actor={a.name} out={a.out} />
              <span>{a.name}</span>
            </li>
          ))}
        </ol>
        <ol className="seq-labels">
          {msgs.map((m, i) => {
            const lo = Math.min(m.from, m.to);
            return (
              <li
                key={i}
                className="seq-label"
                style={{ top: HEAD + i * ROW + 4, left: `calc(${lo * w + w / 2}% + 6px)`, right: 0 }}
                title={m.step.s ? `${m.step.t}：${m.step.s}` : m.step.t}
              >
                <span className="seq-no">{i + 1}</span>
                {/* 矢印の字は「何をするか」。行き先の名前は上の箱で分かる */}
                <span>{m.step.s ?? m.step.t}</span>
              </li>
            );
          })}
        </ol>
      </div>
    </figure>
  );
}
