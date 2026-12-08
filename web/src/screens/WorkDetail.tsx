// 作業の詳しい画面（design-system.md「作業の詳しい画面」）。段階・承認待ち・概要（頼んだことと、お金と時間・この作業）・やりとり・変えたファイルと差分。
import { FloatHost, FloatPanel } from "../components/FloatPanel";
import { useEffect, useState } from "react";
import { Icon } from "../components/Icon";
import { Markdown } from "../components/Markdown";
import { Menu, useMenu } from "../components/Menu";
import { ModelPicker } from "../components/ModelPicker";
import { FolderCard } from "../components/FolderCard";
import { GroupCard } from "../components/GroupCard";
import { MergeCard, PlanCard, QueuedCard, StuckCard } from "../components/PlanCard";
import { Stage, StageNames } from "../components/Stage";
import { TaskTalk } from "../components/TaskTalk";
import { useToast } from "../components/Toast";
import { api } from "../lib/api";
import { clock, duration, isWaiting, percent, statusLabel, yen } from "../lib/format";
import { RESUMABLE_WHY, RUNNING, STOPPABLE, useLive } from "../lib/live";
import { MODEL_SWITCHABLE } from "../lib/models";
import { routeHash } from "../lib/route";
import type { ChangedFile, TaskDetail } from "../lib/types";
import { useData } from "../lib/useData";
import { taskMenu } from "./Work";


export function WorkDetail({ id, embedded = false }: { id: string; embedded?: boolean }) {
  const live = useLive();
  const toast = useToast();
  const d = useData<TaskDetail>(`/api/tasks/${encodeURIComponent(id)}`, 4000, "tasks");
  // 右上の枠を広げているか（変えたファイルを見るときなど）
  const [wide, setWide] = useState(false);
  const { menu, setMenu } = useMenu();
  const t = d.data;
  const homeName = live.look.home === "sky" ? "今日の空" : "ホーム";
  // 作業の途中でモデルを替える（2026-12-06）。空は「自動」
  const [switching, setSwitching] = useState(false);
  const changeModel = async (model: string) => {
    setSwitching(true);
    try {
      const r = await api<TaskDetail>(`/api/tasks/${encodeURIComponent(id)}/model`, { method: "PUT", body: { model: model || null } });
      toast({ text: `モデルを ${r.model} にしました` });
      d.reload();
    } catch (err) {
      toast({ text: err instanceof Error ? err.message : String(err) });
    } finally {
      setSwitching(false);
    }
  };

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
    <div className={`${embedded ? "detail" : "page detail"} work-chat`}>
      <header className="page-head">
        <div>
          {!embedded && (
            <nav className="crumbs sub" aria-label="場所">
              <a href={routeHash({ name: "home" })}>{homeName}</a> › <a href={routeHash({ name: "work" })}>作業</a>
            </nav>
          )}
          <h1>{t.title}</h1>
          {t.branch && (
            <p className="sub">
              <code>{t.branch}</code>
            </p>
          )}
        </div>
        <div className="head-actions">
          {STOPPABLE.includes(t.status) && (
            <button type="button" className="btn" onClick={() => void act("stop", "止めました（再開で続けられます）")}>
              止める
            </button>
          )}
          {(t.status === "interrupted" ||
            (t.status === "stuck" && RESUMABLE_WHY.includes(t.stuckWhy ?? ""))) && (
            <button type="button" className="btn primary" onClick={() => void act("resume", "再開しました")}>
              再開
            </button>
          )}
          {t.status === "stuck" && t.stuckWhy === "check" && (
            <button type="button" className="btn primary" onClick={() => void act("retry", "やり直します")}>
              やり直す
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

      <FloatHost
        show
        wide={wide}
        main={
          <div className="work-thread">
            <Request task={t} />
            {t.status === "plan" && <PlanCard task={t} onDone={reload} />}
            {t.status === "stuck" && <StuckCard task={t} onDone={reload} />}
            {t.status === "queued" && <QueuedCard task={t} onDone={reload} />}
            {t.status === "review" && <MergeCard task={t} onDone={reload} onFiles={() => setWide(true)} />}
            {t.folder && t.status !== "review" && <FolderCard task={t} onDone={reload} />}
            {t.group && <GroupCard task={t} />}
      
      
            <p className="sub">
              {t.conversationId ? <a href={`#/chat/${encodeURIComponent(t.conversationId)}`}>元の会話を開く</a> : "この作業は会話から頼んでいません。"}
            </p>
            <TaskTalk task={t} live={running || t.status === "failed"} onSaid={reload} />
          </div>
        }
        panel={
          <FloatPanel
            title="この作業"
            wide={wide}
            onToggle={() => setWide(!wide)}
            compact={
              <>
                <p className={`stage-now${isWaiting(t.status) ? " wait" : t.status === "failed" ? " bad" : t.status === "done" ? " good" : ""}`}>{statusLabel(t.status)}</p>
                <p className="sub float-info">
                  {yen(t.yen)}{t.limitYen != null ? ` / ${yen(t.limitYen)}` : ""}・{duration(started, end)} / {t.limitMin} 分
                </p>
                <p className="sub float-info">{t.repoName ?? "—"}{t.model ? `・${t.model}` : ""}</p>
                {t.files && t.files.length > 0 && (
                  <button type="button" className="link" onClick={() => setWide(true)}>
                    変えたファイル {t.files.length} 個を見る
                  </button>
                )}
              </>
            }
          >
            <div className="float-wide-body">
            <section className="section stage-box" aria-label="段階">
              <Stage status={t.status} why={t.stuckWhy} big showLabel={false} />
              <StageNames status={t.status} why={t.stuckWhy} times={times} />
              <p className={`stage-now${isWaiting(t.status) ? " wait" : t.status === "failed" ? " bad" : t.status === "done" ? " good" : ""}`}>
                {statusLabel(t.status)}
                {t.result && t.status !== "stuck" && t.status !== "review" && t.status !== "queued" && <span className="sub">　{t.result}</span>}
              </p>
            </section>
      
      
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
                    {t.conversationId && (
                      <>
                        <dt>元の会話</dt>
                        <dd>
                          <a href={`#/chat/${encodeURIComponent(t.conversationId)}`}>この作業を頼んだ会話を開く</a>
                        </dd>
                      </>
                    )}
                    <dt>モデル</dt>
                    <dd>
                      {t.model || "—"}
                      {t.assignee === "altair" && MODEL_SWITCHABLE.includes(t.status) && (
                        <span className="model-switch">
                          <ModelPicker
                            label="モデルを替える"
                            value={t.model}
                            destination={t.repoDestination ?? "open"}
                            disabled={switching}
                            onChange={(m) => void changeModel(m)}
                          />
                          <span className="sub">途中で替えると、動いている返事を止めて新しいモデルで続けます。</span>
                        </span>
                      )}
                    </dd>
                    <dt>呼び出し</dt>
                    <dd>{t.usage.calls} 回</dd>
                    <dt>入力</dt>
                    <dd>
                      {(t.usage.hit + t.usage.miss).toLocaleString("ja-JP")} トークン
                      {t.hitRate != null && <span className="sub">（キャッシュ {percent(t.hitRate)}）</span>}
                    </dd>
                    <dt>出力</dt>
                    <dd>{t.usage.output.toLocaleString("ja-JP")} トークン</dd>
                    {(
                      <>
                        <dt>worktree</dt>
                        <dd className="path">{t.worktree ?? "（消しました）"}</dd>
                      </>
                    )}
                  </dl>
                </section>
    
              <section>
                <h2>変えたファイル{t.files ? `（${t.files.length}）` : ""}</h2>
                <Files task={t} />
              </section>
            </div>
          </FloatPanel>
        }
      />
      <Menu menu={menu} onClose={() => setMenu(null)} />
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

/** 概要のタブの中身：頼んだこと（元の文章・最終的な命令文）と、たたんだ計画。お金と時間・この作業は右の列に出す */
function Request({ task }: { task: TaskDetail }) {
  return (
    <section className="section request" aria-label="概要">
      <div className="request-scroll">
        {task.original && (
          <>
            <h2>元の文章（分ける前）</h2>
            <p className="goal">{task.original}</p>
          </>
        )}
        <h2>{task.original ? "最終的な命令文（この作業に頼んだ文）" : "頼んだこと"}</h2>
        <p className="goal">{task.goal}</p>
      </div>
      {task.plan && task.status !== "plan" && (
        <details className="plan-more">
          <summary>計画</summary>
          <Markdown text={task.plan} />
        </details>
      )}
    </section>
  );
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

function Files({ task }: { task: TaskDetail }) {
  const files = task.files;
  const [sel, setSel] = useState<string | null>(null);
  const path = sel ?? files?.[0]?.path ?? null;
  // push 済みなら GitHub の比較のページ（2026-12-04。差分は手元の git から出し、GitHub でも見られるようにする）
  const gh = task.compareUrl ? (
    <p className="sub">
      <a href={task.compareUrl} target="_blank" rel="noreferrer">
        GitHub で差分を見る
      </a>
    </p>
  ) : null;
  if (!files)
    return (
      <>
        <p className="sub">worktree も、取り込んだコミットの記録もないので、変えたファイルを出せません。</p>
        {gh}
      </>
    );
  if (!files.length)
    return (
      <>
        <p className="sub">まだファイルを変えていません。</p>
        {gh}
      </>
    );
  return (
    <>
    {gh}
    <div className="files">
      <ul className="file-list" role="listbox" aria-label="変えたファイル">
        {files.map((f) => (
          <FileRow key={f.path} f={f} on={f.path === path} onPick={() => setSel(f.path)} />
        ))}
      </ul>
      {path && <Diff id={task.id} path={path} />}
    </div>
    </>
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
  if (!state.lines.length) return <p className="sub">差分を出せません（バイナリか、大きすぎるファイルです）。</p>;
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
