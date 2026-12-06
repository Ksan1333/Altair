// 応答の Markdown 描画（F-CHAT-07）。最初のバンドルに入れないよう、Markdown.tsx から遅れて読み込む。
// LLM の出力は信用しない: 生の HTML は描かず、画像も読み込まない（外部へ通信しないため）。
// リンクも開かず、飛び先を文字で見せるだけにする。
import { isValidElement, memo, useRef, useState, type ReactNode } from "react";
import ReactMarkdown, { type Components } from "react-markdown";
import rehypeHighlight from "rehype-highlight";
import remarkGfm from "remark-gfm";
import { Icon } from "./Icon";

function CopyButton({ text }: { text: () => string }) {
  const [done, setDone] = useState(false);
  return (
    <button
      type="button"
      className="btn ghost small"
      onClick={async () => {
        await navigator.clipboard.writeText(text());
        setDone(true);
        setTimeout(() => setDone(false), 1500);
      }}
    >
      <Icon name={done ? "check" : "copy"} />
      {done ? "コピーしました" : "コピー"}
    </button>
  );
}

/** ```rust のように書かれた言語の名前（code 要素の className の language-xxx） */
function codeLanguage(children: ReactNode): string | null {
  const child = Array.isArray(children) ? children[0] : children;
  if (!isValidElement<{ className?: string }>(child)) return null;
  return /language-([\w+#.-]+)/.exec(child.props.className ?? "")?.[1] ?? null;
}

function CodeBlock({ children, onSendToKiln }: { children: ReactNode; onSendToKiln?: (text: string) => void }) {
  const ref = useRef<HTMLPreElement>(null);
  const text = () => ref.current?.innerText.replace(/\n$/, "") ?? "";
  const lang = codeLanguage(children);
  return (
    <div className="code-block">
      <div className="code-head">
        <span className="code-lang">
          <Icon name="code" />
          {lang ?? "コード"}
        </span>
        <span className="grow" />
        {onSendToKiln && (
          <button type="button" className="btn ghost small" onClick={() => onSendToKiln(text())}>
            <Icon name="share" />
            Kilnへ送る
          </button>
        )}
        <CopyButton text={text} />
      </div>
      <pre ref={ref}>{children}</pre>
    </div>
  );
}

const remarkPlugins = [remarkGfm];
const rehypePlugins = [rehypeHighlight];

export interface MarkdownProps {
  text: string;
  /** 生成中はハイライトを省く（毎フレームの再描画を軽くするため。完了すると色が付く） */
  streaming?: boolean;
  onSendToKiln?: (text: string) => void;
}

const MarkdownView = memo(function MarkdownView({ text, streaming, onSendToKiln }: MarkdownProps) {
  const components: Components = {
    pre: ({ children }) => <CodeBlock onSendToKiln={onSendToKiln}>{children}</CodeBlock>,
    a: ({ children, href }) => (
      <span>
        {children}
        {href && href !== String(children) && <span className="md-link-url"> ({href})</span>}
      </span>
    ),
    img: ({ alt, src }) => <span className="md-link-url">[画像: {alt || src}]</span>,
  };
  return (
    <div className={streaming ? "md cursor" : "md"}>
      <ReactMarkdown
        remarkPlugins={remarkPlugins}
        rehypePlugins={streaming ? undefined : rehypePlugins}
        components={components}
      >
        {text}
      </ReactMarkdown>
    </div>
  );
});

export default MarkdownView;
