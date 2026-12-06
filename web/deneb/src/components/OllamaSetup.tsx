/**
 * Ollama を入れるボタンと進み具合（Iori・Notoha・Kiln に同じファイルを置いている。直すときは 3 つをそろえる）。
 * 実際に取るのは Rust 側（tool_install.rs）で、公式の配布元（GitHub Releases）の OllamaSetup.exe だけ。
 * SHA-256 を確かめてから、画面なしで入れる（ユーザー単位。管理者権限は要らない）。入れ終わると Ollama が起動する。
 */
import { useEffect, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";

interface Progress {
  stage: "download" | "verify" | "extract" | "install";
  done: number;
  total: number;
}

interface Status {
  installed: boolean;
  installing: boolean;
}

const size = (n: number) => (n >= 1024 ** 3 ? `${(n / 1024 ** 3).toFixed(1)} GB` : `${Math.round(n / 1024 ** 2)} MB`);

function progressText(p: Progress | null): string {
  if (!p) return "配布元を確かめています…";
  if (p.stage === "download") return `取っています… ${size(p.done)} / ${size(p.total)}`;
  if (p.stage === "verify") return "配布元の情報と照らし合わせています…";
  return "入れています…（数分かかることがあります）";
}

/** Ollama が入っているか（動いているかは各アプリがつないで確かめる） */
export const ollamaInstalled = () =>
  invoke<Status>("ollama_setup_status")
    .then((s) => s.installed)
    .catch(() => false);

interface Props {
  /** 入れ終わったとき（つなぎ直しなど） */
  onDone?: () => void;
  /** ボタンの下に出す説明 */
  note?: string;
  /** ボタンのクラス（各アプリの見た目に合わせる） */
  buttonClass?: string;
  /** 説明の文のクラス */
  hintClass?: string;
}

export function OllamaSetup({ onDone, note, buttonClass = "btn", hintClass = "hint" }: Props) {
  const [latest, setLatest] = useState<{ version: string; bytes: number } | null>(null);
  const [busy, setBusy] = useState(false);
  const [progress, setProgress] = useState<Progress | null>(null);
  const [error, setError] = useState("");
  const [done, setDone] = useState("");

  useEffect(() => {
    invoke<{ version: string; bytes: number }>("ollama_setup_latest")
      .then(setLatest)
      .catch(() => setLatest(null));
    // 画面を開き直したとき、入れている最中ならそのまま進み具合を出す
    invoke<Status>("ollama_setup_status")
      .then((s) => setBusy(s.installing))
      .catch(() => {});
  }, []);

  useEffect(() => {
    if (!busy) return;
    const un = listen<Progress>("ollama-setup", (e) => setProgress(e.payload));
    return () => {
      void un.then((f) => f());
    };
  }, [busy]);

  async function install() {
    setBusy(true);
    setError("");
    setDone("");
    setProgress(null);
    try {
      const version = await invoke<string>("ollama_setup_install");
      setDone(`Ollama ${version} を入れました`);
      onDone?.();
    } catch (e) {
      setError(String(e));
    } finally {
      setBusy(false);
      setProgress(null);
    }
  }

  return (
    <div className="ollama-setup" style={{ display: "flex", flexDirection: "column", gap: 4 }}>
      {busy ? (
        <>
          <div style={{ display: "flex", alignItems: "center", gap: 8 }}>
            <span className={hintClass} style={{ flex: 1 }}>
              {progressText(progress)}
            </span>
            {progress?.stage === "download" && (
              <button className={buttonClass} onClick={() => void invoke("ollama_setup_cancel")}>
                やめる
              </button>
            )}
          </div>
          {progress?.stage === "download" && progress.total > 0 && (
            <progress max={progress.total} value={progress.done} style={{ width: "100%" }} />
          )}
        </>
      ) : (
        <>
          <div style={{ display: "flex", alignItems: "center", gap: 8 }}>
            <button className={buttonClass} onClick={() => void install()}>
              Ollama を入れる{latest ? `（${latest.version}・${size(latest.bytes)}）` : ""}
            </button>
            {done && <span className={hintClass}>{done}</span>}
          </div>
          {note && <p className={hintClass}>{note}</p>}
        </>
      )}
      {error && (
        <p className={hintClass} role="alert" style={{ color: "var(--ollama-setup-error, #e5484d)" }}>
          {error}
        </p>
      )}
    </div>
  );
}
