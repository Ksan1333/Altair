// ツール（2026-12-07 ユーザーの希望）：会話で使える道具を、アプリ（キット）ごとのフォルダーにまとめて見せる。入れる・外すもここで。
// 会話に渡すのは「基本」と、話した内容から推測したフォルダーの道具だけ（toolkit.rs）。
import { BrowserPanel } from "../components/BrowserPanel";
import { ToolList, ToolSettingsPanel } from "./Settings";

export function ToolsScreen() {
  return (
    <div className="page">
      <header className="page-head">
        <div>
          <h1>ツール</h1>
          <p className="sub">
            会話で Altair が使える道具です。アプリごとのフォルダーにまとめています。会話には「基本」と、話した内容に合うフォルダーの道具だけを渡します。外した道具は会話で使いません。確認が要る道具は、実行の前に画面と声で確かめます。
          </p>
        </div>
      </header>
      <ToolList />
      <ToolSettingsPanel />
      <BrowserPanel />
    </div>
  );
}
