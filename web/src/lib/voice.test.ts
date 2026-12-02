import { describe, expect, it } from "vitest";
import { creditOf, seconds, type VoiceStatus } from "./voice";

describe("声の表示", () => {
  it("秒の表示・クレジット", () => {
    expect(seconds(1600)).toBe("1.6 秒");
    expect(seconds(null)).toBe("—");
    expect(creditOf(undefined)).toBe("VOICEVOX");
    expect(creditOf({ character: { name: "[声の名前]", style: "ノーマル", credit: "VOICEVOX:[声の名前]" } } as VoiceStatus)).toBe("VOICEVOX:[声の名前]");
  });
});
