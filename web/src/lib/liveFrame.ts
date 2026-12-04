export interface LiveFrame {
  tasks?: number;
  approvals?: number;
}

export function parseLiveFrame(raw: string): LiveFrame | null {
  let value: unknown;
  try {
    value = JSON.parse(raw);
  } catch {
    return null;
  }
  if (!value || typeof value !== "object") return null;
  const o = value as Record<string, unknown>;
  const frame: LiveFrame = {};
  if (typeof o.tasks === "number" && Number.isFinite(o.tasks)) frame.tasks = o.tasks;
  if (typeof o.approvals === "number" && Number.isFinite(o.approvals)) frame.approvals = o.approvals;
  return frame.tasks === undefined && frame.approvals === undefined ? null : frame;
}
