// 右下のキャラクター：Altair と声でやりとりしている間（聞いている・考えている・話している）、選んでいる声の
// VOICEVOX のキャラクター（冥鳴ひまり・麒ヶ島宗麟）を胸から上で出し、話している間は口の差分を声の大きさで切り替える
// （2026-12-02 ユーザーの希望「ボイスロイドのキャラを右下でしゃべらせる。リップシンクぽいこと」
// 「絵の上に口が乗っていて気持ち悪い。聞いているときも出して。差分を変える形で」「キャラクターはさっきのに戻して」）。
// - 絵は入れた VOICEVOX の portrait.png（/api/voice/portrait/{番号}）。git には入れない
// - 口の差分（閉じ・半開き・開き）は、読み込んだ絵から lib/mouth.ts で作る（口の下を縦にずらす）
// - 口の動きは本体（Rust）が流す声から作った 40 ms ごとの大きさ（altair:voice の mouth）
// - 聞いている間は少し前へ、考えている間は少し傾ける。動きを減らす設定では体は動かさない
// - PC の窓だけ（Vega では声をスマホで流すので、この知らせは来ない）
import { useEffect, useRef, useState } from "react";
import { useLive } from "../lib/live";
import { mouthFrames, pickMouth, type MouthFrame } from "../lib/mouth";
import { useData } from "../lib/useData";
import { useVoice, type VoiceStatus } from "../lib/voice";

/** 絵の中の切り出す所（portrait.png の画素：左・上・幅・高さ） */
const CROPS: Record<number, { name: string; crop: [number, number, number, number] }> = {
  14: { name: "冥鳴ひまり", crop: [92, 10, 164, 200] },
  53: { name: "麒ヶ島宗麟", crop: [50, 15, 164, 200] },
};
/** 表示の幅（px） */
const WIDTH = 200;
/** やりとりが終わってから消すまで */
const LINGER_MS = 1_500;
const FRAMES: MouthFrame[] = ["closed", "half", "open"];

interface Segment {
  at: number;
  step: number;
  levels: number[];
}

interface Made {
  speaker: number;
  size: [number, number];
  urls: Record<MouthFrame, string>;
}

/** 絵を読み、口の差分の画像（data: の URL）を 3 つ作る */
function useMouthImages(speaker: number | null): Made | null {
  const [made, setMade] = useState<Made | null>(null);
  useEffect(() => {
    if (speaker == null || !CROPS[speaker] || made?.speaker === speaker) return;
    let alive = true;
    const img = new Image();
    img.onload = () => {
      if (!alive) return;
      const c = document.createElement("canvas");
      c.width = img.naturalWidth;
      c.height = img.naturalHeight;
      const g = c.getContext("2d");
      if (!g) return;
      g.drawImage(img, 0, 0);
      const src = g.getImageData(0, 0, c.width, c.height);
      const frames = mouthFrames({ width: src.width, height: src.height, data: src.data }, speaker);
      if (!frames) return;
      const urls = {} as Record<MouthFrame, string>;
      for (const k of FRAMES) {
        g.putImageData(new ImageData(new Uint8ClampedArray(frames[k].data), src.width, src.height), 0, 0);
        urls[k] = c.toDataURL("image/png");
      }
      setMade({ speaker, size: [c.width, c.height], urls });
    };
    img.src = `/api/voice/portrait/${speaker}`;
    return () => {
      alive = false;
    };
  }, [speaker, made?.speaker]);
  return made && made.speaker === speaker ? made : null;
}

export function Character() {
  const live = useLive();
  const v = useVoice();
  const [visible, setVisible] = useState(false);
  const status = useData<VoiceStatus>(visible ? "/api/voice" : null, 60_000);
  const [spoke, setSpoke] = useState<number | null>(null);
  const speaker = spoke ?? status.data?.settings.speaker ?? null;
  const images = useMouthImages(visible ? speaker : null);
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
        if (d.speaker != null && CROPS[d.speaker]) setSpoke(d.speaker);
        setVisible(true);
      }
      // 聞き始めたら（割り込み・次の話しかけ）口の動きは捨てる
      if (d.type === "state" && (d.state === "listening" || d.state === "hearing")) segments.current = [];
    };
    window.addEventListener("altair:voice", on);
    return () => window.removeEventListener("altair:voice", on);
  }, []);

  // 立ち絵が出ている間は、送る欄の右を立ち絵の幅だけ空ける（話すボタンにかぶらないよう。2026-12-08）
  const shown = visible && speaker != null && !!CROPS[speaker] && !!images;
  useEffect(() => {
    document.documentElement.classList.toggle("with-character", shown);
    return () => document.documentElement.classList.remove("with-character");
  }, [shown]);

  // やりとりが始まったら出す
  useEffect(() => {
    if (active) setVisible(true);
  }, [active]);

  // 時刻に合わせて口の差分を切り替え、やりとりが終わって少したったら消す（描き直しは data 属性だけ）
  useEffect(() => {
    if (!visible) return;
    let raf = 0;
    let smooth = 0;
    let idleSince = 0;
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
      if (box.current) box.current.dataset.mouth = pickMouth(smooth);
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

  if (!visible || speaker == null || !CROPS[speaker] || !images) return null;
  const f = CROPS[speaker];
  const [cx, cy, cw, ch] = f.crop;
  const s = WIDTH / cw;
  return (
    <div ref={box} className={live.look.motion ? "character motion" : "character"} data-state={v.state} data-mouth="closed" aria-hidden="true">
      <div className="character-frame" style={{ width: WIDTH, height: ch * s }}>
        {FRAMES.map((k) => (
          <img key={k} className={`character-img m-${k}`} src={images.urls[k]} alt="" draggable={false} style={{ left: -cx * s, top: -cy * s, width: images.size[0] * s, height: images.size[1] * s }} />
        ))}
      </div>
      <span className="character-credit">VOICEVOX:{f.name}</span>
    </div>
  );
}
