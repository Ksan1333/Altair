// 複数のリポジトリにまたがる作業（2026-12-06。crates/altair-core/src/work/multi.rs）。
// まとめた作業には、リポジトリごとの作業の並びと様子を出す。リポジトリごとの作業には、まとめた作業へ戻る道を出す。
import { statusLabel } from "../lib/format";
import { go } from "../lib/route";
import type { TaskDetail } from "../lib/types";

const STATE: Record<string, string> = {
  planning: "リポジトリごとに分けた計画を書いています（承認すると、リポジトリごとの作業を順に進めます）",
  running: "リポジトリごとの作業を順に進めています（前の作業が取り込めてから次を始めます）",
  stuck: "どれかの作業が失敗したか止めて聞いているので、あとの作業は始めていません（まだ取り込んでいないものは取り込みません）",
  done: "全部のリポジトリで取り込みました",
};

export function GroupCard({ task }: { task: TaskDetail }) {
  const g = task.group;
  if (!g) return null;
  if (g.role === "part") {
    return (
      <p className="sub group-part">
        まとめた作業
        <button type="button" className="link" onClick={() => g.parentId && go({ name: "work-detail", id: g.parentId })}>
          「{g.parentTitle ?? "—"}」
        </button>
        の一部です。ほかのリポジトリは読むだけで、書き換えるのはこのリポジトリだけです。
      </p>
    );
  }
  return (
    <section className={`approval group-card${g.state === "stuck" ? " stuck" : ""}`} aria-label="まとめた作業">
      <div className="approval-head">
        <span className="approval-tag">まとめた作業（{g.repos?.join("・")}）</span>
      </div>
      <p className={g.state === "stuck" ? "approval-q error" : "approval-q"}>{STATE[g.state ?? "planning"]}</p>
      {!!g.children?.length && (
        <ol className="group-children">
          {g.children.map((c) => (
            <li key={c.id}>
              <button type="button" className="link" onClick={() => go({ name: "work-detail", id: c.id })}>
                {c.title}
              </button>
              <span className="sub">
                {c.repoName ?? "—"}・{statusLabel(c.status)}
              </span>
            </li>
          ))}
        </ol>
      )}
    </section>
  );
}
