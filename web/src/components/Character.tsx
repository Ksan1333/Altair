// 右下のキャラクター：Altair が声で話している間、選んでいる声の VOICEVOX のキャラクターを胸から上で出し、
// 声の大きさに合わせて口を開け閉めする（2026-12-02 ユーザーの希望「ボイスロイドのキャラを右下でしゃべらせる。リップシンクぽいこと」）。
// - 口の動きは本体（Rust）が流す声から作った 40 ms ごとの大きさ（altair:voice の mouth）。届いた時刻に合わせて動かす
// - 絵は入れた VOICEVOX の portrait.png（/api/voice/portrait/{番号}）。git には入れない
// - 口は絵の口の上に楕円を重ねて縦に開く（口の開いた差分の絵はないため）。動きを減らす設定では体は揺らさない
// - PC の窓だけ（Vega では声をスマホで流すので、この知らせは来ない）
import { useEffect, useRef, useState } from "react";
import { useLive } from "../lib/live";

/** 絵の中の切り出す所と口の位置（portrait.png の画素。口は真ん中と半径） */
const FACES: Record<number, { name: string; crop: [number, number, number, number]; mouth: [number, number, number, number] }> = {
  14: { name: "冥鳴ひまり", crop: [92, 10, 164, 200], mouth: [174.5, 77.5, 3.6, 3.2] },
  53: { name: "麒ヶ島宗麟", crop: [50, 15, 164, 200], mouth: [132, 81, 4.6, 3.4] },
};

/** 表示の幅（px） */
const WIDTH = 200;
/** 言い終わってから消すまで */
const LINGER_MS = 1_500;

interface Segment {
  at: number;
  step: number;
  levels: number[];
}

export function Character() {
  const live = useLive();
  const [speaker, setSpeaker] = useState<number | null>(null);
  const [visible, setVisible] = useState(false);
  const segments = useRef<Segment[]>([]);
  const box = useRef<HTMLDivElement>(null);

  // 口の動きの知らせを受ける
  useEffect(() => {
    const on = (e: Event) => {
      const d = (e as CustomEvent).detail as { type: string; speaker?: number; atMs?: number; stepMs?: number; levels?: number[] } | null;
      if (!d) return;
      if (d.type === "mouth" && d.speaker != null && FACES[d.speaker] && d.atMs != null && d.stepMs && d.levels) {
        const now = Date.now();
        // 終わったものは捨てる
        segments.current = segments.current.filter((s) => s.at + s.step * s.levels.length > now - LINGER_MS);
        segments.current.push({ at: d.atMs, step: d.stepMs, levels: d.levels });
        setSpeaker(d.speaker);
        setVisible(true);
      }
      // 聞き始めたら（割り込み・次の話しかけ）すぐ閉じる
      if (d.type === "state" && ((d as { state?: string }).state === "listening" || (d as { state?: string }).state === "hearing")) {
        segments.current = [];
      }
    };
    window.addEventListener("altair:voice", on);
    return () => window.removeEventListener("altair:voice", on);
  }, []);

  // 時刻に合わせて口を動かし、流し終わって少したったら消す（描き直しは CSS 変数だけ）
  useEffect(() => {
    if (!visible) return;
    let raf = 0;
    let smooth = 0;
    const tick = () => {
      const now = Date.now();
      let level = 0;
      let end = 0;
      for (const s of segments.current) {
        end = Math.max(end, s.at + s.step * s.levels.length);
        const i = Math.floor((now - s.at) / s.step);
        if (i >= 0 && i < s.levels.length) level = Math.max(level, s.levels[i] / 100);
      }
      // 開くのは速く、閉じるのは少しゆっくり（ぱくぱくしすぎないように）
      smooth = level > smooth ? level : smooth * 0.7 + level * 0.3;
      box.current?.style.setProperty("--mouth", smooth.toFixed(3));
      if (now > end + LINGER_MS) {
        setVisible(false);
        return;
      }
      raf = requestAnimationFrame(tick);
    };
    raf = requestAnimationFrame(tick);
    return () => cancelAnimationFrame(raf);
  }, [visible]);

  if (live.vega || !visible || speaker == null) return null;
  const f = FACES[speaker];
  const s = WIDTH / f.crop[2];
  const [cx, cy, , ch] = f.crop;
  const [mx, my, rx, ry] = f.mouth;
  return (
    <div ref={box} className={live.look.motion ? "character sway" : "character"} aria-hidden="true">
      <div className="character-frame" style={{ width: WIDTH, height: ch * s }}>
        <img className="character-img" src={`/api/voice/portrait/${speaker}`} alt="" style={{ left: -cx * s, top: -cy * s, height: 500 * s }} draggable={false} />
        <span className="character-mouth" style={{ left: (mx - cx - rx) * s, top: (my - cy - ry) * s, width: rx * 2 * s, height: ry * 2 * s }} />
      </div>
      <span className="character-credit">VOICEVOX:{f.name}</span>
    </div>
  );
}

/** 試験用：選べる声の顔のデータ */
export const CHARACTER_FACES = FACES;

/** 試験用：切り出しの幅（cw）が絵の中に収まるか */
export function cropFits(speaker: number, imgW: number, imgH: number): boolean {
  const f = FACES[speaker];
  return !!f && f.crop[0] >= 0 && f.crop[1] >= 0 && f.crop[0] + f.crop[2] <= imgW && f.crop[1] + f.crop[3] <= imgH;
}
