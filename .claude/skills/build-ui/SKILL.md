---
name: build-ui
description: Altair の PC の窓か Vega（スマホの画面）の画面・部品を新しく作る、または見た目を大きく直すときに使う。docs/design/design-system.md と avoid-list.md を先に読む。文言だけの直しや、画面に出ない処理には使わない。
---

# 画面を作る・直す（Altair・Vega）

1. `docs/design/design-system.md` と `docs/design/avoid-list.md` を読み、読んだことを 1 行で報告する。
2. 今ある画面と部品（`web/src` の中）を調べて使い回す。新しい部品を作るなら、先に理由を言う。描いてある画面（ホーム・設定の「見た目」・作業の詳しい画面）は、`docs/design/prototype/` を Edge で開いて操作と状態を確かめ、`docs/design/screens/` と見比べる（試作品のコードは写さない）。
3. 作る前に、色・書体・配置の案を短く書く。avoid-list に当たる所があれば、直してから進む。
4. design-system.md にない色・書体・角の丸み・影は足さない。要るなら理由を言って確認をとり、先に design-system.md と `docs/design/tokens.css` を直す。色は `tokens.css` の CSS 変数（`--bg` など）だけで使い、画面ごとに色コードを書かない。
5. ホームの見た目（早見盤・シンプル）、暗い・明るい、アイコン B・A・C の差し色の組み合わせで確かめる。PC は 1280×800 と 960 幅、Vega は 390 幅。ヘッドレスの Edge か Chrome で撮り、等倍と 3 倍で見る（窓は出さない）。文字のコントラスト（4.5:1、大きな文字は 3:1）と、Vega の押せる所（48px 以上）を測る。
6. 左のナビ（Vega は下のタブ）から新しい画面までたどれるかを確かめる。PC は右クリックのメニューとキーボード（Tab・Enter・Esc）でも操作できるか確かめる。
7. 守った決まり・足したもの・残った課題・確かめていないこと（実機・Windows の書体での見え方など）を分けて報告する。
