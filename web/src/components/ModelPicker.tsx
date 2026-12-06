// 作業のモデルを選ぶ（2026-12-06）。「自動」と、作業用に準備したローカルのモデル（0 円）だけ
import { localTaskChoices } from "../lib/models";
import type { ModelInfo } from "../lib/types";
import { useData } from "../lib/useData";

export function ModelPicker({ value, destination, onChange, disabled, label = "モデル" }: { value: string; destination: string; onChange: (model: string) => void; disabled?: boolean; label?: string }) {
  const models = useData<{ models: ModelInfo[] }>("/api/models");
  const choices = localTaskChoices(models.data?.models ?? [], destination);
  const selected = choices.some((c) => c.id === value) ? value : "";
  return (
    <select className="model-select" aria-label={label} value={selected} disabled={disabled} onChange={(e) => onChange(e.target.value)}>
      <option value="">自動（Altair が決める）</option>
      {choices.map((c) => (
        <option key={c.id} value={c.id}>
          {c.label}
        </option>
      ))}
    </select>
  );
}
