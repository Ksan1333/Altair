// Altair を最新にする（設定のエージェントの中。2026-12-02 ユーザーの希望「Claude Code が使えなくなったあとも入れ替えられるように」）。
// clone で git pull → npm run check → インストーラーを作る → 入れ替えて起動し直す（crates/altair-core/src/selfupdate.rs）。
// PC の窓と Vega の両方から押せる。起動し直す間はつながらないので、そのあいだも読み直して、戻ったら知らせる。
import { useEffect, useRef, useState } from "react";
import { useToast } from "../components/Toast";
import { api } from "../lib/api";
import { ago } from "../lib/format";

interface UpdateStatus {
  state:
    | ""
    | "idle"
    | "pulling"
    | "deps"
    | "checking"
    | "building"
    | "restarting"
    | "failed"
    | "uptodate";
  message: string;
  tail: string;
  startedMs: number | null;
  finishedMs: number | null;
  from: string | null;
  to: string | null;
}

interface UpdateInfo {
  version: string;
  available: boolean;
  clone: string | null;
  status: UpdateStatus;
}

const BUSY = ["pulling", "deps", "checking", "building", "restarting"];
const STEPS: [string, string][] = [
  ["pulling", "取る"],
  ["deps", "部品"],
  ["checking", "確かめる"],
  ["building", "作る"],
  ["restarting", "入れ替える"],
];

export function UpdateSettings() {
  const toast = useToast();
  const [info, setInfo] = useState<UpdateInfo | null>(null);
  const [lost, setLost] = useState(false);
  const [asking, setAsking] = useState(false);
  const [busy, setBusy] = useState(false);
  const restarting = useRef(false);

  const load = async () => {
    try {
      const i = await api<UpdateInfo>("/api/update");
      // 起動し直したあとの Altair は、様子が空から始まる
      if (restarting.current && !BUSY.includes(i.status.state)) {
        restarting.current = false;
        toast({ text: `Altair を起動し直しました（版 ${i.version}）` });
      }
      setInfo(i);
      setLost(false);
    } catch {
      if (restarting.current) setLost(true);
    }
  };

  useEffect(() => {
    void load();
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);
  const state = info?.status.state ?? "";
  const running = BUSY.includes(state) || restarting.current;
  useEffect(() => {
    if (state === "restarting") restarting.current = true;
    if (!running) return;
    const t = window.setInterval(() => void load(), 2000);
    return () => window.clearInterval(t);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [running, state]);

  const start = async (force: boolean) => {
    setBusy(true);
    setAsking(false);
    try {
      await api("/api/update", { method: "POST", body: { force } });
      await load();
    } catch (e) {
      toast({ text: e instanceof Error ? e.message : String(e) });
    } finally {
      setBusy(false);
    }
  };

  const s = info?.status;
  const stepAt = STEPS.findIndex(([k]) => k === state);
  return (
    <section className="section" aria-labelledby="h-update">
      <h3 id="h-update">Altair を最新にする</h3>
      <p className="sub">
        PC の clone で最新のコミットを取り、<code>npm run check</code>{" "}
        が通ったらインストーラーを作って入れ替え、起動し直します。数分かかり、起動し直す
        1 分ほどは Altair
        につながりません。動いている作業があるときはできません。
      </p>
      {info && !info.available ? (
        <p className="sub">
          Altair の
          clone（Documents\Claude\Altair）が見つからないので、ここからは最新にできません。
        </p>
      ) : (
        <>
          <dl className="facts">
            <dt>いまの版</dt>
            <dd>{info?.version ?? "—"}</dd>
            {s?.state && (
              <>
                <dt>様子</dt>
                <dd
                  className={state === "failed" ? "error" : undefined}
                  role="status"
                >
                  {lost ? "起動し直しています…" : s.message}
                  {s.from && s.to && s.from !== s.to && (
                    <>
                      {" "}
                      （<code>{s.from}</code> → <code>{s.to}</code>）
                    </>
                  )}
                  {s.finishedMs && !running && (
                    <span className="sub">　{ago(s.finishedMs)}</span>
                  )}
                </dd>
              </>
            )}
          </dl>
          {running && stepAt >= 0 && (
            <ol className="update-steps" aria-label="進み具合">
              {STEPS.map(([k, label], i) => (
                <li
                  key={k}
                  className={
                    i < stepAt ? "done" : i === stepAt ? "now" : undefined
                  }
                >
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
          {asking ? (
            <div className="form-actions">
              <span className="sub">
                起動し直すので、1 分ほど Altair が止まります。始めますか？
              </span>
              <button
                type="button"
                className="btn primary"
                onClick={() => void start(false)}
              >
                始める
              </button>
              <button
                type="button"
                className="btn"
                onClick={() => setAsking(false)}
              >
                やめる
              </button>
            </div>
          ) : (
            <div className="form-actions">
              <button
                type="button"
                className="btn primary"
                disabled={busy || running || !info}
                onClick={() => setAsking(true)}
              >
                {running ? "最新にしています" : "最新にする"}
              </button>
              {state === "uptodate" && (
                <button
                  type="button"
                  className="btn"
                  disabled={busy}
                  onClick={() => void start(true)}
                >
                  作り直して入れ替える
                </button>
              )}
            </div>
          )}
        </>
      )}
    </section>
  );
}
