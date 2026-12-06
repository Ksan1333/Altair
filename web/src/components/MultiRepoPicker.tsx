// 複数のリポジトリを選ぶ（2026-12-06 持ち主の希望。crates/altair-core/src/work/multi.rs）。主のリポジトリを 1 つ決める。
import type { Repo } from "../lib/types";

const RANK: Record<string, number> = { local: 2, no_retention: 1, open: 0 };

/// いちばん厳しい送り先（1 つでもローカルだけなら全部ローカルのモデル）
export function strictest(dests: string[]): string {
  return dests.reduce((a, d) => ((RANK[d] ?? 0) > (RANK[a] ?? 0) ? d : a), "open");
}

const DEST_TEXT: Record<string, string> = { local: "ローカルだけ", no_retention: "記録を残さない所だけ", open: "制限なし" };

export function MultiRepoPicker({ repos, picked, primary, onPicked, onPrimary }: { repos: Repo[]; picked: string[]; primary: string; onPicked: (ids: string[]) => void; onPrimary: (id: string) => void }) {
  const toggle = (id: string) => {
    const next = picked.includes(id) ? picked.filter((x) => x !== id) : [...picked, id];
    onPicked(next);
    if (!next.includes(primary)) onPrimary(next[0] ?? "");
    else if (!primary && next.length) onPrimary(next[0]);
  };
  const dest = strictest(repos.filter((r) => picked.includes(r.id)).map((r) => r.destination));
  return (
    <fieldset className="field">
      <legend>リポジトリ（2〜5 つ。主を 1 つ）</legend>
      <ul className="multi-repos">
        {repos.map((r) => {
          const on = picked.includes(r.id);
          return (
            <li key={r.id}>
              <label className="check">
                <input type="checkbox" checked={on} disabled={!on && picked.length >= 5} onChange={() => toggle(r.id)} />
                {r.name}
              </label>
              {on && (
                <label className="radio">
                  <input type="radio" name="multi-primary" checked={primary === r.id} onChange={() => onPrimary(r.id)} />主
                </label>
              )}
            </li>
          );
        })}
      </ul>
      <span className="sub">
        まず主のリポジトリで、リポジトリごとに何を変えるかを分けた計画を書きます。承認すると、リポジトリごとの作業を順に（前の作業が取り込めてから次を）進めます。どれかが失敗・止めて聞いたら、あとの作業は始めません。
        {picked.length >= 2 && `送り先は、選んだうちいちばん厳しい「${DEST_TEXT[dest] ?? dest}」にそろえます。`}
      </span>
    </fieldset>
  );
}
