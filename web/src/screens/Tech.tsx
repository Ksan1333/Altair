// 技術（2026-12-03 ユーザーの希望「会話・アーティファクト・音声認識・音声書き出しなど全ての技術の詳細を確認できる画面」）。
// ナビのお知らせの上。中身は仕様書 docs/APP_SPECIFICATION.md の要約で、仕組みを変えたらここも直す。
// 声の部品の様子と選んでいる声だけは、本体から読んで今の値を出す。
import { SeqFlow } from "../components/SeqFlow";
import { useVoiceStatus } from "../components/TalkButton";
import { creditOf } from "../lib/voice";

interface Row {
  name: string;
  body: string;
}
/** 流れの図の 1 こま。out は PC の外へ出るところ（色を変える） */
interface Step {
  t: string;
  s?: string;
  out?: boolean;
}
interface Part {
  id: string;
  title: string;
  lead: string;
  rows: Row[];
}

// 図（2026-12-03 ユーザーの希望「分かりにくいので図示して」）。項目ごとに、左から右へ流れる箱と矢印で描く
const FLOWS: Record<string, { name: string; steps: Step[] }[]> = {
  chat: [
    {
      name: "ひとことを送ってから返事が出るまで",
      steps: [
        { t: "ひとこと", s: "文字・ファイル・画像・PDF" },
        { t: "内蔵サーバー", s: "履歴 20 件と記憶を添える" },
        { t: "中継", s: "ここで API の鍵を付ける" },
        { t: "0 円のモデル", s: "Cerebras・Gemini など。有料は答え直すときだけ", out: true },
        { t: "Tavily", s: "調べるときだけ。検索の言葉だけ", out: true },
        { t: "画面", s: "1 文字ずつ流す" },
        { t: "DB", s: "会話と使った金額を残す" },
      ],
    },
    {
      name: "リサーチ",
      steps: [
        { t: "頼み" },
        { t: "観点に分ける", s: "3〜6 個" },
        { t: "5〜10 回調べる", s: "Tavily の深い検索", out: true },
        { t: "報告書", s: "出典の番号つきの文書" },
      ],
    },
  ],
  artifact: [
    {
      name: "作ってから動くまで",
      steps: [
        { t: "モデルの返事", s: "<artifact> の印で囲んで書く", out: true },
        { t: "切り出す", s: "流れの途中で Altair が拾う" },
        { t: "版にして残す", s: "DB。直すと版が増える" },
        { t: "切り離した枠", s: "iframe の sandbox。Cookie・API・外の通信に触れない" },
        { t: "あなたの画面", s: "表示とコードを切り替え" },
      ],
    },
  ],
  listen: [
    {
      name: "声が頼みになるまで（全部この PC の中）",
      steps: [
        { t: "マイク", s: "cpal。16kHz にする" },
        { t: "物音を引く", s: "RNNoise。キーボードの音など" },
        { t: "区切る", s: "黙ったら話し終わり" },
        { t: "文字にする", s: "whisper.cpp（GPU）" },
        { t: "呼び方か見る", s: "違えば文字ごと捨てる" },
        { t: "頼みにする", s: "会話と同じ道でモデルへ" },
      ],
    },
  ],
  speak: [
    {
      name: "返事が声になるまで",
      steps: [
        { t: "返事の文", s: "モデルから流れてくる", out: true },
        { t: "文で区切る", s: "最初の文からすぐ読む" },
        { t: "読みに直す", s: "英語をカタカナに・ファイル名は言わない" },
        { t: "声にする", s: "VOICEVOX（PC の中）" },
        { t: "スピーカー", s: "口の動きと吹き出しも出す" },
      ],
    },
    {
      name: "読み上げの途中で声がしたら",
      steps: [
        { t: "声らしい音", s: "0.24 秒続いたら" },
        { t: "読み上げを止める", s: "捨てずに待つ" },
        { t: "聞き取る", s: "whisper.cpp" },
        { t: "言葉なら話をやめる", s: "物音・自分の声なら続きを読む" },
      ],
    },
  ],
  work: [
    {
      name: "頼んでから取り込むまで",
      steps: [
        { t: "作業を頼む", s: "会話・声。大きな頼みは分けて順に" },
        { t: "worktree", s: "元の clone には触れない" },
        { t: "計画", s: "ふだんのモデル。解釈を 1 行で見せる", out: true },
        { t: "OpenCode が直す", s: "安いモデル。危ない操作は承認を聞く", out: true },
        { t: "確認のコマンド", s: "3 回落ちたら承認を得て上のモデルで 2 回まで" },
        { t: "取り込み", s: "rebase して Altair が push", out: true },
        { t: "お知らせ", s: "終わった・止めて聞いている" },
      ],
    },
  ],
  memory: [
    {
      name: "覚えるまでと、使うまで",
      steps: [
        { t: "会話" },
        { t: "候補を作る", s: "0 円のモデルを先に。「覚えて」はその場で", out: true },
        { t: "あなたが決める", s: "覚える・捨てる" },
        { t: "DB", s: "SQLite の全文検索" },
        { t: "次の会話に添える", s: "関係しそうなものだけ" },
      ],
    },
  ],
  notice: [
    {
      name: "知らせが届くまで",
      steps: [
        { t: "見張る", s: "作業・支出・リポジトリ" },
        { t: "間引く", s: "同じ知らせは 24 時間に 1 回・夜は控える" },
        { t: "PC の通知", s: "Windows のトースト・声" },
      ],
    },
  ],
};

const PARTS: Part[] = [
  {
    id: "base",
    title: "全体の作り",
    lead: "この PC の Altair が全部の中心です。画面は PC の窓だけで、外からは受けません（スマホの Vega は 2026-12-07 にやめました）。",
    rows: [
      { name: "PC の窓", body: "Tauri 2（Rust）。画面は WebView2 に React・Vite・TypeScript で描きます。窓・トレイ・ホットキー・録音・PC の通知は src-tauri、それ以外の本体は Tauri に依存しない altair-core（Rust）にあります。" },
      { name: "内蔵サーバー", body: "axum（Rust）。127.0.0.1 でだけ待ち、画面（web/dist を exe に埋め込んだもの）と API を配ります。返事は Server-Sent Events で 1 文字ずつ流します。" },
      { name: "データ", body: "SQLite（rusqlite）1 つ：%USERPROFILE%\\.ksanhub\\Altair\\altair.db。会話・アーティファクト・記憶・作業・支出・お知らせが入ります。設定は settings.json。" },
      { name: "API の鍵", body: "Windows の資格情報マネージャー（altair.<名前>）だけに置き、DB・設定・git には入れません。" },
    ],
  },
  {
    id: "chat",
    title: "会話",
    lead: "文字の会話も声の会話も、同じ仕組みで返事を作ります。",
    rows: [
      { name: "モデル", body: "既定は「無料（自動）」：0 円のモデルだけを Cerebras → Gemini → OpenRouter → Groq → この PC（Ollama）の順に試します。有料の DeepSeek は、返事の下の「有料のモデルで答え直す」を押すか、送る欄で選んだときだけ使います。Altair の中の中継（OpenAI 互換の形）が鍵を付けて送り、使った量と金額を記録します。" },
      { name: "切り替え", body: "断られた（残高切れ・混雑・上限）か、0 円のモデルが 40 秒答え始めないときは次を試します。うまくいった予備は、同じ会話で 15 分のあいだ先に使います。返事の横には、実際に答えたモデルを出します。" },
      { name: "学習に使われない会話", body: "無料枠のクラウドは送った内容を学習に使い得るので、体重・お金・予定などの個人の話や、外へ出さない会話には使いません（その会話はこの PC のモデルが答えます）。" },
      { name: "道具", body: "Kurashi・ReviewInsight・Basho・MediaShelf・InstaVault・Kiln・Notoha・KsanHub・天気・予定・Web のページ・専用のブラウザなど。毎回全部は渡さず、直近の言葉から推した組（キット）だけを渡し、足りなければモデルが組を足します。書く・動かすものは確認を出します。" },
      { name: "書き方", body: "返事は Markdown（見出し・箇条書き・表など）で書かせ、画面で整えて出します。聞き返すときは選択肢のボタンで 1 問ずつ聞きます。" },
      { name: "渡すもの", body: "決まりの指示・今の日時・固定した記憶と関係しそうな記憶・直近 20 のひとこと。アーティファクトは同じものなら最新の版だけを中身ごと渡します。送り先が「ローカルだけ」のリポジトリの会話には記憶を添えません。" },
      { name: "Web 検索", body: "Tavily の鍵を入れたときだけ、モデルに検索の道具を見せます（1 回の返事で 2 回まで）。写真は説明つきで受け取り、答えに合うものだけをモデルが選んで返事の下に並べます。出典はふだん閉じておきます。" },
      { name: "リサーチ", body: "送る欄の「リサーチ」を入れて送ると、頼みを観点に分けて 5〜10 回調べ（Tavily の advanced）、出典の番号を付けた報告書を文書のアーティファクトで書きます。検索は 10 回で止めます。" },
      { name: "画像と PDF", body: "画像（PNG・JPEG・WebP・GIF。1 枚 5MB まで）は DB に置き、新しい 4 枚までを Kimi に中身ごと渡します（DeepSeek は画像を読めないので、画像のある間は Kimi に頼みます）。PDF（20MB まで）は PC の中で文字を取り出して、文字のファイルとして渡します。スキャンした画像だけの PDF は読めません。" },
      { name: "題名", body: "最初の返事のあと、0 円のモデル（だめなら DeepSeek）に 20 文字ほどの題名を作らせます（裏で動かし、返事は待たせません）。" },
      { name: "遅いとき", body: "最初の言葉が 6 秒来なければ「ごめんね、時間がかかってるよ。」と伝えます。モデルが考えている間は「考えています…」。出力の上限は付けず、上限で止まったら理由を残します。" },
      { name: "操作", body: "止める（本体が流れの切れ目で止めて、そこまでを残す）・作り直す・直して送り直す（後ろの会話は消える）・探す（題名と中身の文字）・Markdown で書き出す・ピン止め・日にちで分ける。" },
      { name: "ファイル", body: "文字のファイルを 1 回に 5 つ・1 つ 10 万文字まで。ひとことの中に <file name=\"…\"> で囲んで足し、モデルにも同じ形で渡します。選ぶ・落とす・貼り付けるで付けられます。" },
    ],
  },
  {
    id: "artifact",
    title: "アーティファクト",
    lead: "会話の返事の中で、画面の試作・アイコン・文書・図を作って、会話の横で動かします。",
    rows: [
      { name: "書き方", body: "モデルが返事の中に <artifact title=\"…\" kind=\"html | react | svg | markdown | mermaid\"> を書きます。Altair が返事を残す前に取り出し、版ごとに DB に入れて、返事の文には印（⟦artifact:ID:版⟧）を残します。" },
      { name: "書いている間", body: "中身の文字は出さず、「書いています…（N 行）」のカードにします。声の会話・字幕も同じです。" },
      { name: "一部だけ直す", body: "mode=\"edit\" の中に「前」と「後」の組を書かせ、最新の版のちょうど 1 か所に当てて新しい版にします。当てられなければ理由を返事に残します。" },
      { name: "切り離し", body: "<iframe sandbox=\"allow-scripts\"> と CSP で動かします。中のスクリプトは持ち主の分からない場所（opaque origin）で動き、Altair の Cookie・API・画面に触れられず、外へも通信できません。" },
      { name: "出し方", body: "中身の高さが窓の半分までなら会話の中にそのまま出し、大きいものはカードにして右に開きます。HTML には Altair の見た目（色・書体・ボタン）を下敷きに入れます。" },
      { name: "自分で作るアプリ", body: "HTML のアーティファクトは「アプリとして保存」で、アプリの画面の「自分で作ったアプリ」に並びます。データは window.altair.load()・save() でアプリごとに 1 つの JSON（1MB まで）に残ります。試すとき（保存の前）は、データはその場だけです。" },
      { name: "ライブラリ", body: "Tailwind・Chart.js・marked（Markdown）・Mermaid（図）と、React の動かし口（preact/compat と sucrase で JSX・TypeScript をその場で変換）を exe に埋め込み、/artifact-libs/ で配ります。中身に要るものだけを読ませ、外の CDN は使いません。" },
    ],
  },
  {
    id: "listen",
    title: "声：聞き取り",
    lead: "聞き取りは全部 PC の中で行い、外の AI に送るのは文字だけです。",
    rows: [
      { name: "物音を引く", body: "RNNoise（nnnoiseless。PC の中で動くノイズ除去）でキーボードやファンの音を小さくしてから、区切りと聞き取りに回します。声らしさも出るので、声らしくない音では読み上げを止めません。設定で切れます。" },
      { name: "録音", body: "cpal でマイクを 1 つだけ開き、16kHz にして使います。ホットキー（既定 Ctrl+Alt+Space）・会話の「話す」・呼びかけで始まります。" },
      { name: "話し終わり", body: "音の大きさで見分けます。最初の 0.2 秒でまわりの音を測り、1.0 秒（設定で 0.6〜2.0 秒）黙ったら区切ります。" },
      { name: "文字にする", body: "whisper.cpp の whisper-server と日本語向けの kotoba-whisper-v2.0（q5_0）。既定は GPU（CUDA）で 1 回約 0.2 秒（CPU だと約 17 秒）。声のない所は Silero VAD で聞き取らずに捨てます。" },
      { name: "聞き違いを捨てる", body: "whisper の決まり文句・自分（Altair）の声の聞き返し・確からしさの低い短い言葉は会話に入れません。" },
      { name: "呼びかけと割り込み", body: "呼び方（既定は「アルテア」。設定で変えられ、声に出して聞こえ方を覚えさせられる）で呼ぶと聞き始めます（似た音も認める）。話している途中に声がすると読み上げを止めて聞き、聞き取って言葉になっていれば話をやめ、物音や自分の声なら続きを読みます。答え終わったら 6 秒だけ続けて聞きます。" },
    ],
  },
  {
    id: "speak",
    title: "声：読み上げ",
    lead: "返事は 1 文できたらすぐ読み始めます。",
    rows: [
      { name: "合成", body: "VOICEVOX エンジン（CPU の版）。1 文目は読点でも区切って早く読み始め、続きはその間に作ります。出力は 24kHz の WAV で、声の大きさ 10〜150% と速さを変えられます。" },
      { name: "読まないもの", body: "コードとアーティファクトの中身は読まず、「画面に出しました。」と 1 回だけ言います。" },
      { name: "キャラクター", body: "右下に選んだ VOICEVOX のキャラクターを出し、声の大きさで口の差分を 40ms ごとに切り替えます。クレジット（VOICEVOX:名前）を画面に出します。" },
      { name: "起こし方", body: "画面を開いたら部品を先に起こして温めます（最初の声まで 4.8 秒 → 1.4 秒）。5 分使わなければ止めます。" },
    ],
  },
  {
    id: "work",
    title: "作業（エージェント）",
    lead: "コードの編集は OpenCode に任せ、Altair は場所・予算・確認・取り込みを受け持ちます。",
    rows: [
      { name: "動かし方", body: "作業ごとに git worktree（%USERPROFILE%\\.altair-work）を作り、OpenCode のサーバーを 127.0.0.1 で起動して頼みます。自分が開いている clone には触りません。" },
      { name: "決まり", body: "OpenCode に git push・git tag・gh release・gh workflow をさせません。確認のコマンド（npm run check など）が通ったあと、Altair が push します。" },
      { name: "承認", body: "コマンドの許可・計画・取り込みは承認待ちにして、PC の窓から答えられます。作業ごとに金額の上限があります。" },
      { name: "やりとりと話しかけ", body: "OpenCode のセッションの発言を読み、モデルの文・考えたこと・道具の使い方を会話の形で流します（作業ごとに DB に写すので、worktree を消したあとも読めます）。下の欄から作業に一言送れ、止まった・失敗した作業もその一言で続けられます。ふだんの会話からも、作業の様子を聞いたり一言伝えたりできます（ローカルだけのリポジトリの作業は、ローカルだけの会話からしか見えません）。" },
      { name: "添える記憶", body: "作業には、固定した記憶・リポジトリの名前が出る記憶・決めたことと好みだけを添えます。ありふれた言葉で別の話まで外のモデルに送らないためです。" },
      { name: "Claude に回す", body: "止めた作業は、その worktree で claude remote-control を新しいコンソールに開きます。Claude の契約のログインには Altair は触れません。" },
    ],
  },
  {
    id: "memory",
    title: "記憶",
    lead: "覚えたことを、関係しそうな頼みのときだけ添えます。",
    rows: [
      { name: "探し方", body: "SQLite の全文検索（FTS5 の trigram）。日本語でも形態素解析なしで探せます。2 文字の言葉は文字の一部で探します。固定した記憶は毎回添えます。" },
      { name: "覚え方", body: "「〜を覚えて」「〜を忘れて」はその場で。会話からは 0 円のモデル（だめなら DeepSeek）に候補を作らせて覚えます。覚えるのは 1 か月後も役に立つことだけで、その日の記録・作業の進み具合・URL は覚えません。言い換えただけの同じ記憶（文字の 6 割以上が重なる）も足しません。鍵・パスワードらしいものと、ローカルだけのリポジトリの会話は覚えません。" },
    ],
  },
  {
    id: "notice",
    title: "お知らせ",
    lead: "PC の通知と声で届けます。",
    rows: [
      { name: "届け方", body: "Windows の通知（tauri-plugin-notification）と、声を入れていれば声で呼びかけます。一覧は日付ごとに分けて、ベルから開きます。" },
      { name: "毎日の声かけ", body: "朝のまとめ・昼のリマインド・夜の MediaShelf の日課・バックアップから日がたったとき・ReviewInsight の実績がまだのとき・Kurashi の記録がまだのとき。時刻と日数はお知らせの設定で変えられます。" },
      { name: "その場で入力", body: "Kurashi の知らせには「ここで入力」があり、その日の体重・食事・習慣などを入れる枠が開きます。" },
      { name: "うるさくしない", body: "同じお知らせは 24 時間に 1 回、夜は急ぎだけ、1 日の数の上限、朝のまとめ。種類ごとに止められます。" },
    ],
  },
  {
    id: "routine",
    title: "定期タスク",
    lead: "決めた時刻に、決めた頼みを Altair が会話として実行します（例：中古品の見回り）。",
    rows: [
      { name: "いつ", body: "毎日の時刻か、N 時間ごと。1 日 48 回まで。「今すぐ実行」もできます。" },
      { name: "結果", body: "タスクごとの会話（「定期：題名」）に残し、お知らせで届けます。前の結果と比べて、新しいことだけを伝えます。" },
    ],
  },
  {
    id: "browser",
    title: "専用のブラウザ",
    lead: "Altair 専用の Edge で Web のページを読み、まとめます。",
    rows: [
      { name: "ログイン", body: "ツールの画面の「ログイン用に開く」で窓を開き、メルカリなどにログインしてから閉じます。ログインの情報は Altair 専用の場所（データの browser フォルダー）に残り、ふだんの Edge とは分かれています。" },
      { name: "読む・操作する", body: "読むのは画面なしの Edge（DevTools の口を 127.0.0.1 だけで開く）。押す・入れる・送るの操作は「させない・毎回確認する・いつでも許す」から選べます（既定はさせない）。" },
    ],
  },
  {
    id: "kurashi",
    title: "Kurashi（暮らしの記録）",
    lead: "2026-12-07 に Altair に統合しました。データはこの PC だけに置きます。",
    rows: [
      { name: "見る・書く", body: "カレンダーで日を選ぶと、その日の会話・Kurashi の記録・今月の支出が並びます。「Kurashi で書く」で入力の枠が開き、30 日の体重の推移もそこに出ます。" },
      { name: "会話から", body: "「体重 85kg」「昼はおにぎり」などを会話で頼むと、確認してから記録します。朝・昼・夕食を書くと、その食事の習慣のチェックも付けます。" },
      { name: "データ", body: "%USERPROFILE%\\.ksanhub\\Altair\\kurashi\\data.json。AWS の Kurashi からは 12-07 に写し終えました。" },
    ],
  },
];

/** 全体の配置：PC の中・外のサービス */
function Arch() {
  const box = (t: string, s: string) => (
    <li className="flow-step">
      <span className="strong">{t}</span>
      <span className="flow-sub">{s}</span>
    </li>
  );
  const out = (t: string, s: string) => (
    <li className="flow-step out">
      <span className="strong">{t}</span>
      <span className="flow-sub">{s}</span>
    </li>
  );
  return (
    <figure className="flow-fig">
      <figcaption>どこで何が動いているか</figcaption>
      <div className="arch">
        <section className="arch-col arch-pc" aria-label="この PC">
          <h3>この PC（Altair）</h3>
          <ul>
            {box("窓", "Tauri 2・WebView2・React")}
            {box("内蔵サーバー", "axum。127.0.0.1 でだけ待つ")}
            {box("本体", "altair-core（Rust）")}
            {box("声の部品", "whisper.cpp・VOICEVOX・RNNoise")}
            {box("OpenCode", "作業でコードを直す")}
            {box("データ", "SQLite 1 つ・設定")}
            {box("鍵の置き場", "Windows の資格情報マネージャー")}
          </ul>
        </section>
        <section className="arch-col" aria-label="外のサービス">
          <h3>外のサービス</h3>
          <ul>
            {out("0 円のモデル", "Cerebras・Gemini・OpenRouter・Groq。会話の文字が出る")}
            {out("DeepSeek・Kimi", "有料のモデル。答え直すとき・作業")}
            {out("Tavily", "Web 検索。検索の言葉だけ出る")}
            {out("GitHub", "作業の push")}
            {out("Claude", "「Claude に回す」ときだけ起こす")}
          </ul>
          <p className="arch-link sub">声と、ローカルだけのリポジトリの中身は外へ出ない</p>
        </section>
      </div>
    </figure>
  );
}

/** 内側のサイドバーに出す項目（知識の画面） */
export const TECH_PARTS = PARTS.map((p) => ({ id: p.id, title: p.title }));

/** embedded：知識の画面の中に置くとき（見出しと項目のチップは出さない。項目は内側のサイドバー） */
export function TechScreen({ embedded = false, part }: { embedded?: boolean; part?: string }) {
  // 知識の画面からは 1 項目ずつ出す（どこからどこまでが同じ話か分かるように。2026-12-08）
  const parts = part ? PARTS.filter((p) => p.id === part) : PARTS;
  const voice = useVoiceStatus();
  const v = voice.data;
  return (
    <div className={embedded ? "tech-page embedded" : "page tech-page"}>
      {!embedded && <header className="page-head">
        <div>
          <h1>技術</h1>
          <p className="sub">Altair がどんな仕組みで動いているかです。くわしい決まりは仕様書（docs/APP_SPECIFICATION.md）にあります。</p>
        </div>
      </header>}
      {!embedded && <nav className="tech-index" aria-label="技術の項目">
        {PARTS.map((p) => (
          <a key={p.id} href={`#tech-${p.id}`} className="chip" onClick={(e) => (e.preventDefault(), document.getElementById(`tech-${p.id}`)?.scrollIntoView({ behavior: "smooth", block: "start" }))}>
            {p.title}
          </a>
        ))}
      </nav>}
      {v && (!part || part === "base") && (
        <section className="section tech-now" aria-label="いまの声">
          <h2>いまの声</h2>
          <dl className="tech-rows">
            <div>
              <dt>声を使う</dt>
              <dd>{v.settings.enabled ? "入れています" : "切っています"}{v.settings.enabled ? `（聞き取りは ${v.settings.gpu ? "GPU" : "CPU"} で）` : ""}</dd>
            </div>
            <div>
              <dt>声</dt>
              <dd>{creditOf(v)}</dd>
            </div>
          </dl>
        </section>
      )}
      {parts.map((p) => (
        <section key={p.id} id={`tech-${p.id}`} className="section">
          {!part && <h2>{p.title}</h2>}
          {p.lead && <p className="sub">{p.lead}</p>}
          {p.id === "base" && <Arch />}
          {(FLOWS[p.id] ?? []).map((f) => (
            <SeqFlow key={f.name} name={f.name} steps={f.steps} />
          ))}
          {/* 細かい説明は最初から開いておく（2026-12-08 持ち主「くわしくを閉じてない状態にして」）。畳むこともできる */}
          <details className="more" open>
            <summary>くわしく（{p.rows.length} 項目）</summary>
            <dl className="tech-rows">
              {p.rows.map((r) => (
                <div key={r.name}>
                  <dt>{r.name}</dt>
                  <dd>{r.body}</dd>
                </div>
              ))}
            </dl>
          </details>
        </section>
      ))}
    </div>
  );
}
