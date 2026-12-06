// 作業を頼む画面の「フォルダーを選ぶ」（2026-12-06 持ち主の希望。PC の窓だけ。crates/altair-core/src/work/folder.rs）。
// パスを入れて確かめると、選べるか・git か・大きさを出す。送り先（制限なし・ローカルだけ）は必ず選ばせ、既定はローカルだけ。
import { useState } from "react";
import { api } from "../lib/api";

export interface FolderChecked {
  path: string;
  name: string;
  scan: { files: number; bytes: number; capped: boolean; keyFile: string | null; git: boolean };
  large: boolean;
  registered: string | null;
}

export interface FolderChoice {
  path: string;
  destination: "local" | "open";
  confirmLarge: boolean;
  checked: FolderChecked | null;
}

export const emptyFolder = (): FolderChoice => ({ path: "", destination: "local", confirmLarge: false, checked: null });

/// 頼めるか（確かめが済み、大きければ写してよいと印を付けた）
export function folderReady(f: FolderChoice): boolean {
  return !!f.checked && f.checked.path === f.path.trim().replace(/^"|"$/g, "") && (!f.checked.large || f.confirmLarge);
}

export function FolderPicker({ value, onChange }: { value: FolderChoice; onChange: (f: FolderChoice) => void }) {
  const [error, setError] = useState("");
  const [busy, setBusy] = useState(false);
  const [sizeText, setSizeText] = useState("");
  const check = async () => {
    setBusy(true);
    setError("");
    try {
      const r = await api<{ folder: FolderChecked; sizeText: string }>("/api/folders/check", { method: "POST", body: { path: value.path } });
      setSizeText(r.sizeText);
      onChange({ ...value, path: r.folder.path, checked: r.folder, confirmLarge: false });
    } catch (e) {
      onChange({ ...value, checked: null });
      setError(e instanceof Error ? e.message : String(e));
    } finally {
      setBusy(false);
    }
  };
  const c = value.checked;
  return (
    <>
      <div className="field">
        <label htmlFor="folder-path">フォルダー</label>
        <div className="folder-row">
          <input
            id="folder-path"
            value={value.path}
            onChange={(e) => onChange({ ...value, path: e.target.value, checked: null })}
            placeholder="例：D:\work\site（エクスプローラーの「パスのコピー」をそのまま貼れます）"
          />
          <button type="button" className="btn" disabled={busy || !value.path.trim()} onClick={() => void check()}>
            {busy ? "確かめています" : "確かめる"}
          </button>
        </div>
        {error && (
          <span className="error" role="alert">
            {error}
          </span>
        )}
        {c && (
          <span className="sub" role="status">
            {c.registered
              ? "このフォルダーは登録してあるリポジトリなので、そのリポジトリの決まりで作業します。"
              : c.scan.git
                ? "git のリポジトリなので、仮に登録して worktree で作業します（終わったら登録を残すか聞きます）。"
                : `git ではないので、作業の場所に写しを作って作業します（${c.scan.files.toLocaleString()} ファイル・${sizeText}）。元のフォルダーは作業中に触らず、確認が通ったら差分を見て「反映する」で書き戻します。`}
            計画の承認は必ず通します。
          </span>
        )}
        {c?.large && (
          <label className="check">
            <input type="checkbox" checked={value.confirmLarge} onChange={(e) => onChange({ ...value, confirmLarge: e.target.checked })} />
            大きいフォルダーです（{c.scan.capped ? "20 万ファイル以上" : `${c.scan.files.toLocaleString()} ファイル`}・{sizeText}）。それでも写す
          </label>
        )}
      </div>
      {!c?.registered && (
        <fieldset className="field">
          <legend>コードの送り先</legend>
          <div className="radios">
            {(
              [
                ["local", "ローカルだけ（この PC のモデル）"],
                ["open", "制限なし（外部のモデルにも送る）"],
              ] as const
            ).map(([v, label]) => (
              <label key={v} className="radio">
                <input type="radio" name="folder-dest" value={v} checked={value.destination === v} onChange={() => onChange({ ...value, destination: v })} />
                {label}
              </label>
            ))}
          </div>
        </fieldset>
      )}
    </>
  );
}
