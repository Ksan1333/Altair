// Kurashi で書く：その日の入力項目だけを並べる枠（2026-12-08。前は Kurashi の画面をそのまま開いていた）。
// 保存は PUT /api/kurashi/days/{日付} で、その日の記録を丸ごと置き換える（写真・AI レビュー・TODO はそのまま残す）
import { useState, type FormEvent } from "react";
import { useToast } from "../components/Toast";
import { api } from "../lib/api";
import { useData } from "../lib/useData";
import { MEALS, type Habit, type KurashiDay } from "./Calendar";

type Ex = NonNullable<KurashiDay["ex"]>[number];

/** 入力から保存する形を作る（空の欄は持たない。前の記録の写真・レビュー・TODO は残す） */
export function buildDay(base: KurashiDay | undefined, f: { weight: string; meals: Record<string, string>; checks: Record<string, boolean>; nums: Record<string, string>; ex: Ex[]; memo: string; cheat: boolean }): KurashiDay {
  const out: KurashiDay = { ...(base ?? {}) };
  const w = Number(f.weight);
  out.weight = f.weight.trim() && Number.isFinite(w) && w > 0 ? Math.round(w * 10) / 10 : null;
  const meals: Record<string, string> = {};
  for (const [k, v] of Object.entries(f.meals)) if (v.trim()) meals[k] = v.trim();
  out.meals = meals;
  const checks: Record<string, boolean> = {};
  for (const [k, v] of Object.entries(f.checks)) if (v) checks[k] = true;
  out.checks = checks;
  const nums: Record<string, number> = {};
  for (const [k, v] of Object.entries(f.nums)) {
    const n = Number(v);
    if (v.trim() && Number.isFinite(n) && n > 0) nums[k] = Math.round(n);
  }
  out.nums = nums;
  out.ex = f.ex.filter((e) => e.name.trim());
  out.memo = f.memo.trim();
  out.cheat = f.cheat;
  return out;
}

export function KurashiForm({ date, day, habits, onSaved }: { date: string; day: KurashiDay | undefined; habits: Habit[]; onSaved: () => void }) {
  const toast = useToast();
  const [weight, setWeight] = useState(day?.weight != null ? String(day.weight) : "");
  const [meals, setMeals] = useState<Record<string, string>>({ ...(day?.meals ?? {}) });
  const [checks, setChecks] = useState<Record<string, boolean>>({ ...(day?.checks ?? {}) });
  const [nums, setNums] = useState<Record<string, string>>(Object.fromEntries(Object.entries(day?.nums ?? {}).map(([k, v]) => [k, String(v)])));
  const [ex, setEx] = useState<Ex[]>([...(day?.ex ?? [])]);
  const [memo, setMemo] = useState(day?.memo ?? "");
  const [cheat, setCheat] = useState(!!day?.cheat);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  const checkHabits = habits.filter((h) => h.type !== "num");
  const numHabits = habits.filter((h) => h.type === "num");

  const save = async (e: FormEvent) => {
    e.preventDefault();
    setBusy(true);
    setError("");
    try {
      await api(`/api/kurashi/days/${date}`, { method: "PUT", body: buildDay(day, { weight, meals, checks, nums, ex, memo, cheat }) });
      toast({ text: `${Number(date.slice(5, 7))} 月 ${Number(date.slice(8))} 日の記録を保存しました` });
      onSaved();
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err));
    } finally {
      setBusy(false);
    }
  };

  return (
    <form className="kurashi-form" onSubmit={save}>
      <div className="kf-row">
        <label className="kf-label" htmlFor="kf-weight">
          体重
        </label>
        <span className="kf-inline">
          <input id="kf-weight" type="number" inputMode="decimal" step="0.1" min="20" max="300" value={weight} onChange={(e) => setWeight(e.target.value)} />
          kg
        </span>
      </div>
      {numHabits.map((h) => (
        <div key={h.k} className="kf-row">
          <label className="kf-label" htmlFor={`kf-n-${h.k}`}>
            {h.t}
          </label>
          <span className="kf-inline">
            <input id={`kf-n-${h.k}`} type="number" inputMode="numeric" min="0" value={nums[h.k] ?? ""} onChange={(e) => setNums({ ...nums, [h.k]: e.target.value })} />
            {h.unit}
          </span>
        </div>
      ))}
      <fieldset className="kf-group">
        <legend>食事</legend>
        {MEALS.map(([k, label]) => (
          <div key={k} className="kf-row">
            <label className="kf-label" htmlFor={`kf-m-${k}`}>
              {label}
            </label>
            <input id={`kf-m-${k}`} type="text" maxLength={200} placeholder="食べたもの" value={meals[k] ?? ""} onChange={(e) => setMeals({ ...meals, [k]: e.target.value })} />
          </div>
        ))}
      </fieldset>
      <fieldset className="kf-group">
        <legend>習慣</legend>
        <div className="kf-checks">
          {checkHabits.map((h) => (
            <label key={h.k} className="radio">
              <input type="checkbox" checked={!!checks[h.k]} onChange={(e) => setChecks({ ...checks, [h.k]: e.target.checked })} />
              {h.t}
            </label>
          ))}
          <label className="radio">
            <input type="checkbox" checked={cheat} onChange={(e) => setCheat(e.target.checked)} />
            チートデイ
          </label>
        </div>
      </fieldset>
      <fieldset className="kf-group">
        <legend>運動</legend>
        {ex.map((x, i) => (
          <div key={x.id ?? i} className="kf-ex">
            <input aria-label="運動の名前" type="text" maxLength={60} placeholder="スクワット" value={x.name} onChange={(e) => setEx(ex.map((y, j) => (j === i ? { ...y, name: e.target.value } : y)))} />
            {(["min", "sets", "reps"] as const).map((k) => (
              <span key={k} className="kf-inline">
                <input
                  aria-label={{ min: "分", sets: "セット", reps: "回" }[k]}
                  type="number"
                  min="0"
                  value={x[k] ?? ""}
                  onChange={(e) => setEx(ex.map((y, j) => (j === i ? { ...y, [k]: e.target.value ? Number(e.target.value) : undefined } : y)))}
                />
                {{ min: "分", sets: "セット", reps: "回" }[k]}
              </span>
            ))}
            <button type="button" className="link" onClick={() => setEx(ex.filter((_, j) => j !== i))}>
              外す
            </button>
          </div>
        ))}
        <button type="button" className="btn small" onClick={() => setEx([...ex, { id: String(Date.now()), name: "" }])}>
          運動を足す
        </button>
      </fieldset>
      <div className="kf-row kf-memo">
        <label className="kf-label" htmlFor="kf-memo">
          メモ
        </label>
        <textarea id="kf-memo" rows={3} maxLength={2000} value={memo} onChange={(e) => setMemo(e.target.value)} />
      </div>
      {error && <p className="error">{error}</p>}
      <p className="kf-actions">
        <button type="submit" className="btn primary" disabled={busy}>
          {busy ? "保存しています…" : "保存"}
        </button>
      </p>
    </form>
  );
}

interface ImportStatus {
  days: number;
  imported: { at: string } | null;
  remote: boolean;
}

/** AWS の Kurashi から写す（まだ写していなくて、鍵の置き場に AWS の Kurashi の URL と合言葉があるときだけ出す） */
export function KurashiImport({ onDone }: { onDone: () => void }) {
  const status = useData<ImportStatus>("/api/kurashi/status");
  const toast = useToast();
  const [busy, setBusy] = useState(false);
  const s = status.data;
  if (!s || !s.remote || s.imported) return null;
  const run = () => {
    setBusy(true);
    api<{ days: number; photos: number; lost: number }>("/api/kurashi/import", { method: "POST" })
      .then((r) => {
        toast({ text: `AWS の Kurashi から ${r.days} 日分の記録と写真 ${r.photos} 枚を写しました${r.lost ? `（写せなかった写真 ${r.lost} 枚）` : ""}` });
        status.reload();
        onDone();
      })
      .catch((e: unknown) => toast({ text: e instanceof Error ? e.message : String(e) }))
      .finally(() => setBusy(false));
  };
  return (
    <p className="kurashi-import" role="status">
      <span>AWS の Kurashi の記録と食事の写真を、この PC に写せます（一度だけ。AWS のほうは消しません）。</span>
      <button type="button" className="btn small" disabled={busy} onClick={run}>
        {busy ? "写しています…" : "AWS の Kurashi から写す"}
      </button>
    </p>
  );
}
