// カレンダー（2026-12-07 ユーザーの希望）：上半分が月のカレンダー、下半分が 3 列（その日の会話・その日の Kurashi の記録・今月の支出）。
// Kurashi の記録は全部ここで見られる（書くときは「Kurashi で書く」でその日の Kurashi の画面を開く）。支出は日を選んでも変えずに今月を出す。
import { Fragment, useMemo, useState } from "react";
import { Modal } from "../components/Modal";
import { KurashiForm, KurashiImport } from "./KurashiForm";
import type { Conversation } from "../lib/chat";
import { go } from "../lib/route";
import type { Spend as SpendData } from "../lib/types";
import { useData } from "../lib/useData";
import { Spend, SpendSummary } from "./Spend";

export interface KurashiDay {
  weight?: number | null;
  meals?: Record<string, string>;
  checks?: Record<string, boolean>;
  nums?: Record<string, number>;
  ex?: { id?: string; name: string; min?: number; reps?: number; sets?: number }[];
  memo?: string;
  todos?: { id?: string; text: string; done: boolean }[];
  cheat?: boolean;
  photos?: Record<string, string>;
  review?: { text: string; at: string } | null;
}
export interface Habit {
  k: string;
  t: string;
  type?: string;
  unit?: string;
  off?: boolean;
}
interface KurashiState {
  days: Record<string, KurashiDay>;
  settings: { habits?: Habit[] } | null;
}

/** Kurashi の既定の習慣（Kurashi の画面の DEFAULT_HABITS と同じ。設定で変えていればそちらを使う） */
export const DEFAULT_HABITS: Habit[] = [
  { k: "steps", t: "歩数", type: "num", unit: "歩" },
  { k: "breakfast", t: "朝食" },
  { k: "lunch", t: "昼食" },
  { k: "walk", t: "食後ウォーキング 15分以上" },
  { k: "gym", t: "自宅筋トレ 約20分" },
  { k: "supper", t: "夕食" },
  { k: "nosugar", t: "今日は甘い飲み物ゼロだった" },
  { k: "dinner", t: "夕食は寝る3時間前までに済んだ" },
];
export const MEALS: [string, string][] = [
  ["breakfast", "朝"],
  ["lunch", "昼"],
  ["supper", "夜"],
  ["snack", "間食"],
];
const WEEK = ["日", "月", "火", "水", "木", "金", "土"];

const pad = (n: number) => String(n).padStart(2, "0");
const ymd = (y: number, m: number, d: number) => `${y}-${pad(m + 1)}-${pad(d)}`;
/** 日本の日付（YYYY-MM-DD） */
export function dayOf(ms: number): string {
  return new Date(ms + 9 * 3600_000).toISOString().slice(0, 10);
}

/** その月のマス（前後の月の日は null） */
export function monthCells(y: number, m: number): (string | null)[] {
  const first = new Date(Date.UTC(y, m, 1)).getUTCDay();
  const days = new Date(Date.UTC(y, m + 1, 0)).getUTCDate();
  const cells: (string | null)[] = Array.from({ length: first }, () => null);
  for (let d = 1; d <= days; d++) cells.push(ymd(y, m, d));
  while (cells.length % 7) cells.push(null);
  return cells;
}

/** 会話の最後の言葉の先頭（アーティファクトの印は外す） */
export function preview(t: string): string {
  return t.replace(/⟦artifact:[^⟧]*⟧?/g, "").replace(/\s+/g, " ").trim();
}

export function hasRecord(d: KurashiDay | undefined): boolean {
  if (!d) return false;
  return (
    d.weight != null ||
    Object.values(d.meals ?? {}).some((t) => t.trim() !== "") ||
    Object.values(d.checks ?? {}).some(Boolean) ||
    Object.values(d.nums ?? {}).some((n) => n > 0) ||
    (d.ex?.length ?? 0) > 0 ||
    (d.memo ?? "").trim() !== "" ||
    (d.todos?.length ?? 0) > 0 ||
    !!d.review
  );
}

export function CalendarScreen() {
  const today = dayOf(Date.now());
  const [sel, setSel] = useState(today);
  // 「Kurashi で書く」はその場の枠で開く（2026-12-07 ユーザーの希望「モーダルに」）。閉じたら記録を読み直す
  const [writing, setWriting] = useState<string | null>(null);
  // 支出の詳しい画面は、カレンダーの上の枠で開く（2026-12-07 支出の画面をやめた）
  const [spendOpen, setSpendOpen] = useState(false);
  const [month, setMonth] = useState(() => ({ y: Number(today.slice(0, 4)), m: Number(today.slice(5, 7)) - 1 }));
  const kurashi = useData<KurashiState>("/api/kurashi/state", 60_000);
  const convs = useData<{ conversations: Conversation[] }>("/api/conversations", 60_000);
  const spend = useData<SpendData>("/api/spend", 60_000);

  const talkDays = useMemo(() => {
    const s = new Set<string>();
    for (const c of convs.data?.conversations ?? []) {
      s.add(dayOf(c.createdMs));
      s.add(dayOf(c.updatedMs));
    }
    return s;
  }, [convs.data]);
  const cells = monthCells(month.y, month.m);
  const shift = (n: number) =>
    setMonth(({ y, m }) => {
      const t = new Date(Date.UTC(y, m + n, 1));
      return { y: t.getUTCFullYear(), m: t.getUTCMonth() };
    });
  const dayConvs = (convs.data?.conversations ?? []).filter((c) => dayOf(c.createdMs) === sel || dayOf(c.updatedMs) === sel);
  const kday = kurashi.data?.days[sel];
  const habits = (kurashi.data?.settings?.habits ?? DEFAULT_HABITS).filter((h) => !h.off);

  return (
    <div className="calendar-page">
      <section className="cal-top" aria-label="カレンダー">
        <header className="cal-head">
          <button type="button" className="btn" onClick={() => shift(-1)} aria-label="前の月">
            ‹
          </button>
          <h1>
            {month.y} 年 {month.m + 1} 月
          </h1>
          <button type="button" className="btn" onClick={() => shift(1)} aria-label="次の月">
            ›
          </button>
          <button
            type="button"
            className="btn"
            onClick={() => {
              setSel(today);
              setMonth({ y: Number(today.slice(0, 4)), m: Number(today.slice(5, 7)) - 1 });
            }}
          >
            今日
          </button>
          <span className="cal-legend sub">
            <i className="dot kurashi" aria-hidden="true" />
            Kurashi の記録
            <i className="dot convo" aria-hidden="true" />
            会話
          </span>
        </header>
        <div className="cal-grid" role="grid">
          {WEEK.map((w) => (
            <span key={w} className="cal-week" role="columnheader">
              {w}
            </span>
          ))}
          {cells.map((d, i) =>
            d ? (
              <button
                key={d}
                type="button"
                role="gridcell"
                aria-selected={d === sel}
                className={`cal-day${d === sel ? " sel" : ""}${d === today ? " today" : ""}`}
                onClick={() => setSel(d)}
              >
                <span className="num">{Number(d.slice(8))}</span>
                <span className="marks" aria-hidden="true">
                  {hasRecord(kurashi.data?.days[d]) && <i className="dot kurashi" />}
                  {talkDays.has(d) && <i className="dot convo" />}
                </span>
                {kurashi.data?.days[d]?.weight != null && <span className="w">{kurashi.data.days[d].weight} kg</span>}
              </button>
            ) : (
              <span key={`e${i}`} className="cal-day empty" />
            ),
          )}
        </div>
      </section>

      <section className="cal-cols">
        <div className="cal-col">
          <h2>
            {Number(sel.slice(5, 7))} 月 {Number(sel.slice(8))} 日の会話
          </h2>
          {dayConvs.length === 0 ? (
            <p className="sub">この日の会話はありません。</p>
          ) : (
            <ul className="cal-list">
              {dayConvs.map((c) => (
                <li key={c.id}>
                  <button type="button" className="link" onClick={() => go({ name: "chat", id: c.id })}>
                    {c.title || "（題名なし）"}
                  </button>
                  {c.last && <span className="sub">{preview(c.last.text)}</span>}
                  {(c.tokens ?? 0) > 0 && <span className="sub cal-usage">{usageLabel(c.tokens ?? 0, c.yen ?? 0)}</span>}
                </li>
              ))}
            </ul>
          )}
        </div>

        <div className="cal-col">
          <h2>Kurashi の記録</h2>
          <KurashiImport onDone={kurashi.reload} />
          <KurashiDayView day={kday} habits={habits} />
          <p className="cal-actions">
            <button type="button" className="btn primary" disabled={sel > today} onClick={() => setWriting(sel)}>
              Kurashi で書く
            </button>
          </p>
          <WeightChart days={kurashi.data?.days ?? {}} end={sel} />
        </div>

        <div className="cal-col">
          <h2>今月の支出</h2>
          {spend.data ? <SpendSummary s={spend.data} compact /> : <p className="sub">読み込んでいます…</p>}
          <p className="cal-actions">
            <button type="button" className="btn" onClick={() => setSpendOpen(true)}>
              支出を詳しく見る
            </button>
          </p>
        </div>
      </section>
      {spendOpen && (
        <Modal title="支出" wide onClose={() => setSpendOpen(false)}>
          <div className="spend-modal">
            <Spend />
          </div>
        </Modal>
      )}
      {writing && (
        <Modal
          title={`Kurashi（${Number(writing.slice(5, 7))} 月 ${Number(writing.slice(8))} 日）`}
          wide
          onClose={() => {
            setWriting(null);
            kurashi.reload();
          }}
        >
          <KurashiForm
            date={writing}
            day={kurashi.data?.days?.[writing]}
            habits={habits}
            onSaved={() => {
              setWriting(null);
              kurashi.reload();
            }}
          />
        </Modal>
      )}
    </div>
  );
}

/** 会話で使った量：「1,234 トークン・1 円未満」 */
export function usageLabel(tokens: number, yen: number): string {
  const y = yen < 1 ? "1 円未満" : `${Math.round(yen).toLocaleString("ja-JP")} 円`;
  return `${tokens.toLocaleString("ja-JP")} トークン・${y}`;
}

/** 体重の推移（選んだ日までの 30 日。1 本の線なので凡例は付けず、題で示す。点に乗せると日付と値） */
export function weightPoints(days: Record<string, KurashiDay>, end: string, span = 30): { day: string; w: number }[] {
  const out: { day: string; w: number }[] = [];
  const endMs = Date.parse(`${end}T00:00:00Z`);
  for (let i = span - 1; i >= 0; i--) {
    const d = new Date(endMs - i * 86400_000).toISOString().slice(0, 10);
    const w = days[d]?.weight;
    if (typeof w === "number") out.push({ day: d, w });
  }
  return out;
}

function WeightChart({ days, end }: { days: Record<string, KurashiDay>; end: string }) {
  const pts = weightPoints(days, end);
  const [hover, setHover] = useState<number | null>(null);
  if (pts.length < 2) return <p className="sub cal-chart-empty">体重の記録が 2 日分たまると、ここに 30 日の推移を出します。</p>;
  const W = 300, H = 110, L = 34, R = 8, T = 8, B = 20;
  const ws = pts.map((p) => p.w);
  const lo = Math.floor(Math.min(...ws) - 0.5), hi = Math.ceil(Math.max(...ws) + 0.5);
  const startMs = Date.parse(`${end}T00:00:00Z`) - 29 * 86400_000;
  const x = (d: string) => L + ((Date.parse(`${d}T00:00:00Z`) - startMs) / (29 * 86400_000)) * (W - L - R);
  const y = (w: number) => T + (1 - (w - lo) / (hi - lo)) * (H - T - B);
  const line = pts.map((p, i) => `${i ? "L" : "M"}${x(p.day).toFixed(1)},${y(p.w).toFixed(1)}`).join("");
  const h = hover === null ? null : pts[hover];
  return (
    <figure className="cal-chart">
      <figcaption>体重（{Number(end.slice(5, 7))} 月 {Number(end.slice(8))} 日までの 30 日）</figcaption>
      <svg viewBox={`0 0 ${W} ${H}`} role="img" aria-label={`体重の推移。${pts[0].w} kg から ${pts[pts.length - 1].w} kg`} onMouseLeave={() => setHover(null)}>
        {[lo, hi].map((t) => (
          <g key={t}>
            <line className="grid" x1={L} x2={W - R} y1={y(t)} y2={y(t)} />
            <text className="axis" x={L - 6} y={y(t) + 4} textAnchor="end">
              {t}
            </text>
          </g>
        ))}
        <text className="axis" x={L} y={H - 4}>
          {Number(pts[0].day.slice(5, 7))}/{Number(pts[0].day.slice(8))}
        </text>
        <text className="axis" x={W - R} y={H - 4} textAnchor="end">
          {Number(end.slice(5, 7))}/{Number(end.slice(8))}
        </text>
        <path className="line" d={line} />
        {h && <line className="cross" x1={x(h.day)} x2={x(h.day)} y1={T} y2={H - B} />}
        {pts.map((p, i) => (
          <g key={p.day} onMouseEnter={() => setHover(i)}>
            <circle className="hit" cx={x(p.day)} cy={y(p.w)} r={9} />
            <circle className={`pt${hover === i ? " on" : ""}`} cx={x(p.day)} cy={y(p.w)} r={hover === i ? 4 : 2.5} />
          </g>
        ))}
      </svg>
      <p className="sub cal-chart-tip" aria-live="polite">
        {h ? `${Number(h.day.slice(5, 7))} 月 ${Number(h.day.slice(8))} 日：${h.w} kg` : `最新 ${pts[pts.length - 1].w} kg`}
      </p>
    </figure>
  );
}

function KurashiDayView({ day, habits }: { day: KurashiDay | undefined; habits: Habit[] }) {
  if (!hasRecord(day) || !day) return <p className="sub">この日の記録はありません。</p>;
  const meals = MEALS.filter(([k]) => (day.meals?.[k] ?? "").trim() !== "");
  const checks = habits.filter((h) => h.type !== "num");
  const nums = habits.filter((h) => h.type === "num" && (day.nums?.[h.k] ?? 0) > 0);
  return (
    <dl className="cal-kurashi">
      {day.weight != null && (
        <>
          <dt>体重</dt>
          <dd>
            <b>{day.weight} kg</b>
            {day.cheat ? "（チートデイ）" : ""}
          </dd>
        </>
      )}
      {meals.length > 0 && (
        <>
          <dt>食事</dt>
          <dd>
            {meals.map(([k, label]) => (
              <span key={k} className="line">
                {label}：{day.meals?.[k]}
                {day.photos?.[k] ? "（写真あり）" : ""}
              </span>
            ))}
          </dd>
        </>
      )}
      {checks.length > 0 && (
        <>
          <dt>習慣</dt>
          <dd>
            {checks.map((h) => (
              <span key={h.k} className={`line${day.checks?.[h.k] ? "" : " sub"}`}>
                {day.checks?.[h.k] ? "済み" : "まだ"}　{h.t}
              </span>
            ))}
          </dd>
        </>
      )}
      {nums.map((h) => (
        <Fragment key={h.k}>
          <dt>{h.t}</dt>
          <dd>
            {day.nums?.[h.k]} {h.unit ?? ""}
          </dd>
        </Fragment>
      ))}
      {(day.ex?.length ?? 0) > 0 && (
        <>
          <dt>運動</dt>
          <dd>
            {day.ex?.map((e, i) => (
              <span key={e.id ?? i} className="line">
                {e.name}
                {e.min ? ` ${e.min} 分` : ""}
                {e.sets ? ` ${e.sets} セット` : ""}
                {e.reps ? ` × ${e.reps} 回` : ""}
              </span>
            ))}
          </dd>
        </>
      )}
      {(day.memo ?? "").trim() !== "" && (
        <>
          <dt>メモ</dt>
          <dd className="pre">{day.memo}</dd>
        </>
      )}
      {(day.todos?.length ?? 0) > 0 && (
        <>
          <dt>TODO</dt>
          <dd>
            {day.todos?.map((t, i) => (
              <span key={t.id ?? i} className={`line${t.done ? " sub" : ""}`}>
                {t.done ? "済み" : "まだ"}　{t.text}
              </span>
            ))}
          </dd>
        </>
      )}
      {day.review && (
        <>
          <dt>AI レビュー</dt>
          <dd className="pre">{day.review.text}</dd>
        </>
      )}
    </dl>
  );
}
