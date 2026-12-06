// 決まった段階の手順（設定のエージェントの中。2026-12-06 持ち主の希望。crates/altair-core/src/work/steps.rs）。
// 段階（始め・実装のあと・終わり）・種類（Altair が回す／エージェントに頼む）・頼む文・入れる/外すを並べ、
// 足す・直す・並べ替える・外す（リポジトリごとにも）。変えるのは PC の窓だけで、Vega では見るだけ。
import { useEffect, useState } from "react";
import { useToast } from "../components/Toast";
import { api } from "../lib/api";
import { useLive } from "../lib/live";
import type { Repo } from "../lib/types";
import { useData } from "../lib/useData";

export interface Step {
  id: string;
  name: string;
  stage: "start" | "after_impl" | "end";
  kind: "altair" | "agent";
  action: string;
  text: string;
  enabled: boolean;
}
export interface Steps {
  list: Step[];
  repoOff: Record<string, string[]>;
}

/** あいまいな頼みは、計画の前に 1 問だけ聞く（T1。2026-12-06） */
export function AskFirstSetting() {
  const live = useLive();
  const toast = useToast();
  const { data, reload } = useData<{ askFirst: boolean }>("/api/work/ask-first");
  const save = (v: boolean) =>
    api("/api/work/ask-first", { method: "PUT", body: { askFirst: v } })
      .then(() => toast({ text: v ? "あいまいな頼みは、計画の前に 1 問だけ聞きます" : "計画の前に聞くのをやめました" }))
      .catch((e: unknown) => toast({ text: e instanceof Error ? e.message : String(e) }))
      .finally(reload);
  return (
    <section className="section" aria-labelledby="h-ask-first">
      <h3 id="h-ask-first">頼みがあいまいなとき</h3>
      <label className="radio">
        <input type="checkbox" checked={data?.askFirst ?? true} disabled={live.vega || !data} onChange={(e) => void save(e.target.checked)} />
        計画の前に 1 問だけ聞く
      </label>
      <p className="sub">「直して」「いい感じに」のような短い・あいまいな頼みは、計画を省く設定でも計画を書かせ、その前にエージェントが選択肢つきで 1 問だけ聞きます。答えは作業の「やりとり」と承認の一覧で返せます。</p>
    </section>
  );
}

export const STAGES: [Step["stage"], string][] = [
  ["start", "始め"],
  ["after_impl", "実装のあと"],
  ["end", "終わり"],
];
const ACTIONS: [string, string][] = [
  ["rebase", "既定のブランチの最新を取り込む"],
  ["check", "テスト（確認のコマンド）を回す"],
];

/// 一覧の中で 1 つ動かす（上へ -1・下へ +1）
export function moveStep(list: Step[], i: number, by: number): Step[] {
  const j = i + by;
  if (j < 0 || j >= list.length) return list;
  const out = list.slice();
  [out[i], out[j]] = [out[j], out[i]];
  return out;
}

/// そのリポジトリで外すかを切り替える
export function toggleRepoOff(off: Record<string, string[]>, repoId: string, stepId: string): Record<string, string[]> {
  const cur = off[repoId] ?? [];
  const next = cur.includes(stepId) ? cur.filter((x) => x !== stepId) : [...cur, stepId];
  const out = { ...off };
  if (next.length) out[repoId] = next;
  else delete out[repoId];
  return out;
}

export function StepsSettings() {
  const live = useLive();
  const toast = useToast();
  const readOnly = live.vega;
  const loaded = useData<{ steps: Steps }>("/api/steps");
  const repos = useData<{ repos: Repo[] }>("/api/repos").data?.repos ?? [];
  const [steps, setSteps] = useState<Steps | null>(null);
  const [dirty, setDirty] = useState(false);
  const [saving, setSaving] = useState(false);
  useEffect(() => {
    if (loaded.data && !dirty) setSteps(loaded.data.steps);
  }, [loaded.data, dirty]);

  const change = (next: Steps) => {
    setSteps(next);
    setDirty(true);
  };
  const edit = (i: number, patch: Partial<Step>) => steps && change({ ...steps, list: steps.list.map((s, k) => (k === i ? { ...s, ...patch } : s)) });
  const add = () =>
    steps &&
    change({
      ...steps,
      list: [...steps.list, { id: `mine-${Date.now().toString(36)}`, name: "新しい手順", stage: "end", kind: "agent", action: "", text: "", enabled: true }],
    });
  const save = async () => {
    if (!steps) return;
    setSaving(true);
    try {
      const r = await api<{ steps: Steps }>("/api/steps", { method: "PUT", body: steps });
      setSteps(r.steps);
      setDirty(false);
      toast({ text: "決まった手順を保存しました" });
    } catch (e) {
      toast({ text: e instanceof Error ? e.message : String(e) });
    } finally {
      setSaving(false);
    }
  };

  return (
    <section className="section" aria-labelledby="h-steps">
      <h3 id="h-steps">決まった手順</h3>
      <p className="sub">
        作業の決まった段階で、決まった手順を自動で回します。段階は、始め（worktree を作った直後・計画の前）・実装のあと（エージェントが変更を終えた直後・確認のコマンドの前）・終わり（確認が通ったあと・取り込みの前）。種類は、Altair が回す（モデルは使わない）とエージェントに頼む（文で頼み、終わるまで待つ）。段階ごとに、この並びの順で回します（始めでは Altair が回すものを先に回します）。エージェントに頼む手順のお金も作業の上限に数え、結果は作業の「やりとり」に出ます。終わりの手順で直したら、もう一度テストを回してから取り込みます。
      </p>
      {!steps ? (
        <p className="sub">読んでいます…</p>
      ) : (
        <>
          <ol className="steps-list">
            {steps.list.map((s, i) => {
              const builtin = s.id.startsWith("builtin-");
              return (
                <li key={s.id} className={`steps-item${s.enabled ? "" : " off"}`}>
                  <div className="steps-head">
                    <label className="check steps-on">
                      <input type="checkbox" checked={s.enabled} disabled={readOnly} onChange={(e) => edit(i, { enabled: e.target.checked })} />
                      入れる
                    </label>
                    <input className="steps-name" aria-label="手順の名前" value={s.name} disabled={readOnly} onChange={(e) => edit(i, { name: e.target.value })} />
                    {!readOnly && (
                      <span className="steps-move">
                        <button type="button" className="btn small" aria-label={`「${s.name}」を上へ`} disabled={i === 0} onClick={() => change({ ...steps, list: moveStep(steps.list, i, -1) })}>
                          ↑
                        </button>
                        <button type="button" className="btn small" aria-label={`「${s.name}」を下へ`} disabled={i === steps.list.length - 1} onClick={() => change({ ...steps, list: moveStep(steps.list, i, 1) })}>
                          ↓
                        </button>
                        {!builtin && (
                          <button type="button" className="btn small" onClick={() => change({ ...steps, list: steps.list.filter((_, k) => k !== i) })}>
                            消す
                          </button>
                        )}
                      </span>
                    )}
                  </div>
                  <div className="steps-fields">
                    <label className="field">
                      <span>段階</span>
                      <select value={s.stage} disabled={readOnly} onChange={(e) => edit(i, { stage: e.target.value as Step["stage"] })}>
                        {STAGES.map(([v, l]) => (
                          <option key={v} value={v}>
                            {l}
                          </option>
                        ))}
                      </select>
                    </label>
                    <label className="field">
                      <span>種類</span>
                      <select value={s.kind} disabled={readOnly || builtin} onChange={(e) => edit(i, { kind: e.target.value as Step["kind"], action: e.target.value === "altair" ? "rebase" : "" })}>
                        <option value="altair">Altair が回す</option>
                        <option value="agent">エージェントに頼む</option>
                      </select>
                    </label>
                    {s.kind === "altair" ? (
                      <label className="field">
                        <span>中身</span>
                        <select value={s.action} disabled={readOnly || builtin} onChange={(e) => edit(i, { action: e.target.value })}>
                          {ACTIONS.map(([v, l]) => (
                            <option key={v} value={v}>
                              {l}
                            </option>
                          ))}
                        </select>
                      </label>
                    ) : (
                      <label className="field steps-text">
                        <span>頼む文</span>
                        <textarea rows={3} value={s.text} disabled={readOnly} onChange={(e) => edit(i, { text: e.target.value })} />
                      </label>
                    )}
                  </div>
                  {repos.length > 0 && (
                    <details className="steps-repos">
                      <summary className="sub">リポジトリごとに外す{Object.entries(steps.repoOff).some(([, v]) => v.includes(s.id)) ? "（外しているものあり）" : ""}</summary>
                      {repos.map((r) => (
                        <label key={r.id} className="check">
                          <input
                            type="checkbox"
                            checked={!(steps.repoOff[r.id] ?? []).includes(s.id)}
                            disabled={readOnly}
                            onChange={() => change({ ...steps, repoOff: toggleRepoOff(steps.repoOff, r.id, s.id) })}
                          />
                          {r.name} で回す
                        </label>
                      ))}
                    </details>
                  )}
                </li>
              );
            })}
          </ol>
          {readOnly ? (
            <p className="sub">変えるのは PC の窓からだけです。</p>
          ) : (
            <div className="form-actions">
              <button type="button" className="btn" onClick={add}>
                手順を足す
              </button>
              <button type="button" className="btn primary" disabled={!dirty || saving} onClick={() => void save()}>
                {saving ? "保存しています" : "保存する"}
              </button>
              {dirty && (
                <button
                  type="button"
                  className="btn"
                  onClick={() => {
                    setDirty(false);
                    loaded.reload();
                  }}
                >
                  変更をやめる
                </button>
              )}
            </div>
          )}
        </>
      )}
    </section>
  );
}
