import { describe, expect, it } from "vitest";
import type { ModelInfo } from "./api";
import { activeParams, capabilityLabels, fitShort, formatParams, modelOptionLabel, quantBits, shortModelName, specDetails, specSummary } from "./modelSpec";

const base: ModelInfo = {
  name: "hf.co/mradermacher/Huihui-Qwen3.5-9B-abliterated-GGUF:Q5_K_M",
  size: 6.66 * 1024 ** 3,
  quantization: "Q5_K_M",
  parameterSize: "8.95B",
  family: "qwen35",
  contextLength: 262144,
  capabilities: ["completion", "tools", "thinking", "vision"],
  experts: null,
  fit: "comfortable",
};

describe("モデルのスペック", () => {
  it("Hugging Face の名前を短くする", () => {
    expect(shortModelName(base.name)).toBe("Huihui-Qwen3.5-9B-abliterated");
    expect(shortModelName("hf.co/mradermacher/gemma-4-31B-it-uncensored-heretic-i1-GGUF:IQ3_XXS")).toBe("gemma-4-31B-it-uncensored-heretic");
    expect(shortModelName("hf.co/soyaakinohara/Spark-X2.5-4B-Heretic-jp-gguf:Q4_K_M")).toBe("Spark-X2.5-4B-Heretic-jp");
    expect(shortModelName("qwen3.5:9b")).toBe("qwen3.5:9b");
  });

  it("パラメータ数を丸める", () => {
    expect(formatParams("8.95B")).toBe("9B");
    expect(formatParams("34.7B")).toBe("35B");
    expect(formatParams("1.72B")).toBe("1.7B");
    expect(formatParams("494M")).toBe("494M");
    expect(formatParams(null)).toBe(null);
    expect(formatParams("不明")).toBe("不明");
  });

  it("MoE の動かす規模を名前から読む", () => {
    expect(activeParams("hf.co/mradermacher/Huihui-Qwen3.6-35B-A3B-abliterated-i1-GGUF:Q4_K_M")).toBe("3B");
    expect(activeParams("gemma-4-26B-A4B-it")).toBe("4B");
    expect(activeParams("gemma-4-E4B-it")).toBe(null);
    expect(activeParams(base.name)).toBe(null);
  });

  it("量子化のビット数", () => {
    expect(quantBits("Q4_K_M")).toBe(4);
    expect(quantBits("IQ3_XXS")).toBe(3);
    expect(quantBits("UD-IQ3_XXS")).toBe(3);
    expect(quantBits("Q8_0")).toBe(8);
    expect(quantBits("F16")).toBe(16);
    expect(quantBits("BF16")).toBe(16);
    expect(quantBits(null)).toBe(null);
  });

  it("機能は画像・思考・道具を出す", () => {
    expect(capabilityLabels(base.capabilities)).toEqual(["画像", "思考", "道具"]);
    expect(capabilityLabels(["completion"])).toEqual([]);
  });

  it("GPU への載り方。MoE は CPU 併用でも影響が小さいと添える", () => {
    expect(fitShort("cpu_mix", false)).toBe("一部CPU（遅め）");
    expect(fitShort("cpu_mix", true)).toBe("一部CPU（MoEなので影響小）");
    expect(fitShort("unknown", false)).toBe(null);
    expect(fitShort(undefined, false)).toBe(null);
  });

  it("プルダウンの項目", () => {
    expect(specSummary(base)).toBe("9B・5ビット・6.7 GB・GPUに収まる");
    expect(modelOptionLabel(base)).toBe("Huihui-Qwen3.5-9B-abliterated ｜ 9B・5ビット・6.7 GB・GPUに収まる");
    const moe: ModelInfo = {
      ...base,
      name: "hf.co/mradermacher/Huihui-Qwen3.6-35B-A3B-abliterated-i1-GGUF:Q4_K_M",
      parameterSize: "34.7B",
      quantization: "Q4_K_M",
      size: 21.2 * 1e9,
      experts: { count: 256, used: 8 },
      fit: "cpu_mix",
    };
    expect(specSummary(moe)).toBe("35B MoE（使うのは3B）・4ビット・19.7 GB・一部CPU（MoEなので影響小）");
    // 詳細が取れない（llama.cpp など）ときも名前は出る
    expect(modelOptionLabel({ ...base, name: "local.gguf", size: 0, quantization: null, parameterSize: null, fit: null })).toBe("local.gguf");
  });

  it("詳しいスペック", () => {
    const labels = specDetails({ ...base, experts: { count: 128, used: 8 }, name: "x-30B-A3B" }).map((i) => i.label);
    expect(labels).toEqual(["9B", "MoE・使うのは約3B", "Q5_K_M（5ビット）", "6.7 GB", "GPUに収まる", "画像", "思考", "道具", "最大 262k"]);
    expect(specDetails({ ...base, quantization: null, size: 0, fit: null, capabilities: [], contextLength: null, parameterSize: null })).toEqual([]);
  });
});
