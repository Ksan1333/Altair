import { groupShots } from "../lib/shots";
import type { TaskDetail } from "../lib/types";

/** 取り込みの前に Altair が撮った画面。画像はモデルに送らず、承認する人が見る */
export function WorkShots({ task }: { task: TaskDetail }) {
  const groups = groupShots(task.shots);
  if (groups.length === 0) return null;
  return (
    <div className="shots" aria-label="取り込みの前に撮った画面">
      <p className="sub shots-note">Altair が確認のあとに撮った画面です（モデルには送っていません）。</p>
      {groups.map((g) => (
        <section className={`shots-group ${g.surface}`} key={g.surface} aria-label={g.surface === "pc" ? "PC の画面" : "Vega の画面"}>
          <h4 className="shots-head">{g.surface === "pc" ? "PC" : "Vega"}</h4>
          <div className="shots-grid">
            {g.shots.map((s) => (
              <figure className="shot" key={s.id}>
                <img
                  src={`/api/tasks/${task.id}/shots/${s.id}`}
                  alt={`${g.surface === "pc" ? "PC" : "Vega"} の ${s.screen} の画面`}
                  loading="lazy"
                  decoding="async"
                />
                <figcaption>{s.name}</figcaption>
              </figure>
            ))}
          </div>
        </section>
      ))}
    </div>
  );
}
