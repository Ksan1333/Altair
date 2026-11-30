// 宇宙の BGM（design-system.md の「音」）。既存の曲は使わず、Web Audio でその場に作る。PC の窓が見えている間だけ、小さく流す。
//   ・低いうねり：A1 付近の 2 つの音をわずかにずらして重ね、ゆっくり息をするように大きさと明るさを変える
//   ・不安：半音上（B♭1）のかすかな音が、ゆっくり出ては消える
//   ・遠い音：暗い音階（A・B♭・C・D・E♭）の柔らかい音が、3〜8 秒ごとにひとつ、長い残響の中で鳴る
//   ・鈴：12〜30 秒に 1 回、遠くで金属のような音（倍音をずらす）
//   ・ノイズ：まばらなパチッという小さな音（フィルムの傷の音）
//   ・きらめき：2〜6.5 秒ごとに、結晶のような高い短い鈴を 1〜4 つ（音の高さを毎回少し揺らす）
// 鳴らし始めは 4 秒かけて大きくし、止めるときは 0.8 秒で消してから AudioContext を止める。

/** 設定の音量（0〜100）から、いちばん外の大きさ。耳に合わせて 1.5 乗し、100 で 0.9 倍 */
export function masterGain(volume: number): number {
  const v = Math.min(100, Math.max(0, volume)) / 100;
  return Math.pow(v, 1.5) * 0.9;
}

/** 遠い音に使う音階（Hz）。A のマイナーに半音（B♭）と E♭ を混ぜ、落ち着かない響きにする */
export const DARK_SCALE = [220, 233.08, 261.63, 293.66, 311.13, 440];

/** 鈴の倍音（基音に対する比と大きさ）。整数倍からずらして金属の響きにする */
export const BELL_PARTIALS: [number, number][] = [
  [1, 1],
  [2.76, 0.5],
  [5.4, 0.25],
  [8.93, 0.12],
];

/** 結晶のきらめきの音の高さ（Hz）。E6 から E7 の明るい五音 */
export const CRYSTAL_SCALE = [1318.5, 1568, 1760, 2093, 2349.3, 2637];

/** 結晶の倍音（比と大きさ）。2 倍と 3 倍の少し上を混ぜて、ガラスのような響きにする */
export const CRYSTAL_PARTIALS: [number, number][] = [
  [1, 1],
  [2.003, 0.3],
  [3.01, 0.12],
  [4.2, 0.06],
];

type Ctx = AudioContext;

export function impulse(ctx: Ctx, seconds: number, decay: number): AudioBuffer {
  const len = Math.floor(ctx.sampleRate * seconds);
  const buf = ctx.createBuffer(2, len, ctx.sampleRate);
  for (let ch = 0; ch < 2; ch++) {
    const d = buf.getChannelData(ch);
    for (let i = 0; i < len; i++) d[i] = (Math.random() * 2 - 1) * Math.pow(1 - i / len, decay);
  }
  return buf;
}

function lfo(ctx: Ctx, hz: number, depth: number, target: AudioParam) {
  const o = ctx.createOscillator();
  o.frequency.value = hz;
  const g = ctx.createGain();
  g.gain.value = depth;
  o.connect(g).connect(target);
  o.start();
  return o;
}

export class Ambience {
  private ctx: Ctx | null = null;
  private master: GainNode | null = null;
  private dry: GainNode | null = null;
  private timers: number[] = [];
  private playing = false;

  /** 流し始める（もう流れていれば音量だけ変える）。自動再生が止められたら、最初に触ったときに始める */
  play(volume: number) {
    if (this.playing) {
      this.setVolume(volume);
      return;
    }
    this.playing = true;
    if (!this.ctx) this.build();
    const ctx = this.ctx;
    if (!ctx || !this.master) return;
    const now = ctx.currentTime;
    this.master.gain.cancelScheduledValues(now);
    this.master.gain.setValueAtTime(this.master.gain.value, now);
    this.master.gain.linearRampToValueAtTime(masterGain(volume), now + 4);
    void ctx.resume().catch(() => undefined);
    if (ctx.state !== "running") this.resumeOnGesture();
    this.schedule();
  }

  setVolume(volume: number) {
    if (!this.ctx || !this.master || !this.playing) return;
    this.master.gain.setTargetAtTime(masterGain(volume), this.ctx.currentTime, 0.3);
  }

  /** 0.8 秒で消して止める */
  pause() {
    if (!this.playing) return;
    this.playing = false;
    for (const t of this.timers) clearTimeout(t);
    this.timers = [];
    const ctx = this.ctx;
    if (!ctx || !this.master) return;
    const now = ctx.currentTime;
    this.master.gain.cancelScheduledValues(now);
    this.master.gain.setValueAtTime(this.master.gain.value, now);
    this.master.gain.linearRampToValueAtTime(0, now + 0.8);
    const t = window.setTimeout(() => {
      if (!this.playing) void ctx.suspend().catch(() => undefined);
    }, 900);
    this.timers.push(t);
  }

  close() {
    this.pause();
    void this.ctx?.close().catch(() => undefined);
    this.ctx = null;
  }

  private resumeOnGesture() {
    const go = () => {
      window.removeEventListener("pointerdown", go);
      window.removeEventListener("keydown", go);
      if (this.playing) void this.ctx?.resume().catch(() => undefined);
    };
    window.addEventListener("pointerdown", go);
    window.addEventListener("keydown", go);
  }

  private build() {
    const Ac = window.AudioContext;
    if (!Ac) return;
    const ctx = new Ac();
    this.ctx = ctx;
    const master = ctx.createGain();
    master.gain.value = 0;
    master.connect(ctx.destination);
    this.master = master;
    // 残響（宇宙の広さ）
    const verb = ctx.createConvolver();
    verb.buffer = impulse(ctx, 6, 2.5);
    const wet = ctx.createGain();
    wet.gain.value = 0.7;
    verb.connect(wet).connect(master);
    const dry = ctx.createGain();
    dry.gain.value = 0.6;
    dry.connect(master);
    dry.connect(verb);
    this.dry = dry;

    // 低いうねり
    const lp = ctx.createBiquadFilter();
    lp.type = "lowpass";
    lp.frequency.value = 240;
    lp.Q.value = 0.7;
    const drone = ctx.createGain();
    drone.gain.value = 0.32;
    lp.connect(drone).connect(dry);
    for (const [hz, type, gain] of [
      [55, "sine", 0.9],
      [55.35, "sine", 0.7],
      [82.41, "triangle", 0.18],
      [110.2, "sine", 0.12],
    ] as const) {
      const o = ctx.createOscillator();
      o.type = type;
      o.frequency.value = hz;
      const g = ctx.createGain();
      g.gain.value = gain;
      o.connect(g).connect(lp);
      o.start();
    }
    lfo(ctx, 0.045, 110, lp.frequency);
    lfo(ctx, 0.07, 0.1, drone.gain);

    // 不安：半音上がかすかに出ては消える
    const dis = ctx.createOscillator();
    dis.frequency.value = 58.27;
    const disGain = ctx.createGain();
    disGain.gain.value = 0.06;
    dis.connect(disGain).connect(lp);
    dis.start();
    lfo(ctx, 0.021, 0.06, disGain.gain);
  }

  private later(ms: number, f: () => void) {
    const t = window.setTimeout(() => {
      this.timers = this.timers.filter((x) => x !== t);
      if (this.playing) f();
    }, ms);
    this.timers.push(t);
  }

  private schedule() {
    const tone = () => {
      this.tone();
      this.later(3000 + Math.random() * 5000, tone);
    };
    const bell = () => {
      this.bell();
      this.later(12000 + Math.random() * 18000, bell);
    };
    const crackle = () => {
      this.crackle();
      this.later(400 + Math.random() * 2600, crackle);
    };
    this.later(2500, tone);
    this.later(9000, bell);
    this.later(1500, crackle);
    const crystal = () => {
      this.crystal();
      this.later(2000 + Math.random() * 4500, crystal);
    };
    this.later(4000, crystal);
  }

  /** 結晶のきらめき：高い音の短い鈴を 1〜4 つ、少しずつずらして鳴らす（音の高さは毎回少し揺らす） */
  private crystal() {
    const ctx = this.ctx;
    if (!ctx || !this.dry) return;
    const count = 1 + Math.floor(Math.random() * 4);
    const pan = ctx.createStereoPanner();
    pan.pan.value = Math.random() * 1.6 - 0.8;
    pan.connect(this.dry);
    let at = ctx.currentTime;
    for (let n = 0; n < count; n++) {
      const hz = CRYSTAL_SCALE[Math.floor(Math.random() * CRYSTAL_SCALE.length)] * (0.98 + Math.random() * 0.04);
      const decay = 0.6 + Math.random() * 0.9;
      const g = ctx.createGain();
      g.gain.setValueAtTime(0, at);
      g.gain.linearRampToValueAtTime(0.035 * (0.6 + Math.random() * 0.4), at + 0.004);
      g.gain.exponentialRampToValueAtTime(0.0001, at + decay);
      g.connect(pan);
      for (const [ratio, amp] of CRYSTAL_PARTIALS) {
        const o = ctx.createOscillator();
        o.frequency.value = hz * ratio;
        const a = ctx.createGain();
        a.gain.value = amp;
        o.connect(a).connect(g);
        o.start(at);
        o.stop(at + decay + 0.05);
      }
      at += 0.07 + Math.random() * 0.12;
    }
  }

  private tone() {
    const ctx = this.ctx;
    if (!ctx || !this.dry) return;
    const hz = DARK_SCALE[Math.floor(Math.random() * DARK_SCALE.length)];
    const now = ctx.currentTime;
    const g = ctx.createGain();
    g.gain.setValueAtTime(0, now);
    g.gain.linearRampToValueAtTime(0.08, now + 0.8);
    g.gain.exponentialRampToValueAtTime(0.0001, now + 5);
    const pan = ctx.createStereoPanner();
    pan.pan.value = Math.random() * 1.2 - 0.6;
    g.connect(pan).connect(this.dry);
    for (const [mul, amp] of [
      [1, 1],
      [2, 0.15],
    ]) {
      const o = ctx.createOscillator();
      o.frequency.value = hz * mul;
      const a = ctx.createGain();
      a.gain.value = amp;
      o.connect(a).connect(g);
      o.start(now);
      o.stop(now + 5.2);
    }
  }

  private bell() {
    const ctx = this.ctx;
    if (!ctx || !this.dry) return;
    const base = [880, 1046.5, 1244.5][Math.floor(Math.random() * 3)];
    const now = ctx.currentTime;
    const pan = ctx.createStereoPanner();
    pan.pan.value = Math.random() * 1.6 - 0.8;
    // 遠くで鳴るので、直接の音は小さく、残響を多めに
    const g = ctx.createGain();
    g.gain.value = 0.03;
    g.connect(pan).connect(this.dry);
    for (const [ratio, amp] of BELL_PARTIALS) {
      const o = ctx.createOscillator();
      o.frequency.value = base * ratio;
      const a = ctx.createGain();
      a.gain.setValueAtTime(0, now);
      a.gain.linearRampToValueAtTime(amp, now + 0.01);
      a.gain.exponentialRampToValueAtTime(0.0001, now + 7 / ratio + 1);
      o.connect(a).connect(g);
      o.start(now);
      o.stop(now + 8.5);
    }
  }

  private crackle() {
    const ctx = this.ctx;
    if (!ctx || !this.master) return;
    const len = Math.floor(ctx.sampleRate * 0.006);
    const buf = ctx.createBuffer(1, len, ctx.sampleRate);
    const d = buf.getChannelData(0);
    for (let i = 0; i < len; i++) d[i] = (Math.random() * 2 - 1) * (1 - i / len);
    const src = ctx.createBufferSource();
    src.buffer = buf;
    const hp = ctx.createBiquadFilter();
    hp.type = "highpass";
    hp.frequency.value = 2500;
    const g = ctx.createGain();
    g.gain.value = 0.01 + Math.random() * 0.02;
    const pan = ctx.createStereoPanner();
    pan.pan.value = Math.random() * 2 - 1;
    src.connect(hp).connect(g).connect(pan).connect(this.master);
    src.start();
  }
}
