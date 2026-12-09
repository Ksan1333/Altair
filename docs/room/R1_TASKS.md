# R1 の頼み方（部屋のホーム・今日の予定・ひとこと）

> 設計は [DESIGN.md](DESIGN.md) の 3 章・3.1・4 章・5 章・7 章の R1。見本は [../design/prototype/Room.html](../design/prototype/Room.html)。
> R1 は 2 つに分け、どちらも Altair の AI（OpenCode）に頼む（2026-12-09 に PC には部屋を作らないと決めたため）。R1a が取り込まれてから R1b を始める。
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

## R1b：予定を早見盤に出す・「くらし」の枠（Altair の AI に頼む）

2026-12-09 に PC には部屋を作らないと決めたので、R1b も Altair の AI に頼む。R1a が `main` に入ってから、次を貼る。

```
Altair のリポジトリで、部屋の「今日の予定」を PC の画面に出してください。予定の API（/api/room/events）は R1a で済んでいます。
設計は docs/room/DESIGN.md の「2026-12-09 の改め」の表です。先に .claude/skills/build-ui/SKILL.md・docs/design/design-system.md・avoid-list.md を読む。
見た目は今の Altair の決まりのまま（夜空。新しい色・書体・角の丸みを足さない）。

やること：
1. 早見盤（web/src/screens/Home.tsx の SkyHome）：今日の予定を、今の予約・期限と同じ並べ方で星として置く（時刻なしの予定は置かず、一覧にだけ出す）。
   星の色は今ある変数から選び、design-system.md の「早見盤」の節に予定の星の行を足す。
2. シンプルのホーム（SimpleHome）と早見盤の横の一覧に「今日の予定」の行を足す（時刻・題名。押すと「くらし」の予定のタブへ）。
3. ナビに「くらし」を足し（カレンダーの下）、web/src/screens/Life.tsx を作る。タブは「予定」だけ動かし、家計簿・日記・リスト・作品感想ノート・工程記録・ひとりごとは「準備中」の行にする。
   予定のタブ：日付ごとの行（今日・明日・以降）、足す（日付・時刻は任意・題名）、済み、消す。シンプルのホームと同じ「行と線」で作り、カードで区切らない。
4. node tools/ui-shots.mjs で、早見盤・シンプル・くらし（暗い・明るい）を撮って見てから報告する。

できたと言える条件：予定を足すと早見盤の星と一覧に出る。早見盤とシンプルの今の動きが変わらない。npm run check が通る。
してはいけないこと：ドットの書体・部屋の絵・tokens.css にない色を使わない。Vega（スマホ）を足し直さない。
```

確認：画面は撮った画像を自分の目で見てから取り込む。Linux では Windows 前提の試験が 8 件ほど落ちるので、最後の `npm run check` は持ち主の PC で回す。

## R1 のあと

R3（家計簿）→ R2（工程記録・リスト）→ R5（作品感想ノート）の頼む文は [ALTAIR_TASKS.md](ALTAIR_TASKS.md)。Altair の AI に、1 つの R を「DB と API → 画面 → 試験」の 3 つの作業に分けて頼む。R7（声と会話の道具）は送り先の止め方に触れるので Altair の AI には任せない。
