// Altair 専用のブラウザ（2026-12-08）：ログイン用に窓を開く・操作の許可を選ぶ。本体は crates/altair-core/src/browser.rs
import { useState } from "react";
import { api } from "../lib/api";
import { useData } from "../lib/useData";
import { useToast } from "./Toast";

type Mode = "deny" | "confirm" | "allow";
const MODES: { id: Mode; label: string; note: string }[] = [
  { id: "deny", label: "させない", note: "読むだけ。押す・入れる・送るはしません" },
  { id: "confirm", label: "毎回確認する", note: "操作の前に、画面と声で確かめます" },
  { id: "allow", label: "いつでも許す", note: "確かめずに操作します（購入・送信などに気をつけて）" },
];

export function BrowserPanel() {
  const toast = useToast();
  const d = useData<{ config?: { browserWrite?: Mode } }>("/api/tools");
  const mode = d.data?.config?.browserWrite ?? "deny";
  const [url, setUrl] = useState("https://jp.mercari.com/");
  const fail = (e: unknown) => toast({ text: e instanceof Error ? e.message : String(e) });
  const open = () =>
    api("/api/browser/open", { method: "POST", body: { url } })
      .then(() => toast({ text: "ログイン用の窓を開きました。ログインしたら窓を閉じてください" }))
      .catch(fail);
  const setMode = (m: Mode) => api("/api/browser/mode", { method: "PUT", body: { write: m } }).then(d.reload).catch(fail);
  return (
    <section className="section">
      <h3>ブラウザ</h3>
      <p className="sub">
        Altair 専用のブラウザ（この PC の Edge。ふだんの Edge とはログインを分けています）でページを読みます。ログインが要るサイトは、ここで窓を開いてログインしてから閉じてください。窓が開いている間は、Altair はブラウザを使えません。
      </p>
      <div className="browser-open">
        <input aria-label="開く URL" value={url} onChange={(e) => setUrl(e.target.value)} />
        <button type="button" className="btn" disabled={!url.trim()} onClick={() => void open()}>
          ログイン用に開く
        </button>
      </div>
      <fieldset className="browser-mode">
        <legend>押す・入れる・送るの操作</legend>
        {MODES.map((m) => (
          <label key={m.id} className="radio">
            <input type="radio" name="browser-mode" checked={mode === m.id} onChange={() => void setMode(m.id)} />
            <span>
              {m.label}
              <span className="sub">　{m.note}</span>
            </span>
          </label>
        ))}
      </fieldset>
    </section>
  );
}
