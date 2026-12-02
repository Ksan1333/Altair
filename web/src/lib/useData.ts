// API を読んで持つ。every を渡すと、その間隔で読み直す。
// 本体からの `altair:reload` の知らせ（SSE）でも読み直す。画面が隠れているあいだは、間隔での読み直しはしない。
import { useCallback, useEffect, useRef, useState } from "react";
import { api, ApiError } from "./api";

export interface Data<T> {
  data: T | undefined;
  error: ApiError | undefined;
  reload: () => void;
}

export function useData<T>(path: string | null, every = 0): Data<T> {
  const [data, setData] = useState<T>();
  const [error, setError] = useState<ApiError>();
  const [tick, setTick] = useState(0);
  const alive = useRef(true);
  const reload = useCallback(() => setTick((t) => t + 1), []);

  useEffect(() => {
    alive.current = true;
    return () => {
      alive.current = false;
    };
  }, []);

  useEffect(() => {
    if (!path) return;
    let stale = false;
    api<T>(path)
      .then((d) => {
        if (stale || !alive.current) return;
        setData(d);
        setError(undefined);
      })
      .catch((e: unknown) => {
        if (stale || !alive.current) return;
        setError(e instanceof ApiError ? e : new ApiError(0, "error", String(e)));
      });
    return () => {
      stale = true;
    };
  }, [path, tick]);

  useEffect(() => {
    if (!path || every <= 0) return;
    const id = window.setInterval(() => {
      if (document.visibilityState === "visible") setTick((t) => t + 1);
    }, every);
    return () => window.clearInterval(id);
  }, [path, every]);

  // 本体が「作業か承認が変わった」と言ったら、間隔を待たずに読み直す（F5 も同じ知らせを使う）
  useEffect(() => {
    const on = () => setTick((t) => t + 1);
    window.addEventListener("altair:reload", on);
    return () => window.removeEventListener("altair:reload", on);
  }, []);

  return { data, error, reload };
}
