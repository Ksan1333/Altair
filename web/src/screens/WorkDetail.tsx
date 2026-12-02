// 作業の詳しい画面（design-system.md「作業の詳しい画面」）。段階・承認待ち・ログの要約・変えたファイルと差分・お金と時間。
import { useEffect, useState } from "react";
import { ApprovalCard } from "../components/ApprovalCard";
import { Icon } from "../components/Icon";
import { Markdown } from "../components/Markdown";
import { Menu, useMenu } from "../components/Menu";
import { MergeCard, PlanCard, QueuedCard, StuckCard } from "../components/PlanCard";
import { Stage, StageNames } from "../components/Stage";
import { TaskTalk } from "../components/TaskTalk";
import { useToast } from "../components/Toast";
import { api } from "../lib/api";
import { clock, duration, isWaiting, percent, statusLabel, yen } from "../lib/format";
import { RUNNING, STOPPABLE, useLive } from "../lib/live";
import { routeHash } from "../lib/route";
import type { ChangedFile, TaskDetail, TaskEvent } from "../lib/types";
import { useData } from "../lib/useData";
import { taskMenu } from "./Work";

type Tab = "talk" | "log" | "files";

export function WorkDetail({ id, embedded = false }: { id: string; embedded?: boolean }) {
  const live = useLive();
  const toast = useToast();
  const d = useData<TaskDetail>(`/api/tasks/${encodeURIComponent(id)}`, 4000);
  const [tab, setTab] = useState<Tab>("talk");
  const { menu, setMenu } = useMenu();
  const t = d.data;
  const homeName = live.look.home === "sky" ? "今日の空" : "ホーム";

  if (d.error && !t) {
    return (
      <div className={embedded ? "detail" : "page"}>
        <p className="error" role="alert">
          {d.error.message}
        </p>
        <a href={routeHash({ name: "work" })}>作業の一覧へ</a>
      </div>
    );
  }
  if (!t) return <div className={`${embedded ? "detail" : "page"} sub`}>読み込んでいます</div>;

  const reload = () => {
    d.reload();
    live.reload();
  };
  const running = RUNNING.includes(t.status);
  const now = Date.now();
  const end = running ? now : t.updatedMs;
  const act = (path: string, ok: string) =>
    api(`/api/tasks/${t.id}/${path}`, { method: "POST", body: {} })
      .then(() => toast({ text: ok }))
      .catch((e: unknown) => toast({ text: e instanceof Error ? e.message : String(e) }))
      .finally(reload);
  const started = t.events.find((e) => e.kind === "started")?.atMs ?? t.createdMs;
  const times = stageTimes(t, started);

  return (
    <div className={embedded ? "detail" : "page detail"}>
      <header className="page-head">
        <div>
          {!embedded && !live.vega && (
            <nav className="crumbs sub" aria-label="場所">
              <a href={routeHash({ name: "home" })}>{homeName}</a> › <a href={routeHash({ name: "work" })}>作業</a>
            </nav>
          )}
          {!embedded && live.vega && (
            <a className="back" href={routeHash({ name: "work" })}>
              <Icon name="back" size={20} />
              作業
            </a>
          )}
          <h1>{t.title}</h1>
          <p className="sub">
            {t.repoName ?? ""}
            {t.branch && (
              <>
                {" "}
                <code>{t.branch}</code>
              </>
            )}
          </p>
        </div>
        <div className="head-actions">
          {STOPPABLE.includes(t.status) && (
            <button type="button" className="btn" onClick={() => void act("stop", "止めました（再開で続けられます）")}>
              止める
            </button>
          )}
          {t.status === "interrupted" && (
            <button type="button" className="btn primary" onClick={() => void act("resume", "再開しました")}>
              再開
            </button>
          )}
          <button
            type="button"
            className="btn icon"
            aria-label="その他"
            title="その他"
            onClick={(e) => {
              const r = e.currentTarget.getBoundingClientRect();
              setMenu({ x: r.left - 200, y: r.bottom + 4, title: t.title, items: taskMenu(t, reload, toast).filter((m) => m.label !== "開く") });
            }}
          >
            <Icon name="more" />
          </button>
        </div>
      </header>

      <section className="section stage-box" aria-label="段階">
        <Stage status={t.status} why={t.stuckWhy} big showLabel={false} />
        <StageNames status={t.status} why={t.stuckWhy} times={times} />
        <p className={`stage-now${isWaiting(t.status) ? " wait" : t.status === "failed" ? " bad" : ""}`}>
          {statusLabel(t.status)}
          {t.result && t.status !== "stuck" && t.status !== "review" && t.status !== "queued" && <span className="sub">　{t.result}</span>}
        </p>
      </section>

      {t.status === "plan" && <PlanCard task={t} onDone={reload} />}
      {t.status === "stuck" && <StuckCard task={t} onDone={reload} />}
      {t.status === "queued" && <QueuedCard task={t} onDone={reload} />}
      {t.status === "review" && <MergeCard task={t} onDone={reload} onFiles={() => setTab("files")} />}
      {t.status !== "canceled" &&
        t.approvals.map((a) => <ApprovalCard key={a.id} approval={a} vega={live.vega} hidden={live.hidden.has(a.id)} onHide={live.hide} onDone={reload} openLink={false} />)}

      <div className="detail-grid">
        <div>
          <div className="tabs-inline" role="tablist">
            <button type="button" role="tab" aria-selected={tab === "talk"} className={tab === "talk" ? "on" : ""} onClick={() => setTab("talk")}>
              やりとり
            </button>
            <button type="button" role="tab" aria-selected={tab === "log"} className={tab === "log" ? "on" : ""} onClick={() => setTab("log")}>
              出来事
            </button>
            <button type="button" role="tab" aria-selected={tab === "files"} className={tab === "files" ? "on" : ""} onClick={() => setTab("files")}>
              変えたファイル{t.files ? `（${t.files.length}）` : ""}
            </button>
          </div>
          {tab === "talk" ? (
            <TaskTalk task={t} live={running || t.status === "failed"} onSaid={reload} />
          ) : tab === "log" ? (
            <Log events={t.events} goal={t.goal} plan={t.status === "plan" ? "" : t.plan} />
          ) : (
            <Files task={t} />
          )}
        </div>
        <aside className="side">
          <section className="section">
            <h2>お金と時間</h2>
            <Meter label="金額" value={`${yen(t.yen)}${t.limitYen != null ? ` / ${yen(t.limitYen)}` : ""}`} ratio={t.limitYen ? t.yen / t.limitYen : null} />
            <Meter label="時間" value={`${duration(started, end)} / ${t.limitMin} 分`} ratio={running ? (end - started) / (t.limitMin * 60000) : null} />
          </section>
          <section className="section">
            <h2>この作業</h2>
            <dl className="facts">
              <dt>リポジトリ</dt>
              <dd>{t.repoName ?? "—"}</dd>
              <dt>ブランチ</dt>
              <dd>{t.branch ? <code>{t.branch}</code> : "—"}</dd>
              <dt>モデル</dt>
              <dd>{t.model || "—"}</dd>
              <dt>呼び出し</dt>
              <dd>{t.usage.calls} 回</dd>
              <dt>入力</dt>
              <dd>
                {(t.usage.hit + t.usage.miss).toLocaleString("ja-JP")} トークン
                {t.hitRate != null && <span className="sub">（キャッシュ {percent(t.hitRate)}）</span>}
              </dd>
              <dt>出力</dt>
              <dd>{t.usage.output.toLocaleString("ja-JP")} トークン</dd>
              {!live.vega && (
                <>
                  <dt>worktree</dt>
                  <dd className="path">{t.worktree ?? "（消しました）"}</dd>
                </>
              )}
            </dl>
          </section>
        </aside>
      </div>
      <Menu menu={menu} onClose={() => setMenu(null)} sheet={live.vega} />
    </div>
  );
}

/** 段階ごとの始めの時刻（計画を書かせた作業は、計画を承認してから実行。まだの段階は空けておく） */
export function stageTimes(t: TaskDetail, started: number): (string | undefined)[] {
  const at = (kind: string) => t.events.find((e) => e.kind === kind)?.atMs;
  // 予約したものは、予約の時刻が来て始めたときから数える
  if (t.status === "queued") return ["—", undefined, undefined, undefined];
  started = at("scheduled.start") ?? started;
  const planned =t.plan !== "" || t.status === "planning" || t.status === "plan" || at("plan.ready") != null;
  const approved = at("plan.approved");
  const run = planned ? approved : started;
  const check = at("check");
  const merge = at("merge.start");
  return [
    planned ? `${clock(started)}〜` : "—",
    run != null ? `${clock(run)}〜` : undefined,
    check != null ? `${clock(check)}〜` : undefined,
    merge != null ? `${clock(merge)}〜` : undefined,
  ];
}

function Meter({ label, value, ratio }: { label: string; value: string; ratio: number | null }) {
  return (
    <div className="meter">
      <div className="meter-head">
        <span>{label}</span>
        <span className="strong">{value}</span>
      </div>
      {ratio != null && (
        <div className="bar" role="img" aria-label={`上限の ${percent(ratio)}`}>
          <i style={{ width: `${Math.min(100, ratio * 100)}%` }} />
          <b className="mark80" aria-hidden="true" />
        </div>
      )}
    </div>
  );
}

const EVENT_TEXT: Record<string, string> = {
  started: "頼みました",
  failed: "始められませんでした",
  "approval.asked": "承認を求めました",
  "session.idle": "モデルが終わりました",
  "session.error": "エラーで止まりました",
  stopped: "止めました",
  discarded: "捨てました（worktree を消しました）",
  "claude.opened": "Claude に回しました（PC に Remote Control を開きました）",
  "memories.used": "覚えていることを添えて頼みました",
  "plan.ready": "計画ができました",
  "check.env": "作業の場所のせいで確認が落ちたので、直させずに止めました",
  deps: "依存を入れました",
  "deps.failed": "依存を入れられませんでした",
  interrupted: "中断しました",
  resumed: "再開しました",
  stuck: "止めて聞きました",
  "plan.approved": "計画を承認しました",
  "plan.revise": "計画を直してもらいました",
  fix: "確認の出力を渡して、直してもらいました",
  scheduled: "予約しました",
  "scheduled.start": "予約の時刻になったので始めました",
  "merge.start": "取り込みを始めました",
  "merge.review": "取り込みの承認を待っています",
  "merge.approved": "取り込みを選びました",
  "merge.blocked": "取り込めませんでした",
  "merge.nothing": "取り込むものはありませんでした",
  merged: "push しました",
  retry: "やり直しました（新しいセッションで、ここまでの様子を引き継いで）",
  "model.switch": "計画のあとは普段のモデルで進めます",
  escalate: "確認に続けて落ちたので、上のモデルでやり直します",
  stat: "変えた量を数えました",
  "merge.auto": "テストと文書だけの変更なので、聞かずに取り込みます",
  compacted: "やりとりが長くなったので、前の分を要約しました",
  said: "持ち主が話しかけました",
  "compaction.failed": "前のやりとりを要約できませんでした",
};

export function eventText(e: TaskEvent): string {
  if (e.kind === "preflight") {
    const c = e.body as { passed?: boolean; secs?: number; cached?: boolean } | null;
    if (c?.cached) return "作業の前の確かめは、同じ元のコードで前に通っているので省きました";
    return `作業の前の確かめ（git と確認のコマンド）が${c?.passed ? "通りました" : "通りませんでした"}${c?.secs != null ? `（${c.secs} 秒）` : ""}`;
  }
  if (e.kind === "check" && (e.body as { skipped?: boolean } | null)?.skipped) return "文書だけの変更なので、確認のコマンドを省きました";
  if (e.kind === "check") {
    const c = e.body as { passed?: boolean; code?: number | null; timedOut?: boolean; secs?: number } | null;
    const how = c?.passed ? "通りました" : c?.timedOut ? "時間切れで止めました" : `落ちました（終了コード ${c?.code ?? "不明"}）`;
    const after = (e.body as { afterRebase?: boolean } | null)?.afterRebase ? "（最新に rebase したあと）" : "";
    return `確認のコマンドが${how}${c?.secs != null ? `（${c.secs} 秒）` : ""}${after}`;
  }
  const b = e.body as { message?: string; error?: { message?: string }; model?: string; commit?: string; text?: string } | null;
  const extra = b?.message ?? b?.error?.message ?? (e.kind === "retry" ? b?.model : e.kind === "merged" ? b?.commit?.slice(0, 7) : e.kind === "said" ? b?.text?.slice(0, 120) : undefined);
  return `${EVENT_TEXT[e.kind] ?? e.kind}${extra ? `：${extra}` : ""}`;
}

function Log({ events, goal, plan }: { events: TaskEvent[]; goal: string; plan: string }) {
  const list = [...events].reverse();
  return (
    <div className="log">
      <ol className="rows">
        {list.map((e, i) => (
          <li key={`${e.atMs}-${i}`} className="log-row">
            <span className="sub time">{clock(e.atMs)}</span>
            <span>
              {eventText(e)}
              {e.kind === "check" && !(e.body as { passed?: boolean } | null)?.passed && (e.body as { tail?: string } | null)?.tail && (
                <details className="check-tail">
                  <summary>出力</summary>
                  <pre>{(e.body as { tail: string }).tail}</pre>
                </details>
              )}
            </span>
          </li>
        ))}
      </ol>
      <h3>頼んだこと</h3>
      <p className="goal">{goal}</p>
      {plan && (
        <>
          <h3>計画</h3>
          <Markdown text={plan} />
        </>
      )}
    </div>
  );
}

function Files({ task }: { task: TaskDetail }) {
  const files = task.files;
  const [sel, setSel] = useState<string | null>(null);
  const path = sel ?? files?.[0]?.path ?? null;
  if (!files) return <p className="sub">worktree がないので、変えたファイルを出せません。</p>;
  if (!files.length) return <p className="sub">まだファイルを変えていません。</p>;
  return (
    <div className="files">
      <ul className="file-list" role="listbox" aria-label="変えたファイル">
        {files.map((f) => (
          <FileRow key={f.path} f={f} on={f.path === path} onPick={() => setSel(f.path)} />
        ))}
      </ul>
      {path && <Diff id={task.id} path={path} />}
    </div>
  );
}

function FileRow({ f, on, onPick }: { f: ChangedFile; on: boolean; onPick: () => void }) {
  const i = f.path.lastIndexOf("/");
  return (
    <li role="option" aria-selected={on} tabIndex={0} className={on ? "on" : undefined} onClick={onPick} onKeyDown={(e) => e.key === "Enter" && onPick()}>
      <span className="strong">{f.path.slice(i + 1)}</span>
      <span className="sub">{i >= 0 ? f.path.slice(0, i) : ""}</span>
      <span className="counts">
        <span className="add">＋{f.added}</span> <span className="del">−{f.removed}</span>
      </span>
    </li>
  );
}

interface Line {
  old: number | null;
  now: number | null;
  sign: "+" | "-" | " ";
  text: string;
}

/** git の差分を行に分ける（ファイルの頭の行は出さない） */
export function parseDiff(diff: string): Line[] {
  const out: Line[] = [];
  let a = 0;
  let b = 0;
  for (const raw of diff.split("\n")) {
    const m = /^@@ -(\d+)(?:,\d+)? \+(\d+)(?:,\d+)? @@/.exec(raw);
    if (m) {
      a = Number(m[1]);
      b = Number(m[2]);
      continue;
    }
    if (!a && !b) continue;
    if (raw.startsWith("\\")) continue;
    if (raw.startsWith("+")) out.push({ old: null, now: b++, sign: "+", text: raw.slice(1) });
    else if (raw.startsWith("-")) out.push({ old: a++, now: null, sign: "-", text: raw.slice(1) });
    else if (raw.startsWith(" ")) out.push({ old: a++, now: b++, sign: " ", text: raw.slice(1) });
  }
  return out;
}

function Diff({ id, path }: { id: string; path: string }) {
  const [state, setState] = useState<{ lines: Line[] } | { error: string } | null>(null);
  useEffect(() => {
    let stale = false;
    setState(null);
    api<{ diff: string }>(`/api/tasks/${encodeURIComponent(id)}/diff?path=${encodeURIComponent(path)}`)
      .then((r) => !stale && setState({ lines: parseDiff(r.diff) }))
      .catch((e: unknown) => !stale && setState({ error: e instanceof Error ? e.message : String(e) }));
    return () => {
      stale = true;
    };
  }, [id, path]);
  if (!state) return <p className="sub">差分を読んでいます</p>;
  if ("error" in state) return <p className="error">{state.error}</p>;
  return (
    <div className="diff" role="region" aria-label={`${path} の差分`} tabIndex={0}>
      <table>
        <tbody>
          {state.lines.map((l, i) => (
            <tr key={i} className={l.sign === "+" ? "add" : l.sign === "-" ? "del" : undefined}>
              <td className="ln">{l.old ?? ""}</td>
              <td className="ln">{l.now ?? ""}</td>
              <td className="sg">{l.sign === " " ? "" : l.sign === "+" ? "＋" : "−"}</td>
              <td className="tx">{l.text}</td>
            </tr>
          ))}
        </tbody>
      </table>
    </div>
  );
}
