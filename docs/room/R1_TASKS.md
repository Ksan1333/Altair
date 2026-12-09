# R1 の頼み方（部屋のホーム・今日の予定・ひとこと）

> 設計は [DESIGN.md](DESIGN.md) の 3 章・3.1・4 章・5 章・7 章の R1。見本は [../design/prototype/Room.html](../design/prototype/Room.html)。
> R1 は 2 つに分ける。**R1a（予定の DB と API）は Altair の AI（OpenCode）に頼む。R1b（画面）は Claude に頼む。** R1a が取り込まれてから R1b を始める。
> 始める前に、持ち主が `%USERPROFILE%\.ksanhub\Altair\altair.db` を写しておく（版上げがあるため）。

## R1a：予定の DB と API（Altair の AI に頼む）

下の「頼む文」をそのまま Altair の会話に貼る。

```
Altair のリポジトリで、部屋の「今日の予定」の DB と API だけを作ってください。画面は作りません。
設計は docs/room/DESIGN.md の 3.1 と 5 章（room_events の行）です。

やること：
1. crates/altair-core/migrations/0019_room_events.sql を作り、db/mod.rs の MIGRATIONS の最後に足す。
   表 room_events：id TEXT PRIMARY KEY、date TEXT NOT NULL（YYYY-MM-DD）、time TEXT（HH:MM、なしは NULL）、
   title TEXT NOT NULL、done INTEGER NOT NULL DEFAULT 0、created_at INTEGER NOT NULL（ミリ秒）。索引は date。
2. crates/altair-core/src/db/room_events.rs に、足す・一覧（from〜to の日付、date と time の順。time なしは同じ日の最後）・
   済みにする/戻す・題名と日時を直す・消すを作る。日付と時刻の形は kurashi::is_ymd と同じ考えで確かめる。title は 1〜100 文字。
3. crates/altair-core/src/server/room.rs を作り、server/mod.rs の router に足す：
   GET /api/room/events?from=&to=（省くと今日〜7 日後。日付は clock.rs の日本時間）、POST /api/room/events、
   PATCH /api/room/events/{id}、DELETE /api/room/events/{id}。ほかの /api と同じく PC の窓の持ち主の鍵がある要求だけ受ける。
4. 試験を altair-core に置く（src-tauri には置かない）：版上げが 19→20 に進むこと、並び順、形の悪い日付・空の題名を断ること、消したものが一覧に出ないこと。
5. ARCHITECTURE.md の「入口」の表に「部屋（予定）」の行を足す。CHANGELOG の Unreleased に 1 行足す。

できたと言える条件：npm run check が通る。既存の DB（版 19）を開くと版 20 に上がり、ほかの表の中身は変わらない。
してはいけないこと：画面（web）を触らない。Kurashi の data.json を触らない。外への通信を足さない。
```

確認：取り込む前に、持ち主が差分で `db/mod.rs` の MIGRATIONS の並び（最後に 1 行足しただけか）を見る。

## R1b：部屋のホームの画面（Claude に頼む）

R1a が `main` に入ってから、Claude（Claude Code）に次を頼む。

```
Altair のリポジトリで、ホームの見た目に 3 つ目の「部屋」を足してください（docs/room/DESIGN.md の R1。予定の API は R1a で済み）。
先に .claude/skills/build-ui/SKILL.md・docs/design/design-system.md・avoid-list.md と、docs/room/DESIGN.md の 3 章・3.1・4 章を読む。

やること：
1. web/src/lib/api.ts の HomeLook に "room" を足し、look.ts の HOMES と設定の「見た目」に「部屋」を足す（既定は sky のまま）。
2. web/src/screens/Room.tsx（ホームが room のときに Home.tsx から出す）：上の札（名前・状態・日付時刻・今日の予定の数。
   天気・工程・家計簿・ガチャ券の行は R2 以降なので、まだ出さない）・部屋の絵・時計・ひとこと・近日の予定（今日・明日・ほか N 件）・
   予定の画面（足す・済み・消す。R1a の /api/room/events を使う）。右の列の「ひらく」は予定だけ動かし、ほかは「準備中」。
3. 部屋の絵は docs/design/prototype/Room.html の roomSVG()・sprite() を web/src/components/RoomScene.tsx に移植してよい
   （AGENTS.md の例外）。アバターは見本の絵のまま（取り込みは R6）。小物・壁紙・衣装の分岐（ガチャ）は R10 なので入れない。
4. 色と書体：部屋の値（DESIGN.md 4 章）を docs/design/tokens.css と web の tokens.css に [data-style="room"] として足し、
   design-system.md に「部屋の値」の節を足す。DotGothic16 は web に同梱する（外から読まない。OFL のライセンス文も置く）。
4b. 見た目の切り替え：設定の「見た目」に「部屋の見た目：夜空（既定）／ドット」を足す。夜空のときは Altair の今の色・線・角丸のまま、部屋の絵の色だけを Room.html の NIGHT の表で置き換える。
5. ひとこと：今日の予定があれば「今日は「○○」があるよ」、なければ時間帯の決まった文（notify/daily.rs の文を使えるなら使う）。
6. node tools/ui-shots.mjs で部屋のホーム（暗い・明るい）を撮って見てから報告する。

できたと言える条件：設定で部屋に切り替えられ、予定を足すとひとことと近日の予定に出る。早見盤とシンプルが今までどおり動く。npm run check が通る。
```

確認：Linux では Windows 前提の試験が 8 件ほど落ちるので、最後の `npm run check` は持ち主の PC で回す。

## R1 のあと

R3（家計簿）→ R2（工程記録・リスト）→ R5（作品感想ノート）は Altair の AI に、1 つの R を「DB と API → 画面 → 試験」の 3 つの作業に分けて頼む。R7（声と会話の道具）は送り先の止め方に触れるので Altair の AI には任せない。
