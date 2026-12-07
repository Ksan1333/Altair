// 作業：Altair に頼んだ作業の一覧と、新しい作業を頼む。行は右クリック（Vega は長押し）でメニュー、Enter で開く。
import { Fragment, useEffect, useState } from "react";
import { Icon } from "../components/Icon";
import { Menu, useMenu, type MenuItem } from "../components/Menu";
import { Stage } from "../components/Stage";
import { useToast } from "../components/Toast";
import { api } from "../lib/api";
import { dayGroups } from "../lib/chat";
import { duration, tokens, yen } from "../lib/format";
import { RESUMABLE_WHY, RUNNING, STOPPABLE, useLive } from "../lib/live";
import { go, routeHash } from "../lib/route";
import type { Repo, Task } from "../lib/types";
import { useData } from "../lib/useData";
import { setWorkDraft } from "../lib/workDraft";
import { WorkDetail } from "./WorkDetail";

// 新しい作業は会話で頼む（2026-12-07 ユーザーの希望「作業画面を消して、新しい作業を押したら会話が出るように（会話で作業を振りたい）」）。
// 「＋ 新しい作業」・Ctrl+N・会話の「作業にする」・知らせの提案から、会話の画面を「作業を頼む」形で開く。前の「新しい作業」の枠はやめた
export function requestNewWork(fill?: { title?: string; goal: string; conversationId?: string; repoId?: string }) {
  setWorkDraft({ goal: fill?.goal ?? "", repoId: fill?.repoId, conversationId: fill?.conversationId });
  go({ name: "chat", id: fill?.conversationId });
}

export const MODELS: { id: string; label: string }[] = [
  { id: "deepseek/deepseek-flash", label: "DeepSeek（ふだん）" },
  { id: "deepseek/deepseek-v4-pro", label: "DeepSeek Pro（難しい作業）" },
  { id: "moonshotai/kimi-k3.1-pro", label: "Kimi" },
];

/** Claude に回したときの知らせ（AUTO-08） */
export const CLAUDE_OK = "PC に Claude の Remote Control を開きました。続きは Claude のアプリで進めてください";
export const AGY_OK = "PC に Antigravity CLI（agy）を作業の worktree で開きました。続きはその窓で頼んでください";

export function taskMenu(t: Task, reload: () => void, toast: ReturnType<typeof useToast>): MenuItem[] {
  const live = STOPPABLE.includes(t.status);
  const post = (path: string, ok: string) =>
    api(path, { method: "POST", body: {} })
      .then(() => toast({ text: ok }))
      .catch((e: unknown) => toast({ text: e instanceof Error ? e.message : String(e) }))
      .finally(reload);
  return [
    { label: "開く", onSelect: () => go({ name: "work-detail", id: t.id }) },
    ...(t.status === "interrupted" || (t.status === "stuck" && RESUMABLE_WHY.includes(t.stuckWhy ?? ""))
      ? [{ label: "再開", onSelect: () => void post(`/api/tasks/${t.id}/resume`, "再開しました") }]
      : [{ label: "止める", disabled: !live, onSelect: () => void post(`/api/tasks/${t.id}/stop`, "止めました（再開で続けられます）") }]),
    ...(t.status === "stuck" && t.stuckWhy === "check"
      ? [{ label: "やり直す", onSelect: () => void post(`/api/tasks/${t.id}/retry`, "やり直します") }]
      : []),
    {
      label: "ブランチ名をコピー",
      disabled: !t.branch,
      onSelect: () => void navigator.clipboard?.writeText(t.branch ?? "").then(() => toast({ text: "ブランチ名をコピーしました" })),
    },
    {
      label: "Claude に回す",
      disabled: !t.worktree || !["stuck", "interrupted", "review", "failed"].includes(t.status),
      onSelect: () => void post(`/api/tasks/${t.id}/claude`, CLAUDE_OK),
    },
    {
      label: "Antigravity に回す",
      disabled: !t.worktree || !["stuck", "interrupted", "review", "failed"].includes(t.status),
      onSelect: () => void post(`/api/tasks/${t.id}/agy`, AGY_OK),
    },
    { label: "捨てる（worktree も消す）", danger: true, disabled: !t.worktree || t.status === "merging" || t.status === "checking", onSelect: () => void post(`/api/tasks/${t.id}/discard`, "捨てました") },
  ];
}

export function WorkRows({ tasks, now, grouped = false }: { tasks: Task[]; now: number; grouped?: boolean }) {
  const live = useLive();
  const toast = useToast();
  const { menu, setMenu, bind } = useMenu();
  if (tasks.length === 0) return null;
  // 作業も、最後に動いた日で分ける（2026-12-03 ユーザーの希望。ホームの短い一覧では分けない）
  const groups = grouped ? dayGroups(tasks, now) : [{ label: "", items: tasks }];
  return (
    <>
      {live.vega ? (
        groups.map((g) => (
          <Fragment key={g.label}>
            {g.label && <h3 className="chat-group">{g.label}</h3>}
            <ul className="rows">
              {g.items.map((t) => (
                <li key={t.id} {...bind(t.title, () => taskMenu(t, live.reload, toast))}>
                  <a className="work-row" href={routeHash({ name: "work-detail", id: t.id })}>
                    <span className="wr-title strong">{t.title}</span>
                    <span className="wr-yen">{yen(t.yen)}</span>
                    <span className="wr-stage">
                      <Stage status={t.status} why={t.stuckWhy} />
                      {RUNNING.includes(t.status) && <span className="sub">{duration(t.createdMs, now)}</span>}
                    </span>
                    <span className="wr-repo sub">
                      {[t.repoName ?? "", scaleText(t)].filter(Boolean).join(" · ")}
                    </span>
                  </a>
                </li>
              ))}
            </ul>
          </Fragment>
        ))
      ) : (
        <table className="table work-table">
          <thead>
            <tr>
              <th>作業（右クリックでメニュー）</th>
              <th>段階</th>
              <th className="num">変えた行</th>
              <th className="num">トークン</th>
              <th className="num">時間</th>
              <th className="num">金額 / 上限</th>
            </tr>
          </thead>
          {groups.map((g) => (
          <tbody key={g.label}>
            {g.label && (
              <tr className="day-row">
                <th colSpan={6} scope="colgroup">
                  {g.label}
                </th>
              </tr>
            )}
            {g.items.map((t) => (
              <tr
                key={t.id}
                tabIndex={0}
                className="work-tr"
                {...bind(t.title, () => taskMenu(t, live.reload, toast))}
                // 行のどこを押しても開く（2026-12-03 ユーザーの希望「題名を押さないと開けないのは不便」）。字を選んでいるときは開かない
                onClick={(e) => {
                  if (e.button !== 0 || window.getSelection()?.toString()) return;
                  if ((e.target as HTMLElement).closest("a")) return;
                  go({ name: "work-detail", id: t.id });
                }}
                onKeyDown={(e) => {
                  if (e.key === "Enter") go({ name: "work-detail", id: t.id });
                  if (e.key === "Delete" && t.worktree) setMenu({ x: 0, y: 0, title: t.title, items: taskMenu(t, live.reload, toast).filter((m) => m.danger) });
                }}
              >
                <td>
                  <a className="strong" href={routeHash({ name: "work-detail", id: t.id })} tabIndex={-1}>
                    {t.title}
                  </a>
                  <div className="sub">
                    {t.repoName ?? ""}
                    {t.chain && `　分けた作業 ${t.chain.seq} / ${t.chain.total}`}
                  </div>
                </td>
                <td>
                  <Stage status={t.status} why={t.stuckWhy} />
                </td>
                <td className="num">{t.lines ? <LinesCell lines={t.lines} /> : "—"}</td>
                <td className="num">{t.tokens ? tokens(t.tokens) : "—"}</td>
                <td className="num">{RUNNING.includes(t.status) ? duration(t.createdMs, now) : "—"}</td>
                <td className="num">
                  {yen(t.yen)}
                  {t.limitYen != null && <span className="sub"> / {yen(t.limitYen)}</span>}
                </td>
              </tr>
            ))}
          </tbody>
          ))}
        </table>
      )}
      <Menu menu={menu} onClose={() => setMenu(null)} sheet={live.vega} />
    </>
  );
}

/** 変えた行（足した行は +、消した行は −。ファイルの数は下に小さく） */
function LinesCell({ lines }: { lines: NonNullable<Task["lines"]> }) {
  return (
    <>
      <span className="lines-add">+{lines.added.toLocaleString("ja-JP")}</span> <span className="lines-del">−{lines.removed.toLocaleString("ja-JP")}</span>
      <div className="sub">{lines.files} ファイル</div>
    </>
  );
}

/** Vega の行に出す規模の短い文 */
function scaleText(t: Task): string {
  const parts: string[] = [];
  if (t.lines) parts.push(`+${t.lines.added} −${t.lines.removed}`);
  if (t.tokens) parts.push(`${tokens(t.tokens)} トークン`);
  return parts.join(" · ");
}

/** 取り込みの承認待ちをまとめて取り込む（2 件以上のとき）。1 回目で確かめ、2 回目で順に取り込む。PC は承認の画面の上（2026-12-07 に作業の一覧の画面から移した） */
export function MergeAll({ tasks }: { tasks: Task[] }) {
  const toast = useToast();
  const [armed, setArmed] = useState(false);
  const [busy, setBusy] = useState(false);
  useEffect(() => {
    if (!armed) return;
    const t = window.setTimeout(() => setArmed(false), 5000);
    return () => window.clearTimeout(t);
  }, [armed]);
  if (tasks.length < 2) return null;
  const run = async () => {
    if (!armed) return setArmed(true);
    setArmed(false);
    setBusy(true);
    let ok = 0;
    for (const t of tasks) {
      try {
        await api(`/api/tasks/${t.id}/merge`, { method: "POST", body: {} });
        ok += 1;
      } catch (e) {
        toast({ text: `「${t.title}」を取り込めません：${e instanceof Error ? e.message : String(e)}` });
      }
    }
    setBusy(false);
    toast({ text: `${ok} 件の取り込みを始めました` });
  };
  return (
    <button type="button" className={armed ? "btn danger" : "btn"} disabled={busy} onClick={() => void run()} title="差分を見ずに、取り込みの承認待ちを全部取り込みます">
      {armed ? `本当に ${tasks.length} 件取り込む` : `まとめて取り込む（${tasks.length} 件）`}
    </button>
  );
}

export function Work({ id }: { id?: string }) {
  const live = useLive();
  // PC は作業の一覧の画面をやめた（左のサイドバーに会話と作業の一覧がある。2026-12-07）。作業の道だけで来たら、会話で新しい作業を頼む形を開く
  useEffect(() => {
    if (!live.vega && !id) requestNewWork();
  }, [live.vega, id]);
  if (id) return live.vega ? <WorkDetail id={id} /> : <div className="page work-page"><WorkDetail key={id} id={id} embedded /></div>;
  if (!live.vega) return null;
  return <VegaWorkList />;
}

/** Vega の作業のタブ：動いている作業と終わった作業の一覧（Vega には左のサイドバーがないので残す）。新しい作業は会話で頼む */
function VegaWorkList() {
  const live = useLive();
  const repos = useData<{ repos: Repo[] }>("/api/repos", 60000);
  const now = Date.now();
  const mine = live.tasks.filter((t) => t.assignee === "altair");
  const active = mine.filter((t) => RUNNING.includes(t.status));
  // 終わった作業は、最後に動いた日の新しい順（日にちで分けるため）
  const past = mine.filter((t) => !RUNNING.includes(t.status)).sort((a, b) => b.updatedMs - a.updatedMs);
  return (
    <div className="page">
      <header className="page-head">
        <div>
          <h1>作業</h1>
          <p className="sub">Altair に頼んだ作業です。動いているもの {active.length} 件。</p>
        </div>
        <div className="head-actions">
          <MergeAll tasks={mine.filter((t) => t.status === "review" && !t.folder)} />
          <button type="button" className="btn primary" onClick={() => requestNewWork()} title="会話で新しい作業を頼む">
            <Icon name="plus" />
            新しい作業
          </button>
        </div>
      </header>
      <section className="section">
        <h2>動いている作業</h2>
        {active.length ? <WorkRows tasks={active} now={now} /> : <p className="sub">いま動いている作業はありません。</p>}
      </section>
      <section className="section">
        <h2>終わった作業</h2>
        {past.length ? <WorkRows tasks={past} now={now} grouped /> : <p className="sub">まだありません。</p>}
      </section>
      {/* 登録したリポジトリ（下に止めておく。2026-12-02 ユーザーの希望）。押すとそのリポジトリで、会話で新しい作業を頼む */}
      <footer className="repo-dock" aria-label="リポジトリ">
        <span className="repo-dock-label sub">リポジトリ</span>
        <ul className="repo-dock-list">
          {(repos.data?.repos ?? []).map((r) => (
            <li key={r.id}>
              <button type="button" className="chip" title={`${r.name} で新しい作業を頼む`} onClick={() => requestNewWork({ goal: "", repoId: r.id })}>
                {r.name}
              </button>
            </li>
          ))}
          {repos.data && repos.data.repos.length === 0 && <li className="sub">まだありません</li>}
        </ul>
      </footer>
    </div>
  );
}
