// Tauri の @tauri-apps/plugin-dialog の代わり。Altair の内蔵サーバーが PC に Windows の標準のファイルのダイアログを出し、選んだパスを返す。
// Deneb の画面は選んだパスを命令に渡す作りなので、パスで返せば画面はそのまま動く（どちらも同じ PC の中）。

interface Filter {
  name: string;
  extensions: string[];
}

export interface OpenDialogOptions {
  multiple?: boolean;
  directory?: boolean;
  title?: string;
  filters?: Filter[];
  defaultPath?: string;
}

export interface SaveDialogOptions {
  title?: string;
  filters?: Filter[];
  defaultPath?: string;
}

async function ask<T>(body: Record<string, unknown>): Promise<T> {
  const res = await fetch("/api/deneb/dialog", { method: "POST", headers: { "content-type": "application/json", "x-altair": "1" }, credentials: "same-origin", body: JSON.stringify(body) });
  const j = (await res.json()) as { paths?: string[] | null; error?: string };
  if (!res.ok) throw j.error ?? `${res.status}`;
  return j.paths as T;
}

export async function open(options: OpenDialogOptions = {}): Promise<string | string[] | null> {
  const paths = await ask<string[] | null>({ kind: options.directory ? "folder" : "open", ...options });
  if (!paths || paths.length === 0) return null;
  return options.multiple ? paths : paths[0];
}

export async function save(options: SaveDialogOptions = {}): Promise<string | null> {
  const paths = await ask<string[] | null>({ kind: "save", ...options });
  return paths?.[0] ?? null;
}
