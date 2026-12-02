// アプリ（KsanHub、2026-12-03）：この PC に入っているアプリの一覧。
// PC の窓（持ち主）はアプリを起動し、公開ページをブラウザーで開ける。Vega は一覧と公開ページのリンクだけ。
// 入れる・消す・更新はしない（catalog.json は読み取り専用。仕様書 6 章）。
import { useState } from "react";
import { useToast } from "../components/Toast";
import { api, type KsanHubApp } from "../lib/api";
import { useLive } from "../lib/live";
import { useData } from "../lib/useData";

interface Catalog {
  apps: KsanHubApp[];
  reason: string | null;
}

/** 開くボタンを出さないときの、そのアプリの状態の一言 */
function note(a: KsanHubApp): string | null {
  if (a.id === "altair") return "いま使っています";
  if (a.kind === "web") return "KsanHub から開いてください";
  if (a.kind === "android") return "Android";
  if (a.kind === "concept") return "コンセプト";
  if (a.installed === false) return "入っていません";
  return null;
}

export function Apps() {
  const live = useLive();
  const toast = useToast();
  const { data, error, reload } = useData<Catalog>("/api/ksanhub");
  const [busy, setBusy] = useState<string | null>(null);

  const open = async (a: KsanHubApp) => {
    setBusy(a.id);
    try {
      await api(`/api/ksanhub/${encodeURIComponent(a.id)}/open`, { method: "POST" });
    } catch (e) {
      toast({ text: e instanceof Error ? e.message : String(e) });
      reload();
    } finally {
      setBusy(null);
    }
  };

  const action = (a: KsanHubApp) => {
    // PC の窓（持ち主）は、PC のアプリと公開ページを開ける（Altair 自身は除く）
    if (!live.vega && a.id !== "altair" && (a.kind === "pages" || a.installed === true)) {
      return (
        <button type="button" className="btn" disabled={busy === a.id} onClick={() => void open(a)}>
          開く
        </button>
      );
    }
    // Vega は公開ページだけ、リンクで開く
    if (live.vega && a.kind === "pages" && a.url) {
      return (
        <a className="btn" href={a.url} target="_blank" rel="noreferrer">
          開く
        </a>
      );
    }
    const n = note(a);
    return n ? <span className="sub">{n}</span> : null;
  };

  return (
    <div className="page">
      <header className="page-head">
        <div>
          <h1>アプリ</h1>
          <p className="sub">
            {live.vega
              ? "この PC に入っている KsanHub のアプリです。公開ページはここから開けます。"
              : "この PC に入っている KsanHub のアプリです。PC のアプリは起動し、公開ページはブラウザーで開きます。"}
          </p>
        </div>
      </header>
      {error ? (
        <p className="error" role="alert">
          {error instanceof Error ? error.message : String(error)}
        </p>
      ) : !data ? (
        <p className="sub">読んでいます…</p>
      ) : data.reason ? (
        <p className="sub">{data.reason}</p>
      ) : data.apps.length === 0 ? (
        <p className="sub">アプリはありません。</p>
      ) : (
        <ul className="rows notices">
          {data.apps.map((a) => (
            <li key={a.id}>
              <div className="row-link">
                <span className="row-main">
                  <span className="strong">{a.name}</span>
                  {a.description && <span className="sub">{a.description}</span>}
                </span>
              </div>
              {action(a)}
            </li>
          ))}
        </ul>
      )}
    </div>
  );
}
