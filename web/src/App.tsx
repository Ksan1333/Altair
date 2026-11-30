import { useEffect, useState } from "react";
import { api, type Look, type Me } from "./lib/api";
import { applyLook } from "./lib/look";

type State = { kind: "loading" } | { kind: "ready"; me: Me } | { kind: "error"; message: string };

/** M1 の土台の画面。自分が誰か（PC の窓か、ペアリングした端末か）と版だけを出す。画面の中身は M1 で作る */
export function App() {
  const [state, setState] = useState<State>({ kind: "loading" });

  useEffect(() => {
    let alive = true;
    (async () => {
      try {
        const me = await api<Me>("/api/me");
        const look = await api<Look>("/api/settings/look");
        if (!alive) return;
        applyLook(look);
        setState({ kind: "ready", me });
      } catch (e) {
        if (alive) setState({ kind: "error", message: e instanceof Error ? e.message : String(e) });
      }
    })();
    return () => {
      alive = false;
    };
  }, []);

  return (
    <main className="boot">
      <h1>Altair</h1>
      {state.kind === "loading" && <p className="sub">読み込んでいます</p>}
      {state.kind === "ready" && (
        <>
          <p>{state.me.owner ? "この PC の窓です。" : `${state.me.deviceName} からつないでいます。`}</p>
          <p className="sub">版 {state.me.version}。画面はこれから作ります。</p>
        </>
      )}
      {state.kind === "error" && (
        <p className="error" role="alert">
          {state.message}
        </p>
      )}
    </main>
  );
}
