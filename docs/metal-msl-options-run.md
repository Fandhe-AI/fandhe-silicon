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

## 4 つのカーネルの照らし（2/5）

### 所在

| 項目 | 事実 | 確かめ方 |
| ---- | ---- | -------- |
| ファイル | `crates/contract/src/metal_options_flow_device_tests.rs` | `crates/contract/src/lib.rs` の `mod metal_options_flow_device_tests;`（`cfg` は `test`・`backend-metal`・`test-support`） |
| device の部分 | 同ファイルの `device` module（`cfg` は `target_os = "macos"` と `native-blocking-wait`）。5 本とも `#[ignore]` | `device::gemm`・`device::flow` の `#[test]` |
| 純粋な部分 | 同ファイルの `pure_tests`（どの OS でも走る） | 下の「確かめ方」 |

### 組む入力

| 役割 | 組む `PipelineInput` | 数学モード | 関数の精度 |
| ---- | -------------------- | ---------- | ---------- |
| 特殊化する GEMM | `MslSpecializedWithOptions` | `MslMathMode::Safe` | `MslFloatFunctions::Precise` |
| 特殊化しない GEMM・加算・Relu | `MslWithOptions` | `MslMathMode::Safe` | （欄なし） |

### device の要る試験

| 試験 | 照らすもの |
| ---- | ---------- |
| `device::gemm` の `specialized_gemm_sq512_matches_reference_with_options`・`specialized_gemm_sq2048_matches_reference_with_options` | 特殊化する GEMM の出力と CPU の参照 |
| `device::flow` の `gemm_add_relu_sq512_matches_reference_with_options`・`gemm_add_relu_sq2048_matches_reference_with_options`・`gemm_add_relu_odd_matches_reference_with_options` | GEMM→加算→Relu の各段の出力と CPU の参照 |

### 待ちの上限

- 1 回の投入の完了の待ちは 60 秒まで（`WAIT`）。
- 各試験の本体は 600 秒まで（`LIMIT`）。超えると失敗にする。

### 確かめ方

```console
$ cargo test -p fandhe-silicon-contract --features backend-metal,test-support --lib metal_options_flow_device_tests
```

`test result: ok. 17 passed; 0 failed; 0 ignored` が出る（純粋な部分の 17 本）。

## 数学モード Safe の MSL と metallib の 17 ケース（3/5）

### 所在

| 項目 | 事実 | 確かめ方 |
| ---- | ---- | -------- |
| ファイル | `crates/contract/src/metal_options_parity_device_tests.rs` | `crates/contract/src/lib.rs` の `mod metal_options_parity_device_tests;`（`cfg` は `test`・`backend-metal`・`test-support`） |
| device の部分 | 同ファイルの `device` module（`cfg` は `target_os = "macos"` と `native-blocking-wait`）。3 本とも `#[ignore]`。`artifact-inspection` の無い組では 1 本 | `device` の `#[test]` |
| 純粋な部分 | 同ファイルの `pure_tests`（どの OS でも走る） | 下の「確かめ方」 |

### device の要る試験

| 試験 | 入口の組 | 比べるもの | 出す行の形 |
| ---- | -------- | ---------- | ---------- |
| `safe_msl_runs_the_17_cases_and_matches_the_reference` | `MslWithOptions`（`Safe`）の `create_pipeline` と `dispatch_ex` | 17 ケースの出力と CPU の参照（GEMM と Relu は `T1` と特殊値の規則、Top-k は `compare_topk`） | `output case=<名前> len=<要素数> sha256=<64 桁> bytes=<16 進>` と `cases matched=<数>/<数>` |
| `safe_msl_and_the_precompiled_library_give_identical_bits_via_create_pipeline` | 前者は上と同じ。後者は事前にコンパイルした成果物の `create_pipeline_checked_from_metallib` と `dispatch_checked` | 2 つの経路の出力のバイト列が 17 ケースすべてで同じ。前者の出力と CPU の参照 | `identical case=<名前> sha256=<64 桁> same=<true または false>` と `cases matched=<数>/<数>` |
| `safe_msl_and_the_precompiled_library_give_identical_bits_via_create_pipeline_checked` | 前者は `MslWithOptions`（`Safe`）の `create_pipeline_checked` と `dispatch_checked`。後者は上と同じ | 上と同じ | 上と同じ |

### 待ちの上限

- 1 回の投入の完了の待ちは 60 秒まで（`WAIT`）。
- 各試験の本体は 600 秒まで（`LIMIT`）。超えると失敗にする。

### 確かめ方

```console
$ cargo test -p fandhe-silicon-contract --features backend-metal,test-support --lib metal_options_parity_device_tests
```

`test result: ok. 10 passed; 0 failed; 0 ignored` が出る（純粋な部分の 10 本）。

## 定数と精度を付けた作成と投入（4/5）

### 所在

| 項目 | 事実 | 確かめ方 |
| ---- | ---- | -------- |
| ファイル | `crates/contract/src/metal_specialized_options_device_tests.rs` | `crates/contract/src/lib.rs` の `mod metal_specialized_options_device_tests;`（`cfg` は `test`・`backend-metal`・`test-support`） |
| device の部分 | 同ファイルの `device` module（`cfg` は `target_os = "macos"` と `native-blocking-wait`）。2 本とも `#[ignore]` | `device` の `#[test]` |
| 純粋な部分 | 同ファイルの `pure_tests`（どの OS でも走る） | 下の「確かめ方」 |

### 組む入力

| 項目 | 値 |
| ---- | -- |
| `PipelineInput` | `MslSpecializedWithOptions` |
| 数学モード | `MslMathMode::Safe` |
| 関数の精度 | `MslFloatFunctions::Precise` |
| 定数 | 番号 0 が `U32`、番号 1 が `Bool` |
| `BindingLayout` | slot 0 の 1 件 |
| 宣言 | slot 0 の `U32`・shape `[2]`・stride `[1]`・alignment 4 |

### device の要る試験

| 試験 | 照らすもの | 出す行の形 |
| ---- | ---------- | ---------- |
| `specialized_safe_precise_is_created_through_both_entries` | 定数 `(7, true)` の入力が `create_pipeline` と `create_pipeline_checked` のどちらでも `Ok` | `<口の名前> result=<ok または種類>` |
| `specialized_constants_reach_the_output_after_one_dispatch` | 定数 `(7, true)` と `(9, false)` のそれぞれで `create_pipeline_checked` と `dispatch_checked` を 1 回ずつ流し、出力の 2 語が `[7, 1]`・`[9, 0]` | `constants value=<数> flag=<真偽> words=<語,語>` |

### 既存の試験との当て先

| 照らすもの | 試験 |
| ---------- | ---- |
| 定数・`Safe`・`Precise` を付けた `create_pipeline` の作成 | `backend_metal.rs` の `msl_specialized_with_options_is_created_for_every_mode_and_function_choice`（数学モード 2 値と関数の精度 2 値の組で `Ok`） |
| 同じ作成の `create_pipeline_checked` の側 | この節の `specialized_safe_precise_is_created_through_both_entries` |
| 1 回の投入で定数の値が出ること | この節の `specialized_constants_reach_the_output_after_one_dispatch` |
| `Fast` と `Fast` の組の作成 | `msl_specialized_with_options_is_created_for_every_mode_and_function_choice` |
| キャッシュキーの分け（device に触れない） | `backend_metal.rs` の `specialized_with_options_keys_do_not_mix_with_other_inputs` |

### 待ちの上限

- 1 回の投入の完了の待ちは 60 秒まで（`WAIT`）。
- 各試験の本体は 600 秒まで（`LIMIT`）。超えると失敗にする。

### 確かめ方

```console
$ cargo test -p fandhe-silicon-contract --features backend-metal,test-support --lib metal_specialized_options_device_tests
```

`test result: ok. 8 passed; 0 failed; 0 ignored` が出る（純粋な部分の 8 本）。

## 確かめ方

```console
$ make measure-verify
```

## 段

| 段 | 節 |
| -- | -- |
| 1/5 | 数学モードと関数の精度を付けた入力で一覧の全入口を受け付けるコマンド（1/5） |
| 2/5 | 4 つのカーネルの照らし（2/5） |
| 3/5 | 数学モード Safe の MSL と metallib の 17 ケース（3/5） |
| 4/5 | 定数と精度を付けた作成と投入（4/5） |
