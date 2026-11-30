// 背景の宇宙と BGM（設定の「見た目」の「背景の動き」「BGM」「音量」）。
// 背景は PC の窓と Vega の両方、BGM は PC の窓だけ。窓が隠れる・最小化すると BGM を止め、戻ると流し直す。
// 背景は今の画面（scene）ごとに宇宙の違う場所・深さを見せ、画面を移るとそこへ移る。
import { useEffect, useRef } from "react";
import { Ambience } from "../lib/ambience";
import { startCosmos, type CosmosHandle } from "../lib/cosmos";

export function Cosmos({ motion, scene }: { motion: boolean; scene: string }) {
  const canvas = useRef<HTMLCanvasElement>(null);
  const handle = useRef<CosmosHandle | null>(null);
  const first = useRef({ motion, scene });

  useEffect(() => {
    if (!canvas.current) return;
    const h = startCosmos(canvas.current, first.current.motion, first.current.scene);
    handle.current = h;
    return () => {
      h.stop();
      handle.current = null;
    };
  }, []);
  useEffect(() => handle.current?.setMoving(motion), [motion]);
  useEffect(() => handle.current?.setScene(scene), [scene]);

  return <canvas ref={canvas} className="cosmos" aria-hidden="true" />;
}

/** PC の窓の BGM。見えている間だけ流す */
export function useAmbience(enabled: boolean, volume: number) {
  const amb = useRef<Ambience | null>(null);
  const vol = useRef(volume);
  vol.current = volume;
  const shown = useRef(true);

  useEffect(() => {
    if (!enabled) return;
    const a = new Ambience();
    amb.current = a;
    const sync = () => {
      if (shown.current && !document.hidden && vol.current > 0) a.play(vol.current);
      else a.pause();
    };
    // 窓（Tauri）からの「最小化した・戻った」
    const onShown = (e: Event) => {
      shown.current = (e as CustomEvent<boolean>).detail !== false;
      sync();
    };
    window.addEventListener("altair:shown", onShown);
    document.addEventListener("visibilitychange", sync);
    sync();
    return () => {
      window.removeEventListener("altair:shown", onShown);
      document.removeEventListener("visibilitychange", sync);
      a.close();
      amb.current = null;
    };
  }, [enabled]);

  useEffect(() => {
    const a = amb.current;
    if (!a) return;
    if (volume <= 0) a.pause();
    else if (shown.current && !document.hidden) a.play(volume);
  }, [volume]);
}
