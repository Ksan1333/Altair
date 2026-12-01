// 右下の案内役：Altair が声でやりとりしている間（聞いている・考えている・話している）、星をモチーフにした
// Altair の案内役を右下に出す（2026-12-02 ユーザーの希望「ボイスロイドのキャラを右下でしゃべらせる。リップシンクぽいこと」
// 「絵の上に口が乗っていて気持ち悪い。聞いているときも出して。差分を変える形で」「星とか宇宙モチーフがいい」）。
// - VOICEVOX のキャラクターには星・宇宙がモチーフの人がいないので、Altair で描いた絵（SVG）にした。声は選んだ VOICEVOX の声
// - 口は 3 つの差分（閉じ・半開き・開き）を、本体が流す声の 40 ms ごとの大きさ（altair:voice の mouth）で切り替える
// - 目はまばたき（ときどき閉じの差分）、考えている間は上を見る差分、聞いている間は大きく開いた差分
// - 動きを減らす設定では、浮かぶ・きらめく動きを止める（差分の切り替えは残す）
// - PC の窓だけ（Vega では声をスマホで流すので、口の知らせは来ない）
import { useEffect, useRef, useState } from "react";
import { useLive } from "../lib/live";
import { useVoice } from "../lib/voice";

/** 声の番号と、クレジットに出す名前 */
const VOICE_NAMES: Record<number, string> = { 14: "冥鳴ひまり", 53: "麒ヶ島宗麟" };
/** やりとりが終わってから消すまで */
const LINGER_MS = 1_500;

export type MouthFrame = "closed" | "half" | "open";

/** 声の大きさ（0〜1）から口の差分を選ぶ */
export function mouthFrame(level: number): MouthFrame {
  if (level < 0.15) return "closed";
  if (level < 0.5) return "half";
  return "open";
}

/** 角の丸い星の頂点（中心・外の半径・内の半径） */
export function starPoints(cx: number, cy: number, outer: number, inner: number): string {
  const pts: string[] = [];
  for (let i = 0; i < 10; i++) {
    const r = i % 2 === 0 ? outer : inner;
    const a = -Math.PI / 2 + (i * Math.PI) / 5;
    pts.push(`${(cx + r * Math.cos(a)).toFixed(1)},${(cy + r * Math.sin(a)).toFixed(1)}`);
  }
  return pts.join(" ");
}

const STAR = starPoints(100, 104, 74, 44);

interface Segment {
  at: number;
  step: number;
  levels: number[];
}

export function Character() {
  const live = useLive();
  const v = useVoice();
  const [speaker, setSpeaker] = useState<number | null>(null);
  const [visible, setVisible] = useState(false);
  const segments = useRef<Segment[]>([]);
  const box = useRef<HTMLDivElement>(null);
  const active = v.state !== "idle";
  const activeRef = useRef(active);
  activeRef.current = active;

  // 口の動きの知らせを受ける
  useEffect(() => {
    const on = (e: Event) => {
      const d = (e as CustomEvent).detail as { type: string; speaker?: number; atMs?: number; stepMs?: number; levels?: number[]; state?: string } | null;
      if (!d) return;
      if (d.type === "mouth" && d.atMs != null && d.stepMs && d.levels) {
        const now = Date.now();
        segments.current = segments.current.filter((s) => s.at + s.step * s.levels.length > now - LINGER_MS);
        segments.current.push({ at: d.atMs, step: d.stepMs, levels: d.levels });
        if (d.speaker != null && VOICE_NAMES[d.speaker]) setSpeaker(d.speaker);
        setVisible(true);
      }
      // 聞き始めたら（割り込み・次の話しかけ）口の動きは捨てる
      if (d.type === "state" && (d.state === "listening" || d.state === "hearing")) segments.current = [];
    };
    window.addEventListener("altair:voice", on);
    return () => window.removeEventListener("altair:voice", on);
  }, []);

  // やりとりが始まったら出す
  useEffect(() => {
    if (active) setVisible(true);
  }, [active]);

  // 時刻に合わせて口の差分を切り替え、まばたきし、やりとりが終わって少したったら消す（描き直しは data 属性だけ）
  useEffect(() => {
    if (!visible) return;
    let raf = 0;
    let smooth = 0;
    let idleSince = 0;
    let nextBlink = Date.now() + 2_000 + Math.random() * 3_000;
    const tick = () => {
      const now = Date.now();
      let level = 0;
      let end = 0;
      for (const s of segments.current) {
        end = Math.max(end, s.at + s.step * s.levels.length);
        const i = Math.floor((now - s.at) / s.step);
        if (i >= 0 && i < s.levels.length) level = Math.max(level, s.levels[i] / 100);
      }
      // 開くのは速く、閉じるのは少しゆっくり（差分が細かく行き来しないように）
      smooth = level > smooth ? level : smooth * 0.6 + level * 0.4;
      const el = box.current;
      if (el) {
        el.dataset.mouth = mouthFrame(smooth);
        const blinking = now >= nextBlink && now < nextBlink + 140;
        if (now >= nextBlink + 140) nextBlink = now + 2_500 + Math.random() * 3_500;
        el.dataset.blink = blinking ? "1" : "0";
      }
      const busy = activeRef.current || now < end;
      if (busy) idleSince = 0;
      else if (!idleSince) idleSince = now;
      if (idleSince && now - idleSince > LINGER_MS) {
        setVisible(false);
        return;
      }
      raf = requestAnimationFrame(tick);
    };
    raf = requestAnimationFrame(tick);
    return () => cancelAnimationFrame(raf);
  }, [visible]);

  if (live.vega || !visible) return null;
  const name = speaker != null ? VOICE_NAMES[speaker] : null;
  return (
    <div ref={box} className={live.look.motion ? "character motion" : "character"} data-state={v.state} data-mouth="closed" data-blink="0" aria-hidden="true">
      <svg className="character-svg" viewBox="0 0 200 200" width="168" height="168">
        {/* 後ろのきらめき */}
        <g className="ch-sparkles">
          <path className="ch-sparkle s1" d="M30 40 l3 9 9 3 -9 3 -3 9 -3 -9 -9 -3 9 -3z" />
          <path className="ch-sparkle s2" d="M172 30 l2 6 6 2 -6 2 -2 6 -2 -6 -6 -2 6 -2z" />
          <path className="ch-sparkle s3" d="M180 120 l2.5 7 7 2.5 -7 2.5 -2.5 7 -2.5 -7 -7 -2.5 7 -2.5z" />
        </g>
        <g className="ch-body">
          {/* 輪の奥 */}
          <g transform="rotate(-14 100 150)">
            <path className="ch-ring back" d="M14 150 A86 20 0 0 1 186 150" />
          </g>
          {/* 体：角の丸い星（太い線で角を丸める） */}
          <polygon className="ch-outline" points={STAR} />
          <polygon className="ch-fill" points={STAR} />
          <ellipse className="ch-shine" cx="78" cy="78" rx="12" ry="7" transform="rotate(-30 78 78)" />
          {/* ほお */}
          <ellipse className="ch-cheek" cx="70" cy="120" rx="9" ry="5" />
          <ellipse className="ch-cheek" cx="130" cy="120" rx="9" ry="5" />
          {/* 目：開き・大きく開き（聞いている）・上を見る（考えている）・閉じ（まばたき） */}
          <g className="ch-eyes-open">
            <ellipse className="ch-eye" cx="84" cy="104" rx="6" ry="9" />
            <ellipse className="ch-eye" cx="116" cy="104" rx="6" ry="9" />
            <circle className="ch-eye-hi" cx="86" cy="100" r="2.4" />
            <circle className="ch-eye-hi" cx="118" cy="100" r="2.4" />
          </g>
          <g className="ch-eyes-wide">
            <ellipse className="ch-eye" cx="84" cy="103" rx="7.5" ry="10.5" />
            <ellipse className="ch-eye" cx="116" cy="103" rx="7.5" ry="10.5" />
            <circle className="ch-eye-hi" cx="86.5" cy="98.5" r="3" />
            <circle className="ch-eye-hi" cx="118.5" cy="98.5" r="3" />
            <circle className="ch-eye-hi" cx="81.5" cy="108" r="1.4" />
            <circle className="ch-eye-hi" cx="113.5" cy="108" r="1.4" />
          </g>
          <g className="ch-eyes-up">
            <ellipse className="ch-eye" cx="82" cy="101" rx="6" ry="9" />
            <ellipse className="ch-eye" cx="114" cy="101" rx="6" ry="9" />
            <circle className="ch-eye-hi" cx="81" cy="96" r="2.4" />
            <circle className="ch-eye-hi" cx="113" cy="96" r="2.4" />
          </g>
          <g className="ch-eyes-closed">
            <path className="ch-lid" d="M77 106 Q84 111 91 106" />
            <path className="ch-lid" d="M109 106 Q116 111 123 106" />
          </g>
          {/* 口：閉じ・半開き・開き */}
          <path className="ch-mouth-closed" d="M93 122 Q100 128 107 122" />
          <g className="ch-mouth-half">
            <path className="ch-mouth-in" d="M93 121 Q100 120 107 121 Q105 129 100 129 Q95 129 93 121z" />
          </g>
          <g className="ch-mouth-open">
            <path className="ch-mouth-in" d="M92 119 Q100 117 108 119 Q107 134 100 134 Q93 134 92 119z" />
            <path className="ch-tongue" d="M95 130 Q100 125 105 130 Q103 133.5 100 133.5 Q97 133.5 95 130z" />
          </g>
          {/* 輪の手前 */}
          <g transform="rotate(-14 100 150)">
            <path className="ch-ring" d="M14 150 A86 20 0 0 0 186 150" />
          </g>
        </g>
        {/* 考えている間：左上の考えの粒 */}
        <g className="ch-think">
          <circle cx="46" cy="56" r="3" />
          <circle cx="34" cy="40" r="4.5" />
          <circle cx="24" cy="22" r="6" />
        </g>
        {/* 聞いている間：右上に音の波 */}
        <g className="ch-listen">
          <path d="M168 38 Q178 50 168 62" />
          <path d="M180 28 Q194 50 180 72" />
        </g>
      </svg>
      <span className="character-credit" style={{ visibility: name ? "visible" : "hidden" }}>
        声 VOICEVOX:{name ?? "—"}
      </span>
    </div>
  );
}
