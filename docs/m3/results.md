# M3-0：声の部品の準備と測った結果

記録の日：2026-12-01。この PC（Ryzen 5 3600・6 コア 12 スレッド、RTX 3060 12GB）で、外の AI には何も送らずに測った。道具は `tools/m3/setup-voice.mjs`（置く）と `tools/m3/probe-voice.mjs`（測る）。

## 結論

- **聞き取り（whisper.cpp）は GPU で動かす。** CPU では、短い 1 文でも 1 回 約 17 秒かかった（whisper は音の長さに関係なく 30 秒ぶんを処理するため）。`--audio-ctx 768` で縮めても約 8 秒で、目標の 3 秒に入らない。CUDA の版なら 1 回 約 0.19 秒（10 秒の文でも 0.23 秒）で、GPU のメモリは約 0.85GB 使う。仕様書の「声の部品は既定で CPU」を「聞き取りだけ既定で GPU、読み上げは CPU」に直した（14 章）。GPU が使えないときは、CPU に落として遅いと知らせる。
- **読み上げ（VOICEVOX）は CPU で足りる。** 短い 1 文（音 2.5〜3.8 秒）で合成に約 0.7〜1.1 秒。1 文目を読点（、）で切れば約 0.4 秒になる。1 文目だけは読点でも区切って読み始める（M3-2）。
- **目安：** 話し終わりの無音 0.8 秒 ＋ 聞き取り 0.2 秒 ＋ 1 文目（読点まで）の合成 0.4 秒 ＝ 1.4 秒。DeepSeek が返事の最初の区切りを返すまでに使えるのは約 1.6 秒。DeepSeek の時間はまだ測っていない（M3-6 で 20 回測る）。
- 聞き取りの正しさ：VOICEVOX の声（ずんだもん）を聞かせて、文字の誤り率（句読点を除く）は 6 文中 4 文で 0〜5%。漢数字は算用数字になる（「三件」→「3件」）。1 文で「支出」の「支」が毎回落ちた（合成の声のためか、本物の声で M3-6 に確かめる）。

## 置き場所と版

`<ホーム>\Altair\voice`（この PC は `%USERPROFILE%\.ksanhub\Altair\voice`、合わせて約 2.8GB）。`setup-voice.mjs` が取ってきて、公式のハッシュ（GitHub の Release の digest・Hugging Face の LFS の oid）と照らしてから置く。置いた版は `installed.json`。

| 場所 | 中身 | 版・出どころ | ライセンス |
| --- | --- | --- | --- |
| `whisper\cuda` | whisper.cpp の CUDA 12.4 の版（`whisper-server.exe`。CUDA の DLL も入っている） | [ggml-org/whisper.cpp](https://github.com/ggml-org/whisper.cpp) b5907 | MIT |
| `whisper\x64` | whisper.cpp の CPU の版（GPU がないときの代わり） | 同上 | MIT |
| `models\ggml-kotoba-whisper-v2.0-q5_0.bin` | 日本語向けの聞き取りのモデル（538MB） | [kotoba-tech/kotoba-whisper-v2.0-ggml](https://huggingface.co/kotoba-tech/kotoba-whisper-v2.0-ggml) | Apache-2.0 |
| `models\ggml-silero-v6.2.0.bin` | Silero VAD の whisper.cpp 用（話し終わりの見分けに使うか M3-1 で決める） | [ggml-org/whisper-vad](https://huggingface.co/ggml-org/whisper-vad) | MIT |
| `voicevox` | VOICEVOX エンジンの CPU の版（`run.exe`。44 キャラクター・128 スタイル） | [VOICEVOX/voicevox_engine](https://github.com/VOICEVOX/voicevox_engine) 0.26.2 | エンジンは LGPL-3.0。声は各キャラクターの規約に従い「VOICEVOX:キャラクター名」を出す |

VOICEVOX エンジンの規約：商用・非商用を問わず使え、アプリに組み込んで配ってよい。作った声は各音声ライブラリの規約に従い、VOICEVOX を使ったと分かるクレジットを出す（`resources\engine_manifest_assets\terms_of_service.md`）。Altair は部品を配らず、この PC で取ってくる。

## 測った値

起動：VOICEVOX は約 1.8 秒で答え始め、最初の合成（話者の読み込みを含む）は 2.7 秒。whisper-server は CPU で 0.8 秒・CUDA で 1.7 秒。

聞き取り（6 文。中央値。CPU と CUDA は 3 回、`--audio-ctx 768` は 2 回ずつ）

| 文 | 音の長さ | CPU | CPU `--audio-ctx 768` | CUDA |
| --- | --- | --- | --- | --- |
| 今日の作業はあと三件残っています。 | 3.0 秒 | 16.9 秒 | 7.8 秒 | 0.17 秒 |
| ビルドが終わったら知らせてください。 | 2.5 秒 | 17.0 秒 | 7.9 秒 | 0.18 秒 |
| 明日の朝九時に、支出のまとめを読み上げて。 | 3.8 秒 | 17.0 秒 | 7.9 秒 | 0.19 秒 |
| テストが二回落ちたので、止めて待っています。 | 3.5 秒 | 17.7 秒 | 8.2 秒 | 0.19 秒 |
| このリポジトリの説明書を短く直してほしい。 | 3.7 秒 | 16.9 秒 | 8.4 秒 | 0.19 秒 |
| 設定の画面に、声の速さを〜結果を教えて。（2 文） | 9.6 秒 | 17.3 秒 | 8.2 秒 | 0.23 秒 |

`--audio-ctx 768` は 2 文の例で終わりを繰り返した（「結果を教えて結果を教えて」）ので、縮めるのは使わない。

読み上げ（VOICEVOX・CPU 6 スレッド。合成の時間は `audio_query` と `synthesis` の合計、3 回の中央値）

| 区切り | ずんだもん | 四国めたん | 春日部つむぎ |
| --- | --- | --- | --- |
| はい。 | 0.29 秒（音 0.6 秒） | 0.27 秒 | 0.26 秒 |
| 分かりました、 | 0.40 秒（音 1.1 秒） | 0.35 秒 | 0.35 秒 |
| 今日の作業は、 | 0.44 秒（音 1.3 秒） | 0.41 秒 | 0.41 秒 |
| あと三件残っています。 | 0.61 秒（音 2.0 秒） | 0.53 秒 | 0.56 秒 |
| 今日の作業はあと三件残っています。 | 0.84 秒（音 3.0 秒） | 0.74 秒 | 0.73 秒 |

速さ 1.3 倍にしても合成の時間は縮まらない（0.9 秒）。合成は音の長さのおよそ 0.3 倍なので、続きの文は前の文を流している間に作れる。

## M3-1 から先で決めること

- whisper-server を常に起こしておくか、話しかけたときに起こすか（起動 1.7 秒・GPU 0.85GB）。Kiln・ComfyUI と取り合うので、既定は「声を使う設定のときだけ起こし、5 分使わなければ止める」とし、GPU の空き（`nvidia-smi`）が 1GB を切っていたら CPU の版で起こして遅いと知らせる。
- 話し終わりの見分け：録音の側で Silero VAD を回す（ONNX を Rust から）か、音の大きさで見分けるか。whisper-server の `--vad` は送ったファイルの中の無音を除くだけで、話し終わりは決めない。
- 本物の声（PC のマイク・スマホ）での聞き取りの正しさと、DeepSeek の返事の最初の区切りまでの時間は M3-6 で測る。
