# CUDA の背後実装のオプション付きの CUDA C（TASK-526）の所在と本リポの現状

TASK-526 の作業のうち、`PipelineInput::CudaCWithOptions` の型・NVRTC に渡す列・キー・拒否の値・試験の所在と、本リポで観測できる事実を置く。
spec の本文は転記しない（[spec-confidentiality](../.claude/rules/spec-confidentiality.md)）。

## 記録の所在

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-526。ポインタのみ）。内容・理由・経緯は本書に置かない。

## 所在

feature は `backend-cuda`。

| 項目 | 所在 |
| ---- | ---- |
| 型 | `crates/core/src/execution.rs` の `CudaCOptions`・`PipelineInput::CudaCWithOptions` |
| 列を作る部品 | `crates/contract/src/backend_cuda/nvrtc_options.rs` の `nvrtc_options` |
| 分類と変換 | `crates/contract/src/backend_cuda.rs` の `classify_pipeline_input`・`module_input`・`compile_with_nvrtc`・`compile_cuda_c_with_options`・`options_only`・`run_nvrtc` |
| キー | 同 `cuda_cache_key` |
| Metal の分類 | `crates/contract/src/backend_metal.rs` |
| device の要る試験 | `crates/contract/src/cuda_cudac_options_device_tests.rs` |

## 渡す列

`nvrtc_options` は次の順で列を作る。

1. `--gpu-architecture=compute_<major><minor>`
2. `--include-path=<p>`（渡した順に 1 件ずつ）
3. `--fmad=false`（`fmad` が偽のときだけ）
4. `--frandom-seed=<10 進>`（seed があるときだけ）

- 置き場所の検査を capability の検査より先に行う。
- `options_only` は列だけを持つ `CompileOptions` を作り、型つきの欄は既定のまま NVRTC に渡す。
- 選択が既定のままなら、列は `CudaC` の `compile_options` と同じになる。

## キー

`cuda_cache_key` は `CudaCWithOptions` について次のとおり動く。

- 置き場所があっても `Some`。置き場所の文字列は NVRTC に渡す列の一部として入り、ヘッダの中身は読まずキーにも入らない。改行を含む置き場所だけ `None`。
- そのため、置き場所の先のヘッダを書き換えても、ソース・列・版が同じならキーは同じになる。
- `options_hash` は列を `"\n"` でつないだ文字列の `sha256_u64`。
- `compiler_id`・`target`・`specialization_hash` は `CudaC` と同じ。
- NVRTC の版を保持していないとき、または列の組み立てが失敗したときは `None`。

## 拒否の値

| 入力 | 返す値 |
| ---- | ------ |
| 置き場所が空の文字列 | `InvalidArgument("include path <添字> is empty")` |
| 置き場所に NUL を含む | `InvalidArgument("include path <添字> contains a NUL byte")` |
| ソースに NUL を含む | `ArtifactRejected { kind: "cuda-c" }` |
| 入口名に NUL を含む | `ArtifactRejected { kind: "function" }` |
| NVRTC の失敗 | `nvrtc_failure` の写しのまま |
| NVRTC のライブラリが無い | `Unsupported { op: "create_pipeline" }` |
| Metal での `CudaCWithOptions` | `ArtifactRejected { kind: "unsupported-input" }` |

- 置き場所の理由の文に載るのは添字だけで、パスの文字列は載らない。
- 検査の順は、ソースの NUL、入口名の NUL、置き場所の順。いずれも NVRTC の呼び出し口を呼ばない。
- NVRTC が失敗しても呼び出し口は 1 回だけ呼ばれ、置き場所を足した再試行はしない。

## 試験

device に触らない試験は `module_input` に代わりの呼び出し口を渡して観察する形で、device の `create_pipeline` は通らない。

| 試験 | 所在 | 内容 |
| ---- | ---- | ---- |
| `nvrtc_options` の `tests` | `nvrtc_options.rs` | 列の順と拒否 |
| `cuda_c_options_input_tests` | `backend_cuda.rs` | 分類・列の受け渡し・拒否・失敗後の 1 回だけの呼び出し |
| `include_path_rejections_name_only_the_index_and_skip_the_compiler` | 同上 | 理由が添字だけで、呼び出し口は 0 回 |
| `nul_in_source_or_entry_point_is_reported_before_include_paths` | 同上 | 検査の順 |
| `nvrtc_failure_is_returned_unchanged_after_one_call` | 同上 | 失敗をそのまま返し、呼び出しは 1 回 |
| キーの試験（`include_paths_give_a_key_from_the_options_list` ほか） | 同上 | キーの欄 |
| Metal の分類の拒否 | `crates/contract/tests/backend_metal_unsupported_input.rs` | `CudaCWithOptions` を Metal が `unsupported-input` で拒む |
| `header_kernels_create_pipelines_with_the_include_dir_option`・`header_kernels_without_the_include_dir_are_rejected_as_cuda_c` | `cuda_cudac_options_device_tests.rs` | device の要る試験（`#[ignore = "requires a CUDA device"]`）。feature は `backend-cuda`・`native-blocking-wait`・`test-support` の組 |

## 確かめ方

```sh
cargo test -p fandhe-silicon-contract --features backend-cuda --lib cuda_c_options_input_tests
cargo test -p fandhe-silicon-contract --features backend-cuda --lib nvrtc_options
```

device の要る試験は次の feature の組で流す。

```sh
cargo test -p fandhe-silicon-contract --features backend-cuda,native-blocking-wait,test-support --lib cuda_cudac_options_device_tests -- --ignored
```

## 段

| 段 | Issue |
| -- | ----- |
| 1/8〜6/8 | #14084〜#14089 の範囲 |
| 7/8 | #14090 |
| 8/8 | #14091 |

## 完了の条件の確かめ（8/8）

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-526。ポインタのみ）。

時点のコミット: `71957d4a`。`docs/spec` の gitlink は `6a4fd29baf9b8beb4baac5799b0f5e1ba9b050b0`。

各段の squash:

| 段 | Issue | PR | squash |
| -- | ----- | -- | ------ |
| 1/8 | #14084 | #22032 | `a67909e6` |
| 2/8 | #14085 | #22038 | `a9a9648f` |
| 3/8 | #14086 | #22044 | `85c6ec7c` |
| 4/8 | #14087 | #22047 | `db3dc9e9` |
| 5/8 | #14088 | #22050 | `2f46b135` |
| 6/8 | #14089 | #22054 | `69fbf007` |
| 7/8 | #14090 | #22056 | `ad2eabdd` |

| # | 確かめる項目 | 方法 | 結果 |
| - | ------------ | ---- | ---- |
| (1) | 段ごとに足した・変えた試験の名前と `#[ignore]` | 時点のコミットに `git grep -n` を当てる | 下の表と出力 (1) |
| (2) | device に触らない試験 | 7 つの `cargo test`（作業木で流した） | 7 つとも終了コード 0 |
| (3) | device の要る試験 | 宣言だけを `git grep -n -B1` で示す。流していない | 出力 (1) の `#[ignore = "requires a CUDA device"]` |
| (4) | 依存の差 | 各 squash の `<squash>^..<squash>` に `git diff --stat` を当てる（`Cargo.toml`・`Cargo.lock`・`deps-approved.toml`・`deny.toml`・`crates/*/Cargo.toml`）。続けて `make deps-check` | 7 つとも差なし。`make deps-check` は終了コード 0 |
| (5) | unsafe を含む行 | 各 squash の `git diff -U0 <squash>^..<squash>` の `+`・`-` の行（ファイルの見出し行を除く）を数える。個数の試験 `backend_cuda_unsafe_count` を流す | 7 つとも 0 行。個数の試験は終了コード 0。2/8 は個数の試験 2 ファイルに `src/backend_cuda/nvrtc_options.rs` の行を足している |
| (6) | 品質ゲート | `make check`・`make verify`・`make deny`・`make build-profiles` | 下の「品質ゲート」 |
| (7) | CI | main の push の run `48571062926`（`71957d4a`） | `success`。`ad2eabdd` は `71957d4a` の祖先。`make verify + build-profiles (macos-latest)`・`ci-complete` とも `success` |

段ごとの試験:

| 段 | 試験 | 所在 | `#[ignore]` |
| -- | ---- | ---- | ----------- |
| 1/8 | `execution_pipeline_input_has_ten_variants`・`execution_cuda_c_options_defaults_and_setters`・`execution_source_variants_keep_fields`・`execution_pipeline_input_stays_non_exhaustive` | `crates/core/src/execution.rs`・`crates/core/tests/execution_pipeline_input.rs`・`crates/core/tests/execution_type_coverage.rs` | なし |
| 2/8 | `nvrtc_options` の `tests` の 9 関数 | `crates/contract/src/backend_cuda/nvrtc_options.rs` | なし |
| 3/8・7/8 | `cuda_c_options_input_tests` の 9 関数 | `crates/contract/src/backend_cuda.rs` | なし |
| 4/8 | `cuda_c_with_default_options_has_the_cuda_c_key`・`cuda_c_with_options_key_is_built_from_the_options_list`・`changing_one_option_changes_only_the_options_hash`・`include_paths_give_no_key`・`cuda_c_with_options_key_is_none_without_the_materials` | `crates/contract/src/backend_cuda.rs` | なし |
| 5/8 | Metal の分類の拒否の入力を足した単体試験 4 関数と、`unsupported_inputs()`・`well_formed_unsupported_inputs()` を使う統合試験 | `crates/contract/src/backend_metal.rs`・`crates/contract/tests/backend_metal_error_mapping.rs`・`crates/contract/tests/backend_metal_unsupported_input.rs` | 単体試験はなし。統合試験は `#[ignore = "touches the Metal device; run only in a dedicated device session"]`（2 ファイルとも `#![cfg(target_os = "macos")]`） |
| 6/8 | `header_kernels_create_pipelines_with_the_include_dir_option`・`header_kernels_without_the_include_dir_are_rejected_as_cuda_c` | `crates/contract/src/cuda_cudac_options_device_tests.rs` | `#[ignore = "requires a CUDA device"]` |

出力 (1):

```text
$ git grep -n -E 'fn (execution_pipeline_input_has_ten_variants|execution_cuda_c_options_defaults_and_setters|cuda_c_with_default_options_has_the_cuda_c_key|cuda_c_with_options_key_is_built_from_the_options_list|changing_one_option_changes_only_the_options_hash|include_paths_give_no_key|cuda_c_with_options_key_is_none_without_the_materials)\(' -- crates
crates/contract/src/backend_cuda.rs:7949:    fn cuda_c_with_default_options_has_the_cuda_c_key() {
crates/contract/src/backend_cuda.rs:7990:    fn cuda_c_with_options_key_is_built_from_the_options_list() {
crates/contract/src/backend_cuda.rs:8010:    fn changing_one_option_changes_only_the_options_hash() {
crates/contract/src/backend_cuda.rs:8038:    fn include_paths_give_no_key() {
crates/contract/src/backend_cuda.rs:8054:    fn cuda_c_with_options_key_is_none_without_the_materials() {
crates/core/src/execution.rs:373:    fn execution_pipeline_input_has_ten_variants() {
crates/core/tests/execution_pipeline_input.rs:171:fn execution_cuda_c_options_defaults_and_setters() {
$ git grep -n -B1 'fn header_kernels_' -- crates/contract/src/cuda_cudac_options_device_tests.rs
crates/contract/src/cuda_cudac_options_device_tests.rs-91-#[ignore = "requires a CUDA device"]
crates/contract/src/cuda_cudac_options_device_tests.rs:92:fn header_kernels_create_pipelines_with_the_include_dir_option() {
--
crates/contract/src/cuda_cudac_options_device_tests.rs-124-#[ignore = "requires a CUDA device"]
crates/contract/src/cuda_cudac_options_device_tests.rs:125:fn header_kernels_without_the_include_dir_are_rejected_as_cuda_c() {
```

(2) の 7 つの実行（すべて終了コード 0）:

```text
cargo test -p fandhe-silicon-core --test execution_pipeline_input
cargo test -p fandhe-silicon-core --test execution_type_coverage
cargo test -p fandhe-silicon-core --lib execution_pipeline_input_has_ten_variants
cargo test -p fandhe-silicon-contract --features backend-cuda --lib nvrtc_options
cargo test -p fandhe-silicon-contract --features backend-cuda --lib cuda_c_options_input_tests
cargo test -p fandhe-silicon-contract --features backend-cuda --lib backend_cuda::tests::
cargo test -p fandhe-silicon-contract --test backend_cuda_unsafe_count
```

Linux では Metal の統合試験は流れない。macOS 側は (7) の `make verify + build-profiles (macos-latest)` の結論で示す。

品質ゲート:

| コマンド | 終了コード |
| -------- | ---------- |
| `make check` | 0 |
| `make verify` | 0 |
| `make deny` | 0 |
| `make deps-check` | 0 |
| `make build-profiles` | 0 |

## 今の値の補い（置き場所のある入力のキー）

上の「完了の条件の確かめ（8/8）」は、時点のコミットの記録として書き換えない。その後、置き場所のある入力も `Some` を返す形に変わり、試験 `include_paths_give_no_key` は `include_paths_give_a_key_from_the_options_list` に置き換わった（今の振る舞いは「キー」の節）。
