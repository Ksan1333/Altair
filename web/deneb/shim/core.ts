// Tauri の @tauri-apps/api/core の代わり（Altair の中の Deneb。2026-12-07）。
// invoke は Altair の内蔵サーバーの /api/deneb/invoke/<命令> を呼ぶ。応答は 1 行に 1 つの JSON：
//   {"ch": "<引数の名前>", "data": …}（Channel に流す知らせ）・{"ok": …}（命令の返り値）・{"err": "…"}（失敗）
// 返り値が来たあとも、Channel の知らせ（流す返事など）が終わるまで読み続ける。

// Deneb の画面は「Tauri の中か」をこの印で見る（inTauri）。Altair の中では Tauri の代わりがあるので立てておく
(window as unknown as Record<string, unknown>).__TAURI_INTERNALS__ ??= { altair: true };

export class Channel<T> {
  onmessage: (message: T) => void = () => {};
}

/** Altair の窓の印（内蔵サーバーが Altair の窓からの呼び出しと分かるように付ける） */
const HEADERS = { "content-type": "application/json", "x-altair": "1" };

function encode(args: Record<string, unknown> | undefined): { body: Record<string, unknown>; channels: Map<string, Channel<unknown>> } {
  const body: Record<string, unknown> = {};
  const channels = new Map<string, Channel<unknown>>();
  for (const [k, v] of Object.entries(args ?? {})) {
    if (v instanceof Channel) {
      channels.set(k, v as Channel<unknown>);
      body[k] = { __channel: k };
    } else {
      body[k] = v;
    }
  }
  return { body, channels };
}

function fromBase64(s: string): ArrayBuffer {
  const bin = atob(s);
  const out = new Uint8Array(bin.length);
  for (let i = 0; i < bin.length; i++) out[i] = bin.charCodeAt(i);
  return out.buffer;
}

/** バイト列を返す命令（Base64 で届くので ArrayBuffer に戻す） */
const BYTES = new Set(["file_read"]);

export async function invoke<T>(cmd: string, args?: Record<string, unknown>): Promise<T> {
  const { body, channels } = encode(args);
  const res = await fetch(`/api/deneb/invoke/${encodeURIComponent(cmd)}`, { method: "POST", headers: HEADERS, credentials: "same-origin", body: JSON.stringify(body) });
  if (!res.ok || !res.body) {
    let msg = `${res.status}`;
    try {
      const j = (await res.json()) as { error?: string };
      if (j.error) msg = j.error;
    } catch {
      /* 本文が JSON でなければ番号だけ */
    }
    throw msg;
  }
  const reader = res.body.getReader();
  const decoder = new TextDecoder();
  return new Promise<T>((resolve, reject) => {
    let buf = "";
    let settled = false;
    const handle = (line: string) => {
      if (!line.trim()) return;
      let msg: { ch?: string; data?: unknown; ok?: unknown; err?: string };
      try {
        msg = JSON.parse(line);
      } catch {
        return;
      }
      if (msg.ch !== undefined) {
        channels.get(msg.ch)?.onmessage(msg.data);
      } else if ("err" in msg) {
        settled = true;
        reject(msg.err);
      } else if ("ok" in msg) {
        settled = true;
        resolve((BYTES.has(cmd) && typeof msg.ok === "string" ? fromBase64(msg.ok) : msg.ok) as T);
      }
    };
    const pump = async () => {
      try {
        for (;;) {
          const { done, value } = await reader.read();
          if (done) break;
          buf += decoder.decode(value, { stream: true });
          let i: number;
          while ((i = buf.indexOf("\n")) >= 0) {
            handle(buf.slice(0, i));
            buf = buf.slice(i + 1);
          }
        }
        handle(buf);
        if (!settled) reject("Altair との通信が途中で切れました");
      } catch (e) {
        if (!settled) reject(String(e));
      }
    };
    void pump();
  });
}
