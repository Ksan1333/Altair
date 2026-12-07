// モデルとエージェント（2026-12-08 ユーザーの希望「サイドバーに出して、同じ画面に 2 カラムで」）。中身は設定にあったものをそのまま使う
import { AgentSettings, ModelSettings } from "./Settings";

export function AiScreen() {
  return (
    <div className="page ai-page">
      <header className="page-head">
        <div>
          <h1>モデルとエージェント</h1>
          <p className="sub">左は会話と作業に使うモデル、右は作業をする OpenCode と、決まった段階で回す手順です。</p>
        </div>
      </header>
      <div className="ai-cols">
        <div className="ai-col">
          <h2>モデル</h2>
          <ModelSettings />
        </div>
        <div className="ai-col">
          <h2>エージェント</h2>
          <AgentSettings />
        </div>
      </div>
    </div>
  );
}
