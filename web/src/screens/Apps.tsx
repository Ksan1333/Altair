// アプリ（2026-12-07 に KsanHub と同じ見せ方にした）：KsanHub の catalog.json の一覧を、組ごとの行で出す。
// 行を押すとその場でカードに開き、説明・特徴・技術・使うのに必要なもの・詳しいことを出す（KsanHub の PC 版・Web 版の「アプリ」と同じ作り）。
// PC の窓は「開く」でアプリを起動・公開ページを開く。入れる・消す・更新は KsanHub で行う（会話の app_install でも頼める）。
import { MiniAppList } from "../components/MiniApps";
import { useState } from "react";
import { useToast } from "../components/Toast";
import { api } from "../lib/api";
import { useData } from "../lib/useData";

interface Spec {
  env: string;
  need: string;
  optional: string;
  guide: string;
}
export interface AppItem {
  id: string;
  name: string;
  tagline: string;
  color: string;
  hasIcon: boolean;
  features: string[];
  stack: string[];
  kind?: string;
  group?: string;
  installed?: boolean | null;
  url?: string | null;
  spec?: Spec;
  details?: string[];
  status?: string;
  version?: string;
  endedOn?: string;
  repo?: string;
}
interface View {
  groups: { id: string; title: string }[];
  apps: AppItem[];
  ended: AppItem[];
  reason: string | null;
}

/** 状態の札（KsanHub と同じ言葉） */
export function statusOf(a: AppItem, ended: boolean): [string, string] {
  if (ended) return [a.status || "終了", "ended"];
  switch (a.kind) {
    case "android":
      return ["Android", "android"];
    case "web":
      return ["Web（AWS）", "web"];
    case "pages":
      return ["Web（GitHub Pages）", "web"];
    case "concept":
      return ["構想", "none"];
    default:
      return ["Windows", "none"];
  }
}

/** 組に分ける（catalog の組の順。どの組にもないものは「そのほか」、終了したものは最後） */
export function grouped(v: View): { id: string; title: string; items: AppItem[]; ended: boolean }[] {
  const out = v.groups.map((g) => ({ ...g, items: v.apps.filter((a) => a.group === g.id), ended: false }));
  const rest = v.apps.filter((a) => !v.groups.some((g) => g.id === a.group));
  if (rest.length) out.push({ id: "other", title: "そのほか", items: rest, ended: false });
  if (v.ended.length) out.push({ id: "ended", title: "終了したプロジェクト", items: v.ended, ended: true });
  return out.filter((g) => g.items.length > 0);
}

function AppIcon({ a }: { a: AppItem }) {
  const [broken, setBroken] = useState(false);
  if (a.hasIcon && !broken) return <img className="app-icon" src={`/api/ksanhub/icon/${encodeURIComponent(a.id)}`} alt="" width={32} height={32} onError={() => setBroken(true)} />;
  return (
    <span className="app-icon fallback" style={{ background: a.color || "var(--accent)" }} aria-hidden="true">
      {(a.name || "?")[0]}
    </span>
  );
}

export function Apps() {
  const toast = useToast();
  const { data, error } = useData<View>("/api/ksanhub/view");
  const [open, setOpen] = useState<Set<string>>(() => new Set(location.hash.split("/")[2] ? [location.hash.split("/")[2]] : []));
  const [closed, setClosed] = useState<Set<string>>(new Set());
  const [busy, setBusy] = useState<string | null>(null);
  const flip = (set: Set<string>, id: string) => {
    const n = new Set(set);
    if (n.has(id)) n.delete(id);
    else n.add(id);
    return n;
  };
  const launch = async (a: AppItem) => {
    setBusy(a.id);
    try {
      await api(`/api/ksanhub/${encodeURIComponent(a.id)}/open`, { method: "POST" });
      toast({ text: `${a.name} を開きました` });
    } catch (e) {
      toast({ text: e instanceof Error ? e.message : String(e) });
    } finally {
      setBusy(null);
    }
  };
  /** 開くボタンを出すか（Altair 自身・入っていない・Android などは出さない） */
  const canOpen = (a: AppItem, ended: boolean) => !ended && a.id !== "altair" && (a.kind === "pages" ? !!a.url : a.installed === true);

  const groups = data ? grouped(data) : [];
  const count = data ? data.apps.filter((a) => a.kind !== "self" && a.kind !== "concept").length : 0;
  return (
    <div className="page apps-page">
      <header className="page-head">
        <div>
          <h1>アプリ</h1>
          <p className="sub">
            KsanHub の一覧です（アプリ {count} 本）。押すと説明が開きます。入れる・更新は KsanHub で行うか、会話で頼めます。
          </p>
        </div>
      </header>
      {error && (
        <p className="error" role="alert">
          {error.message}
        </p>
      )}
      <MiniAppList />
      {data?.reason && <p className="sub">{data.reason}</p>}
      {groups.map((g) => {
        const shut = closed.has(g.id);
        return (
          <section key={g.id} className="app-group">
            <button type="button" className="app-group-head" aria-expanded={!shut} onClick={() => setClosed((s) => flip(s, g.id))}>
              <svg className={`chev${shut ? " shut" : ""}`} viewBox="0 0 16 16" aria-hidden="true">
                <path d="M3.5 6l4.5 4.5L12.5 6" fill="none" stroke="currentColor" strokeWidth="1.6" strokeLinecap="round" strokeLinejoin="round" />
              </svg>
              <span className="strong">{g.title}</span>
              <span className="sub">{g.items.length}</span>
            </button>
            {!shut && (
              <ul className="app-rows">
                {g.items.map((a) => {
                  const [st, tone] = statusOf(a, g.ended);
                  const isOpen = open.has(a.id);
                  const version = g.ended ? [a.version, a.endedOn ? `${a.endedOn} に終了` : ""].filter(Boolean).join("、") : "";
                  const spec = a.spec ? ([["動く環境", a.spec.env], ["必須", a.spec.need], ["任意", a.spec.optional], ["目安", a.spec.guide]] as const).filter(([, t]) => t) : [];
                  const details = g.ended ? (a.repo ? [`リポジトリ：${a.repo}`] : []) : (a.details ?? []);
                  return (
                    <li key={a.id} className={`app-item${isOpen ? " open" : ""}${g.ended ? " ended" : ""}`}>
                      <div className="app-row">
                        <button type="button" className="app-row-main" aria-expanded={isOpen} onClick={() => setOpen((s) => flip(s, a.id))}>
                          <AppIcon a={a} />
                          <span className="app-row-text">
                            <span className="strong">{a.name}</span>
                            <span className="sub">{a.tagline}</span>
                          </span>
                          {version && <span className="sub app-version">{version}</span>}
                          <span className={`pill tone-${tone}`}>{st}</span>
                        </button>
                        {canOpen(a, g.ended) && (
                          <button type="button" className="btn" disabled={busy === a.id} onClick={() => void launch(a)}>
                            {busy === a.id ? "開いています" : "開く"}
                          </button>
                        )}
                      </div>
                      {isOpen && (
                        <div className="app-card">
                          {a.features.length > 0 && (
                            <ul className="features">
                              {a.features.map((f) => (
                                <li key={f}>{f}</li>
                              ))}
                            </ul>
                          )}
                          {a.stack.length > 0 && (
                            <ul className="stack">
                              {a.stack.map((s) => (
                                <li key={s}>{s}</li>
                              ))}
                            </ul>
                          )}
                          {spec.length > 0 && (
                            <dl className="spec">
                              <dt className="spec-title">使うのに必要なもの</dt>
                              {spec.map(([l, t]) => (
                                <div key={l} className="spec-row">
                                  <dt>{l}</dt>
                                  <dd>{t}</dd>
                                </div>
                              ))}
                            </dl>
                          )}
                          {details.length > 0 && (
                            <ul className="details">
                              {details.map((d) => (
                                <li key={d}>{d}</li>
                              ))}
                            </ul>
                          )}
                          {!g.ended && a.installed === false && <p className="sub">この PC には入っていません。KsanHub から入れられます。</p>}
                        </div>
                      )}
                    </li>
                  );
                })}
              </ul>
            )}
          </section>
        );
      })}
    </div>
  );
}
