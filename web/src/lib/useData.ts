// API を読んで持つ。every を渡すと、その間隔で読み直す。
// 本体からの `altair:reload`（F5・全読み直し）と、topic を渡したときの `altair:reload:<topic>`（SSE）でも読み直す。
// 画面が隠れているあいだは、間隔での読み直しはしない。
import { useCallback, useEffect, useRef, useState } from "react";
import { api, ApiError } from "./api";

export interface Data<T> {
  data: T | undefined;
  error: ApiError | undefined;
  reload: () => void;
}

export function useData<T>(path: string | null, every = 0, topic?: string): Data<T> {
  const [data, setData] = useState<T>();
  const [error, setError] = useState<ApiError>();
  const [tick, setTick] = useState(0);
  const alive = useRef(true);
  // いまの path。path が変わったら、前の path の応答は捨てる（別の画面のデータを混ぜない）
  const currentPath = useRef(path);
  // 最後に反映した要求の番号。遅れて届いた古い応答で、新しい表示を戻さない。
  // ただし、まだ何も反映していない古い応答は捨てない（読み直しが続いても表示が空のままにならない）
  const seq = useRef(0);
  const applied = useRef(0);
  const reload = useCallback(() => setTick((t) => t + 1), []);

  useEffect(() => {
    alive.current = true;
    return () => {
      alive.current = false;
    };
  }, []);

  useEffect(() => {
    currentPath.current = path;
  }, [path]);

  useEffect(() => {
    if (!path) return;
    const id = ++seq.current;
    const fresh = () => alive.current && currentPath.current === path && id >= applied.current;
    api<T>(path)
      .then((d) => {
        if (!fresh()) return;
        applied.current = id;
        setData(d);
        setError(undefined);
      })
      .catch((e: unknown) => {
        if (!fresh()) return;
        applied.current = id;
        setError(e instanceof ApiError ? e : new ApiError(0, "error", String(e)));
      });
  }, [path, tick]);

  useEffect(() => {
    if (!path || every <= 0) return;
    const id = window.setInterval(() => {
      if (document.visibilityState === "visible") setTick((t) => t + 1);
    }, every);
    return () => window.clearInterval(id);
  }, [path, every]);

  // F5 の全読み直しはいつも受ける。SSE は topic の側が変わったときだけ読み直す
  useEffect(() => {
    const on = () => setTick((t) => t + 1);
    const name = topic ? `altair:reload:${topic}` : null;
    window.addEventListener("altair:reload", on);
    if (name) window.addEventListener(name, on);
    return () => {
      window.removeEventListener("altair:reload", on);
      if (name) window.removeEventListener(name, on);
    };
  }, [topic]);

  return { data, error, reload };
}
