// アーティファクト（仕様書 5 章「アーティファクト」）：返事の中のカードと、中身を動かす面。
// 中身は iframe（sandbox="allow-scripts"）で /api/artifacts/{id}/{版}/view を開く。サーバーも CSP の sandbox を付けるので、
// 中身のスクリプトは Altair の画面・Cookie・API に触れられず、外へも通信できない。
// PC は会話の右に並べ、Vega は画面いっぱいに重ねる。
import { saveAsApp } from "./MiniApps";
import { useEffect, useRef, useState } from "react";
import { api } from "../lib/api";
import { fileName, kindLabel, type Artifact } from "../lib/artifact";
import { Icon } from "./Icon";
import { useToast } from "./Toast";

/** 返事の中のカード（押すと開く） */
/** 会話の中に出してよい高さ（窓の高さの半分。2026-12-08 持ち主「画面の半分程度だったらチャットに載せる」） */
export function fitsInline(height: number, viewport: number): boolean {
  return height > 0 && height <= viewport * 0.5;
}

/** 会話の中のアーティファクト：中身が窓の半分に収まればその場に出し、大きければカードにする（押すと右に開く） */
export function ArtifactInline({ artifact, version, open, onOpen }: { artifact?: Artifact; version: number; open: boolean; onOpen: () => void }) {
  const frame = useRef<HTMLIFrameElement>(null);
  const [height, setHeight] = useState(0);
  const [big, setBig] = useState(false);
  const v = artifact?.versions.find((x) => x.version === version);
  const usable = !!artifact && !!v?.complete;
  useEffect(() => {
    if (!usable) return;
    const on = (e: MessageEvent) => {
      if (e.source !== frame.current?.contentWindow) return;
      const h = Number((e.data as { altairHeight?: unknown } | null)?.altairHeight);
      if (!Number.isFinite(h)) return;
      if (fitsInline(h, window.innerHeight)) {
        setHeight(h);
        setBig(false);
      } else setBig(true);
    };
    window.addEventListener("message", on);
    return () => window.removeEventListener("message", on);
  }, [usable]);
  if (!usable || big || open) return <ArtifactCard artifact={artifact} version={version} open={open} onOpen={onOpen} />;
  const base = `/api/artifacts/${encodeURIComponent(artifact.id)}/${version}`;
  return (
    <div className={`artifact-inline${height ? "" : " measuring"}`}>
      <iframe ref={frame} src={`${base}/view`} sandbox="allow-scripts" title={artifact.title} referrerPolicy="no-referrer" style={{ height: height || 1 }} />
      {height > 0 && (
        <button type="button" className="link artifact-inline-open" onClick={onOpen}>
          <Icon name="artifact" size={14} /> {artifact.title}（右に開く）
        </button>
      )}
      {!height && <ArtifactCard artifact={artifact} version={version} open={open} onOpen={onOpen} />}
    </div>
  );
}

export function ArtifactCard({ artifact, version, open, onOpen }: { artifact?: Artifact; version: number; open: boolean; onOpen: () => void }) {
  const v = artifact?.versions.find((x) => x.version === version);
  const latest = artifact ? Math.max(...artifact.versions.map((x) => x.version)) : version;
  return (
    <button type="button" className={`artifact-card${open ? " on" : ""}`} onClick={onOpen} disabled={!artifact} aria-pressed={open}>
      <Icon name="artifact" size={20} />
      <span className="artifact-card-main">
        <span className="strong">{artifact?.title ?? "消されたアーティファクト"}</span>
        <span className="sub">
          {artifact ? `${kindLabel(artifact.kind)}　版 ${version}${version < latest ? `（最新は版 ${latest}）` : ""}` : ""}
          {v && !v.complete ? "　途中で切れました" : ""}
        </span>
      </span>
      <span className="artifact-card-open">{open ? "開いています" : "開く"}</span>
    </button>
  );
}

/** 書いている途中のカード（中身の代わりに行の数） */
export function ArtifactDraft({ title, lines, closed, edit }: { title: string; lines: number; closed: boolean; edit?: boolean }) {
  return (
    <div className="artifact-card draft" role="status">
      <Icon name="artifact" size={20} />
      <span className="artifact-card-main">
        <span className="strong">{title || "アーティファクト"}</span>
        <span className="sub">{closed ? "書き終えました。残しています…" : edit ? `一部を直しています…（${lines} 行）` : `書いています…（${lines} 行）`}</span>
      </span>
    </div>
  );
}

export function ArtifactPanel({ artifact, version, onVersion, onClose }: { artifact: Artifact; version: number; onVersion: (v: number) => void; onClose: () => void }) {
  const toast = useToast();
  const [tab, setTab] = useState<"view" | "code">("view");
  const [code, setCode] = useState<string | null>(null);
  const [reload, setReload] = useState(0);
  const base = `/api/artifacts/${encodeURIComponent(artifact.id)}/${version}`;
  const v = artifact.versions.find((x) => x.version === version);

  useEffect(() => {
    setCode(null);
  }, [artifact.id, version]);

  const asApp = async () => {
    try {
      const r = await saveAsApp(artifact.id, artifact.title);
      toast({ text: r.already ? "もうアプリとして保存してあります" : "アプリの画面の「自分で作ったアプリ」に並べました" });
    } catch (e) {
      toast({ text: e instanceof Error ? e.message : String(e) });
    }
  };

  const body = async (): Promise<string> => {
    if (code != null) return code;
    const r = await api<{ body: string }>(base);
    setCode(r.body);
    return r.body;
  };

  useEffect(() => {
    if (tab === "code") body().catch((e: unknown) => toast({ text: e instanceof Error ? e.message : String(e) }));
  }, [tab, base]);

  // Esc で閉じる
  useEffect(() => {
    const on = (e: KeyboardEvent) => {
      if (e.key === "Escape" && !e.defaultPrevented) onClose();
    };
    window.addEventListener("keydown", on);
    return () => window.removeEventListener("keydown", on);
  }, [onClose]);

  const copy = () =>
    body()
      .then((t) => navigator.clipboard.writeText(t))
      .then(() => toast({ text: "コードをコピーしました" }))
      .catch((e: unknown) => toast({ text: e instanceof Error ? e.message : String(e) }));
  const save = () =>
    body()
      .then((t) => {
        const url = URL.createObjectURL(new Blob([t], { type: artifact.kind === "svg" ? "image/svg+xml" : "text/html" }));
        const a = document.createElement("a");
        a.href = url;
        a.download = fileName(artifact.title, artifact.kind, version);
        a.click();
        setTimeout(() => URL.revokeObjectURL(url), 10_000);
      })
      .catch((e: unknown) => toast({ text: e instanceof Error ? e.message : String(e) }));

  return (
    <section className={`artifact-panel${""}`} aria-label={`アーティファクト「${artifact.title}」`}>
      <header className="artifact-head">
        <button type="button" className="btn icon" onClick={onClose} aria-label="閉じる" title="閉じる（Esc）">
          <Icon name="back" />
        </button>
        <div className="artifact-title">
          <h2>{artifact.title}</h2>
          <span className="sub">
            {kindLabel(artifact.kind)}
            {v && !v.complete ? "・途中で切れました" : ""}
          </span>
        </div>
        {artifact.versions.length > 1 && (
          <select aria-label="版" value={version} onChange={(e) => onVersion(Number(e.target.value))}>
            {artifact.versions.map((x) => (
              <option key={x.version} value={x.version}>
                版 {x.version}
              </option>
            ))}
          </select>
        )}
      </header>
      <div className="artifact-bar">
        <div className="tabs-inline artifact-tabs" role="tablist" aria-label="見せ方">
          <button type="button" role="tab" aria-selected={tab === "view"} className={tab === "view" ? "on" : undefined} onClick={() => setTab("view")}>
            表示
          </button>
          <button type="button" role="tab" aria-selected={tab === "code"} className={tab === "code" ? "on" : undefined} onClick={() => setTab("code")}>
            コード
          </button>
        </div>
        <div className="artifact-actions">
          {tab === "view" && (
            <button type="button" className="btn" onClick={() => setReload((n) => n + 1)} title="はじめの状態から動かし直す">
              やり直す
            </button>
          )}
          <button type="button" className="btn" onClick={() => void copy()}>
            <Icon name="copy" /> コピー
          </button>
          <button type="button" className="btn" onClick={() => void save()}>
            保存
          </button>
          {artifact.kind === "html" && (
            <button type="button" className="btn" onClick={() => void asApp()} title="アプリの画面に並べて、いつでも開けるようにする">
              アプリとして保存
            </button>
          )}
        </div>
      </div>
      <div className="artifact-body">
        {tab === "view" ? (
          <iframe key={`${base}-${reload}`} src={`${base}/view`} sandbox="allow-scripts" title={artifact.title} referrerPolicy="no-referrer" />
        ) : (
          <pre className="artifact-code">
            <code>{code ?? "読んでいます…"}</code>
          </pre>
        )}
      </div>
    </section>
  );
}
