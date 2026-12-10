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

- 置き場所が 1 件でもあると `None`。
- 置き場所が空なら、`options_hash` は列を `"\n"` でつないだ文字列の `sha256_u64`。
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
| キーの試験（`include_paths_give_no_key` ほか） | 同上 | キーの欄 |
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
