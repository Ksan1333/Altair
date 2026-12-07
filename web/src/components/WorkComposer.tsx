// 会話の送る欄の「作業を頼む」形（2026-12-07 ユーザーの希望「新しい作業を押したら会話が出るように（会話で作業を振りたい）。
// その時にリポジトリと頼むことを決めたい。分けるか・始める時刻・上限・題名は自動でいい。モデルは有料のを使うなら確認を取ってほしい」）。
// 決めるのは頼む先（リポジトリ。前の「新しい作業」の枠にあった「複数のリポジトリ」「フォルダーを選ぶ」も同じ選び口から）と頼むことだけ。
// 題名は頼むことの最初の行、上限は設定の既定、すぐ始め、長い頼みは Altair が分けて上から順に進める（1 つのリポジトリのときだけ）。
// 有料のモデルで進めるとき（送り先が「ローカルだけ」でない）は、頼む前に確かめる。この PC のモデルを準備してあれば、そちら（0 円）でも頼める。
// 頼んだ文と「頼みました」は会話に残し、作業はこの会話の下に出る（ChatTasks）。
import { useState, type FormEvent, type KeyboardEvent } from "react";
import { api } from "../lib/api";
import type { Conversation } from "../lib/chat";
import { yen } from "../lib/format";
import { useLive } from "../lib/live";
import { localTaskChoices } from "../lib/models";
import { shouldSplit, titleFromGoal, type SplitPart } from "../lib/split";
import type { ModelInfo, Repo, Spend, Task } from "../lib/types";
import { useData } from "../lib/useData";
import { LAST_REPO, usesPaidModel, type WorkDraft } from "../lib/workDraft";
import { emptyFolder, FolderPicker, folderReady, type FolderChoice } from "./FolderPicker";
import { Modal } from "./Modal";
import { MultiRepoPicker, strictest } from "./MultiRepoPicker";

const DEST_NOTE: Record<string, string> = {
  local: "送り先が「ローカルだけ」なので、外のモデルには送らず、この PC のモデルで作業します（0 円）。",
  no_retention: "送り先が「記録を残さない所だけ」なので、学習に使わず記録を残さない経路のモデルで作業します。",
};

/** 選び口の、リポジトリ以外の値 */
const MULTI = "__multi";
const FOLDER = "__folder";

export function WorkComposer({ draft, conversationId, onCancel, onDone }: { draft: WorkDraft; conversationId?: string; onCancel: () => void; onDone: (c: Conversation) => void }) {
  const live = useLive();
  const repos = useData<{ repos: Repo[] }>("/api/repos");
  const models = useData<{ models: ModelInfo[] }>("/api/models");
  const spend = useData<Spend>("/api/spend");
  const list = repos.data?.repos ?? [];
  const [pick, setPickState] = useState(() => draft.repoId ?? localStorage.getItem(LAST_REPO) ?? "");
  const setPick = (v: string) => {
    setPickState(v);
    if (v !== MULTI && v !== FOLDER) localStorage.setItem(LAST_REPO, v);
  };
  // 複数のリポジトリ（2026-12-06）とフォルダー（2026-12-06。PC の窓だけ）
  const multi = pick === MULTI && list.length >= 2;
  const byFolder = pick === FOLDER && !live.vega;
  const repo = multi || byFolder ? undefined : (list.find((r) => r.id === pick) ?? list[0]);
  const [picked, setPicked] = useState<string[]>([]);
  const [primary, setPrimary] = useState("");
  const multiReady = picked.length >= 2 && picked.includes(primary);
  const [folder, setFolder] = useState<FolderChoice>(emptyFolder);
  const destination = byFolder ? folder.destination : multi ? strictest(list.filter((r) => picked.includes(r.id)).map((r) => r.destination)) : (repo?.destination ?? "open");
  const targetName = byFolder ? "選んだフォルダー" : multi ? `${picked.length} つのリポジトリにまたがる` : `「${repo?.name ?? ""}」`;

  const [goal, setGoal] = useState(draft.goal);
  const [asking, setAsking] = useState(false);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  const local = localTaskChoices(models.data?.models ?? [], destination);
  const taskYen = spend.data?.budget.taskYen ?? 30;
  const taskMin = spend.data?.budget.taskMin ?? 30;
  const targetReady = byFolder ? folderReady(folder) : multi ? multiReady : !!repo;
  const ready = targetReady && !!goal.trim() && !busy;
  // 分けるのは 1 つのリポジトリのときだけ（前の枠と同じ）
  const willSplit = !multi && !byFolder && shouldSplit(goal);

  const submit = (e?: FormEvent) => {
    e?.preventDefault();
    if (!ready) return;
    // 有料のモデルを使うなら、先に確かめる
    if (usesPaidModel(destination, "")) setAsking(true);
    else void start("");
  };

  /** 作業を作って、会話に残す返事の文を返す */
  const create = async (g: string, cid: string, model: string): Promise<string> => {
    const m = model || undefined;
    if (multi) {
      const t = await api<Task>("/api/tasks/multi", { method: "POST", body: { repoIds: picked, primaryId: primary, title: titleFromGoal(g), goal: g, conversationId: cid, model: m } });
      return `${picked.length} つのリポジトリにまたがる作業「${t.title}」を頼みました。まず計画を書きます。進み具合はこの下に出ます。`;
    }
    if (byFolder) {
      const t = await api<Task>("/api/tasks", { method: "POST", body: { kind: "edit", folder: { path: folder.path, destination: folder.destination, confirmLarge: folder.confirmLarge }, title: titleFromGoal(g), goal: g, conversationId: cid, model: m, start: "now" } });
      return `フォルダー（${folder.path}）の作業「${t.title}」を頼みました。写しで作業し、反映する前に確かめます。進み具合はこの下に出ます。`;
    }
    if (!repo) throw new Error("リポジトリを選んでください");
    // 長い頼みは分けて上から順に進める（自動で。分けるのにもふだんのモデルを 1 回使うので、この PC のモデルで頼むときは分けない）
    let parts: SplitPart[] = [];
    let note = "";
    if (!model && willSplit) {
      try {
        parts = (await api<{ parts: SplitPart[] }>("/api/tasks/split", { method: "POST", body: { repoId: repo.id, goal: g } })).parts;
      } catch {
        note = "（分けられなかったので、1 つの作業として頼みました）";
      }
    }
    if (parts.length > 1) {
      const r = await api<{ tasks: Task[] }>("/api/tasks/batch", { method: "POST", body: { repoId: repo.id, original: g, parts, conversationId: cid, model: m } });
      return `${repo.name} に ${r.tasks.length} 個の作業に分けて頼みました。上から順に進めます。\n\n${r.tasks.map((t, i) => `${i + 1}. ${t.title}`).join("\n")}`;
    }
    const t = await api<Task>("/api/tasks", { method: "POST", body: { kind: "edit", repoId: repo.id, title: titleFromGoal(g), goal: g, conversationId: cid, model: m, start: "now" } });
    return `${repo.name} に「${t.title}」を頼みました${note}。進み具合はこの下に出ます。`;
  };

  const start = async (model: string) => {
    setAsking(false);
    setBusy(true);
    setError("");
    const g = goal.trim();
    try {
      // 頼んだ文を会話に残す（新しい会話なら、ここで会話ができる）
      const mine = await api<{ conversation: Conversation }>("/api/conversations/note", { method: "POST", body: { conversationId, role: "user", text: g } });
      const conv = mine.conversation;
      let reply: string;
      try {
        reply = await create(g, conv.id, model);
      } catch (err) {
        // 頼めなかったことも会話に残す（頼んだ文だけが残って、頼めたように見えないように）
        const why = err instanceof Error ? err.message : String(err);
        await api("/api/conversations/note", { method: "POST", body: { conversationId: conv.id, role: "assistant", text: `作業を頼めませんでした：${why}` } }).catch(() => undefined);
        throw err;
      }
      await api("/api/conversations/note", { method: "POST", body: { conversationId: conv.id, role: "assistant", text: reply } }).catch(() => undefined);
      live.reload();
      onDone(conv);
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err));
    } finally {
      setBusy(false);
    }
  };

  const onKey = (e: KeyboardEvent<HTMLTextAreaElement>) => {
    // Enter で頼む。Shift+Enter は改行（日本語の変換中は送らない）
    if (e.key === "Enter" && !e.shiftKey && !e.nativeEvent.isComposing) {
      e.preventDefault();
      submit();
    }
  };

  const value = multi ? MULTI : byFolder ? FOLDER : (repo?.id ?? "");
  return (
    <form className="composer work-composer" onSubmit={submit} aria-label="作業を頼む">
      <div className="work-bar">
        <span className="work-bar-title">作業を頼む</span>
        {!repos.data ? (
          <span className="sub">リポジトリを読んでいます…</span>
        ) : list.length === 0 && live.vega ? (
          <span className="sub">まだリポジトリを登録していません。PC の Altair の設定の「リポジトリ」から登録してください。</span>
        ) : (
          <label className="work-repo">
            <span className="sub">頼む先</span>
            <select value={value} onChange={(e) => setPick(e.target.value)} disabled={busy}>
              {list.map((r) => (
                <option key={r.id} value={r.id}>
                  {r.name}
                </option>
              ))}
              {list.length >= 2 && <option value={MULTI}>複数のリポジトリ…</option>}
              {!live.vega && <option value={FOLDER}>フォルダーを選ぶ…</option>}
            </select>
          </label>
        )}
        {repos.data && list.length === 0 && !live.vega && (
          <span className="sub">
            リポジトリは<a href="#/settings/repos">設定の「リポジトリ」</a>で登録できます。
          </span>
        )}
      </div>
      {multi && <MultiRepoPicker repos={list} picked={picked} primary={primary} onPicked={setPicked} onPrimary={setPrimary} />}
      {byFolder && <FolderPicker value={folder} onChange={setFolder} />}
      {!byFolder && DEST_NOTE[destination] && <p className="sub">{DEST_NOTE[destination]}</p>}
      <textarea
        aria-label="頼むこと"
        value={goal}
        rows={live.vega ? 2 : 3}
        maxLength={4000}
        autoFocus
        placeholder="頼むこと：何をしてほしいか、どうなったら終わりか（Enter で頼む・Shift+Enter で改行）"
        onChange={(e) => setGoal(e.target.value)}
        onKeyDown={onKey}
        disabled={busy}
      />
      <p className="sub">
        題名・上限（{yen(taskYen)}・{taskMin} 分）・始める時刻（すぐ）は自動です。{!multi && !byFolder && "長い頼みは Altair が作業に分けて、上から順に進めます。"}
      </p>
      {error && (
        <p className="error" role="alert">
          {error}
        </p>
      )}
      <div className="composer-row">
        <button type="button" className="btn" onClick={onCancel} disabled={busy} title="作業にせず、ふつうに話す">
          ふつうの会話にする
        </button>
        <button type="submit" className="btn primary" disabled={!ready}>
          {busy ? "頼んでいます…" : "頼む"}
        </button>
      </div>
      {asking && (
        <Modal title="有料のモデルで作業します" onClose={() => setAsking(false)}>
          <p>
            {targetName}の作業は、有料のモデル（ふだんは DeepSeek）で進めます。1 つの作業の上限は <span className="strong">{yen(taskYen)}</span>・{taskMin} 分です（設定の既定）。
          </p>
          {willSplit && <p className="sub">長い頼みなので、作業に分けるのにもモデルを 1 回使います。</p>}
          {local.length > 0 && <p className="sub">この PC のモデル（{local[0].label}）でも頼めます。0 円ですが、遅く、難しい作業には向きません{willSplit ? "（分けずに 1 つの作業にします）" : ""}。</p>}
          <div className="form-actions">
            <button type="button" className="btn primary" onClick={() => void start("")} autoFocus>
              有料のモデルで頼む
            </button>
            {local.length > 0 && (
              <button type="button" className="btn" onClick={() => void start(local[0].id)}>
                この PC のモデルで頼む（0 円）
              </button>
            )}
            <button type="button" className="btn" onClick={() => setAsking(false)}>
              やめる
            </button>
          </div>
        </Modal>
      )}
    </form>
  );
}
