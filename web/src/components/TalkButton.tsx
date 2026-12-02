// 話すボタン（仕様書 5 章・design-system.md の「PC と Vega で分けること」の声）。
// PC：押すと本体が録音を始め、話し終わり（無音 0.8 秒）で区切る。録音中にもう一度押すと、そこで区切る。読み上げ中に押すと止めて聞く。
// Vega：声は使わない（押して話すは 2026-12-02 にやめた）。押すと会話を開く。PC で声を切っているときも会話を開く。
import { useEffect, useRef, type CSSProperties, type ReactNode } from "react";
import { useLive } from "../lib/live";
import { go } from "../lib/route";
import { useData } from "../lib/useData";
import { pcListen, useVoice, warmVoice, type VoiceStatus } from "../lib/voice";
import { Icon } from "./Icon";

export function useVoiceStatus(every = 30000) {
  return useData<VoiceStatus>("/api/voice", every);
}

export function TalkButton({
  conversationId,
  className,
  follow = false,
  children,
}: {
  conversationId?: string;
  className: string;
  /** 聞き取れたら、その会話を開く（ホームのボタン） */
  follow?: boolean;
  children?: ReactNode;
}) {
  const live = useLive();
  const status = useVoiceStatus();
  const v = useVoice();
  const startedHere = useRef(false);
  const enabled = status.data?.settings.enabled ?? false;
  const mine = v.state !== "idle" && (startedHere.current || v.conversationId === (conversationId ?? null));
  const listening = mine && v.state === "listening";

  // 話すボタンが出たら（ホーム・会話を開いたら）、声の部品を先に起こしてもらう
  useEffect(() => {
    if (!live.vega && enabled && status.data?.settings.warmOnOpen) warmVoice();
  }, [live.vega, enabled, status.data?.settings.warmOnOpen]);

  // 聞き取れたら会話を開く
  useEffect(() => {
    if (!follow || !startedHere.current || !v.conversationId) return;
    if (v.state === "thinking" || v.state === "speaking") {
      startedHere.current = false;
      go({ name: "chat", id: v.conversationId });
    }
  }, [follow, v.state, v.conversationId]);
  useEffect(() => {
    if (v.state === "idle") startedHere.current = false;
  }, [v.state]);

  const label = live.vega ? "会話を開く" : !enabled ? "話しかける（会話を開く）" : listening ? "話し終わったら押す（区切る）" : "話しかける";

  const ring = listening ? 4 : 0;
  // --ring-k は 0〜1（早見盤の太陽の光の線を伸ばす）
  const style = { "--ring": `${ring}px`, "--ring-k": ring / 8 } as CSSProperties;

  // Vega は声を使わない（押して話すは 2026-12-02 にやめた）。押すと会話を開く
  if (live.vega || !enabled) {
    return (
      <button type="button" className={className} aria-label={label} title={label} onClick={() => go({ name: "chat" })}>
        {children ?? <Icon name={live.vega ? "chat" : "mic"} size={24} />}
      </button>
    );
  }

  return (
    <button
      type="button"
      className={`${className}${listening ? " listening" : ""}`}
      style={style}
      aria-label={label}
      aria-pressed={listening}
      title={status.data?.settings.hotkey ? `${label}（${status.data.settings.hotkey}）` : label}
      onClick={() => {
        startedHere.current = true;
        void pcListen(conversationId);
      }}
    >
      {children ?? <Icon name="mic" size={24} />}
    </button>
  );
}
