// Altair を Release する（設定のエージェントの中、「Altair を最新にする」の下。2026-12-06 持ち主の希望）。
// PC の窓だけで押せる。押すと内容（今の版・次の版・CHANGELOG の [Unreleased]・インストーラー名）を出して確かめ、
// clone が main の最新で clean か → npm run check → 版を上げてコミット → NSIS を作る → タグ・push・gh release create を
// この PC で順に行う（crates/altair-core/src/release.rs。GitHub Actions は使わない）。
import { useEffect, useState } from "react";
import { Markdown } from "../components/Markdown";
import { Modal } from "../components/Modal";
import { useToast } from "../components/Toast";
import { api } from "../lib/api";
import { ago } from "../lib/format";

type Bump = "patch" | "minor" | "major";

interface ReleaseStatus {
  state: "" | "idle" | "checking_clone" | "checking" | "bumping" | "building" | "publishing" | "done" | "failed";
  message: string;
  tail: string;
  version: string | null;
  url: string | null;
  startedMs: number | null;
  finishedMs: number | null;
}

interface ReleaseInfo {
  available: boolean;
  preview: { current: string; next: string; tag: string; installer: string; unreleased: string } | null;
  status: ReleaseStatus;
}

const BUSY = ["checking_clone", "checking", "bumping", "building", "publishing"];
export const RELEASE_STEPS: [string, string][] = [
  ["checking_clone", "clone"],
  ["checking", "確かめる"],
  ["bumping", "版を上げる"],
  ["building", "作る"],
  ["publishing", "公開する"],
];
const BUMPS: [Bump, string][] = [
  ["patch", "パッチ"],
  ["minor", "マイナー"],
  ["major", "メジャー"],
];

export function ReleaseSettings() {
  const toast = useToast();
  const [bump, setBump] = useState<Bump>("patch");
  const [info, setInfo] = useState<ReleaseInfo | null>(null);
  const [error, setError] = useState("");
  const [asking, setAsking] = useState(false);
  const [sending, setSending] = useState(false);

  const load = async (b: Bump = bump) => {
    try {
      setInfo(await api<ReleaseInfo>(`/api/release?bump=${b}`));
      setError("");
    } catch (e) {
      setError(e instanceof Error ? e.message : String(e));
    }
  };
  useEffect(() => {
    void load(bump);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [bump]);
  const s = info?.status;
  const state = s?.state ?? "";
  const running = BUSY.includes(state);
  useEffect(() => {
    if (!running) return;
    const t = window.setInterval(() => void load(), 2000);
    return () => window.clearInterval(t);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [running]);

  const p = info?.preview;
  const start = async () => {
    if (!p) return;
    setSending(true);
    try {
      await api("/api/release", { method: "POST", body: { bump, version: p.next } });
      setAsking(false);
      await load();
    } catch (e) {
      toast({ text: e instanceof Error ? e.message : String(e) });
    } finally {
      setSending(false);
    }
  };
  const stepAt = RELEASE_STEPS.findIndex(([k]) => k === state);

  return (
    <section className="section" aria-labelledby="h-release">
      <h3 id="h-release">Release する</h3>
      <p className="sub">
        clone が main の最新でコミットしていない変更がないことを確かめ、<code>npm run check</code> が通ったら版を上げてコミットし、インストーラーを作って、タグ・push・GitHub の Release まで行います。全部この PC で行い、GitHub Actions は使いません。数分かかります。
      </p>
      {info && !info.available ? (
        <p className="sub">Altair の clone（Documents\Claude\Altair）が見つからないので、ここからは Release できません。</p>
      ) : (
        <>
          {error && (
            <p className="error" role="alert">
              {error}
            </p>
          )}
          <dl className="facts">
            <dt>今の版</dt>
            <dd>{p?.current ?? "—"}</dd>
            <dt>次の版</dt>
            <dd>
              <div className="radios" role="radiogroup" aria-label="版の上げ方">
                {BUMPS.map(([v, label]) => (
                  <label key={v} className="radio">
                    <input type="radio" name="release-bump" value={v} checked={bump === v} disabled={running} onChange={() => setBump(v)} />
                    {label}
                  </label>
                ))}
              </div>
              {p && <strong>{p.next}</strong>}
            </dd>
            {s?.state && (
              <>
                <dt>様子</dt>
                <dd className={state === "failed" ? "error" : undefined} role="status">
                  {s.message}
                  {s.url && (
                    <>
                      {" "}
                      <a href={s.url} target="_blank" rel="noreferrer">
                        Release を開く
                      </a>
                    </>
                  )}
                  {s.finishedMs && !running && <span className="sub">　{ago(s.finishedMs)}</span>}
                </dd>
              </>
            )}
          </dl>
          {running && stepAt >= 0 && (
            <ol className="update-steps" aria-label="Release の進み具合">
              {RELEASE_STEPS.map(([k, label], i) => (
                <li key={k} className={i < stepAt ? "done" : i === stepAt ? "now" : undefined}>
                  {label}
                </li>
              ))}
            </ol>
          )}
          {state === "failed" && s?.tail && (
            <details className="update-tail">
              <summary>出力の終わり</summary>
              <pre>{s.tail}</pre>
            </details>
          )}
          <div className="form-actions">
            <button type="button" className="btn primary" disabled={running || !p || !p.unreleased} onClick={() => setAsking(true)}>
              {running ? "Release しています" : "Release する"}
            </button>
            {p && !p.unreleased && <span className="sub">CHANGELOG の [Unreleased] が空なので、Release するものがありません。</span>}
          </div>
        </>
      )}
      {asking && p && (
        <Modal title={`Altair ${p.next} を Release する`} onClose={() => setAsking(false)} wide>
          <dl className="facts">
            <dt>今の版</dt>
            <dd>{p.current}</dd>
            <dt>次の版</dt>
            <dd>
              {p.next}（タグ <code>{p.tag}</code>）
            </dd>
            <dt>インストーラー</dt>
            <dd>
              <code>{p.installer}</code>
            </dd>
          </dl>
          <h4>CHANGELOG の [Unreleased]（Release の本文になります）</h4>
          <div className="release-notes">
            <Markdown text={p.unreleased} />
          </div>
          <p className="sub">押すと、確認が通ったあと版を上げたコミット・タグを main に push し、GitHub に Release を作ります。途中で落ちたら、そこで止めて理由を出します。</p>
          <div className="form-actions">
            <button type="button" className="btn primary" disabled={sending} onClick={() => void start()}>
              {sending ? "始めています" : "Release する"}
            </button>
            <button type="button" className="btn" onClick={() => setAsking(false)}>
              やめる
            </button>
          </div>
        </Modal>
      )}
    </section>
  );
}
