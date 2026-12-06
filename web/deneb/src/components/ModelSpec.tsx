// 選んだモデルのスペックを小さく並べる。`compact` なら札にせず「·」で区切った 1 行にする（入力欄の下で使う）
import type { ModelInfo } from "../lib/api";
import { specDetails } from "../lib/modelSpec";

export function ModelSpecLine({ model, compact }: { model: ModelInfo | undefined; compact?: boolean }) {
  if (!model) return null;
  const items = specDetails(model);
  if (items.length === 0) return null;
  return (
    <div className={compact ? "spec-line compact" : "spec-line"} aria-label={`${model.name} のスペック`} title={model.name}>
      {items.map((i) => (
        <span key={i.label} className={`spec-item ${i.tone ?? ""}`} title={i.title}>
          {i.tone && <span className="dot" aria-hidden="true" />}
          {i.label}
        </span>
      ))}
    </div>
  );
}
