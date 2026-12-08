// 支出：今月の金額（文の中の金額だけ太く）、予算の棒（80% に印）、モデル別・作業別・日別、月額の契約。
import { useState, type FormEvent, type ReactNode } from "react";
import { useToast } from "../components/Toast";
import { api } from "../lib/api";
import { deepseekBand, percent, whenLabel, yen } from "../lib/format";
import { routeHash } from "../lib/route";
import type { ClaudeEffect, ClaudeWallet, Spend as SpendData } from "../lib/types";
import { useData } from "../lib/useData";

const PROVIDERS: Record<string, string> = { deepseek: "DeepSeek", moonshotai: "Kimi", anthropic: "Claude", local: "ローカル" };

export function todayKey(now = Date.now()): string {
  return new Date(now + 9 * 3600_000).toISOString().slice(0, 10);
}

/** 今月の支出の 1 文と棒（ホームでも使う） */
export function SpendSummary({ s, compact = false }: { s: SpendData; compact?: boolean }) {
  const month = Number(s.month.slice(5));
  const today = s.byDay.find((d) => d.day === todayKey())?.yen ?? 0;
  const ratio = s.usedRatio ?? 0;
  const band = deepseekBand(Date.now());
  return (
    <div className="spend-summary">
      <p>
        {month} 月は <b>{yen(s.apiYen)}</b> を使いました（予算 {yen(s.budget.monthlyYen)} の {percent(ratio)}）。
      </p>
      <div className="bar" role="img" aria-label={`予算の ${percent(ratio)}`}>
        <i style={{ width: `${Math.min(100, ratio * 100)}%` }} />
        <b className="mark80" aria-hidden="true" />
      </div>
      <p className="sub">
        今日は {yen(today)}です。
        {compact && `${band.peak ? "DeepSeek は混む時間帯（料金 2 倍）" : "DeepSeek は空き時間帯"}です（${whenLabel(band.untilMs, Date.now())} まで）。`}
        {!compact && s.subscriptionsYen > 0 && `月額の契約 ${yen(s.subscriptionsYen)}は別です。`}
      </p>
    </div>
  );
}

type SpendTab = "task" | "model" | "day" | "sub" | "wallet";

/** 支出の内訳（2026-12-08 から、カレンダーの「支出を詳しく見る」の枠の中身） */
export function Spend() {
  const toast = useToast();
  const [tab, setTab] = useState<SpendTab>("wallet");
  const d = useData<SpendData>("/api/spend", 15000);
  const s = d.data;
  if (d.error && !s)
    return (
      <p className="error">{d.error.message}</p>
    );
  if (!s) return <p className="sub">読み込んでいます</p>;

  const removeSub = (id: number, name: string) =>
    api(`/api/subscriptions/${id}`, { method: "DELETE" })
      .then(() => toast({ text: `「${name}」を消しました` }))
      .catch((e: unknown) => toast({ text: e instanceof Error ? e.message : String(e) }))
      .finally(d.reload);

  const days = [...s.byDay].reverse().slice(0, 31);
  const panes: { key: SpendTab; label: string; body: ReactNode }[] = [
    { key: "task", label: "作業別", body: (
        <>
          {s.byTask.length ? (
            <table className="table">
              <tbody>
                {s.byTask.map((t) => (
                  <tr key={t.taskId}>
                    <td>
                      <a href={routeHash({ name: "work-detail", id: t.taskId })}>{t.title}</a>
                    </td>
                    <td className="num sub">{t.calls} 回</td>
                    <td className="num">{yen(t.yen)}</td>
                  </tr>
                ))}
              </tbody>
            </table>
          ) : (
            <p className="sub">作業に結びついた支出はまだありません。</p>
          )}
        </>
      ) },
    { key: "model", label: "モデル別", body: (
        <>
          {s.byModel.length ? (
            <table className="table">
              <tbody>
                {s.byModel.map((m) => (
                  <tr key={`${m.provider}/${m.model}`}>
                    <td>
                      {PROVIDERS[m.provider] ?? m.provider}
                      <div className="sub">{m.model}</div>
                    </td>
                    <td className="num sub">{m.hitRate != null ? `キャッシュ ${percent(m.hitRate)}` : ""}</td>
                    <td className="num">{yen(m.yen)}</td>
                  </tr>
                ))}
              </tbody>
            </table>
          ) : (
            <p className="sub">今月はまだ使っていません。</p>
          )}
        </>
      ) },
    { key: "day", label: "日別", body: (
        <>
          {days.length ? (
            <table className="table">
              <tbody>
                {days.map((x) => (
                  <tr key={x.day}>
                    <td>{x.day.slice(5).replace("-", "/")}</td>
                    <td className="num">{yen(x.yen)}</td>
                  </tr>
                ))}
              </tbody>
            </table>
          ) : (
            <p className="sub">まだありません。</p>
          )}
        </>
      ) },
    { key: "sub", label: "月額の契約", body: (
        <>
          <p className="sub">API とは別に払っているもの（予算の上限には入れません）。</p>
          {s.subscriptions.length > 0 && (
            <table className="table">
              <tbody>
                {s.subscriptions.map((x) => (
                  <tr key={x.id}>
                    <td>{x.name}</td>
                    <td className="num">{yen(x.monthlyYen)}</td>
                    <td className="num">
                      <button type="button" className="btn small danger" onClick={() => void removeSub(x.id, x.name)} aria-label={`${x.name} を消す`}>
                        消す
                      </button>
                    </td>
                  </tr>
                ))}
              </tbody>
            </table>
          )}
          <AddSubscription onAdded={d.reload} />
        </>
      ) },
  ];
  if (s.claudeWallet) panes.unshift({ key: "wallet", label: "Claude 財布", body: <WalletSection w={s.claudeWallet} effects={s.claudeEffects ?? []} /> });
  const current = panes.find((p) => p.key === tab) ?? panes[0];
  return (
    <div className="spend-view">
      <SpendSummary s={s} />
      <p className="sub">
        呼び出し {s.calls.toLocaleString("ja-JP")} 回
        {s.hitRate != null && `、キャッシュの命中率 ${percent(s.hitRate)}`}
        {s.refused > 0 && `、上限で断った ${s.refused} 回`}
        {s.uncounted > 0 && `、数えられなかった ${s.uncounted} 回`}。モデルの料金は Altair の料金表で数えています（DeepSeek の混む時間帯は 2 倍）。
      </p>
      <div className="tabs-inline spend-tabs" role="tablist" aria-label="支出の内訳">
        {panes.map((p) => (
          <button key={p.key} type="button" role="tab" aria-selected={current.key === p.key} className={current.key === p.key ? "on" : ""} onClick={() => setTab(p.key)}>
            {p.label}
          </button>
        ))}
      </div>
      <div className="spend-pane" role="tabpanel">
        {current.body}
      </div>
    </div>
  );
}

function AddSubscription({ onAdded }: { onAdded: () => void }) {
  const [name, setName] = useState("");
  const [monthly, setMonthly] = useState("");
  const [error, setError] = useState("");
  const submit = async (e: FormEvent) => {
    e.preventDefault();
    setError("");
    try {
      await api("/api/subscriptions", { method: "POST", body: { name: name.trim(), monthlyYen: Number(monthly), startedMs: Date.now() } });
      setName("");
      setMonthly("");
      onAdded();
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err));
    }
  };
  return (
    <form className={`inline-form${""}`} onSubmit={submit}>
      <input aria-label="契約の名前" placeholder="契約の名前" value={name} maxLength={60} onChange={(e) => setName(e.target.value)} />
      <input aria-label="月額（円）" placeholder="月額（円）" inputMode="numeric" value={monthly} onChange={(e) => setMonthly(e.target.value.replace(/\D/g, ""))} />
      <button type="submit" className="btn" disabled={!name.trim() || !monthly}>
        足す
      </button>
      {error && <p className="error">{error}</p>}
    </form>
  );
}

const USE_LABEL = { plan: "計画", upgrade: "格上げ" } as const;
const SIZE_LABEL = { small: "小さい作業（50 行未満）", large: "大きい作業", all: "全部" } as const;

/** Claude 財布（T4）：残り・今月の使い道と配分・ペース・1 円あたりの効き目。お金は帳簿の上の数字だけ */
export function WalletSection({ w, effects }: { w: ClaudeWallet; effects: ClaudeEffect[] }) {
  const ratio = w.startYen > 0 ? Math.max(0, w.balanceYen) / w.startYen : 0;
  const shown = effects.filter((e) => e.withN + e.withoutN > 0);
  return (
    <section className="section">
      <h2>Claude 財布</h2>
      {!w.enabled && <p className="sub">止めています。計画にも格上げにも Claude を使いません。</p>}
      <p>
        残りは <b>{yen(w.balanceYen)}</b> です（今月の始め {yen(w.startYen)}・使った {yen(w.spentYen)}）。
      </p>
      <div className="bar" role="img" aria-label={`残り ${percent(ratio)}`}>
        <i style={{ width: `${Math.min(100, ratio * 100)}%` }} />
      </div>
      <p className="sub">
        毎月 1 日に 1,000 円足し、余りは 3,000 円まで繰り越します（帳簿の上の数字です。クレジットは Anthropic のコンソールで買ってください）。
      </p>
      <table className="table">
        <tbody>
          <tr>
            <td>計画（{w.planShare}%）</td>
            <td className="num sub">配分 {yen(w.planBudgetYen)}</td>
            <td className="num">{yen(w.planSpentYen)}</td>
          </tr>
          <tr>
            <td>格上げ（{100 - w.planShare}%）</td>
            <td className="num sub">配分 {yen(w.upgradeBudgetYen)}</td>
            <td className="num">{yen(w.upgradeSpentYen)}</td>
          </tr>
        </tbody>
      </table>
      <p className="sub">
        使うペースは {w.pace.toFixed(1)} 倍です{w.pace > 1.2 ? "（1.2 倍を超えたので、計画には Claude を使いません）" : ""}。
        {w.fixed ? `配分は最初の 3 か月は変えません（今は ${w.monthsUsed + 1} か月目）。` : "配分は、月が替わったときに前の月の効き目から案を作り、朝に聞きます。"}
        {w.proposal && !w.proposal.decided && `今、計画の割合を ${w.proposal.planShare}% にする案を聞いています。`}
      </p>
      {shown.length > 0 && <p className="sub">通った率：計画は 1 回目の確認、格上げは格上げのあとの確認。</p>}
      {shown.length > 0 && (
        <table className="table" aria-label="1 円あたりの効き目">
          <tbody>
            {shown.map((e) => (
              <tr key={`${e.use}-${e.size}`}>
                <td>
                  {USE_LABEL[e.use]}
                  <div className="sub">{SIZE_LABEL[e.size]}</div>
                </td>
                <td className="num">
                  Claude あり {e.withN} 件・{e.withRate != null ? percent(e.withRate) : "—"}
                  <div className="sub">
                    なし {e.withoutN} 件・{e.withoutRate != null ? percent(e.withoutRate) : "—"}
                    {e.yenPerTask != null && `・1 件 ${yen(e.yenPerTask)}`}
                  </div>
                </td>
              </tr>
            ))}
          </tbody>
        </table>
      )}
    </section>
  );
}
