// ホーム。早見盤（既定。今日の 24 時間の円）とシンプル（一覧）。中身と操作はどちらも同じで、並べ方だけが違う。
import { useEffect, useRef, useState } from "react";
import { ApprovalCard } from "../components/ApprovalCard";
import { Icon } from "../components/Icon";
import { TalkButton } from "../components/TalkButton";
import { STATE_LABEL, useVoice } from "../lib/voice";
import { requestNewWork, WorkRows } from "./Work";
import { SpendSummary } from "./Spend";
import { clock, greeting, statusLabel, yen } from "../lib/format";
import { RUNNING, useLive, visibleApprovals, waitingCount, type Live } from "../lib/live";
import { routeHash } from "../lib/route";
import type { Spend } from "../lib/types";
import { constellations, DONE_DAYS, hash01, orbitPeriod, orbitRadii, type DoneTask } from "../lib/sky";
import { useData } from "../lib/useData";
import { RecentNotices } from "./Notices";

function summary(waiting: number, running: number): string {
  const parts = [waiting ? `承認待ちが ${waiting} 件` : "", running ? `動いている作業が ${running} 件` : ""].filter(Boolean);
  return `${greeting()}。${parts.length ? `${parts.join("、")}あります。` : "いま動いている作業はありません。"}`;
}

export function Home() {
  const live = useLive();
  return live.look.home === "sky" ? <SkyHome /> : <SimpleHome />;
}

function Approvals({ live, max }: { live: Live; max: number }) {
  const list = visibleApprovals(live).slice(0, max);
  const byId = new Map(live.tasks.map((t) => [t.id, t]));
  return (
    <>
      {list.map((a) => {
        const t = a.taskId ? byId.get(a.taskId) : undefined;
        return <ApprovalCard key={a.id} approval={a} taskTitle={t?.title} repoName={t?.repoName} vega={live.vega} hidden={false} onHide={live.hide} onDone={live.reload} />;
      })}
      {waitingCount(live) > list.length && (
        <p className="more-waiting">
          <a href="#/approvals">{list.length > 0 ? `ほかに ${waitingCount(live) - list.length} 件の承認待ち` : `承認待ち ${waitingCount(live)} 件（計画・取り込みなど）`}</a>
        </p>
      )}
    </>
  );
}

function HeadActions({ vega }: { vega: boolean }) {
  if (vega) return null;
  return (
    <div className="head-actions">
      <TalkButton className="btn">
        <Icon name="mic" />
        話しかける
      </TalkButton>
      <button type="button" className="btn primary" onClick={() => requestNewWork()} title="新しい作業（Ctrl+N）">
        <Icon name="plus" />
        新しい作業
      </button>
    </div>
  );
}


function SimpleHome() {
  const live = useLive();
  const spend = useData<Spend>("/api/spend", 30000);
  const now = Date.now();
  const work = live.tasks.filter((t) => t.assignee === "altair");
  const active = work.filter((t) => RUNNING.includes(t.status));
  const recent = work.filter((t) => !RUNNING.includes(t.status)).slice(0, 5);
  const waiting = waitingCount(live);
  return (
    <div className="page">
      <header className="page-head">
        <div>
          <h1>ホーム</h1>
          <p className="sub">{summary(waiting, active.length)}</p>
        </div>
        <HeadActions vega={live.vega} />
      </header>
      <div className="home-grid">
        <div>
          <Approvals live={live} max={live.vega ? 1 : 3} />
          <section className="section">
            <div className="section-head">
              <h2>動いている作業</h2>
              <a href={routeHash({ name: "work" })}>すべての作業</a>
            </div>
            {active.length ? <WorkRows tasks={active} now={now} /> : <p className="sub">いま動いている作業はありません。</p>}
          </section>
          {recent.length > 0 && (
            <section className="section">
              <h2>最近の作業</h2>
              <ul className="rows">
                {recent.map((t) => (
                  <li key={t.id} className="news">
                    <span className="sub time">{clock(t.updatedMs)}</span>
                    <a href={routeHash({ name: "work-detail", id: t.id })}>{t.title}</a>
                    <span className={`sub${t.status === "failed" ? " bad" : t.status === "done" ? " good" : ""}`}>{statusLabel(t.status)}</span>
                  </li>
                ))}
              </ul>
            </section>
          )}
        </div>
        <aside className="side">
          <RecentNotices max={3} />
          <section className="section">
            <div className="section-head">
              <h2>今月の支出</h2>
              <a href={routeHash({ name: "spend" })}>{live.vega ? "くわしく" : "支出"}</a>
            </div>
            {spend.data ? <SpendSummary s={spend.data} compact /> : <p className="sub">{spend.error?.message ?? "読み込んでいます"}</p>}
          </section>
        </aside>
      </div>
      <VoiceLine />
    </div>
  );
}

/** 声の様子（聞いています…など）。何もしていなければ出さない */
function VoiceLine() {
  const v = useVoice();
  if (v.state === "idle" && !v.error) return null;
  return (
    <p className={`voice-line${v.error && v.state === "idle" ? " error" : " sub"}`} role="status">
      {v.state === "idle" ? v.error : STATE_LABEL[v.state]}
    </p>
  );
}

// ---------- 早見盤 ----------

const DAY_MS = 86400_000;

/** 日本時間のその日の 0 時からの時間（0〜24） */
function hourOf(ms: number): number {
  return (((ms + 9 * 3600_000) % DAY_MS) + DAY_MS) % DAY_MS / 3600_000;
}

function polar(cx: number, cy: number, r: number, hour: number): [number, number] {
  const a = (hour / 24) * Math.PI * 2;
  return [cx + r * Math.sin(a), cy - r * Math.cos(a)];
}

function arc(cx: number, cy: number, r: number, from: number, to: number): string {
  const [x1, y1] = polar(cx, cy, r, from);
  const [x2, y2] = polar(cx, cy, r, to);
  const large = to - from > 12 ? 1 : 0;
  return `M${x1.toFixed(1)} ${y1.toFixed(1)}A${r} ${r} 0 ${large} 1 ${x2.toFixed(1)} ${y2.toFixed(1)}`;
}

/** 背景の小さな星（意味を持たせない。毎回同じ場所） */
function bgStars(n: number, cx: number, cy: number, r: number): [number, number][] {
  let s = 7;
  const rnd = () => ((s = (s * 16807) % 2147483647) / 2147483647);
  const out: [number, number][] = [];
  while (out.length < n) {
    const x = cx + (rnd() * 2 - 1) * r;
    const y = cy + (rnd() * 2 - 1) * r;
    if (Math.hypot(x - cx, y - cy) < r - 6) out.push([x, y]);
  }
  return out;
}

interface Star {
  key: string;
  hour: number;
  kind: "running" | "wait" | "queued" | "due";
  name: string;
  note: string;
  href: string;
}

/** 名前を n 文字で切る（切ったら「…」） */
function cut(s: string, n: number): string {
  return s.length > n ? `${s.slice(0, n)}…` : s;
}

interface Box {
  x1: number;
  y1: number;
  x2: number;
  y2: number;
}

/** 名前の四角（星から gap だけ離す。文字の幅は、全角 14px・半角 8px として見積もる） */
function labelBox(x: number, y: number, a: string, b: string, left: boolean, gap: number, em = 14): Box {
  const w = (s: string) => [...s].reduce((n, ch) => n + (ch.charCodeAt(0) > 255 ? em : em * 0.58), 0);
  const width = Math.max(w(a), w(b));
  const top = b ? y - 20 : y - 10;
  const bottom = b ? y + 14 : y + 10;
  return left ? { x1: x - gap - width, y1: top, x2: x - gap + 2, y2: bottom } : { x1: x + gap - 2, y1: top, x2: x + gap + width, y2: bottom };
}

const hit = (a: Box, b: Box) => a.x1 < b.x2 && b.x1 < a.x2 && a.y1 < b.y2 && b.y1 < a.y2;

interface Dial {
  c: number;
  disc: number;
  mic: number;
  /** いまの針の上の点（名前が針に乗らないように） */
  hand: [number, number][];
  /** 名前の文字の大きさ（PC 14px・Vega 13px） */
  em: number;
}

/** 名前が円盤の中に収まり、針・話すボタン・ほかの名前に重ならないか */
function fits(d: Dial, b: Box, taken: Box[]): boolean {
  const corners: [number, number][] = [
    [b.x1, b.y1],
    [b.x2, b.y1],
    [b.x1, b.y2],
    [b.x2, b.y2],
  ];
  if (corners.some(([x, y]) => Math.hypot(x - d.c, y - d.c) > d.disc - 4)) return false;
  if (hit(b, { x1: d.c - d.mic, y1: d.c - d.mic, x2: d.c + d.mic, y2: d.c + d.mic })) return false;
  if (d.hand.some(([x, y]) => x > b.x1 && x < b.x2 && y > b.y1 && y < b.y2)) return false;
  return !taken.some((o) => hit(o, b));
}

interface Placed {
  x: number;
  y: number;
  left: boolean;
}

/** 時刻のまわりで、名前が収まる場所を探す（半径を内側へ、左右を入れ替え、少し時刻をずらす） */
function findSpot(d: Dial, hour: number, a: string, b: string, gap: number, taken: Box[], shifts: number[], radii: number[]): (Placed & { box: Box }) | null {
  for (const shift of shifts) {
    for (const f of radii) {
      const [x, y] = polar(d.c, d.c, d.disc * f, (hour + shift + 24) % 24);
      for (const left of x < d.c ? [true, false] : [false, true]) {
        const bx = labelBox(x, y, a, b, left, gap, d.em);
        if (fits(d, bx, taken)) return { x, y, left, box: bx };
      }
    }
  }
  return null;
}

/**
 * 順番待ちと期限の星を置く。同じ時刻（15 分以内）のものは 1 つにまとめる（「期限 2 件」）。
 * 順番待ちは針の少し後ろに置く。置けないものは出さない（横の一覧には全部ある）。
 */
function placeOthers(stars: Star[], nowHour: number, d: Dial, vega: boolean, taken: Box[]) {
  const rest = stars.filter((s) => s.kind === "queued" || s.kind === "due");
  const groups: { s: Star; n: number }[] = [];
  for (const s of rest) {
    const at = s.kind === "queued" && s.hour < 0 ? (nowHour - 1.5 + 24) % 24 : s.hour;
    const g = groups.find((x) => x.s.kind === s.kind && Math.abs(x.s.hour - at) < 0.25);
    if (g) g.n++;
    else groups.push({ s: { ...s, hour: at }, n: 1 });
  }
  const occupied = [...taken];
  const out: (Placed & { s: Star; label: string })[] = [];
  const max = vega ? 6 : 9;
  for (const { s, n } of groups) {
    const label = n > 1 ? `${s.kind === "due" ? "期限" : "順番待ち"} ${n} 件` : cut(s.name, max);
    const star = n > 1 ? { ...s, note: s.kind === "due" ? s.note : "順番待ち", name: label } : s;
    const spot = findSpot(d, s.hour, label, star.note, 12, occupied, [0, -0.6, 0.6, -1.2, 1.2, -2, 2], [0.84, 0.7, 0.56, 0.44]);
    if (!spot) continue;
    occupied.push(spot.box);
    out.push({ s: star, x: spot.x, y: spot.y, left: spot.left, label });
  }
  return out;
}

/** PC の早見盤の大きさ：窓の幅に合わせて広げる（1280 幅で 552px、900px まで）。窓の高さからはみ出さない（2026-12-01 ユーザー希望） */
export function dialSize(w: number, h: number): number {
  return Math.round(Math.max(420, Math.min(900, w * 0.43, h - 220)));
}

function useWindowSize() {
  const [s, setS] = useState({ w: window.innerWidth, h: window.innerHeight });
  useEffect(() => {
    const on = () => setS({ w: window.innerWidth, h: window.innerHeight });
    window.addEventListener("resize", on);
    return () => window.removeEventListener("resize", on);
  }, []);
  return s;
}

function SkyDial({ stars, done, now, size, vega, motion }: { stars: Star[]; done: DoneTask[]; now: number; size: number; vega: boolean; motion: boolean }) {
  const c = size / 2;
  // いちばん外は背景の星図と同じ細い円と、ゆっくり回る目盛りの点。その内側に時刻の環
  const orbit = c - 3;
  const ringOuter = c - (vega ? 12 : 16);
  const ringInner = c - (vega ? 36 : 48);
  const disc = ringInner - 4;
  const h = hourOf(now);
  const day = new Date(now + 9 * 3600_000).getUTCDay();
  const weekday = day !== 0 && day !== 6;
  const every = vega ? 3 : 2;
  const numR = (ringOuter + ringInner) / 2;
  const busyR = ringInner + 7;
  // 動いている作業は、まん中の太陽のまわりの軌道を回る星にする（2026-12-06。時刻の弧はやめた）。名前は 1 つにまとめる
  const live = stars.filter((s) => s.kind === "running" || s.kind === "wait");
  const bg = bgStars(vega ? 40 : 70, c, c, disc);
  const mic = vega ? 36 : 48;
  const hand: [number, number][] = [];
  for (let r = mic; r < ringOuter; r += 6) hand.push(polar(c, c, r, h));
  const d: Dial = { c, disc, mic: mic + 8, hand, em: vega ? 13 : 14 };
  const shown = live.slice(0, 3);
  const orbits = orbitRadii(shown.length, mic, disc);
  const nowLabel = live.length === 1 ? cut(live[0].name, vega ? 8 : 12) : `動いている ${live.length} 件`;
  const labelY = c + (orbits[orbits.length - 1] ?? mic) + 18;
  const nowBox = labelBox(c, labelY, nowLabel, "", false, 0, d.em);
  const nowTaken: Box[] = live.length ? [{ ...nowBox, x1: c - (nowBox.x2 - nowBox.x1) / 2, x2: c + (nowBox.x2 - nowBox.x1) / 2 }] : [];
  // 終わった作業は、リポジトリごとの星座として円盤の外側に残す（2026-12-06）
  const skies = constellations(done, c, disc, vega ? 3 : 4, vega ? 5 : 8);
  const skyTaken: Box[] = skies.flatMap((k) => k.stars.map((s) => ({ x1: s.x - 5, y1: s.y - 5, x2: s.x + 5, y2: s.y + 5 })));
  const placed = placeOthers(stars, h, d, vega, [...nowTaken, ...skyTaken]);

  return (
    <svg className="dial" width={size} height={size} viewBox={`0 0 ${size} ${size}`} role="img" aria-label={`今日の空。いまは ${clock(now)}。動いている作業 ${live.length} 件、ほかの予定 ${placed.length} 件`}>
      {/* 背景の星図と同じ言葉：細い円と、10 分で 1 周する目盛りの点（意味は持たせない） */}
      <circle cx={c} cy={c} r={orbit} className="dial-orbit-line" />
      <g className={motion ? "dial-orbit turning" : "dial-orbit"} style={{ transformOrigin: `${c}px ${c}px` }}>
        {Array.from({ length: 72 }, (_, i) => {
          const [x, y] = polar(c, c, orbit, i / 3);
          return <circle key={i} cx={x} cy={y} r={i % 6 === 0 ? 1.8 : 0.9} className="dial-orbit-dot" />;
        })}
      </g>
      <circle cx={c} cy={c} r={ringOuter} className="dial-ring" />
      <circle cx={c} cy={c} r={ringOuter} className="dial-edge" />
      <circle cx={c} cy={c} r={ringInner} className="dial-edge" />
      <defs>
        <radialGradient id="disc-sky">
          <stop offset="0" style={{ stopColor: "var(--dial-zenith)" }} />
          <stop offset="0.55" style={{ stopColor: "color-mix(in srgb, var(--dial-zenith), var(--dial-horizon) 40%)" }} />
          <stop offset="1" style={{ stopColor: "var(--dial-horizon)" }} />
        </radialGradient>
      </defs>
      <circle cx={c} cy={c} r={disc} className="dial-disc" />
      {[0.33, 0.66].map((f) => (
        <circle key={f} cx={c} cy={c} r={disc * f} className="dial-decl" />
      ))}
      {[0, 6, 12, 18].map((hr) => {
        const [x1, y1] = polar(c, c, mic + 14, hr);
        const [x2, y2] = polar(c, c, disc - 4, hr);
        return <line key={hr} x1={x1} y1={y1} x2={x2} y2={y2} className="dial-decl" />;
      })}
      {bg.map(([x, y], i) => (
        <circle key={i} cx={x} cy={y} r={0.5 + ((i * 37) % 10) * 0.11} opacity={0.3 + ((i * 53) % 10) * 0.07} className="dial-bgstar" />
      ))}
      {weekday &&
        [
          [10, 13],
          [15, 19],
        ].map(([a, b]) => <path key={a} d={arc(c, c, busyR, a, b)} className="dial-busy" strokeWidth={vega ? 5 : 7} fill="none" />)}
      {Array.from({ length: 24 }, (_, i) => {
        if (i % every === 0) {
          const [x, y] = polar(c, c, numR, i);
          return (
            <text key={i} x={x} y={y} className="dial-num" textAnchor="middle" dominantBaseline="central">
              {i}
            </text>
          );
        }
        const [x1, y1] = polar(c, c, ringOuter - 4, i);
        const [x2, y2] = polar(c, c, ringOuter - 10, i);
        return <line key={i} x1={x1} y1={y1} x2={x2} y2={y2} className="dial-tick" />;
      })}
      {/* いまの針 */}
      {(() => {
        const [x1, y1] = polar(c, c, vega ? 36 : 44, h);
        const [x2, y2] = polar(c, c, ringOuter, h);
        // 背景の針と同じ細い線で、先に点
        return (
          <>
            <line x1={x1} y1={y1} x2={x2} y2={y2} className="dial-hand" />
            <circle cx={x2} cy={y2} r={2.6} className="dial-hand-tip" />
          </>
        );
      })()}
      {/* 終わった作業の星座（リポジトリごと。終わった順に星座線で結ぶ） */}
      {skies.map((k) => (
        <g key={k.repo} className="dial-const">
          {k.stars.length > 1 && <polyline points={k.stars.map((s) => `${s.x.toFixed(1)},${s.y.toFixed(1)}`).join(" ")} className="dial-const-line" fill="none" />}
          {k.stars.map((s) => (
            <a key={s.id} href={routeHash({ name: "work-detail", id: s.id })} aria-label={`${s.title}（${k.repo}・終わった作業）`}>
              <title>{`${s.title}（${k.repo}）`}</title>
              <circle cx={s.x} cy={s.y} r={6} className="dial-hit" />
              <circle cx={s.x} cy={s.y} r={2.4} className="dial-const-star" />
            </a>
          ))}
          <text x={k.label.x} y={k.label.y} className="dial-const-name" textAnchor="middle" dominantBaseline="central">
            {cut(k.repo, vega ? 8 : 12)}
          </text>
        </g>
      ))}
      {/* 動いている作業：太陽のまわりの軌道を回る星（承認待ちは止まって差し色の輪） */}
      {shown.map((s, i) => {
        const r = orbits[i];
        const start = hash01(s.key) * 360;
        const spin = motion && s.kind !== "wait";
        return (
          <g key={s.key}>
            <circle cx={c} cy={c} r={r} className="dial-track" />
            <g style={{ transformOrigin: `${c}px ${c}px`, transform: `rotate(${start}deg)` }}>
              <g className={spin ? "dial-spin" : undefined} style={{ transformOrigin: `${c}px ${c}px`, animationDuration: `${orbitPeriod(i)}s` }}>
                <a href={s.href} aria-label={`${s.name}（${s.note}）`}>
                  <title>{`${s.name}（${s.note}）`}</title>
                  <circle cx={c} cy={c - r} r={9} className={s.kind === "wait" ? "dial-wait" : "dial-hit"} />
                  <circle cx={c} cy={c - r} r={4.5} className="dial-star" />
                </a>
              </g>
            </g>
          </g>
        );
      })}
      {live.length > 0 && (
        <text x={c} y={labelY} className="dial-label" textAnchor="middle" dominantBaseline="central">
          {nowLabel}
        </text>
      )}
      {placed.map(({ s, x, y, left, label }) => (
        <a key={s.key} href={s.href} aria-label={`${s.name}（${s.note}）`}>
          {s.kind === "due" ? <rect x={x - 4.5} y={y - 4.5} width={9} height={9} transform={`rotate(45 ${x} ${y})`} className="dial-due" /> : <circle cx={x} cy={y} r={4.5} className="dial-open" />}
          <text x={x + (left ? -12 : 12)} y={y - 7} className="dial-label" textAnchor={left ? "end" : "start"}>
            {label}
          </text>
          <text x={x + (left ? -12 : 12)} y={y + 9} className="dial-sub" textAnchor={left ? "end" : "start"}>
            {s.note}
          </text>
        </a>
      ))}
    </svg>
  );
}

/** 早見盤のまん中の太陽（話すボタンの中身）。丸い核に天文の太陽の記号（輪と点）、まわりに長短 16 本の光の線 */
function Sun() {
  const rays = Array.from({ length: 16 }, (_, i) => {
    const a = (i / 16) * Math.PI * 2;
    const r1 = i % 2 === 0 ? 41 : 37;
    return <line key={i} x1={44 + Math.cos(a) * 32} y1={44 + Math.sin(a) * 32} x2={44 + Math.cos(a) * r1} y2={44 + Math.sin(a) * r1} />;
  });
  return (
    <svg className="sun" viewBox="0 0 88 88" aria-hidden="true">
      <g className="sun-rays">{rays}</g>
      <circle className="sun-core" cx="44" cy="44" r="26" />
      <circle className="sun-mark" cx="44" cy="44" r="15" />
      <circle className="sun-dot" cx="44" cy="44" r="3.5" />
    </svg>
  );
}

/** 早見盤のまん中を、昼の天球の中心として背景に知らせる（大きさが変わったとき・動かしたときも。離れたら画面のまん中に戻す） */
function useSkyCenter() {
  const ref = useRef<HTMLDivElement>(null);
  useEffect(() => {
    const send = () => {
      const r = ref.current?.getBoundingClientRect();
      const detail = r ? { x: r.left + r.width / 2, y: r.top + r.height / 2 } : null;
      window.dispatchEvent(new CustomEvent("altair:sky-center", { detail }));
    };
    send();
    window.addEventListener("resize", send);
    // ホームを上下に動かしたときも（.main の中で動く）
    document.addEventListener("scroll", send, true);
    return () => {
      window.removeEventListener("resize", send);
      document.removeEventListener("scroll", send, true);
      window.dispatchEvent(new CustomEvent("altair:sky-center", { detail: null }));
    };
  }, []);
  return ref;
}

/** 「アルタイル」と呼びかけられたら・聞き始めたら（ボタン・ホットキー・続けて聞く）、まん中から盤の縁まで細い輪が 3 つ広がる（1.4 秒） */
function WakeRipple() {
  const [n, setN] = useState(0);
  const v = useVoice();
  useEffect(() => {
    const onWake = () => setN((x) => x + 1);
    window.addEventListener("altair:wake", onWake);
    return () => window.removeEventListener("altair:wake", onWake);
  }, []);
  useEffect(() => {
    if (v.state === "listening") setN((x) => x + 1);
  }, [v.state]);
  if (n === 0) return null;
  return (
    <svg key={n} className="wake-ripple" viewBox="0 0 100 100" aria-hidden="true">
      {[0, 1, 2].map((i) => (
        <circle key={i} cx="50" cy="50" r="50" style={{ animationDelay: `${i * 180}ms` }} />
      ))}
    </svg>
  );
}

function SkyHome() {
  const live = useLive();
  const spend = useData<Spend>("/api/spend", 30000);
  const now = Date.now();
  const waitIds = new Set(visibleApprovals(live).map((a) => a.taskId));
  const work = live.tasks.filter((t) => t.assignee === "altair" && RUNNING.includes(t.status));
  // タスク（自分の TODO）の画面は 2026-12-02 にやめたので、期限の星は置かない
  const stars: Star[] = [
    ...work.map<Star>((t) => {
      // 予約は始める時刻に置く（24 時間より先と時刻のない順番待ちは -1 ＝針の少し後ろ）
      const at = t.status === "queued" && t.startAtMs && t.startAtMs > now && t.startAtMs - now < 86_400_000 ? t.startAtMs : null;
      const running = t.status !== "queued";
      return {
      key: t.id,
      hour: running ? hourOf(now) : at ? hourOf(at) : -1,
      kind: waitIds.has(t.id) ? "wait" : t.status === "queued" ? "queued" : "running",
      name: t.title,
      note: waitIds.has(t.id) ? "承認待ち" : at ? `予約 ${clock(at)}` : statusLabel(t.status),
      href: routeHash({ name: "work-detail", id: t.id }),
      };
    }),
  ];
  // 終わった作業（ここ 7 日。リポジトリごとの星座にする。2026-12-06）
  const done: DoneTask[] = live.tasks
    .filter((t) => t.assignee === "altair" && t.status === "done" && now - t.updatedMs < DONE_DAYS * 86_400_000)
    .map((t) => ({ id: t.id, title: t.title, repo: t.repoName ?? "—", at: t.updatedMs }));
  const waiting = waitingCount(live);
  const win = useWindowSize();
  const size = live.vega ? 352 : dialSize(win.w, win.h);
  const voice = useVoice();
  const dialRef = useSkyCenter();

  return (
    <div className="page sky">
      <header className="page-head">
        <div>
          <h1>今日の空</h1>
          <p className="sub">
            {summary(waiting, work.length)} いまは {clock(now)} です。
          </p>
        </div>
        <HeadActions vega={live.vega} />
      </header>
      <div className="sky-grid">
        <div className="sky-dial">
          <div className="dial-wrap" ref={dialRef} data-voice={voice.state} style={{ width: size, height: size }}>
            <SkyDial stars={stars} done={done} now={now} size={size} vega={live.vega} motion={live.look.motion} />
            <WakeRipple />
            <TalkButton className="talk">
              <Sun />
            </TalkButton>
          </div>
          <VoiceLine />
          <p className="legend sub">
            <span className="lg-busy" aria-hidden="true" /> DeepSeek の混む時間帯（平日）　<span className="lg-open" aria-hidden="true" /> 順番待ち
          </p>
        </div>
        <aside className="side">
          <Approvals live={live} max={1} />
          <RecentNotices max={3} />
          <section className="section">
            <h2>いまから明日の朝まで</h2>
            {stars.length === 0 ? (
              <p className="sub">動いている作業はありません。</p>
            ) : (
              <ul className="rows">
                {stars.map((s) => (
                  <li key={s.key} className="sky-row">
                    <span className={`sky-mark ${s.kind}`} aria-hidden="true" />
                    <span className="sub">{s.kind === "due" ? s.note : s.kind === "queued" && s.hour >= 0 ? s.note.replace("予約 ", "") : "いま"}</span>
                    <a href={s.href}>
                      <span>{s.name}</span>
                      <span className={`sub${s.kind === "wait" ? " wait" : ""}`}>{s.kind === "due" ? "期限" : s.note}</span>
                    </a>
                  </li>
                ))}
              </ul>
            )}
          </section>
          {spend.data && (
            <p>
              {Number(spend.data.month.slice(5))} 月の支出は <b>{yen(spend.data.apiYen)}</b>（予算 {yen(spend.data.budget.monthlyYen)} の {Math.round((spend.data.usedRatio ?? 0) * 100)}%）
            </p>
          )}
        </aside>
      </div>
    </div>
  );
}
