import { describe, expect, it } from "vitest";
import { creditOf, downsample, encodeWav, joinChunks, seconds, type VoiceStatus } from "./voice";

describe("声の下ごしらえ", () => {
  it("48kHz を 16kHz に直す", () => {
    const x = Float32Array.from({ length: 48000 }, (_, i) => i);
    const y = downsample(x, 48000, 16000);
    expect(y.length).toBe(16000);
    expect(y[100]).toBeCloseTo(300);
    expect(downsample(x, 16000, 16000)).toBe(x);
  });

  it("16bit・モノラルの WAV にする", () => {
    const wav = new DataView(encodeWav(Float32Array.from([0, 1, -1, 2]), 16000));
    expect(wav.byteLength).toBe(44 + 8);
    expect(String.fromCharCode(...[0, 1, 2, 3].map((i) => wav.getUint8(i)))).toBe("RIFF");
    expect(wav.getUint32(24, true)).toBe(16000);
    expect(wav.getUint16(22, true)).toBe(1);
    expect([0, 1, 2, 3].map((i) => wav.getInt16(44 + i * 2, true))).toEqual([0, 32767, -32767, 32767]);
  });

  it("つなぐ・秒の表示・クレジット", () => {
    expect([...joinChunks([Float32Array.from([1, 2]), Float32Array.from([3])])]).toEqual([1, 2, 3]);
    expect(seconds(1640)).toBe("1.6 秒");
    expect(seconds(null)).toBe("—");
    expect(creditOf(undefined)).toBe("VOICEVOX");
    expect(creditOf({ character: { name: "ずんだもん", style: "ノーマル", credit: "VOICEVOX:ずんだもん" } } as VoiceStatus)).toBe("VOICEVOX:ずんだもん");
  });
});
