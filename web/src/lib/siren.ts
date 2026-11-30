// ブラックホールの向こうで流す歌（design-system.md の「ブラックホール」）。ユーザーの希望は「Odyssey の Siren の歌のようなもの」。
// 既存の曲は使わず、言葉のない女声の呼び声をその場で作る（旋律もこのファイルで作ったもの）。
//   ・声：のこぎり波 2 つと正弦波を、母音の響き（フォルマント）を作る 3 つの帯域フィルターに通す。音の間はなめらかに滑り、
//     伸ばす音には少し遅れてビブラートがかかる。母音は「あ・お・う」をフレーズごとに移る
//   ・2 人目のセイレーン：同じ旋律を遅れて追いかける（反対側から）か、音階で 3 度下を重ねる
//   ・低い D と A の持続音、ゆっくり寄せては返す波の音、長い残響
//   ・音階は D のエオリア（D・E・F・G・A・B♭・C）。B♭ の半音が、誘うような、少し怖い響きを作る
import { impulse, masterGain } from "./ambience";

/** D のエオリアの音（12 で割った余り） */
export const D_AEOLIAN = [2, 4, 5, 7, 9, 10, 0];

/** MIDI の音番号から Hz */
export function midiToHz(m: number): number {
  return 440 * Math.pow(2, (m - 69) / 12);
}

/** 音階の上で steps 段ずらす（負なら下へ）。音階にない音はそのまま返す */
export function diatonicShift(m: number, steps: number): number {
  const deg = D_AEOLIAN.indexOf(((m % 12) + 12) % 12);
  if (deg < 0) return m;
  const order = [...D_AEOLIAN].sort((a, b) => a - b);
  const base = m - (((m % 12) + 12) % 12);
  let idx = order.indexOf(((m % 12) + 12) % 12);
  let oct = base;
  for (let i = 0; i < Math.abs(steps); i++) {
    if (steps > 0) {
      idx++;
      if (idx >= order.length) {
        idx = 0;
        oct += 12;
      }
    } else {
      idx--;
      if (idx < 0) {
        idx = order.length - 1;
        oct -= 12;
      }
    }
  }
  return oct + order[idx];
}

export type Vowel = "a" | "o" | "u";

/** 母音の響き（女声）：3 つの山の周波数（Hz）・大きさ・鋭さ */
export const VOWELS: Record<Vowel, { f: [number, number, number]; g: [number, number, number]; q: [number, number, number] }> = {
  a: { f: [800, 1150, 2900], g: [1, 0.5, 0.25], q: [8, 10, 12] },
  o: { f: [450, 800, 2830], g: [1, 0.35, 0.1], q: [8, 10, 12] },
  u: { f: [325, 700, 2530], g: [1, 0.25, 0.08], q: [8, 10, 12] },
};

/** フレーズ：[音番号, 拍] の並び */
export type Phrase = [number, number][];

/** 旋律（このファイルで作った） */
export const PHRASES: Record<"call" | "rise" | "lure" | "fall", Phrase> = {
  // 呼びかけ：A から上の D へ上がり、ゆっくり下の D へ降りる
  call: [[69, 1.5], [74, 1], [72, 0.5], [69, 2], [67, 1], [69, 0.5], [65, 0.5], [64, 1], [62, 3]],
  // 上る：D・F・A と上り、高い E で伸ばして、B♭ を通って A で止まる
  rise: [[62, 1], [65, 1], [69, 1], [76, 2.5], [74, 1], [72, 0.5], [69, 0.5], [70, 1], [69, 3]],
  // 誘い：呼びかけの形で、もっと高く（F まで）上がってから下の D へ
  lure: [[69, 1.5], [74, 1], [76, 0.5], [77, 2], [76, 1], [74, 0.5], [72, 0.5], [70, 1], [69, 1], [62, 3]],
  // 落ちる：高い F から A へ長く降りる
  fall: [[77, 2], [76, 1], [74, 1], [69, 4]],
};

/** 曲の並び：フレーズ・母音・2 人目の歌い方（canon は追いかけ、third は 3 度下）・後ろの休み（拍） */
export const SONG: { phrase: keyof typeof PHRASES; vowel: Vowel; second: "canon" | "third"; rest: number }[] = [
  { phrase: "call", vowel: "a", second: "canon", rest: 2 },
  { phrase: "rise", vowel: "o", second: "third", rest: 2 },
  { phrase: "lure", vowel: "a", second: "canon", rest: 2 },
  { phrase: "fall", vowel: "u", second: "third", rest: 4 },
];

/** 1 拍の秒数（ゆっくり） */
export const BEAT_S = 0.8;
/** 2 人目が追いかけるときの遅れ（拍） */
export const CANON_DELAY = 3;

/** 曲 1 回分の拍の数 */
export function songBeats(): number {
  return SONG.reduce((sum, s) => sum + PHRASES[s.phrase].reduce((a, [, b]) => a + b, 0) + s.rest, 0);
}

/** 1 人の声：のこぎり波 2 つと正弦波 → 3 つの帯域フィルター → 大きさ → 左右 */
class Voice {
  private oscs: OscillatorNode[] = [];
  private filters: BiquadFilterNode[] = [];
  private fGains: GainNode[] = [];
  private vib: GainNode;
  readonly out: GainNode;

  constructor(ctx: AudioContext, dest: AudioNode, pan: number) {
    this.out = ctx.createGain();
    this.out.gain.value = 0;
    const panner = ctx.createStereoPanner();
    panner.pan.value = pan;
    this.out.connect(panner).connect(dest);
    const src = ctx.createGain();
    src.gain.value = 1;
    for (let i = 0; i < 3; i++) {
      const bp = ctx.createBiquadFilter();
      bp.type = "bandpass";
      const g = ctx.createGain();
      src.connect(bp).connect(g).connect(this.out);
      this.filters.push(bp);
      this.fGains.push(g);
    }
    // ビブラート（5.3 回／秒）。深さは音ごとに決める
    const lfo = ctx.createOscillator();
    lfo.frequency.value = 5.3;
    this.vib = ctx.createGain();
    this.vib.gain.value = 0;
    lfo.connect(this.vib);
    lfo.start();
    for (const [type, detune, gain] of [
      ["sawtooth", -5, 0.5],
      ["sawtooth", 5, 0.5],
      ["sine", 0, 0.9],
    ] as const) {
      const o = ctx.createOscillator();
      o.type = type;
      o.detune.value = detune;
      o.frequency.value = 440;
      const g = ctx.createGain();
      g.gain.value = gain;
      this.vib.connect(o.frequency);
      o.connect(g).connect(src);
      o.start();
      this.oscs.push(o);
    }
    this.vowel("a", ctx.currentTime);
  }

  vowel(v: Vowel, at: number) {
    const s = VOWELS[v];
    this.filters.forEach((f, i) => {
      f.frequency.setTargetAtTime(s.f[i], at, 0.15);
      f.Q.setValueAtTime(s.q[i], at);
      // 帯域を細く絞ると小さくなるので、その分を戻す
      this.fGains[i].gain.setTargetAtTime(s.g[i] * 4, at, 0.15);
    });
  }

  /** 1 つの音：なめらかに滑って始め、伸ばす音には遅れてビブラート */
  note(m: number, at: number, dur: number, level: number) {
    const hz = midiToHz(m);
    for (const o of this.oscs) o.frequency.setTargetAtTime(hz, at, 0.05);
    this.out.gain.setTargetAtTime(level, at, 0.1);
    this.vib.gain.setTargetAtTime(0, at, 0.05);
    if (dur > 0.7) this.vib.gain.setTargetAtTime(hz * 0.013, at + 0.35, 0.25);
  }

  rest(at: number) {
    this.out.gain.setTargetAtTime(0, at, 0.3);
    this.vib.gain.setTargetAtTime(0, at, 0.3);
  }
}

/** セイレーンの歌。play で 2.5 秒かけて大きくし、stop で 1.2 秒で消して止める */
export class Siren {
  private ctx: AudioContext | null = null;
  private master: GainNode | null = null;
  private voices: Voice[] = [];
  private timer = 0;

  play(volume: number) {
    if (this.ctx) {
      this.master?.gain.setTargetAtTime(masterGain(volume), this.ctx.currentTime, 0.3);
      return;
    }
    const Ac = window.AudioContext;
    if (!Ac) return;
    const ctx = new Ac();
    this.ctx = ctx;
    const master = ctx.createGain();
    master.gain.value = 0;
    master.connect(ctx.destination);
    master.gain.setValueAtTime(0, ctx.currentTime);
    master.gain.linearRampToValueAtTime(masterGain(volume), ctx.currentTime + 2.5);
    this.master = master;
    // 残響（広い洞窟と海）
    const verb = ctx.createConvolver();
    verb.buffer = impulse(ctx, 5, 2.2);
    const wet = ctx.createGain();
    wet.gain.value = 0.75;
    verb.connect(wet).connect(master);
    const dry = ctx.createGain();
    dry.gain.value = 0.45;
    dry.connect(master);
    dry.connect(verb);

    this.drone(ctx, dry);
    this.waves(ctx, master);
    this.voices = [new Voice(ctx, dry, -0.25), new Voice(ctx, dry, 0.45)];
    void ctx.resume().catch(() => undefined);
    this.loop(ctx.currentTime + 1.2);
  }

  stop() {
    window.clearTimeout(this.timer);
    const ctx = this.ctx;
    const master = this.master;
    this.ctx = null;
    this.master = null;
    this.voices = [];
    if (!ctx || !master) return;
    master.gain.cancelScheduledValues(ctx.currentTime);
    master.gain.setValueAtTime(master.gain.value, ctx.currentTime);
    master.gain.linearRampToValueAtTime(0, ctx.currentTime + 1.2);
    window.setTimeout(() => void ctx.close().catch(() => undefined), 1400);
  }

  /** 曲を 1 回分まとめて予定し、終わる少し前に次の回を予定する */
  private loop(start: number) {
    const ctx = this.ctx;
    if (!ctx) return;
    const [lead, second] = this.voices;
    let t = start;
    for (const part of SONG) {
      const notes = PHRASES[part.phrase];
      lead.vowel(part.vowel, t);
      second.vowel(part.vowel === "a" ? "o" : "a", t);
      let n = t;
      for (const [m, b] of notes) {
        const dur = b * BEAT_S;
        lead.note(m, n, dur, 0.22);
        if (part.second === "third") second.note(diatonicShift(m, -2), n, dur, 0.13);
        else second.note(m, n + CANON_DELAY * BEAT_S, dur, 0.1);
        n += dur;
      }
      lead.rest(n);
      second.rest(part.second === "canon" ? n + CANON_DELAY * BEAT_S : n);
      t = n + part.rest * BEAT_S;
    }
    const wait = (t - ctx.currentTime - 1) * 1000;
    this.timer = window.setTimeout(() => this.loop(t), Math.max(0, wait));
  }

  /** 低い D と A の持続音（ゆっくり息をする） */
  private drone(ctx: AudioContext, dest: AudioNode) {
    const g = ctx.createGain();
    g.gain.value = 0.07;
    const lp = ctx.createBiquadFilter();
    lp.type = "lowpass";
    lp.frequency.value = 500;
    lp.connect(g).connect(dest);
    for (const [hz, gain] of [
      [73.42, 1],
      [110, 0.6],
      [146.83, 0.35],
    ] as const) {
      const o = ctx.createOscillator();
      o.type = "triangle";
      o.frequency.value = hz;
      const og = ctx.createGain();
      og.gain.value = gain;
      o.connect(og).connect(lp);
      o.start();
    }
    const breathe = ctx.createOscillator();
    breathe.frequency.value = 0.06;
    const depth = ctx.createGain();
    depth.gain.value = 0.03;
    breathe.connect(depth).connect(g.gain);
    breathe.start();
  }

  /** 寄せては返す波：低くこもらせた雑音を、ゆっくり大きく・小さくする */
  private waves(ctx: AudioContext, dest: AudioNode) {
    const len = ctx.sampleRate * 4;
    const buf = ctx.createBuffer(2, len, ctx.sampleRate);
    for (let ch = 0; ch < 2; ch++) {
      const d = buf.getChannelData(ch);
      for (let i = 0; i < len; i++) d[i] = Math.random() * 2 - 1;
    }
    const src = ctx.createBufferSource();
    src.buffer = buf;
    src.loop = true;
    const lp = ctx.createBiquadFilter();
    lp.type = "lowpass";
    lp.frequency.value = 420;
    const g = ctx.createGain();
    g.gain.value = 0.035;
    src.connect(lp).connect(g).connect(dest);
    const swell = ctx.createOscillator();
    swell.frequency.value = 0.09;
    const depth = ctx.createGain();
    depth.gain.value = 0.03;
    swell.connect(depth).connect(g.gain);
    swell.start();
    src.start();
  }
}
