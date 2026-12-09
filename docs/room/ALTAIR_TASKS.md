# Altair の AI に頼む文（R1 のあと）

> 設計は [DESIGN.md](DESIGN.md)（特に「2026-12-09 の改め」と 5 章）。R1a・R1b は [R1_TASKS.md](R1_TASKS.md)。
> 1 つの段階を「① DB と API → ② 画面 → ③ 仕上げ」に分けて、1 つずつ Altair の会話に貼る。前のものが `main` に入ってから次を貼る。
> 表を足す作業（①）の前に、持ち主が `%USERPROFILE%\.ksanhub\Altair\altair.db` を写しておく。
> 画面の作業（②）は、撮った画像を持ち主が見てから取り込む。

## どの文にも付く決まり（頼む文の最後に毎回付けてある）

- 版上げは `crates/altair-core/migrations/` に次の番号の SQL を足し、`db/mod.rs` の MIGRATIONS の最後に 1 行足すだけ（並べ替えない）
- 試験は `altair-core` に置く（`src-tauri` に置かない）。テストで環境変数を見ない。日付は `clock.rs` の日本時間
- 画面は今の Altair の決まりのまま（夜空。tokens.css にない色・書体・角の丸みを足さない。カードで区切らず「行と線」）。「くらし」の画面（`web/src/screens/Life.tsx`）にタブとして足す
- できたら `npm run check` を通し、ARCHITECTURE.md の入口の表と CHANGELOG の Unreleased を直す

---

## R3 家計簿

### R3-①（DB と API）

```
Altair のリポジトリで、家計簿の DB と API を作ってください。画面は作りません。設計は docs/room/DESIGN.md の 3.2 と 5 章（room_expenses）。
1. 表 room_expenses：id TEXT PRIMARY KEY、date TEXT NOT NULL、category TEXT NOT NULL、amount INTEGER NOT NULL（円。1〜10,000,000）、memo TEXT NOT NULL DEFAULT ''、created_at INTEGER NOT NULL。索引は date。
2. 分類の一覧は room_settings（なければ作る。1 行の JSON）の categories に持ち、初めは 食費・外食費・交通・交際・日用品・趣味・その他。分類を足す・名前を変える・並べ替える API も作る（使われている分類は消せない）。
3. API（server/room.rs に足す）：GET /api/room/expenses?month=YYYY-MM（その月の行）、GET /api/room/expenses/summary?month=YYYY-MM（合計・分類ごとの件数と合計・日ごとの合計・支出があった日の数・1 日平均（円未満は四捨五入））、POST・PATCH・DELETE。
4. 試験：集計の数字（合計・分類・日ごと・平均）、月の境目（末日と 1 日）、金額の範囲外と存在しない分類を断る。
できたと言える条件：npm run check が通る。既存の表の中身は変わらない。
（決まり：版上げは次の番号の SQL を足して MIGRATIONS の最後に 1 行。試験は altair-core。ARCHITECTURE.md と CHANGELOG を直す。web は触らない。）
```

### R3-②（画面）

```
Altair のリポジトリで、「くらし」に家計簿のタブを作ってください。API は R3-① で済み。先に .claude/skills/build-ui/SKILL.md・docs/design/design-system.md・avoid-list.md を読む。設計は docs/room/DESIGN.md の 3.2。
1. 上：月の切り替え（‹ 2026年12月 ›）、今月の合計（文の中の金額だけ太く）、支出があった日の数と 1 日平均。
2. 分類ごとの行：分類名・件数・金額・棒（棒は上限のある量にだけ使う決まりなので、ここは今月の合計に対する割合の細い線にする）。
3. 日ごとのカレンダー（7 列。金額が多い日ほど地を少し濃く。押すとその日の内訳を下に出す）。
4. 内訳の行（分類・内容・金額・消す・直す）と、記録する欄（日付・分類・金額・内容）。記録は 3 回の操作以内で済むようにし、分類は前回の値を残す。
5. node tools/ui-shots.mjs で家計簿のタブ（暗い・明るい）を撮って見てから報告する。
できたと言える条件：1 件を足すと合計・分類・カレンダーがすぐ変わる。npm run check が通る。
（決まり：夜空の見た目のまま。tokens.css にない色・書体・角の丸みを足さない。カードで区切らない。ARCHITECTURE.md と CHANGELOG を直す。）
```

### R3-③（仕上げ）

```
Altair のリポジトリで、家計簿をホームとつなげてください。
1. シンプルのホームと早見盤の横の一覧に「今月の家計簿 ¥○○」の 1 行を足す（押すと くらし の家計簿のタブへ）。
2. 会話の道具 room_expense_add（日付・分類・金額・内容。足す前に tools.rs の confirm で確認）と room_expense_summary（月の集計を読む）を足し、toolkit.rs のキットに「家計簿」を足す。
3. 試験：道具が確認なしに書かないこと、分類が一覧にないときは聞き返す文を返すこと。
できたと言える条件：会話で「昼ご飯 800 円」と言うと確認のあと記録される。npm run check が通る。
（決まり：ARCHITECTURE.md と CHANGELOG を直す。）
```

---

## R2 工程記録・リスト

### R2-①（DB と API・ReviewInsight からの写し）

```
Altair のリポジトリで、工程記録とリストの DB と API を作ってください。画面は作りません。設計は docs/room/DESIGN.md の 3.4・3.6・5 章。
1. 表 room_worklogs（id・date・phase・project（NULL 可）・memo（NULL 可）・created_at）。phase は 基本設計・詳細設計・実装・単体試験・結合試験・リグレッション試験・レビュー対応・その他 のどれか。
2. 表 room_lists（id・name・kind（plain か repeat）・sort）と room_list_items（id・list_id・text・done・misses（0 以上）・sort）。リストを消すと項目も消える。
3. API：工程の足す・消す・ひとこと直す、GET /api/room/worklogs/week?start=YYYY-MM-DD（その週の工程ごとの日数。同じ日に同じ工程が 2 件あっても 1 日）、最後に使った案件と、今まで使った案件の名前の一覧（使った回数の多い順。候補に出す用）を返す。案件は名前の文字だけで、案件の表や登録の API は作らない。リストと項目の CRUD、項目の misses を 1 増やす、repeat のリストの全部の done を外す、plain のリストの済みを片づける。
4. ReviewInsight からの写し：links/reviewinsight.rs の読み方で ReviewInsight の DB を読み取り専用で開き、作業実績の日付と工程と案件の名前（文字だけ）を room_worklogs に写す API（POST /api/room/worklogs/import-reviewinsight）。同じ日・同じ工程はとばす（2 回押しても増えない）。工程名が上の一覧にないものは「その他」にし、件数を返す。レビュー指摘は写さない。ReviewInsight の DB には書かない。
5. 工程記録は仕事の記録：会話の道具からは扱わない（R7 で別に決める）。外への通信を足さない。
6. 試験：週の日数の数え方、写しを 2 回してもとばされること（一時フォルダーの偽の ReviewInsight の DB で）、misses、repeat の全部外す。
できたと言える条件：npm run check が通る。既存の表の中身は変わらない。
（決まり：版上げは次の番号の SQL を足して MIGRATIONS の最後に 1 行。試験は altair-core。ARCHITECTURE.md と CHANGELOG を直す。web は触らない。）
```

### R2-②（画面）

```
Altair のリポジトリで、「くらし」に工程記録とリストのタブを作ってください。API は R2-① で済み。先に .claude/skills/build-ui/SKILL.md・design-system.md・avoid-list.md を読む。設計は docs/room/DESIGN.md の 3.4・3.6、見本は docs/design/prototype/Room.html の工程記録とリスト（見た目は写さず、夜空の決まりで作る）。
1. 工程記録：工程のボタン 8 つ（押すだけで今日に 1 件）、案件（任意。前の値を残す。打つと今まで使った名前を候補に出す。案件を登録する画面は作らない）、今日の行（ひとことを直せる・消せる）、週の切り替えと工程ごとの日数の行。工程を押したとき、同じ名前で始まる repeat のリストがあれば「○○を開く」を出す。
2. リスト：リストのタブ、項目のチェック、plain は「済みを片づける」、repeat は「＋1（引っかかった）」「引っかかった順」「全部外す」。リストを作る欄（名前・種類）。
3. 設定の中か工程記録のタブに「ReviewInsight から写す」のボタン（写した件数を出す）。
4. node tools/ui-shots.mjs で 2 つのタブを撮って見てから報告する。
できたと言える条件：工程を 1 回押すだけで記録され、週の日数に出る。npm run check が通る。
（決まり：夜空の見た目のまま。カードで区切らない。ARCHITECTURE.md と CHANGELOG を直す。）
```

### R2-③（仕上げ）

```
Altair のリポジトリで、工程記録とリストをホームとつなげてください。
1. シンプルのホームと早見盤の横の一覧に「今日の工程」の 1 行と「リストの残り ○件」（plain の未完了の数）を足す。
2. 週の工程の画面を、週報に撮って使える大きさ（幅 640px で切れない）にする。
できたと言える条件：ホームに今日の工程が出る。npm run check が通る。
（決まり：ARCHITECTURE.md と CHANGELOG を直す。会話の道具は足さない。）
```

---

## R5 作品感想ノート

### R5-①（DB と API）

```
Altair のリポジトリで、作品感想ノートの DB と API を作ってください。画面は作りません。設計は docs/room/DESIGN.md の 3.5・5 章（room_works）。
1. 表 room_works：id・title（1〜200 文字）・kind（アニメ・映画・本・ゲーム・音楽・その他）・status（見たい・途中・見た）・rating（0〜5）・note・date・created_at。
2. API：一覧（kind・status で絞る、q で題名と感想を探す、date の新しい順）、POST・PATCH・DELETE。
3. 試験：絞り込みと検索、範囲外の評価を断る。
できたと言える条件：npm run check が通る。
（決まり：版上げは次の番号の SQL を足して MIGRATIONS の最後に 1 行。試験は altair-core。ARCHITECTURE.md と CHANGELOG を直す。web は触らない。）
```

### R5-②（画面）

```
Altair のリポジトリで、「くらし」に作品感想ノートのタブを作ってください。API は R5-① で済み。先に build-ui の SKILL.md・design-system.md・avoid-list.md を読む。
1. 種類と状態の絞り込み、検索、作品の行（題名・種類・状態・評価・感想・日付・消す・直す）。
2. 書く欄（題名・種類・状態・評価（押して選ぶ 5 段）・感想）。
3. node tools/ui-shots.mjs で撮って見てから報告する。
できたと言える条件：足す・絞る・探すができる。npm run check が通る。
（決まり：夜空の見た目のまま。評価の星は丸い点か数字で出し、きらめきの形にしない。ARCHITECTURE.md と CHANGELOG を直す。）
```

（R5 は小さいので③はない）

---

## R4 日記

### R4-①（Kurashi の日を広げる）

```
Altair のリポジトリで、Kurashi の日の記録に日記を足してください。画面は作りません。設計は docs/room/DESIGN.md の 3.3。
1. crates/altair-core/src/kurashi/mod.rs の日（data.json の days の 1 日）に、diary（{ text: 0〜5000 文字, mood: 1〜5 }）と log（[{ t: "HH:MM" か "HH:MM-HH:MM", text: 1〜200 文字 }] 最大 100 件）を足す。valid_day と clean_day を広げ、古い data.json（diary と log がない）もそのまま読めるようにする。
2. 今ある体重・TODO・メモはそのまま使い、二重に持たない。
3. API は今の PUT /api/kurashi/days/{date} で足りるか確かめ、足りなければ日記だけを直す道を足す。
4. 試験：古い形の日が読めること、形の悪い log を断ること、Kurashi の今の試験が全部通ること。
できたと言える条件：npm run check が通り、Kurashi の今の画面（カレンダーと KurashiForm）の動きが変わらない。
（決まり：試験は altair-core。テストでは本物の data.json を開かず一時フォルダーを使う。ARCHITECTURE.md と CHANGELOG を直す。web は触らない。）
```

### R4-②（画面）

```
Altair のリポジトリで、「くらし」に日記のタブを作ってください。R4-① で Kurashi の日に diary と log が入った。先に build-ui の SKILL.md・design-system.md・avoid-list.md を読む。
1. 日付の切り替え（‹ 12月9日（水） ›・今日へ）、左に時刻つきの記録（足す・消す）、右に気分（5 段）・本文・体重（Kurashi と同じ値）。
2. 日記の一覧（本文のある日だけ。押すとその日へ）。
3. カレンダーの画面の Kurashi の列に、その日の日記の 1 行目を出す。
4. node tools/ui-shots.mjs で撮って見てから報告する。
できたと言える条件：本文・気分・記録・体重が同じ日の記録に保存され、カレンダーにも出る。npm run check が通る。
（決まり：夜空の見た目のまま。ARCHITECTURE.md と CHANGELOG を直す。）
```

---

## R8 天気

### R8-①（読む仕組み）

```
Altair のリポジトリで、天気を読む仕組みを作ってください。設計は docs/room/DESIGN.md の 3.8。
準備：持ち主が気象庁の予報の JSON を 1 つ保存して crates/altair-core/tests/fixtures/jma_forecast.json に置いてある（この形に合わせて書く。形を推測で書かない）。
1. crates/altair-core/src/weather.rs：地域の番号（設定 room_settings の weatherArea）で https://www.jma.go.jp/bosai/forecast/data/forecast/<番号>.json を読み、今日の天気の文・最高と最低の気温・降水確率の最大を取り出す。読めないときは Open-Meteo（緯度経度は設定）に切り替える。
2. 1 時間に 1 回までしか読まない（前の結果と時刻を weather.json に残す）。読めないときは前の値と「○時の予報」を返す。
3. 外へは上の 2 つの宛先だけ。送るのは地域の番号（か緯度経度）だけ。
4. API：GET /api/room/weather、設定で地域を選ぶ PATCH。
5. 試験：fixtures の JSON から正しく取り出せること、1 時間以内は読みに行かないこと、読めないとき前の値を返すこと（通信は偽物に差し替える）。
できたと言える条件：npm run check が通る。
（決まり：試験は altair-core。テストで本物の通信をしない。ARCHITECTURE.md の「全体図の外のサービス」と CHANGELOG を直す。）
```

### R8-②（画面）

```
Altair のリポジトリで、天気をホームに出してください。API は R8-① で済み。先に build-ui の SKILL.md・design-system.md を読む。
1. 早見盤とシンプルのホームの見出しの横に 1 行：地域・天気・最高/最低・降水確率（読めないときは「○時の予報」を添える）。
2. 設定に「天気の地域」を足す（地域の一覧から選ぶ）。
3. 朝の声かけ（notify/daily.rs）で、降水確率が 50% 以上なら傘のひとことを足す。
4. node tools/ui-shots.mjs で撮って見てから報告する。
できたと言える条件：地域を選ぶとホームに出る。npm run check が通る。
（決まり：夜空の見た目のまま。天気のアイコンは絵文字にしない。ARCHITECTURE.md と CHANGELOG を直す。）
```

---

## R9 ひとりごと（投稿と画像のタブまで。X の題名・画像の取り込みは Claude に頼む）

### R9-①（DB と API）

```
Altair のリポジトリで、ひとりごと（自分だけの SNS）の DB と API を作ってください。画面は作りません。設計は docs/room/DESIGN.md の 3.9・5 章。
1. 表 room_posts（id・text（1〜2000 文字）・image（データの場所の room/images/ の中のファイル名。NULL 可）・created_at）と room_bookmarks（id・url（http か https のみ）・title・genre・memo・image（NULL 可）・created_at）。ジャンルの一覧は room_settings の genres（初めは スポット・レシピ・趣味・期間限定・商品・その他）。
2. 画像は今の uploads（db/uploads.rs）の仕組みで受け、room/images/ に写す。消すと画像のファイルも消す。
3. API：投稿の一覧（新しい順・q で探す・画像ありだけ）・足す・消す、ブックマークの一覧（genre で絞る・q で探す）・足す・直す・消す。ブックマークを足すときは URL と手で入れた題名だけを保存する（ページは読みに行かない）。
4. 試験：http(s) 以外の URL を断る、消すと画像も消える、検索。
できたと言える条件：npm run check が通る。
（決まり：版上げは次の番号の SQL を足して MIGRATIONS の最後に 1 行。試験は altair-core。外への通信を足さない。ARCHITECTURE.md と CHANGELOG を直す。web は触らない。）
```

### R9-②（画面）

```
Altair のリポジトリで、「くらし」にひとりごとのタブを作ってください。API は R9-① で済み。先に build-ui の SKILL.md・design-system.md・avoid-list.md を読む。
1. 中のタブ：タイムライン（投稿の欄・画像を 1 枚付ける・投稿の行・#タグ は差し色）、画像（画像のある投稿を 3 列で）、ブックマーク（URL・題名・ジャンルで足す、ジャンルの絞り込みと件数、行に URL とジャンルと保存した時刻）。上に検索。
2. ブックマークの URL は外のブラウザで開く（Altair の窓の中では開かない）。
3. node tools/ui-shots.mjs で 3 つのタブを撮って見てから報告する。
できたと言える条件：投稿・画像・ブックマークを足す・探す・絞るができる。npm run check が通る。
（決まり：夜空の見た目のまま。ARCHITECTURE.md と CHANGELOG を直す。）
```

---

## Altair の AI に頼まないもの

| 段階 | 理由 | 頼む先 |
|---|---|---|
| R7 声と会話の道具（工程記録まわり） | 工程記録を外部のモデルに送らない止め方（ルーターと中継）に触れる | Claude か自分 |
| R9 の X の題名・画像の取り込み | 専用ブラウザ（`browser.rs`）とログインに触れる | Claude |
| R6・R10（アバター・ガチャ） | スマホの部屋の作業。Vega を戻してから | あとで決める |
