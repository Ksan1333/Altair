// モデルが書いた Markdown（計画など）を、記号を見せずに整えて出す。HTML は差し込まず React の要素で組み立てる（lib/markdown.ts）。
import { parseBlocks, parseInline } from "../lib/markdown";

function Line({ text }: { text: string }) {
  return (
    <>
      {parseInline(text).map((p, i) =>
        p.type === "code" ? <code key={i}>{p.text}</code> : p.type === "bold" ? <strong key={i}>{p.text}</strong> : <span key={i}>{p.text}</span>,
      )}
    </>
  );
}

export function Markdown({ text }: { text: string }) {
  return (
    <div className="md">
      {parseBlocks(text).map((b, i) => {
        switch (b.type) {
          case "h":
            // 計画の中の見出しは、カードの見出しより小さく（h4 にそろえる）
            return (
              <h4 key={i} className={b.level <= 2 ? "md-h1" : "md-h2"}>
                <Line text={b.text} />
              </h4>
            );
          case "ul":
          case "ol": {
            const items = b.items.map((it, j) => (
              <li key={j}>
                <Line text={it} />
              </li>
            ));
            return b.type === "ol" ? (
              <ol key={i} start={b.start}>
                {items}
              </ol>
            ) : (
              <ul key={i}>{items}</ul>
            );
          }
          case "code":
            return (
              <pre key={i}>
                <code>{b.text}</code>
              </pre>
            );
          default:
            return (
              <p key={i}>
                <Line text={b.text} />
              </p>
            );
        }
      })}
    </div>
  );
}
