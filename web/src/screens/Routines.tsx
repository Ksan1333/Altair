// 定期タスク（2026-12-08 持ち主の希望「オリジナルの定期タスクを作成して実行させたい。例えば中古品を探すために巡回する」）。
// 「何を頼むか」と「いつ」を登録すると、その時刻に Altair が会話のモデルと道具で調べ、結果をお知らせとタスクごとの会話に残す。
// 本体は crates/altair-core/src/routine.rs
import { useState, type FormEvent } from "react";
import { useToast } from "../components/Toast";
import { api } from "../lib/api";
import { ago } from "../lib/format";
import { useData } from "../lib/useData";

type Every = { kind: "daily"; hour: number; minute: number } | { kind: "hours"; n: number };
interface Routine {
  id: string;
  title: string;
  prompt: string;
  every: Every;
  enabled: boolean;
  conversationId?: string | null;
  lastRunMs?: number | null;
  lastSummary?: string | null;
}

export function everyLabel(e: Every): string {
  return e.kind === "daily" ? `毎日 ${String(e.hour).padStart(2, "0")}:${String(e.minute).padStart(2, "0")}` : `${e.n} 時間ごと`;
}

export function RoutinesScreen() {
  const d = useData<{ routines: Routine[]; busy: boolean }>("/api/routines", 10_000);
  const toast = useToast();
  const list = d.data?.routines ?? [];
  const fail = (e: unknown) => toast({ text: e instanceof Error ? e.message : String(e) });
  const save = (r: Routine, patch: Partial<Routine>) =>
    api(`/api/routines/${r.id}`, { method: "PUT", body: { title: r.title, prompt: r.prompt, every: r.every, enabled: r.enabled, ...patch } }).catch(fail).finally(d.reload);
  const runNow = (r: Routine) =>
    api(`/api/routines/${r.id}/run`, { method: "POST", body: {} })
      .then(() => toast({ text: `「${r.title}」を動かしています。終わったらお知らせします` }))
      .catch(fail)
      .finally(d.reload);
  const remove = (r: Routine) => api(`/api/routines/${r.id}`, { method: "DELETE" }).then(() => toast({ text: `「${r.title}」を消しました` })).catch(fail).finally(d.reload);

  return (
    <div className="page routines-page">
      <header className="page-head">
        <div>
          <h1>定期タスク</h1>
          <p className="sub">決まった時刻に Altair が調べて、結果をお知らせします。前回から新しいもの・変わったことだけを報告します。自動で動くので、記録や送信など確認が要ることはしません。</p>
        </div>
      </header>
      <section className="section">
        <h2>登録したもの</h2>
        {list.length === 0 ? (
          <p className="sub">まだありません。下から足してください。</p>
        ) : (
          <ul className="rows routine-list">
            {list.map((r) => (
              <li key={r.id}>
                <div className="routine-main">
                  <span className="strong">{r.title}</span>
                  <span className="sub">
                    {everyLabel(r.every)}・{r.lastRunMs ? `前回 ${ago(r.lastRunMs)}` : "まだ動かしていません"}
                    {!r.enabled && "・止めています"}
                  </span>
                  <span className="sub routine-prompt">{r.prompt}</span>
                </div>
                <div className="routine-acts">
                  <label className="check">
                    <input type="checkbox" checked={r.enabled} onChange={(e) => void save(r, { enabled: e.target.checked })} /> 動かす
                  </label>
                  <button type="button" className="btn" disabled={d.data?.busy} onClick={() => void runNow(r)}>
                    今すぐ実行
                  </button>
                  {r.conversationId && (
                    <a className="btn" href={`#/chat/${encodeURIComponent(r.conversationId)}`}>
                      結果を見る
                    </a>
                  )}
                  <button type="button" className="link danger" onClick={() => void remove(r)}>
                    消す
                  </button>
                </div>
              </li>
            ))}
          </ul>
        )}
        {d.data?.busy && <p className="sub">いま 1 つ動いています。</p>}
      </section>
      <AddRoutine onAdded={d.reload} />
    </div>
  );
}

function AddRoutine({ onAdded }: { onAdded: () => void }) {
  const toast = useToast();
  const [title, setTitle] = useState("");
  const [prompt, setPrompt] = useState("");
  const [kind, setKind] = useState<"daily" | "hours">("daily");
  const [time, setTime] = useState("09:00");
  const [hours, setHours] = useState(6);
  const [error, setError] = useState("");
  const submit = async (e: FormEvent) => {
    e.preventDefault();
    setError("");
    const [h, m] = time.split(":").map(Number);
    const every: Every = kind === "daily" ? { kind: "daily", hour: h || 0, minute: m || 0 } : { kind: "hours", n: hours };
    try {
      await api("/api/routines", { method: "POST", body: { title, prompt, every } });
      toast({ text: `「${title}」を足しました` });
      setTitle("");
      setPrompt("");
      onAdded();
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err));
    }
  };
  return (
    <section className="section">
      <h2>足す</h2>
      <form className="routine-form" onSubmit={submit}>
        <label>
          題名
          <input value={title} maxLength={40} placeholder="例：中古のキーボードを探す" onChange={(e) => setTitle(e.target.value)} />
        </label>
        <label>
          頼むこと
          <textarea rows={3} value={prompt} maxLength={2000} placeholder="例：〇〇のキーボードの中古を 1 万円以下で探して、見つけたものを値段つきで並べて" onChange={(e) => setPrompt(e.target.value)} />
        </label>
        <div className="routine-when">
          <span>いつ</span>
          <select aria-label="いつ" value={kind} onChange={(e) => setKind(e.target.value as "daily" | "hours")}>
            <option value="daily">毎日</option>
            <option value="hours">何時間かごと</option>
          </select>
          {kind === "daily" ? (
            <input type="time" aria-label="時刻" value={time} onChange={(e) => setTime(e.target.value)} />
          ) : (
            <label className="inline">
              <input type="number" aria-label="何時間ごと" min={1} max={168} value={hours} onChange={(e) => setHours(Number(e.target.value))} /> 時間ごと
            </label>
          )}
        </div>
        {error && <p className="error">{error}</p>}
        <div>
          <button type="submit" className="btn primary" disabled={!title.trim() || !prompt.trim()}>
            足す
          </button>
        </div>
      </form>
    </section>
  );
}
