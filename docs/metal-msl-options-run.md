# 数学モードと関数の精度を付けた MSL の受け付けと投入（TASK-486）の所在と本リポの現状

TASK-486 の作業のうち、数学モードと関数の精度を付けた入力でパイプラインを作る道具と試験の所在と、本リポで観測できる事実を置く。
spec の本文は転記しない（[spec-confidentiality](../.claude/rules/spec-confidentiality.md)）。

## 記録の所在

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-486。ポインタのみ）。内容・理由・経緯は本書に置かない。

## 所在

| 項目 | 事実 | 確かめ方 |
| ---- | ---- | -------- |
| 入力の組み立て | `measure/crates/kernel-accept/src/options.rs`（`pipeline_input_with_options`。純粋で、device に触れない） | `pub mod options;`（`src/lib.rs`） |
| コマンド | `measure/crates/kernel-accept/src/bin/accept-kernel-with-options.rs`（bin `accept-kernel-with-options`） | `measure/crates/kernel-accept/Cargo.toml` の `[[bin]]` |
| 試験 | `measure/crates/kernel-accept/tests/options.rs`・`tests/options_cmd.rs`（どの OS でも走る）・`tests/options_device.rs`（macOS だけ。2 本とも `#[ignore]`） | ファイルの有無 |

## 数学モードと関数の精度を付けた入力で一覧の全入口を受け付けるコマンド（1/5）

### 組む入力

| 一覧の行の `mode` | 組む `PipelineInput` | 数学モード | 関数の精度 | 定数 |
| ----------------- | -------------------- | ---------- | ---------- | ---- |
| `msl` | `MslWithOptions` | `MslMathMode::Safe` | （欄なし） | 渡さない |
| `specialized` | `MslSpecializedWithOptions` | `MslMathMode::Safe` | `MslFloatFunctions::Precise` | 渡した並びをそのまま指す |

### コマンド

- 使い方は `accept-kernel-with-options <manifest> <dir> <path> <entry>`。一覧の読み取り・ソースの照らし・終了コードは `accept-kernel` と同じで、組む入力だけが上の表のとおりに違う。
- 引数の数が 4 でない・一覧が読めない・一覧の形が違う・一覧に無い組・UTF-8 でない引数は終了コード 2 で、標準出力は空。標準エラーに一覧のパス・ディレクトリ・組の値を出さない。
- macOS 以外では、正しい引数で終了コード 3。macOS では、ソースが無い・sha256 が合わない・入口の並びが合わないときに device に届く前に終了コード 1。

### 試験

| 試験 | 照らすもの |
| ---- | ---------- |
| `tests/options.rs` の `msl_row_becomes_msl_with_safe_math` | `msl` の行で `MslWithOptions` と `Safe` |
| `tests/options.rs` の `specialized_row_becomes_specialized_with_safe_math_and_precise_functions` | `specialized` の行で `MslSpecializedWithOptions` と `Safe`・`Precise`、定数の並び |
| `tests/options_cmd.rs`（macOS 以外の unix で 6 本、macOS で 8 本、unix でない OS で 5 本） | 上の「コマンド」の終了コードと出力。UTF-8 でない引数と、macOS の 3 つの照合の失敗は、標準エラーの文で止まった段も照らす |
| `tests/options_device.rs` の `msl_entries_return_pipelines_with_options`・`specialized_entries_return_pipelines_with_options` | 一覧の行ごとに子プロセスを起動し、全行が終了コード 0（1 行の待ちは 60 秒まで。超えたら止めて `timeout` と数える） |

## 確かめ方

```console
$ make measure-verify
```

## 段

| 段 | 節 |
| -- | -- |
| 1/5 | 数学モードと関数の精度を付けた入力で一覧の全入口を受け付けるコマンド（1/5） |
