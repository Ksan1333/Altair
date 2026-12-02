// 背景の宇宙と BGM（設定の「見た目」の「背景の動き」「BGM」「音量」）。
// 背景は PC の窓と Vega の両方、BGM は PC の窓だけ。窓が隠れる・最小化すると BGM を止め、戻ると流し直す。
import { useEffect, useRef } from "react";
import { Ambience } from "../lib/ambience";
import { startCosmos, type CosmosHandle, type SkyCenter } from "../lib/cosmos";
import { useVoice, type VoiceState } from "../lib/voice";

/** 声の様子ごとの針の勢い */
const ENERGY: Record<VoiceState, number> = { idle: 0, listening: 0.6, hearing: 0.9, thinking: 1, speaking: 0.75 };
/** 声の様子ごとの星のきらめき：話している（録っている）間がいちばん強く、聞き取っている間は少し弱く */
const SPARKLE: Record<VoiceState, number> = { idle: 0, listening: 1, hearing: 0.55, thinking: 0, speaking: 0 };

export function Cosmos({ motion }: { motion: boolean }) {
  const canvas = useRef<HTMLCanvasElement>(null);
  const handle = useRef<CosmosHandle | null>(null);
  const first = useRef(motion);
  const voice = useVoice();

  useEffect(() => {
    handle.current?.setEnergy(ENERGY[voice.state] ?? 0);
    handle.current?.setSparkle(SPARKLE[voice.state] ?? 0);
  }, [voice.state]);
  // 「アルタイル」と呼びかけられたら一度大きく揺らす。昼の天球の中心はホームの早見盤から知らされる
  useEffect(() => {
    const onWake = () => handle.current?.kick();
    const onCenter = (e: Event) => handle.current?.setCenter((e as CustomEvent<SkyCenter | null>).detail ?? null);
    window.addEventListener("altair:wake", onWake);
    window.addEventListener("altair:sky-center", onCenter);
    return () => {
      window.removeEventListener("altair:wake", onWake);
      window.removeEventListener("altair:sky-center", onCenter);
    };
  }, []);

  useEffect(() => {
    if (!canvas.current) return;
    const h = startCosmos(canvas.current, first.current);
    handle.current = h;
    return () => {
      h.stop();
      handle.current = null;
    };
  }, []);
  useEffect(() => handle.current?.setMoving(motion), [motion]);

  return <canvas ref={canvas} className="cosmos" aria-hidden="true" />;
}

/** PC の窓の BGM。見えている間だけ流す */
export function useAmbience(enabled: boolean, volume: number) {
  const amb = useRef<Ambience | null>(null);
  const vol = useRef(volume);
  vol.current = volume;
  const shown = useRef(true);
  // ブラックホールの向こうでセイレーンの歌が流れている間は止める
  const siren = useRef(false);
  // ほかのアプリが音を出している間も止める（本体が見張って知らせる。src-tauri/src/other_audio.rs）
  const others = useRef(false);

  useEffect(() => {
    if (!enabled) return;
    const a = new Ambience();
    amb.current = a;
    const sync = () => {
      if (shown.current && !siren.current && !others.current && !document.hidden && vol.current > 0) a.play(vol.current);
      else a.pause();
    };
    const onSiren = (e: Event) => {
      siren.current = (e as CustomEvent<boolean>).detail === true;
      sync();
    };
    window.addEventListener("altair:siren", onSiren);
    const onOthers = (e: Event) => {
      others.current = (e as CustomEvent<boolean>).detail === true;
      sync();
    };
    window.addEventListener("altair:otheraudio", onOthers);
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
      window.removeEventListener("altair:siren", onSiren);
      window.removeEventListener("altair:otheraudio", onOthers);
      document.removeEventListener("visibilitychange", sync);
      a.close();
      amb.current = null;
    };
  }, [enabled]);

  useEffect(() => {
    const a = amb.current;
    if (!a) return;
    if (volume <= 0) a.pause();
    else if (shown.current && !siren.current && !others.current && !document.hidden) a.play(volume);
  }, [volume]);
}
