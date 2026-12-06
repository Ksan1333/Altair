// 作業：Altair に頼んだ作業の一覧と、新しい作業を頼む。行は右クリック（Vega は長押し）でメニュー、Enter で開く。
import { Fragment, useCallback, useEffect, useState, type FormEvent } from "react";
import { Modal } from "../components/Modal";
import { Icon } from "../components/Icon";
import { Menu, useMenu, type MenuItem } from "../components/Menu";
import { Stage } from "../components/Stage";
import { emptyFolder, FolderPicker, folderReady, type FolderChoice } from "../components/FolderPicker";
import { ModelPicker } from "../components/ModelPicker";
import { MultiRepoPicker, strictest } from "../components/MultiRepoPicker";
import { useToast } from "../components/Toast";
import { api } from "../lib/api";
import { dayGroups } from "../lib/chat";
import { duration, isWaiting, statusLabel, tokens, yen } from "../lib/format";
import { RESUMABLE_WHY, RUNNING, STOPPABLE, useLive } from "../lib/live";
import { go, routeHash } from "../lib/route";
import { clearSplit, editParts, runSplit, shouldSplit, splitSnapshot, titleFromGoal, useSplit } from "../lib/split";
import type { Repo, Spend, Task } from "../lib/types";
import { useData } from "../lib/useData";
import { RepoManager } from "./Settings";
import { WorkDetail } from "./WorkDetail";

// Ctrl+N（ほかの画面からも）で新しい作業の欄を開く
let pendingNew = false;
/** 新しい作業の欄に先に入れておくもの（会話の「作業にする」から） */
let prefill: { title: string; goal: string; conversationId?: string; repoId?: string } | null = null;
export function requestNewWork(fill?: { title: string; goal: string; conversationId?: string; repoId?: string }) {
  pendingNew = true;
  prefill = fill ?? null;
  go({ name: "work" });
  window.dispatchEvent(new Event("altair:new-work"));
}

const LAST_REPO = "altair.work.lastRepo";

export const MODELS: { id: string; label: string }[] = [
  { id: "deepseek/deepseek-flash", label: "DeepSeek（ふだん）" },
  { id: "deepseek/deepseek-v4-pro", label: "DeepSeek Pro（難しい作業）" },
  { id: "moonshotai/kimi-k3.1-pro", label: "Kimi" },
];

/** Claude に回したときの知らせ（AUTO-08） */
export const CLAUDE_OK = "PC に Claude の Remote Control を開きました。続きは Claude のアプリで進めてください";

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

/** 取り込みの承認待ちをまとめて取り込む（2 件以上のとき）。1 回目で確かめ、2 回目で順に取り込む */
function MergeAll({ tasks }: { tasks: Task[] }) {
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

/** 左の一覧（PC）の 1 行。どこを押しても開き、右クリック（Vega は長押し）でメニュー */
function WorkSideList({ tasks, now, selected, grouped = false }: { tasks: Task[]; now: number; selected?: string; grouped?: boolean }) {
  const live = useLive();
  const toast = useToast();
  const { menu, setMenu, bind } = useMenu();
  if (tasks.length === 0) return null;
  const groups = grouped ? dayGroups(tasks, now) : [{ label: "", items: tasks }];
  return (
    <>
      {groups.map((g) => (
        <Fragment key={g.label}>
          {g.label && <h3 className="chat-group">{g.label}</h3>}
          <ul>
            {g.items.map((t) => (
              <li key={t.id} {...bind(t.title, () => taskMenu(t, live.reload, toast))}>
                <a href={routeHash({ name: "work-detail", id: t.id })} aria-current={t.id === selected ? "page" : undefined}>
                  <span className="chat-title">
                    <span className="strong">{t.title}</span>
                  </span>
                  <span className="sub">
                    <span className={isWaiting(t.status) ? "wait" : t.status === "failed" ? "bad" : t.status === "done" ? "good" : ""}>{statusLabel(t.status)}</span>
                    {t.repoName ? ` · ${t.repoName}` : ""}
                    {t.chain ? ` · ${t.chain.seq}/${t.chain.total}` : ""}
                  </span>
                </a>
              </li>
            ))}
          </ul>
        </Fragment>
      ))}
      <Menu menu={menu} onClose={() => setMenu(null)} sheet={live.vega} />
    </>
  );
}

// PC でも窓が狭いときは、一覧と詳しい画面を分ける（2 列にすると段階の星座線が入らない）
function useWideSplit() {
  const query = "(min-width: 1181px)";
  const [wide, setWide] = useState(() => window.matchMedia?.(query).matches ?? true);
  useEffect(() => {
    const mq = window.matchMedia?.(query);
    if (!mq) return;
    const on = () => setWide(mq.matches);
    mq.addEventListener("change", on);
    return () => mq.removeEventListener("change", on);
  }, []);
  return wide;
}

export function Work({ id }: { id?: string }) {
  const live = useLive();
  const wide = useWideSplit();
  // 分ける途中なら、画面を移って戻ってきても新しい作業の欄を開き直す（2026-12-03）
  const split = useSplit();
  const [creating, setCreating] = useState(() => pendingNew || split.active);
  // 下のリポジトリから頼むと、新しい作業の欄をそのリポジトリで開き直す
  const [newKey, setNewKey] = useState(0);
  const [managing, setManaging] = useState(false);
  const closeManage = useCallback(() => setManaging(false), []);
  const closeNew = useCallback(() => {
    clearSplit();
    setCreating(false);
  }, []);
  const repos = useData<{ repos: Repo[] }>("/api/repos", 60000);
  const now = Date.now();
  useEffect(() => {
    pendingNew = false;
    const on = () => {
      pendingNew = false;
      setCreating(true);
    };
    window.addEventListener("altair:new-work", on);
    return () => window.removeEventListener("altair:new-work", on);
  }, []);

  const mine = live.tasks.filter((t) => t.assignee === "altair");
  const active = mine.filter((t) => RUNNING.includes(t.status));
  // 終わった作業は、最後に動いた日の新しい順（日にちで分けるため）
  const past = mine.filter((t) => !RUNNING.includes(t.status)).sort((a, b) => b.updatedMs - a.updatedMs);
  const showNew = creating || split.active;
  const header = (
    <header className="page-head">
      <div>
        <h1>作業</h1>
        <p className="sub">Altair に頼んだ作業です。動いているもの {active.length} 件。</p>
      </div>
      <div className="head-actions">
        <MergeAll tasks={mine.filter((t) => t.status === "review" && !t.folder)} />
        <button type="button" className="btn primary" onClick={() => setCreating(true)} title="新しい作業（Ctrl+N）">
          <Icon name="plus" />
          新しい作業
        </button>
      </div>
    </header>
  );
  const newWork = showNew && <NewWork key={newKey} onClose={closeNew} onManage={() => setManaging(true)} />;
  // 登録・変更は画面の上に重ねる枠で開く（2026-12-03 ユーザーの希望「モーダルで出して」）
  const manage = managing && (
    <Modal title="リポジトリの登録と変更" onClose={closeManage} wide>
      <RepoManager onChanged={repos.reload} />
    </Modal>
  );
  // 登録したリポジトリ（下に止めておく。2026-12-02 ユーザーの希望）。押すとそのリポジトリで新しい作業を開く
  const repoDock = (
    <footer className="repo-dock" aria-label="リポジトリ">
      <span className="repo-dock-label sub">リポジトリ</span>
      <ul className="repo-dock-list">
        {(repos.data?.repos ?? []).map((r) => (
          <li key={r.id}>
            <button
              type="button"
              className="chip"
              title={`${r.name} で新しい作業を頼む`}
              onClick={() => {
                localStorage.setItem(LAST_REPO, r.id);
                setNewKey((k) => k + 1);
                setCreating(true);
              }}
            >
              {r.name}
            </button>
          </li>
        ))}
        {repos.data && repos.data.repos.length === 0 && <li className="sub">まだありません</li>}
      </ul>
      {!live.vega && (
        <button type="button" className="btn" onClick={() => setManaging((m) => !m)} aria-expanded={managing}>
          登録・変更
        </button>
      )}
    </footer>
  );

  // Vega と、狭い PC の窓は一覧と詳しい画面を別にする
  if (live.vega || !wide) {
    if (id) return <WorkDetail id={id} />;
    return (
      <div className="page">
        {header}
        {newWork}
        <section className="section">
          <h2>動いている作業</h2>
          {active.length ? <WorkRows tasks={active} now={now} /> : <p className="sub">いま動いている作業はありません。</p>}
        </section>
        <section className="section">
          <h2>終わった作業</h2>
          {past.length ? <WorkRows tasks={past} now={now} grouped /> : <p className="sub">まだありません。</p>}
        </section>
        {manage}
        {repoDock}
      </div>
    );
  }

  // PC は会話と同じく、左に一覧・右に選んだ作業の詳しい内容を出す（2026-12-03）
  return (
    <div className="page work-page">
      {header}
      {newWork}
      <div className="work-split">
        <nav className="chat-list work-list" aria-label="作業の一覧">
          <h3 className="chat-group">動いている作業</h3>
          {active.length ? <WorkSideList tasks={active} now={now} selected={id} /> : <p className="sub">いま動いている作業はありません。</p>}
          <h3 className="chat-group">終わった作業</h3>
          {past.length ? <WorkSideList tasks={past} now={now} selected={id} grouped /> : <p className="sub">まだありません。</p>}
        </nav>
        <div className="work-main">
          {id ? <WorkDetail key={id} id={id} embedded /> : <p className="sub work-empty">左の一覧から作業を選ぶと、ここに詳しい内容が出ます。</p>}
        </div>
      </div>
      {manage}
      {repoDock}
    </div>
  );
}

function NewWork({ onClose, onManage }: { onClose: () => void; onManage: () => void }) {
  const live = useLive();
  const toast = useToast();
  // 分ける途中の状態（画面の外で持つ。画面を移って戻っても入れ直す）
  const s = useSplit();
  const repos = useData<{ repos: Repo[] }>("/api/repos");
  const list = repos.data?.repos ?? [];
  // 前に頼んだリポジトリを覚えておく（並びの先頭のまま違うリポジトリに頼んでしまったため。2026-12-01）
  const [repoId, setRepoIdState] = useState(() => (s.active && s.repoId ? s.repoId : prefill?.repoId ?? localStorage.getItem(LAST_REPO) ?? ""));
  const setRepoId = (id: string) => {
    setRepoIdState(id);
    localStorage.setItem(LAST_REPO, id);
  };
  const [title, setTitle] = useState(() => (s.active ? s.title : prefill?.title ?? ""));
  const [conversationId] = useState(() => (s.active ? s.conversationId : prefill?.conversationId ?? ""));
  const [goal, setGoal] = useState(() => {
    const g = s.active ? s.goal : prefill?.goal ?? "";
    prefill = null;
    return g;
  });
  // 有料のモデルは選べない（Altair が決める。2026-12-04 持ち主の決定）。準備したローカルのモデル（0 円）は選べる（2026-12-06）
  const [model, setModel] = useState("");
  // 1 つの作業の上限（2026-12-02）。空なら設定の既定
  const spend = useData<Spend>("/api/spend");
  const [limitYen, setLimitYen] = useState(() => (s.active ? s.limitYen : ""));
  const [limitMin, setLimitMin] = useState(() => (s.active ? s.limitMin : ""));
  const limitBody = () => ({ limitYen: limitYen.trim() ? Number(limitYen) : undefined, limitMin: limitMin.trim() ? Number(limitMin) : undefined });
  const [start, setStart] = useState<"now" | "offpeak" | "at">("now");
  const [startAt, setStartAt] = useState("");
  // 長い頼みでも自動で分けず、1 つの作業として頼む（2026-12-04 ユーザーの希望）
  const [noSplit, setNoSplit] = useState(false);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  const repo = list.find((r) => r.id === repoId) ?? list[0];
  // リポジトリの代わりにフォルダーを選ぶ（2026-12-06。PC の窓だけ）
  const [target, setTarget] = useState<"repo" | "folder" | "multi">("repo");
  const [folder, setFolder] = useState<FolderChoice>(emptyFolder);
  const byFolder = target === "folder" && !live.vega;
  // 複数のリポジトリにまたがる作業（2026-12-06）。主のリポジトリで計画を書かせ、承認したらリポジトリごとに順に進める
  const multi = target === "multi";
  const [picked, setPicked] = useState<string[]>([]);
  const [primary, setPrimary] = useState("");
  const multiReady = picked.length >= 2 && picked.includes(primary);
  // 大きな頼みを分けて順に進める（2026-12-03）。Altair が分けた案を見て、直してから頼む。
  // 分ける途中は lib/split で持つので、画面を移っても分けた結果は消えない（2026-12-03）
  const parts = s.parts;
  const notes = s.notes;
  const splitting = s.splitting;
  const closeParts = useCallback(() => clearSplit(), []);
  const sendParts = async () => {
    if (!repo || !parts) return;
    setBusy(true);
    try {
      const r = await api<{ tasks: Task[] }>("/api/tasks/batch", { method: "POST", body: { repoId: repo.id, original: s.goal, parts: parts.map((p) => ({ title: p.title.trim(), goal: p.goal.trim() })), conversationId: s.conversationId || undefined, model: model || undefined, ...limitBody() } });
      toast({ text: `${r.tasks.length} 個の作業に分けて頼みました（上から順に進めます）` });
      live.reload();
      clearSplit();
      onClose();
    } catch (err) {
      toast({ text: err instanceof Error ? err.message : String(err) });
    } finally {
      setBusy(false);
    }
  };

  const submit = async (e: FormEvent) => {
    e.preventDefault();
    if ((!byFolder && !multi && !repo) || s.splitting || !goal.trim()) return;
    if (multi) {
      if (!multiReady) {
        setError("リポジトリを 2 つ以上選び、主のリポジトリを決めてください");
        return;
      }
      setBusy(true);
      try {
        const t = await api<Task>("/api/tasks/multi", { method: "POST", body: { repoIds: picked, primaryId: primary, title: title.trim(), goal: goal.trim(), conversationId: conversationId || undefined, model: model || undefined, ...limitBody() } });
        toast({ text: `「${t.title}」を頼みました（まず計画を書きます）` });
        live.reload();
        onClose();
        go({ name: "work-detail", id: t.id });
      } catch (err) {
        setError(err instanceof Error ? err.message : String(err));
      } finally {
        setBusy(false);
      }
      return;
    }
    if (byFolder && !folderReady(folder)) {
      setError("フォルダーを確かめてから頼んでください");
      return;
    }
    setError("");
    // 作業の名前は空でよい。空なら頼むことの最初の行から付ける（2026-12-04 ユーザーの希望）
    const titleText = title.trim() || titleFromGoal(goal);
    // ボタンは「頼む」1 つ。今すぐ頼む長い頼みは、先に分けさせる（2026-12-03 ユーザーの希望。2026-12-04 から分けるのもふだんのモデル）。
    // 「分けずに依頼する」に印が付いていれば分けない。2 つ以上に分かれたら分け方を見せて確かめ、1 つならそのまま頼む
    let fallback = "";
    if (!byFolder && !multi && repo && start === "now" && !noSplit && shouldSplit(goal)) {
      await runSplit({ repoId: repo.id, goal: goal.trim(), title: titleText, limitYen, limitMin, conversationId });
      const r = splitSnapshot();
      if (!r.active) return; // 分けている間に閉じた
      if (r.parts && r.parts.length > 1) return; // 分け方を確かめる枠に替わる
      if (r.error) fallback = "（分けられなかったので、1 つの作業として頼みました）";
      clearSplit();
    }
    setBusy(true);
    try {
      const t = await api<Task>("/api/tasks", { method: "POST", body: { kind: "edit", ...(byFolder ? { folder: { path: folder.path, destination: folder.destination, confirmLarge: folder.confirmLarge } } : { repoId: repo?.id }), title: titleText, goal: goal.trim(), conversationId: conversationId || undefined, model: model || undefined, ...limitBody(), start, startAtMs: start === "at" ? new Date(startAt).getTime() : undefined } });
      toast({ text: t.status === "queued" ? `「${t.title}」を予約しました` : `「${t.title}」を頼みました${fallback}` });
      live.reload();
      onClose();
      go({ name: "work-detail", id: t.id });
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err));
    } finally {
      setBusy(false);
    }
  };

  // 新しい作業は、画面の上に重ねる枠（モーダル）で開く（2026-12-03 ユーザーの希望）。
  // 「分けて順に進める」の確かめも、同じ枠の中で中身を切り替える（重ねて開くと Esc で両方閉じるため）
  return (
    <Modal
      title={parts ? `分け方を確かめる（${parts.length} 個）` : "新しい作業"}
      onClose={parts ? closeParts : onClose}
      wide={!!parts}
    >
      {parts ? (
        <>
          <p className="sub">上から順に 1 つずつ進め、確認が通って取り込まれたら次を始めます。題名と中身は直せます。要らないものは外してください。</p>
          <ol className="parts">
            {parts.map((p, i) => (
              <li key={i}>
                <label className="field">
                  <span>{i + 1}. 題名</span>
                  <input value={p.title} maxLength={100} onChange={(e) => editParts(parts.map((x, j) => (j === i ? { ...x, title: e.target.value } : x)))} />
                </label>
                <label className="field">
                  <span>頼むこと</span>
                  <textarea value={p.goal} rows={3} maxLength={20000} onChange={(e) => editParts(parts.map((x, j) => (j === i ? { ...x, goal: e.target.value } : x)))} />
                </label>
                <button type="button" className="link" disabled={parts.length <= 1} onClick={() => editParts(parts.filter((_, j) => j !== i))}>
                  この作業を外す
                </button>
              </li>
            ))}
          </ol>
          {notes && <p className="sub">作業にしなかったこと：{notes}</p>}
          <div className="form-actions">
            <button type="button" className="btn primary" disabled={busy || parts.some((p) => !p.title.trim() || !p.goal.trim())} onClick={() => void sendParts()}>
              {busy ? "頼んでいます" : `この分け方で頼む（${parts.length} 個）`}
            </button>
            <button type="button" className="btn" onClick={closeParts}>
              やめる
            </button>
          </div>
        </>
      ) : (
        <form className="form" onSubmit={submit} aria-label="新しい作業">
          <fieldset className="field">
            <legend>頼む先</legend>
            <div className="radios">
              <label className="radio">
                <input type="radio" name="target" checked={target === "repo"} onChange={() => setTarget("repo")} />
                登録したリポジトリ
              </label>
              {list.length >= 2 && (
                <label className="radio">
                  <input type="radio" name="target" checked={multi} onChange={() => setTarget("multi")} />
                  複数のリポジトリ
                </label>
              )}
              {!live.vega && (
                <label className="radio">
                  <input type="radio" name="target" checked={target === "folder"} onChange={() => setTarget("folder")} />
                  フォルダーを選ぶ
                </label>
              )}
            </div>
          </fieldset>
          {!byFolder && repos.data && list.length === 0 ? (
            <p className="sub">
              まだリポジトリを登録していません。
              {live.vega ? (
                "PC の Altair の窓の、作業の画面の下にある「登録・変更」から登録してください。"
              ) : (
                <>
                  下の
                  <button type="button" className="link" onClick={onManage}>
                    登録・変更
                  </button>
                  から登録してください。
                </>
              )}
            </p>
          ) : (
            <>
              {byFolder ? (
                <FolderPicker value={folder} onChange={setFolder} />
              ) : multi ? (
                <MultiRepoPicker repos={list} picked={picked} primary={primary} onPicked={setPicked} onPrimary={setPrimary} />
              ) : (
                <label className="field">
                  <span>リポジトリ</span>
                  <select value={repo?.id ?? ""} onChange={(e) => setRepoId(e.target.value)}>
                    {list.map((r) => (
                      <option key={r.id} value={r.id}>
                        {r.name}
                      </option>
                    ))}
                  </select>
                  {repo && repo.destination !== "open" && <span className="sub">このリポジトリは送り先が「{repo.destination === "local" ? "ローカルだけ" : "記録を残さない所だけ"}」なので、外部のモデルには頼まず、この PC のモデルで作業します。</span>}
                </label>
              )}
              <label className="field">
                <span>モデル</span>
                <ModelPicker value={model} destination={byFolder ? folder.destination : multi ? strictest(list.filter((r) => picked.includes(r.id)).map((r) => r.destination)) : repo?.destination ?? "open"} onChange={setModel} />
                <span className="sub">ふだんは自動のままで構いません。この PC のモデル（設定の「モデル」で作業用に準備したもの）を選ぶと 0 円で作業します。大きいモデルほど賢く、遅くなります。作業の途中でも替えられます。</span>
              </label>
              <label className="field">
                <span>作業の名前（空でよい）</span>
                <input value={title} maxLength={80} onChange={(e) => setTitle(e.target.value)} placeholder="空なら「頼むこと」の最初の行から付けます" />
              </label>
              <label className="field">
                <span>頼むこと</span>
                <textarea value={goal} rows={4} maxLength={4000} onChange={(e) => setGoal(e.target.value)} autoFocus placeholder="何をしてほしいか、終わりの形（どうなったら終わりか）" />
                <span className="sub">長い頼みや何行もある頼みは、今すぐ頼むとき、Altair が作業に分けます（分けるのにモデルを 1 回使います）。2 つ以上に分かれたら分け方を見せ、上から順に進めます。分けたくないときは、下の「分けずに依頼する」に印を付けてください。</span>
              </label>
              <fieldset className="field">
                <legend>1 つの作業の上限（空でよい）</legend>
                <div className="limit-fields">
                  <label>
                    <input type="number" inputMode="numeric" min={1} max={100000} value={limitYen} onChange={(e) => setLimitYen(e.target.value)} placeholder={String(spend.data?.budget.taskYen ?? 30)} aria-label="金額の上限（円）" />
                    円
                  </label>
                  <label>
                    <input type="number" inputMode="numeric" min={1} max={1440} value={limitMin} onChange={(e) => setLimitMin(e.target.value)} placeholder={String(spend.data?.budget.taskMin ?? 30)} aria-label="時間の上限（分）" />
                    分
                  </label>
                </div>
                <span className="sub">空なら設定の既定（{yen(spend.data?.budget.taskYen ?? 30)}・{spend.data?.budget.taskMin ?? 30} 分）。分けて頼むときは、分けた作業それぞれの上限です。</span>
              </fieldset>
              <fieldset className="field">
                <legend>始める時刻</legend>
                <div className="radios">
                  {(
                    [
                      ["now", "今すぐ"],
                      ["offpeak", "空き時間帯"],
                      ["at", "日時を決める"],
                    ] as const
                  ).map(([v, label]) => (
                    <label key={v} className="radio">
                      <input type="radio" name="start" value={v} checked={start === v} onChange={() => setStart(v)} />
                      {label}
                    </label>
                  ))}
                </div>
                {start === "offpeak" && <span className="sub">DeepSeek の混む時間帯（平日の 10〜13 時・15〜19 時）を避けて始めます。いま空いていれば、すぐ始めます。</span>}
                {start === "at" && <input type="datetime-local" aria-label="始める日時" value={startAt} onChange={(e) => setStartAt(e.target.value)} />}
              </fieldset>
              {start === "now" && (
                <label className="radio">
                  <input type="checkbox" checked={noSplit} onChange={(e) => setNoSplit(e.target.checked)} />
                  分けずに依頼する
                </label>
              )}
              {(error || s.error) && (
                <p className="error" role="alert">
                  {error || s.error}
                </p>
              )}
            </>
          )}
          <div className="form-actions">
            <button type="submit" className="btn primary" disabled={busy || splitting || (byFolder ? !folderReady(folder) : multi ? !multiReady : !repo) || !goal.trim() || (start === "at" && !startAt)}>
              {splitting ? "分けるか見ています…" : busy ? "頼んでいます" : start === "now" ? "頼む" : "予約する"}
            </button>
            <button type="button" className="btn" onClick={onClose}>
              やめる
            </button>
          </div>
        </form>
      )}
    </Modal>
  );
}
