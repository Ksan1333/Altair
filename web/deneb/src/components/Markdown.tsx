// 応答の Markdown 描画の入口。react-markdown と rehype-highlight（ハイライトの言語定義を含めて大きい）は
// 起動時のバンドルに入れず、最初に応答を出すときに読み込む。読み込むまでは同じ枠に文字だけを出す。
import { lazy, memo, Suspense } from "react";
import type { MarkdownProps } from "./MarkdownView";

const MarkdownView = lazy(() => import("./MarkdownView"));

export const Markdown = memo(function Markdown(props: MarkdownProps) {
  return (
    <Suspense
      fallback={
        <div className={props.streaming ? "md md-plain cursor" : "md md-plain"}>
          <p>{props.text}</p>
        </div>
      }
    >
      <MarkdownView {...props} />
    </Suspense>
  );
});
