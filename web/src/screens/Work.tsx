// 作業：Altair に頼んだ作業の一覧と、新しい作業を頼む。行は右クリックでメニュー、Enter で開く。
import { useEffect, useState } from "react";
import { Menu, useMenu, type MenuItem } from "../components/Menu";
import { Stage } from "../components/Stage";
import { useToast } from "../components/Toast";
import { api } from "../lib/api";
import { dayGroups } from "../lib/chat";
import { duration, tokens, yen } from "../lib/format";
import { RESUMABLE_WHY, RUNNING, STOPPABLE, useLive } from "../lib/live";
import { go, routeHash } from "../lib/route";
import type { Task } from "../lib/types";
import { setWorkDraft } from "../lib/workDraft";
import { WorkDetail } from "./WorkDetail";

// 作業は会話の流れで頼む（2026-12-07 ユーザーの希望。会話のモデルが道具 work_start で始め、有料なら確認を出す）。
// 会話の「作業にする」・知らせの提案は、会話を開いて送る欄に「作業にして：…」を入れる。「新しい作業」のボタンと枠はやめた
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
      {(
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
      <Menu menu={menu} onClose={() => setMenu(null)} />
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
  // PC は作業の一覧の画面をやめた（左のサイドバーに会話と作業の一覧がある。2026-12-07）。作業の道だけで来たら、新しい会話を開く（作業は会話で頼む）
  useEffect(() => {
    if (!id) go({ name: "chat" });
  }, [id]);
  if (id) return <div className="page work-page"><WorkDetail key={id} id={id} embedded /></div>;
  return null;
}
