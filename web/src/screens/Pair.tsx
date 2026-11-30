// Vega のペアリング（まだつながっていない端末で開いたとき）。PC の Altair の設定に出る 6 桁の番号と、端末の名前を入れる。
import { useState, type FormEvent } from "react";
import { api } from "../lib/api";

export function Pair({ onPaired }: { onPaired: () => void }) {
  const [code, setCode] = useState("");
  const [name, setName] = useState("");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");

  const submit = async (e: FormEvent) => {
    e.preventDefault();
    setBusy(true);
    setError("");
    try {
      await api("/api/pair", { method: "POST", body: { code: code.trim(), name: name.trim() } });
      onPaired();
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err));
    } finally {
      setBusy(false);
    }
  };

  const ok = /^\d{6}$/.test(code.trim()) && name.trim().length > 0;
  return (
    <main className="pair">
      <div className="pair-head">
        <img src="/icons/vega-b-192.png" width={48} height={48} alt="" />
        <h1>Vega</h1>
      </div>
      <p>この端末を PC の Altair とつなぎます。PC の Altair の「設定 › 端末と Vega」で「番号を出す」を押し、出た 6 桁の番号を入れてください（5 分のあいだ使えます）。</p>
      <form onSubmit={submit} className="form">
        <label className="field">
          <span>6 桁の番号</span>
          <input inputMode="numeric" autoComplete="one-time-code" maxLength={6} value={code} onChange={(e) => setCode(e.target.value.replace(/\D/g, ""))} className="code-input" autoFocus />
        </label>
        <label className="field">
          <span>この端末の名前</span>
          <input value={name} maxLength={40} onChange={(e) => setName(e.target.value)} placeholder="[端末名]" />
          <span className="sub">あとで端末の一覧に出ます。</span>
        </label>
        {error && (
          <p className="error" role="alert">
            {error}
          </p>
        )}
        <button type="submit" className="btn primary wide" disabled={!ok || busy}>
          {busy ? "つないでいます" : "つなぐ"}
        </button>
      </form>
    </main>
  );
}
