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

## 完了の条件の確かめ（5/5）

（注: 2026-11-30 に `wasm-macos`〔macos-latest〕は `wasm-arm64`〔ubuntu-24.04-arm〕に置き換えた。以下の記録の check 名 `wasm32 build + size + node (macos-latest)` は当時のジョブ名）

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-486。ポインタのみ）。

時点のコミット: `e761f6a5`。`docs/spec` の gitlink は `8b7ee91d68bbe1e1e16c7028bc83d0bcba671fc8`。

| # | 確かめる項目 | 受ける試験・ファイル | 方法 | 結果 |
| - | ------------ | -------------------- | ---- | ---- |
| (1) | 一覧の全入口を受け付けるコマンドと入力の組み立て | `measure/crates/kernel-accept` の `src/options.rs`・bin `accept-kernel-with-options`・`tests/options.rs`・`tests/options_cmd.rs`・`tests/options_device.rs` | `[[bin]]` の所在、行頭の `#[test]` と `#[ignore` の数、device の要る 2 本の名前を `git grep -n` で引く | 出力 (1) |
| (2) | 4 つのカーネルの照らし | `crates/contract/src/metal_options_flow_device_tests.rs` と `lib.rs` の `mod` の行 | 行頭の `#[test]` と `#[ignore` の数、5 本の名前を `git grep -n` で引く | 出力 (2) |
| (3) | 数学モード Safe の MSL と metallib の 17 ケース | `crates/contract/src/metal_options_parity_device_tests.rs` と `lib.rs` の `mod` の行 | 行頭の `#[test]` と `#[ignore` の数、3 本の名前を `git grep -n` で引く | 出力 (3) |
| (4) | 定数と精度を付けた作成と投入と既存の試験の当て先 | `crates/contract/src/metal_specialized_options_device_tests.rs` の 2 本と `crates/contract/src/backend_metal.rs` の 2 本 | 行頭の `#[test]` と `#[ignore` の数、4 本の名前を `git grep -n` で引く | 出力 (4) |
| (5) | device に触らない試験 | 上の各ファイルの純粋な部分 | `cargo test` の実行 | 出力 (5) |
| (6) | 依存・本体・既存の試験の差 | 1/5〜4/5 の squash のコミット | コミットごとの差と変更したファイルの名前 | 出力 (6) |
| (7) | CI | 4/5 のマージの後の main の push の run | `gh run` | 出力 (7) |

`8643e43c`・`25a7ce97`・`4ef8d105`・`e761f6a5` は 1/5〜4/5 の squash のコミット。(5) の `cargo test` は作業木で流した。

出力 (1):

```text
$ git show e761f6a5:measure/crates/kernel-accept/Cargo.toml | grep -n -A2 '^\[\[bin\]\]$'
14:[[bin]]
15-name = "accept-kernel"
16-path = "src/bin/accept-kernel.rs"
--
18:[[bin]]
19-name = "accept-kernel-with-options"
20-path = "src/bin/accept-kernel-with-options.rs"
$ git grep -n "fn msl_entries_return_pipelines_with_options(" e761f6a5 -- measure/crates/kernel-accept/tests/options_device.rs
e761f6a5:measure/crates/kernel-accept/tests/options_device.rs:106:fn msl_entries_return_pipelines_with_options() {
$ git grep -n "fn specialized_entries_return_pipelines_with_options(" e761f6a5 -- measure/crates/kernel-accept/tests/options_device.rs
e761f6a5:measure/crates/kernel-accept/tests/options_device.rs:113:fn specialized_entries_return_pipelines_with_options() {
$ git show e761f6a5:measure/crates/kernel-accept/tests/options.rs | grep -c '^[[:space:]]*#\[test\]'
2
$ git show e761f6a5:measure/crates/kernel-accept/tests/options.rs | grep -c '^[[:space:]]*#\[ignore'
0
$ git show e761f6a5:measure/crates/kernel-accept/tests/options_cmd.rs | grep -c '^[[:space:]]*#\[test\]'
9
$ git show e761f6a5:measure/crates/kernel-accept/tests/options_cmd.rs | grep -c '^[[:space:]]*#\[ignore'
0
$ git show e761f6a5:measure/crates/kernel-accept/tests/options_device.rs | grep -c '^[[:space:]]*#\[test\]'
2
$ git show e761f6a5:measure/crates/kernel-accept/tests/options_device.rs | grep -c '^[[:space:]]*#\[ignore'
2
```

出力 (2):

```text
$ git grep -n -F 'mod metal_options_flow_device_tests;' e761f6a5 -- crates/contract/src/lib.rs
e761f6a5:crates/contract/src/lib.rs:58:mod metal_options_flow_device_tests;
$ git show e761f6a5:crates/contract/src/metal_options_flow_device_tests.rs | grep -c '^[[:space:]]*#\[test\]'
22
$ git show e761f6a5:crates/contract/src/metal_options_flow_device_tests.rs | grep -c '^[[:space:]]*#\[ignore'
5
$ git grep -n "fn specialized_gemm_sq512_matches_reference_with_options(" e761f6a5 -- crates/contract/src/metal_options_flow_device_tests.rs
e761f6a5:crates/contract/src/metal_options_flow_device_tests.rs:1174:        fn specialized_gemm_sq512_matches_reference_with_options() {
$ git grep -n "fn specialized_gemm_sq2048_matches_reference_with_options(" e761f6a5 -- crates/contract/src/metal_options_flow_device_tests.rs
e761f6a5:crates/contract/src/metal_options_flow_device_tests.rs:1187:        fn specialized_gemm_sq2048_matches_reference_with_options() {
$ git grep -n "fn gemm_add_relu_sq512_matches_reference_with_options(" e761f6a5 -- crates/contract/src/metal_options_flow_device_tests.rs
e761f6a5:crates/contract/src/metal_options_flow_device_tests.rs:1204:        fn gemm_add_relu_sq512_matches_reference_with_options() {
$ git grep -n "fn gemm_add_relu_sq2048_matches_reference_with_options(" e761f6a5 -- crates/contract/src/metal_options_flow_device_tests.rs
e761f6a5:crates/contract/src/metal_options_flow_device_tests.rs:1211:        fn gemm_add_relu_sq2048_matches_reference_with_options() {
$ git grep -n "fn gemm_add_relu_odd_matches_reference_with_options(" e761f6a5 -- crates/contract/src/metal_options_flow_device_tests.rs
e761f6a5:crates/contract/src/metal_options_flow_device_tests.rs:1224:        fn gemm_add_relu_odd_matches_reference_with_options() {
```

出力 (3):

```text
$ git grep -n -F 'mod metal_options_parity_device_tests;' e761f6a5 -- crates/contract/src/lib.rs
e761f6a5:crates/contract/src/lib.rs:62:mod metal_options_parity_device_tests;
$ git show e761f6a5:crates/contract/src/metal_options_parity_device_tests.rs | grep -c '^[[:space:]]*#\[test\]'
13
$ git show e761f6a5:crates/contract/src/metal_options_parity_device_tests.rs | grep -c '^[[:space:]]*#\[ignore'
3
$ git grep -n "fn safe_msl_runs_the_17_cases_and_matches_the_reference(" e761f6a5 -- crates/contract/src/metal_options_parity_device_tests.rs
e761f6a5:crates/contract/src/metal_options_parity_device_tests.rs:1067:    fn safe_msl_runs_the_17_cases_and_matches_the_reference() {
$ git grep -n "fn safe_msl_and_the_precompiled_library_give_identical_bits_via_create_pipeline(" e761f6a5 -- crates/contract/src/metal_options_parity_device_tests.rs
e761f6a5:crates/contract/src/metal_options_parity_device_tests.rs:1269:        fn safe_msl_and_the_precompiled_library_give_identical_bits_via_create_pipeline() {
$ git grep -n "fn safe_msl_and_the_precompiled_library_give_identical_bits_via_create_pipeline_checked(" e761f6a5 -- crates/contract/src/metal_options_parity_device_tests.rs
e761f6a5:crates/contract/src/metal_options_parity_device_tests.rs:1281:        fn safe_msl_and_the_precompiled_library_give_identical_bits_via_create_pipeline_checked() {
```

出力 (4):

```text
$ git grep -n -F 'mod metal_specialized_options_device_tests;' e761f6a5 -- crates/contract/src/lib.rs
e761f6a5:crates/contract/src/lib.rs:66:mod metal_specialized_options_device_tests;
$ git show e761f6a5:crates/contract/src/metal_specialized_options_device_tests.rs | grep -c '^[[:space:]]*#\[test\]'
10
$ git show e761f6a5:crates/contract/src/metal_specialized_options_device_tests.rs | grep -c '^[[:space:]]*#\[ignore'
2
$ git grep -n "fn specialized_safe_precise_is_created_through_both_entries(" e761f6a5 -- crates/contract/src/metal_specialized_options_device_tests.rs
e761f6a5:crates/contract/src/metal_specialized_options_device_tests.rs:466:    fn specialized_safe_precise_is_created_through_both_entries() {
$ git grep -n "fn specialized_constants_reach_the_output_after_one_dispatch(" e761f6a5 -- crates/contract/src/metal_specialized_options_device_tests.rs
e761f6a5:crates/contract/src/metal_specialized_options_device_tests.rs:513:    fn specialized_constants_reach_the_output_after_one_dispatch() {
$ git grep -n "fn msl_specialized_with_options_is_created_for_every_mode_and_function_choice(" e761f6a5 -- crates/contract/src/backend_metal.rs
e761f6a5:crates/contract/src/backend_metal.rs:7230:        fn msl_specialized_with_options_is_created_for_every_mode_and_function_choice() {
$ git grep -n "fn specialized_with_options_keys_do_not_mix_with_other_inputs(" e761f6a5 -- crates/contract/src/backend_metal.rs
e761f6a5:crates/contract/src/backend_metal.rs:13781:    fn specialized_with_options_keys_do_not_mix_with_other_inputs() {
```

出力 (5):

```text
$ cargo test -p fandhe-silicon-contract --features backend-metal,test-support --lib metal_options_flow_device_tests 2>&1 | grep -E '^(running|test result:)'
running 17 tests
test result: ok. 17 passed; 0 failed; 0 ignored; 0 measured; 253 filtered out; finished in 0.04s
$ cargo test -p fandhe-silicon-contract --features backend-metal,test-support --lib metal_options_parity_device_tests 2>&1 | grep -E '^(running|test result:)'
running 10 tests
test result: ok. 10 passed; 0 failed; 0 ignored; 0 measured; 260 filtered out; finished in 0.00s
$ cargo test -p fandhe-silicon-contract --features backend-metal,test-support --lib metal_specialized_options_device_tests 2>&1 | grep -E '^(running|test result:)'
running 8 tests
test result: ok. 8 passed; 0 failed; 0 ignored; 0 measured; 262 filtered out; finished in 0.00s
$ cargo test --manifest-path measure/Cargo.toml --locked -p measure-kernel-accept --test options --test options_cmd --test options_device 2>&1 | grep -E '^(running|test result:)'
running 2 tests
test result: ok. 2 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s
running 6 tests
test result: ok. 6 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s
running 0 tests
test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s
```

出力 (6):

```text
$ git diff --stat 8643e43c^ 8643e43c -- Cargo.lock deps-approved.toml Cargo.toml crates/contract/Cargo.toml measure/Cargo.toml measure/Cargo.lock crates/core crates/exec crates/upper crates/contract/src/backend_metal.rs crates/contract/tests
$ git diff --stat 25a7ce97^ 25a7ce97 -- Cargo.lock deps-approved.toml Cargo.toml crates/contract/Cargo.toml measure/Cargo.toml measure/Cargo.lock crates/core crates/exec crates/upper crates/contract/src/backend_metal.rs crates/contract/tests
$ git diff --stat 4ef8d105^ 4ef8d105 -- Cargo.lock deps-approved.toml Cargo.toml crates/contract/Cargo.toml measure/Cargo.toml measure/Cargo.lock crates/core crates/exec crates/upper crates/contract/src/backend_metal.rs crates/contract/tests
$ git diff --stat e761f6a5^ e761f6a5 -- Cargo.lock deps-approved.toml Cargo.toml crates/contract/Cargo.toml measure/Cargo.toml measure/Cargo.lock crates/core crates/exec crates/upper crates/contract/src/backend_metal.rs crates/contract/tests
$ git diff --name-only 8643e43c^ 8643e43c
CLAUDE.md
README.md
docs/metal-msl-options-run.md
measure/crates/kernel-accept/Cargo.toml
measure/crates/kernel-accept/src/bin/accept-kernel-with-options.rs
measure/crates/kernel-accept/src/lib.rs
measure/crates/kernel-accept/src/options.rs
measure/crates/kernel-accept/tests/options.rs
measure/crates/kernel-accept/tests/options_cmd.rs
measure/crates/kernel-accept/tests/options_device.rs
$ git diff --name-only 25a7ce97^ 25a7ce97
CLAUDE.md
README.md
crates/contract/src/lib.rs
crates/contract/src/metal_options_flow_device_tests.rs
docs/metal-msl-options-run.md
$ git diff --name-only 4ef8d105^ 4ef8d105
CLAUDE.md
README.md
crates/contract/src/lib.rs
crates/contract/src/metal_options_parity_device_tests.rs
docs/metal-msl-options-run.md
$ git diff --name-only e761f6a5^ e761f6a5
CLAUDE.md
README.md
crates/contract/src/lib.rs
crates/contract/src/metal_specialized_options_device_tests.rs
docs/metal-msl-options-run.md
```

出力 (7):

```text
$ gh run list --branch main --event push --commit e761f6a5f75b9249dd8efb6e2d86acad0941a768 --workflow ci.yml --json databaseId --jq '.[].databaseId'
44986291438
$ gh run view 44986291438 --json conclusion,headSha,jobs --jq '.conclusion, .headSha, (.jobs[]|select(.name|test("^make (verify|deny)"))|"\(.name): \(.conclusion)")'
success
e761f6a5f75b9249dd8efb6e2d86acad0941a768
make verify (fmt + clippy + test): success
make verify + build-profiles (macos-latest): success
make deny (cargo-deny): success
$ gh run view 44986291438 --json jobs --jq '.jobs[]|select(.name|test("macos"))|"\(.databaseId) \(.name)"'
137097476029 wasm32 build + size + node (macos-latest)
137097476098 make verify + build-profiles (macos-latest)
137097476165 hook script tests (macos-latest)
$ gh run view 44986291438 --job 137097476098 --log | grep -oE '(metal_options_flow_device_tests|metal_options_parity_device_tests|metal_specialized_options_device_tests)::[a-z_:0-9]+ \.\.\. (ok|ignored)' | sort -u | wc -l
45
$ gh run view 44986291438 --job 137097476098 --log | grep -oE '(metal_options_flow_device_tests|metal_options_parity_device_tests|metal_specialized_options_device_tests)::[a-z_:0-9]+ \.\.\. ignored' | sort -u | wc -l
10
```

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
| 5/5 | 完了の条件の確かめ（5/5） |

## 今の値の補い（base c205da94）

記録時点の表と既存の節は書き換えない。以下は base `c205da94` の今の値。

| 表の行 | 前の値 → 今の値 | 測ったコマンド |
| ------ | --------------- | -------------- |
| 「数学モード Safe の MSL と metallib の 17 ケース（3/5）」の「確かめ方」の純粋な部分の試験の数 | 10 → 15（TASK-978 の純粋な部品の試験 5 本。所在は [metal-checked-parity-run](metal-checked-parity-run.md)） | `cargo test -p fandhe-silicon-contract --features backend-metal,test-support --lib metal_options_parity_device_tests` |
