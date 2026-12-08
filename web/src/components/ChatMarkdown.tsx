// 会話の返事の Markdown（見出し・箇条書き・表・コード・リンク）を整えて出す（2026-12-08 持ち主「会話中に書かれた md が変換されてない」）。
// HTML はそのまま差し込まない（react-markdown は既定で生の HTML を描かない）。リンクは別の窓で開く
import ReactMarkdown, { type Components } from "react-markdown";
import remarkGfm from "remark-gfm";

const components: Components = {
  a: ({ href, children }) => (
    <a href={href} target="_blank" rel="noreferrer">
      {children}
    </a>
  ),
  table: ({ children }) => (
    <div className="chat-md-table">
      <table>{children}</table>
    </div>
  ),
};

export function ChatMarkdown({ text }: { text: string }) {
  return (
    <div className="md chat-md">
      <ReactMarkdown remarkPlugins={[remarkGfm]} components={components}>
        {text}
      </ReactMarkdown>
    </div>
  );
}
