# CUDA の背後実装のパイプラインの生成（TASK-803）の所在と本リポの現状

TASK-803 の作業のうち、CUDA の背後実装の `ComputeOps::create_pipeline` の所在と、本リポで観測できる事実を置く。
spec の本文は転記しない（[spec-confidentiality](../.claude/rules/spec-confidentiality.md)）。

## 記録の所在

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-803。ポインタのみ）。内容・理由・経緯は本書に置かない。

## 所在

| 項目 | 事実 | 確かめ方 |
| ---- | ---- | -------- |
| 実装 | `crates/contract/src/backend_cuda.rs` の 1 ファイル | `crates/contract/src/backend_cuda.rs` |
| 口 | `ComputeOps` の `create_pipeline`（`CudaDevice` の実装）。`Device::compute()` は既定の `None` のまま | `grep -n 'create_pipeline' crates/contract/src/backend_cuda.rs` |
| cfg | feature `backend-cuda` かつ `not(target_arch = "wasm32")` | `crates/contract/src/lib.rs` |
| 試験 | 同じファイルの `tests` module。device に触らない | `cargo test -p fandhe-silicon-contract --features backend-cuda --lib backend_cuda` |

## 入力の分類と配置の検査（1/4）

`create_pipeline` が照らす順（最初に当たったものを返す）:

| 順 | 検査 | 関数 |
| -- | ---- | ---- |
| 1 | 入力の分類 | `classify_pipeline_input` |
| 2 | `layout.slots` の重複 | `check_unique_slots` |
| 3 | ソースと入口名の NUL のバイト | `check_no_nul` |

入力ごとの返す値と試験:

| 入力 | 返す値 | 試験 |
| ---- | ------ | ---- |
| `CudaC` | 通る | `only_cuda_c_is_accepted_and_other_inputs_are_classified` |
| `Ptx`・`Wgsl`・知らない variant | `Unsupported { op: "create_pipeline", backend: Cuda }` | 同上 |
| `Msl`・`SpirV`・`Dxil`・`MslSpecialized`・`MslWithOptions`・`MslSpecializedWithOptions`・`Metallib` | `ArtifactRejected { kind: "unsupported-input" }` | 同上 |
| 重複した slot | `InvalidArgument`（重複した最初の番号を載せる） | `duplicate_slots_are_invalid_argument` |
| ソースの NUL | `ArtifactRejected { kind: "cuda-c" }` | `nul_bytes_are_rejected_before_compilation` |
| 入口名の NUL | `ArtifactRejected { kind: "function" }` | 同上 |

## NVRTC のコンパイルとパイプラインの表（2/4）

1/4 の 3 つの検査の後に続く手順:

| 順 | 手順 | 関数・呼び出し |
| -- | ---- | -------------- |
| 4 | `CudaC` のソースを PTX にコンパイルする | `compile_cuda_c` |
| 5 | context を呼び出し元の thread に束ねる | `bind_to_thread` |
| 6 | モジュールを読み込む | `load_module` |
| 7 | 入口名で関数を取得する | `load_function` |
| 8 | 関数と配置の写しを device のパイプラインの表に登録し、`PipelineHandle` を返す | `create_pipeline` |

NVRTC に渡すオプションは `--gpu-architecture=compute_<major><minor>` の 1 つだけ。試験は `compile_options_are_only_the_gpu_architecture`。

失敗ごとの返す値と試験:

| 失敗 | 返す値 | 試験 |
| ---- | ------ | ---- |
| NVRTC のライブラリが無い | `Unsupported { op: "create_pipeline", backend: Cuda }` | `absent_nvrtc_library_is_unsupported_without_panicking` |
| compute capability が負 | `BackendFailure { op: "create_pipeline" }` | `compile_options_are_only_the_gpu_architecture` |
| NVRTC の失敗（`COMPILATION`・`INVALID_PROGRAM`・`INVALID_OPTION`・`INVALID_INPUT`） | `ArtifactRejected { kind: "cuda-c" }` | `nvrtc_failures_map_to_artifact_rejected_or_backend_failure` |
| NVRTC のそのほかの失敗（メモリ不足・内部エラーなど） | `BackendFailure { op: <呼び出しの名前> }` | 同上 |
| モジュールの読み込みの失敗（`INVALID_PTX`・`INVALID_IMAGE`・`NO_BINARY_FOR_GPU`・`UNSUPPORTED_PTX_VERSION`・`NOT_FOUND`） | `ArtifactRejected { kind: "module" }` | `driver_codes_are_classified_by_artifact_cause` |
| 関数の取得の失敗（上と同じコード） | `ArtifactRejected { kind: "function" }` | 同上 |
| ドライバのそのほかの失敗（メモリ不足・context の無効化・不正なアドレスなど） | `BackendFailure { op: "cuModuleLoadData" / "cuModuleGetFunction" }` | 同上 |
| ドライバや NVRTC を呼ぶ中の panic | `BackendFailure { op: "create_pipeline" }` | `a_panic_in_the_pipeline_guard_is_backend_failure` |

表に入るものは、取得した関数と `layout` の写し。`layout` は `slots` の重複の検査と写しのほかには読まない。識別子は device ごとに 1 から払い出し、尽きたときは `BackendFailure { op: "create_pipeline" }` を返す。device は読み取った compute capability を持つ（試験は `attributes_keep_the_compute_capability`）。

## device の要る試験（3/4）

device に触る試験は `crates/contract/src/backend_cuda.rs` の `device_tests` module にあり、どれも `#[ignore = "requires a CUDA device"]` を付けている。`open_device` が `request_device` の本体で、試験はこれで具体の型 `CudaDevice` を受け取る。

| 試験 | 確かめること |
| ---- | ------------ |
| `cuda_c_kernel_creates_a_pipeline_of_this_device` | CUDA C のカーネルからパイプラインが作られ、その device の識別子を持つ |
| `two_pipelines_on_one_device_get_distinct_ids` | 同じ device で 2 回作ると識別子が異なる |
| `slots_that_differ_from_the_kernel_arguments_still_create_a_pipeline` | 空の `slots` も、引数より多い `slots` も作られる |
| `the_pipeline_table_keeps_a_copy_of_the_layout` | 表が渡した `layout` の写しを持つ |
| `duplicate_slots_are_invalid_argument_and_add_no_pipeline` | 重複した `slots` は `InvalidArgument` で、表の件数が増えない |
| `uncompilable_source_is_artifact_rejected_cuda_c` | コンパイルできないソースは `ArtifactRejected { kind: "cuda-c" }` |
| `missing_entry_point_is_artifact_rejected_function` | 無い入口名は `ArtifactRejected { kind: "function" }` |
| `ptx_is_unsupported_and_msl_is_unsupported_input` | PTX は `Unsupported`、MSL は `ArtifactRejected { kind: "unsupported-input" }` |
| `compute_capability_is_read_from_the_device` | device が読み取った compute capability が `(0, 0)` でない |

確かめ:

```sh
cargo test -p fandhe-silicon-contract --features backend-cuda --lib backend_cuda::device_tests
```

`0 passed; 0 failed; 9 ignored` の形で通る。

## 完了の条件の確かめ（4/4）

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-803。ポインタのみ）。

時点のコミット: `a2c63a0`

| # | 確かめ | コマンド | 結果 |
| - | ------ | -------- | ---- |
| 1 | 単体 | `cargo test -p fandhe-silicon-contract --features backend-cuda --lib backend_cuda::tests` | 14 passed、終了コード 0 |
| 2 | device の要る試験の宣言 | `cargo test -p fandhe-silicon-contract --features backend-cuda --lib backend_cuda::device_tests` | 0 passed; 0 failed; 9 ignored、終了コード 0 |
| 3 | 個数テスト | `cargo test -p fandhe-silicon-contract --test backend_cuda_unsafe_count` | 1 passed、終了コード 0 |
| 4 | NVRTC のオプション | (1) の出力の `compile_options_are_only_the_gpu_architecture` の行 | `ok` |
| 5 | 公開 API | `make public-api-sdk-check` | `sdk_type_refs_total=0`、終了コード 0 |
| 6 | 依存 | `make deps-check` | 終了コード 0。`git diff --exit-code db7b704 HEAD -- Cargo.lock` は終了コード 0。`git diff db7b704 HEAD -- deps-approved.toml` の差分は cudarc の記録の `purpose` の 1 行だけ（`version`・`used_by`・`approval_ref` に差分なし） |
| 7 | wasm32 | `make wasm-backend-check` | `feature=backend-cuda name=cudarc wasm32_n=0 native_n=1 result=match`、終了コード 0 |
| 8 | CI | `gh run view 42443838545`（3/4 のマージの main の push の run） | conclusion `success`、headSha `909dd0b5e9ded439a3520b2ee17f87faaba14131`。`make verify (fmt + clippy + test)`・`make verify + build-profiles (macos-latest)`・`make deny (cargo-deny)` が `success` |

(1) の出力。

```text
running 14 tests
test backend_cuda::tests::a_panic_in_the_guard_is_device_unavailable ... ok
test backend_cuda::tests::a_panic_in_the_memory_guard_is_backend_failure ... ok
test backend_cuda::tests::a_panic_in_the_pipeline_guard_is_backend_failure ... ok
test backend_cuda::tests::driver_codes_are_classified_by_artifact_cause ... ok
test backend_cuda::tests::compile_options_are_only_the_gpu_architecture ... ok
test backend_cuda::tests::absent_library_is_device_unavailable_without_panicking ... ok
test backend_cuda::tests::nul_bytes_are_rejected_before_compilation ... ok
test backend_cuda::tests::nvrtc_failures_map_to_artifact_rejected_or_backend_failure ... ok
test backend_cuda::tests::duplicate_slots_are_invalid_argument ... ok
test backend_cuda::tests::attribute_failures_are_device_unavailable ... ok
test backend_cuda::tests::only_cuda_c_is_accepted_and_other_inputs_are_classified ... ok
test backend_cuda::tests::attributes_keep_the_compute_capability ... ok
test backend_cuda::tests::grid_dims_come_from_attributes_and_reject_failures ... ok
test backend_cuda::tests::absent_nvrtc_library_is_unsupported_without_panicking ... ok
test result: ok. 14 passed; 0 failed; 0 ignored; 0 measured; 22 filtered out; finished in 0.00s
```

(2) の出力。

```text
running 9 tests
test result: ok. 0 passed; 0 failed; 9 ignored; 0 measured; 0 filtered out; finished in 0.00s
```

(3) の出力。

```text
running 1 test
test backend_cuda_unsafe_count_matches_expected ... ok
test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s
```

(5) の出力。

```text
record: commit=a2c63a0ec9f9cd73e26baf9dfabeecf06ad21048 documents=10 public_items_total=13617 sdk_type_refs_total=0 sdk_other_refs_total=0 common_declared_deps=0 common_chip_deps=0
```

(7) の出力。

```text
deps: feature=backend-cuda name=cudarc wasm32_n=0 native_n=1 result=match
```

(8) の出力。

```text
conclusion: success
headSha: 909dd0b5e9ded439a3520b2ee17f87faaba14131
make verify (fmt + clippy + test): success
make verify + build-profiles (macos-latest): success
make deny (cargo-deny): success
```

## 段

| 段 | 内容 | Issue |
| -- | ---- | ----- |
| 1/4 | 入力の分類と配置の検査 | #5713 |
| 2/4 | NVRTC のコンパイルとパイプラインの表 | #5714 |
| 3/4 | device の要る試験 | #5715 |
| 4/4 | 完了の条件の確かめ | #5716 |

## 今の値の補い（base 1417dc5）

記録時点の表と既存の節は書き換えない。以下は base `1417dc5` で観測した今の値（実行環境は GPU なしの Linux）。

| 表の行 | 前の値 → 今の値 | 測ったコマンド |
| ------ | --------------- | -------------- |
| 「完了の条件の確かめ（4/4）」の (1) の行と出力（`backend_cuda::tests`） | `14 passed; 0 failed; 0 ignored; 0 measured; 22 filtered out` → `50 passed; 0 failed; 0 ignored; 0 measured; 24 filtered out`（`running 50 tests`） | `cargo test -p fandhe-silicon-contract --features backend-cuda --lib backend_cuda::tests` |
| (2) の行と出力（`backend_cuda::device_tests`） | `0 passed; 0 failed; 9 ignored; 0 measured; 0 filtered out`（`running 9 tests`）→ `0 passed; 0 failed; 11 ignored; 0 measured; 63 filtered out`（`running 11 tests`） | `cargo test -p fandhe-silicon-contract --features backend-cuda --lib backend_cuda::device_tests` |

## 今の値の補い（base 70ab958）

記録時点の表と既存の節は書き換えない。以下は base `70ab958` で観測した今の値（実行環境は GPU なしの Linux）。

訂正: 「所在」の表の「口」の行の「`Device::compute()` は既定の `None` のまま」は、今は当たらない。`CudaDevice` は `Device::compute()` を上書きして `Some(self)` を返す（`crates/contract/tests/backend_cuda_reach.rs` の `compute_only_device_has_compute_and_no_graphics` が `device.compute().is_some()` を確かめる。device の要る試験）。

| 表の行 | 前の値 → 今の値 | 測ったコマンド |
| ------ | --------------- | -------------- |
| 「所在」の表の「口」の行 | `Device::compute()` は既定の `None` のまま → `Device::compute()` は `Some(self)`（所在は `backend_cuda.rs` の 1661 行目） | `grep -n 'fn compute(' -A2 crates/contract/src/backend_cuda.rs`、`grep -n 'compute().is_some()' crates/contract/tests/backend_cuda_reach.rs` |
| 「今の値の補い（base 1417dc5）」の (1) の行と出力（`backend_cuda::tests`） | `50 passed; 0 failed; 0 ignored; 0 measured; 24 filtered out` → `50 passed; 0 failed; 0 ignored; 0 measured; 39 filtered out`（passed の数は同じ） | `cargo test -p fandhe-silicon-contract --features backend-cuda --lib backend_cuda::tests` |
| (2) の行と出力（`backend_cuda::device_tests`） | `0 passed; 0 failed; 11 ignored; 0 measured; 63 filtered out` → `78 filtered out`（ignored は同じ 11） | `cargo test -p fandhe-silicon-contract --features backend-cuda --lib backend_cuda::device_tests` |
| `--features backend-cuda --lib backend_cuda` | `57 passed; 0 failed; 19 ignored; 0 measured; 13 filtered out`（`running 76 tests`） | `cargo test -p fandhe-silicon-contract --features backend-cuda --lib backend_cuda` |

## 今の値の補い（base 85bc0dbc）

記録時点の表と既存の節は書き換えない。以下は base `85bc0dbc` で確かめた今の値。所在は [cuda-create-pipeline-ptx](cuda-create-pipeline-ptx.md) の 1/3 の節（TASK-804）。

| 表の行 | 前の値 → 今の値 | 照らす試験 |
| ------ | --------------- | ---------- |
| 「入力ごとの返す値と試験」の `Ptx` の行（`Ptx`・`Wgsl`・知らない variant） | `Ptx` は `Unsupported` → `Ptx` は通る（`AcceptedInput::Ptx`）。`Wgsl`・知らない variant は `Unsupported { op: "create_pipeline", backend: Cuda }` のまま（知らない variant は `classify_pipeline_input` の `_` の分岐で、この試験は通らない） | `cuda_c_and_ptx_are_accepted_and_other_inputs_are_classified`（入力は `CudaC`・`Ptx`・`Wgsl` などの列挙した variant） |
| 同じ表の `CudaC` の行・`Msl` などの行の試験の名前 | `only_cuda_c_is_accepted_and_other_inputs_are_classified` → `cuda_c_and_ptx_are_accepted_and_other_inputs_are_classified` | 同上 |
| 「device の要る試験（3/4）」の表の `ptx_is_unsupported_and_msl_is_unsupported_input` の行 | `ptx_is_unsupported_and_msl_is_unsupported_input`（PTX は `Unsupported`、MSL は `ArtifactRejected { kind: "unsupported-input" }`）→ `wgsl_is_unsupported_and_msl_is_unsupported_input`（WGSL は `Unsupported`、MSL は `ArtifactRejected { kind: "unsupported-input" }`） | `wgsl_is_unsupported_and_msl_is_unsupported_input`（device の要る試験） |
| 「入力の分類と配置の検査（1/4）」の順 3（ソースと入口名の NUL のバイト） | `check_no_nul` → `module_input` が `CudaC` では `check_no_nul`、`Ptx` では `check_ptx_no_nul` を呼ぶ（`Ptx` のテキストの NUL は `ArtifactRejected { kind: "module" }`） | `nul_bytes_are_rejected_before_compilation`・`nul_bytes_are_rejected_before_the_module_text_is_made` |
| 「NVRTC のコンパイルとパイプラインの表（2/4）」の順 4（`CudaC` のソースを PTX にコンパイルする） | `compile_cuda_c` を呼ぶ → `CudaC` は device の `compile_with_nvrtc`（中で `compile_cuda_c`）を 1 回呼ぶ。`Ptx` はこの手順を通らず、テキストをそのまま PTX にして順 5 へ進む。NVRTC のライブラリが無いときの `Unsupported` は `compile_cuda_c` の中で返すので、`CudaC` の入力だけに当たる | `cuda_c_input_calls_the_compiler_once_with_the_source`・`ptx_input_becomes_the_module_text_without_calling_the_compiler`・`absent_nvrtc_library_is_unsupported_without_panicking` |

## 今の値の補い（base bfd3834b）

記録時点の表と既存の節は書き換えない。以下は base `bfd3834b` で確かめた今の値。所在は [cuda-lost-pipeline](cuda-lost-pipeline.md) の 1/2 の節（TASK-561）。

| 表の行 | 前の値 → 今の値 | 照らす試験 |
| ------ | --------------- | ---------- |
| 「入力の分類と配置の検査（1/4）」の `create_pipeline` が照らす順 | 順 1 は入力の分類 → 入力の分類の前に `check_not_lost` を呼ぶ。模擬のロストの後は、呼んだ時点の世代の `DeviceLost { generation }` を返し、入力の分類・`layout.slots` の重複・NUL のバイトの照らしと NVRTC のコンパイルに入らない | `create_pipeline_after_the_loss_returns_device_lost_without_compiling`（device の要る試験） |

## 今の値の補い（base 931ba492）

記録時点の表と既存の節は書き換えない。以下は base `931ba492` に対するこの変更の後の今の値。所在は [cuda-sticky-error](cuda-sticky-error.md) の 1/2 の節（TASK-194）。

| 表の行 | 前の値 → 今の値 | 照らす試験 |
| ------ | --------------- | ---------- |
| 「NVRTC のコンパイルとパイプラインの表（2/4）」の失敗の表の、ドライバのそのほかの失敗（不正なアドレスを含む） | `BackendFailure { op: "cuModuleLoadData" / "cuModuleGetFunction" }` → sticky error の 11 の値は、成果物の分類より先に、移した後の世代の `DeviceLost { generation }` で device をロストへ移す。ほかは前の値のまま | `a_sticky_error_on_each_call_path_returns_device_lost_and_notifies_once`（device の要る試験） |

## 今の値の補い（base afd723c）

記録時点の表と既存の節は書き換えない。以下は base `afd723c` に対するこの変更の後の今の値。所在は [cuda-capability-insufficient](cuda-capability-insufficient.md) の 3/5 の節（TASK-178）。

| 表の行 | 前の値 → 今の値 | 照らす試験 |
| ------ | --------------- | ---------- |
| 「入力の分類と配置の検査（1/4）」の `create_pipeline` が照らす順 | 変わらない。`create_pipeline_with_requirements` は、入力の分類と `slots` の重複の後、NUL のバイトの前に能力を照らす | `pipeline_request_checks_declarations_input_slots_then_capability` |
| 作るパイプラインの印 | 要求の列が空 → `create_pipeline_with_requirements` で作ると宣言をまとめた列を持つ | `create_pipeline_with_requirements_creates_a_pipeline_holding_the_merged_requirements`（device の要る試験） |

## 今の値の補い（base 26cd5acc）

記録時点の表と既存の節は書き換えない。以下は base `26cd5acc` に対するこの変更の後の今の値（TASK-537）。所在は `crates/contract/src/backend_cuda.rs` の `create_pipeline_requiring`・`translate_wgsl`。

| 表の行 | 前の値 → 今の値 | 照らす試験 |
| ------ | --------------- | ---------- |
| 「今の値の補い（base 85bc0dbc）」の `Ptx` の行のうち `Wgsl` | `classify_pipeline_input` で `Unsupported` → `create_pipeline_requiring` が `translate_wgsl` へ回す。WGSL から CUDA C への変換の口の無いビルド（差し込みは試験のビルドだけ）は、入力を読まずに `Unsupported { op: "create_pipeline", backend: Cuda }` を返す | `without_a_translator_the_input_is_not_read` |
| 「入力の分類と配置の検査（1/4）」の `create_pipeline` が照らす順（`Wgsl` の入力） | ロストの照らしの後、要求のまとめ、変換の口の有無、`slots` の重複、WGSL の検証、変換の順。通れば `CudaC` と同じ経路に入る | `without_a_translator_the_input_is_not_read`・`the_earlier_stage_wins`・`inputs_that_fail_validation_are_not_translated`・`translation_failure_carries_only_the_returned_phrase`・`accepted_input_goes_to_the_cuda_c_path`・`requirement_errors_come_before_validation`（device の要る試験） |

## 今の値の補い（base 5bb65330）

記録時点の表と既存の節は書き換えない。以下は base `5bb65330` に対するこの変更の後の今の値（TASK-1629）。所在は `crates/contract/src/backend_cuda.rs` の `translate_wgsl`。

| 表の行 | 前の値 → 今の値 | 照らす試験 |
| ------ | --------------- | ---------- |
| 「今の値の補い（base 26cd5acc）」の `create_pipeline` が照らす順（`Wgsl` の入力） | 能力の不足は、変換の後 → `slots` の重複の後、WGSL の検証の前 | `a_declared_shortage_is_returned_before_the_source_is_read`・`a_shortage_comes_before_validation_on_both_paths`（device の要る試験） |

## 今の値の補い（base 0703d22f）

記録時点の表と既存の節は書き換えない。以下は base `0703d22f` に対するこの変更の後の今の値（TASK-1629）。所在は `crates/contract/src/backend_cuda.rs` の `wgsl_translator_of`。

| 表の行 | 前の値 → 今の値 | 照らす試験 |
| ------ | --------------- | ---------- |
| 「今の値の補い（base 26cd5acc）」の `Wgsl` の行 | 単体試験のほかのビルドは変換の口が無く `Unsupported` → `Wgsl` は変換の口を持ち、CUDA C に変換してから `CudaC` と同じ経路に入る。`WgslWithOptions` は `Unsupported { op: "create_pipeline", backend: Cuda }` | `outside_unit_tests_only_the_plain_wgsl_input_is_translated`・`a_wgsl_source_makes_a_pipeline_that_is_not_launched`（device の要る試験） |

## 今の値の補い（base 868b4e6a）

記録時点の表と既存の節は書き換えない。以下は base `868b4e6a` に対するこの変更の後の今の値（TASK-2070）。所在は `crates/contract/src/backend_cuda.rs` の `build_pipeline`。

| 項目 | 今の値 | 照らす試験 |
| ---- | ------ | ---------- |
| `PipelineEntry::max_threads` | `build_pipeline` が `max_threads_per_block` を読み、`max_threads_from_attribute` で `workgroup_limits.invocations` を上限に切り詰めて入れる。`pipeline_max_threads` の戻り値 | `the_pipeline_thread_maximum_is_the_smaller_of_the_two_values`。`the_thread_maximum_query_checks_loss_first`（device の要る試験） |
| `max_threads` を決められない読み（失敗・負・0） | `create_pipeline` は `BackendFailure` を返し、表は増えない | 上の 1 件目。`a_failed_thread_maximum_read_fails_the_creation`（device の要る試験） |

## 今の値の補い（TASK-2974）

記録時点の表と既存の節は書き換えない。背後実装が直に呼ぶ関数の状態の値は整数で受け、sticky error の値は [cuda-sticky-error](cuda-sticky-error.md) の 1/2 の節による。
