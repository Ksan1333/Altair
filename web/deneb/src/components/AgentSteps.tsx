// エージェントモードで AI が使った道具の並び。許可待ちのものは差分やコマンドを開いて見せ、「許可」「拒否」を出す。
import { memo, useState } from "react";
import type { AgentStep } from "../lib/api";
import { diffLineKind, statusLabel, stepTarget, toolLabel } from "../lib/agent";
import { Icon, type IconName } from "./Icon";
import { Markdown } from "./Markdown";

const TOOL_ICONS: Record<string, IconName> = {
  list_dir: "folder",
  read_file: "file",
  search: "search",
  write_file: "edit",
  edit_file: "edit",
  run_command: "code",
};

/** 差分（行頭の + と - で色を分ける）。コマンドは見出しのあとをそのまま出す */
export function StepPreview({ text }: { text: string }) {
  const lines = text.split("\n");
  return (
    <div className="step-preview">
      {lines.map((line, i) => {
        const kind = diffLineKind(line, i);
        return (
          <div key={i} className={`diff-line ${kind}`}>
            {line || " "}
          </div>
        );
      })}
    </div>
  );
}

function StepCard({ step, onApprove }: { step: AgentStep; onApprove?: (id: string, allow: boolean) => void }) {
  const [answered, setAnswered] = useState(false);
  const pending = step.status === "pending";
  const icon = TOOL_ICONS[step.tool] ?? "settings";
  const head = (
    <>
      <Icon name={icon} />
      <span className="step-tool">{toolLabel(step.tool)}</span>
      <code className="step-target" title={stepTarget(step)}>
        {stepTarget(step)}
      </code>
      <span className={`step-status ${step.status}`}>
        {step.status === "running" && <span className="cursor" />}
        {statusLabel(step.status)}
      </span>
    </>
  );
  if (pending) {
    return (
      <div className="agent-step pending" role="group" aria-label={`${toolLabel(step.tool)}の許可`}>
        <div className="step-head">{head}</div>
        {step.preview && <StepPreview text={step.preview} />}
        <div className="step-actions">
          <span className="sub grow">この操作を行ってよいですか？</span>
          <button
            type="button"
            className="btn small"
            disabled={answered || !onApprove}
            onClick={() => {
              setAnswered(true);
              onApprove?.(step.id, false);
            }}
          >
            拒否
          </button>
          <button
            type="button"
            className="btn small primary"
            disabled={answered || !onApprove}
            onClick={() => {
              setAnswered(true);
              onApprove?.(step.id, true);
            }}
          >
            <Icon name="check" />
            許可
          </button>
        </div>
      </div>
    );
  }
  const hasBody = !!step.preview || !!step.result;
  return (
    <details className={`agent-step ${step.status}`}>
      <summary className="step-head">
        {head}
        {hasBody && <Icon name="chevronRight" className="disclosure" />}
      </summary>
      {step.preview && <StepPreview text={step.preview} />}
      {step.result && <pre className="step-result">{step.result}</pre>}
    </details>
  );
}

interface Props {
  steps: AgentStep[];
  /** 応答の途中だけ渡す（許可待ちに答える） */
  onApprove?: (id: string, allow: boolean) => void;
}

export const AgentSteps = memo(function AgentSteps({ steps, onApprove }: Props) {
  if (steps.length === 0) return null;
  return (
    <div className="agent-steps">
      {steps.map((s) => (
        <div key={s.id} className="agent-round">
          {s.preface.trim() && <Markdown text={s.preface} streaming={false} />}
          <StepCard step={s} onApprove={onApprove} />
        </div>
      ))}
    </div>
  );
});
