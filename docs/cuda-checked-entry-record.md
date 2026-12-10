# CUDA の `create_pipeline_checked`・`dispatch_checked` の入口の入力と試験の対応（TASK-812）

## 記録の所在

private spec 側の記録に従う（ポインタのみ）。TASK-812。

## 入力と試験の対応（4/6）

CUDA の背後実装で宣言を照らす入口は 3 つある。この頁は、入口ごとに流す入力と、それを当てる試験（ファイルと関数）と期待を引く。

### 期待の欄の見方

- 「先頭 `Cn` で拒否」は、戻り値が `ContractError::InvalidArgument` で、文言の先頭が検査名 `Cn` であること。全文は表に書かず、試験を見る。パイプラインの入口では、パイプラインの表が増えないことも見る
- 「受理」は `Ok`。パイプラインの入口なら、ハンドルの device の識別子がその device で、パイプラインの表が 1 つ増える。`dispatch_checked` なら `dispatch_ex` の数が 1 で、投入して完了まで待つ
- `Cn` 以外の期待は 2 つある。保持した driver の版が古いときは、入口ごとの `op` の `ContractError::Unsupported` が返る。存在しないハンドルの対照は、`dispatch_ex` まで届いて内側が `InvalidArgument` で拒む
- 1 つの試験が拒否と対照（受理）を両方持つときは 2 行に分ける。ループで値だけを変える試験は、期待が同じ入力を 1 行にまとめる

## `create_pipeline_checked`

### 所在

| 項目 | 値 |
| ---- | -- |
| 流す口 | `CudaDevice::create_pipeline_checked`。device に触らない行は、入口が中で使う `check_declared_params`・`c2_gate`・`validate_declared_operands` を直接呼ぶ |
| 試験のファイル | `crates/contract/src/backend_cuda.rs` の `checked_pipeline_device_tests`・`declared_param_tests`・`declared_param_device_tests` |
| feature | 必須は `backend-cuda` だけ（3 つの module は `#[cfg(test)]` のみ）。下の実行例は `native-blocking-wait`・`test-support` も付ける |
| `#[ignore]` | device の要る試験（`checked_pipeline_device_tests`・`declared_param_device_tests`）は `requires a CUDA device`。`declared_param_tests` は device に触らず、ignore が無い |

### device の要る試験（`checked_pipeline_device_tests`）

どの試験も `CudaC` の `add_one`（仮引数は 2 つのバッファと 1 つの `unsigned int`）を使い、配置は slot 0・1・2。

| 入力 | ファイル | 試験 | 期待 |
| ---- | -------- | ---- | ---- |
| 宣言 1 件・配置 3 件 | `backend_cuda.rs` | `declared_count_mismatch_is_rejected_and_adds_no_pipeline` | 先頭 `C1` で拒否 |
| 宣言 3 件で slot 0 の `shape` が 2 次元・`stride` が 1 次元 | `backend_cuda.rs` | `dimension_mismatch_is_rejected_and_adds_no_pipeline` | 先頭 `C3` で拒否 |
| `Wgsl` の入力・宣言 1 件・配置 2 件 | `backend_cuda.rs` | `rejection_comes_before_the_input_is_classified` | 先頭 `C1` で拒否（入力の分類より前） |
| 合う宣言 3 件（`F32` の `[4]` が 2 件・`U32` の `[1]`） | `backend_cuda.rs` | `matching_declaration_creates_a_pipeline_of_this_device` | 受理 |
| `Ptx` の入力・合う宣言 3 件 | `backend_cuda.rs` | `matching_declaration_with_ptx_input_creates_a_pipeline_of_this_device` | 受理 |

### device の要る試験（`declared_param_device_tests`）

`gemm_main`（3 つのバッファと 3 つの `unsigned int`）・`elementwise_relu_main`（2 つのバッファと 1 つの `unsigned int`）・`topk_partial_main`（3 つのバッファと 2 つの `unsigned int`）の `CudaC` を使う。

| 入力 | ファイル | 試験 | 期待 |
| ---- | -------- | ---- | ---- |
| 3 つのカーネルそれぞれに合う宣言（`gemm_main` は 6 件、`elementwise_relu_main` は 3 件、`topk_partial_main` は 5 件） | `backend_cuda.rs` | `the_three_kernels_pass_the_checked_entry` | 受理（3 回。表は 1 つずつ増える） |
| `gemm_main` の slot 3 を `U32` の 2 要素（8 バイト）で宣言 | `backend_cuda.rs` | `an_eight_byte_m_is_rejected_and_adds_no_pipeline` | 先頭 `C2` で拒否 |
| `elementwise_relu_main`・配置と宣言が 2 件（仮引数は 3 つ） | `backend_cuda.rs` | `a_declaration_shorter_than_the_kernel_is_rejected` | 先頭 `C2` で拒否 |
| 保持した driver の版を 12039 にする・`elementwise_relu_main` の合う宣言 3 件 | `backend_cuda.rs` | `an_old_driver_is_unsupported_before_compiling` | `Unsupported`（`op` は `create_pipeline_checked(C2)`）。NVRTC の呼び出し口にも入らず、表は増えない |
| `gemm_main` の slot 3〜5 の型を、大きさの同じ `F32`・`I32` に替える | `backend_cuda.rs` | `a_declaration_of_another_type_with_the_same_bytes_passes_the_checked_entry` | 受理（型ごとに 1 回。表は 1 つずつ増える） |
| `Ptx` の入力（`elementwise_relu_main`）・配置 2 件・合う宣言 3 件 | `backend_cuda.rs` | `a_ptx_input_with_a_count_mismatch_is_rejected_before_loading` | 先頭 `C1` で拒否。モジュールの読み込みに入らない |
| `Ptx` の入力・配置 3 件・slot 0 の `stride` を 2 次元にした宣言 | `backend_cuda.rs` | `a_ptx_input_with_a_dimension_mismatch_is_rejected_before_loading` | 先頭 `C3` で拒否。モジュールの読み込みに入らない |

### device に触らない試験（`declared_param_tests`）

`check_declared_params` に宣言と仮引数の並び（位置と大きさ）を渡す。仮引数の並びは、バッファの束縛が 8 バイト、定数が 4 バイトの `unsigned int`。

| 入力 | ファイル | 試験 | 期待 |
| ---- | -------- | ---- | ---- |
| バッファの束縛の仮引数の大きさの定数 `BUFFER_PARAM_BYTES` | `backend_cuda.rs` | `a_buffer_param_is_eight_bytes` | 8 に等しい |
| 3 つのカーネルの仮引数の並びと、それに合う宣言 | `backend_cuda.rs` | `the_three_kernels_match_their_declarations` | 受理（3 組） |
| 入口を通す試験の宣言 5 組（3 つのカーネルに合う宣言・`m` を 8 バイトにした宣言・1 件少ない宣言）を、slot を 0 から件数だけ並べた配置に当てる | `backend_cuda.rs` | `the_entry_test_declarations_pass_c1_and_c3` | `validate_declared_operands` が受理 |
| `elementwise_relu_main` の宣言・位置だけが違う仮引数の並び | `backend_cuda.rs` | `param_offsets_are_not_compared` | 受理 |
| `gemm_main` の slot 3 を 8 バイトで宣言 | `backend_cuda.rs` | `an_eight_byte_m_is_rejected` | 先頭 `C2` で拒否 |
| 宣言 2 件・仮引数 3 つ、宣言 4 件・仮引数 3 つ、宣言 1 件・仮引数 0 | `backend_cuda.rs` | `a_count_mismatch_is_rejected` | 先頭 `C2` で拒否 |
| 宣言 0 件・仮引数 0 | `backend_cuda.rs` | `a_count_mismatch_is_rejected` | 受理 |
| slot 7・3・5 の順に渡した宣言（`U32` の `[1]`・`F32` の `[16]` が 2 件）・仮引数 3 つ | `backend_cuda.rs` | `declarations_are_ordered_by_slot` | 受理（slot の昇順で仮引数と対応する） |
| slot 0 が `U32` の `[1]`、slot 1・2 が `F32` の `[16]` | `backend_cuda.rs` | `declarations_are_ordered_by_slot` | 先頭 `C2` で拒否 |
| 同じ slot 1 の宣言 2 件を、小さい方（`U32` の `[1]`）を先にして渡す | `backend_cuda.rs` | `duplicate_slots_keep_the_given_order` | 先頭 `C2` で拒否 |
| 同じ slot 1 の宣言 2 件を、大きい方（`F32` の `[4]`）を先にして渡す | `backend_cuda.rs` | `duplicate_slots_keep_the_given_order` | 受理 |
| `F16` の `[1]` と 2 バイト、`Bool` の `[]` と 1 バイト、`U32` の `[3]` と 12 バイト | `backend_cuda.rs` | `a_constant_matches_its_declared_bytes` | 受理 |
| `F32` の `[2]`（8 バイト）と 16 バイトの仮引数 | `backend_cuda.rs` | `a_constant_matches_its_declared_bytes` | 先頭 `C2` で拒否 |
| `F32` の `[u64::MAX, 2]`（`u64` をあふれる）と 8 バイトの仮引数 | `backend_cuda.rs` | `an_overflowing_declaration_matches_only_a_buffer` | 受理 |
| 同じ宣言と 4 バイトの仮引数 | `backend_cuda.rs` | `an_overflowing_declaration_matches_only_a_buffer` | 先頭 `C2` で拒否 |
| 保持した driver の版が 12039・0・-1（入口の `op` は `create_pipeline_checked(C2)`） | `backend_cuda.rs` | `the_c2_gate_names_the_entry` | `Unsupported`（`op` は入口の名前） |
| 保持した driver の版が 12040・13000 | `backend_cuda.rs` | `the_c2_gate_names_the_entry` | 受理 |
| `gemm_main` の slot 3〜5 の型を、大きさの同じ `F32`・`I32` に替える | `backend_cuda.rs` | `a_declared_type_is_not_compared_only_the_byte_size` | 受理（`validate_declared_operands` と `check_declared_params` の両方） |
| 同じ入力で slot 3 を 8 バイトにした宣言 | `backend_cuda.rs` | `a_declared_type_is_not_compared_only_the_byte_size` | 先頭 `C2` で拒否 |

## `create_pipeline_checked_with_requirements`

### 所在

| 項目 | 値 |
| ---- | -- |
| 流す口 | `CudaDevice::create_pipeline_checked_with_requirements`。device に触らない行は `c2_gate` を直接呼ぶ |
| 試験のファイル | `crates/contract/src/backend_cuda.rs` の `checked_pipeline_device_tests`・`declared_param_device_tests`・`declared_param_tests` |
| feature | 必須は `backend-cuda` だけ（3 つの module は `#[cfg(test)]` のみ）。下の実行例は `native-blocking-wait`・`test-support` も付ける |
| `#[ignore]` | device の要る試験は `requires a CUDA device`。`declared_param_tests` は device に触らず、ignore が無い |

| 入力 | ファイル | 試験 | 期待 |
| ---- | -------- | ---- | ---- |
| `add_one`・宣言 1 件・配置 3 件・要求は空 | `backend_cuda.rs` | `with_requirements_declared_count_mismatch_is_rejected_and_adds_no_pipeline` | 先頭 `C1` で拒否 |
| `add_one`・宣言 3 件で slot 0 の `shape` が 2 次元・`stride` が 1 次元・要求は空 | `backend_cuda.rs` | `with_requirements_dimension_mismatch_is_rejected_and_adds_no_pipeline` | 先頭 `C3` で拒否 |
| `add_one`・合う宣言 3 件・要求は空 | `backend_cuda.rs` | `with_requirements_matching_declaration_creates_a_pipeline_of_this_device` | 受理 |
| `gemm_main` の slot 3 を 8 バイトで宣言・要求は空 | `backend_cuda.rs` | `the_entry_with_requirements_also_rejects_an_eight_byte_m` | 先頭 `C2` で拒否 |
| 保持した driver の版を 12039 にする・`elementwise_relu_main` の合う宣言 3 件 | `backend_cuda.rs` | `an_old_driver_is_unsupported_before_compiling` | `Unsupported`（`op` は `create_pipeline_checked_with_requirements(C2)`）。表は増えない |
| 保持した driver の版が 12039・0・-1 | `backend_cuda.rs` | `the_c2_gate_names_the_entry` | `Unsupported`（`op` は `create_pipeline_checked_with_requirements(C2)`） |
| 保持した driver の版が 12040・13000 | `backend_cuda.rs` | `the_c2_gate_names_the_entry` | 受理 |

## `dispatch_checked`

### 所在

| 項目 | 値 |
| ---- | -- |
| 流す口 | `CommandQueue::dispatch_checked`。CUDA の背後実装は上書きせず、既定の本体は `crates/core/src/execution/submit.rs`。`dispatch_ex` の呼び出しは包み `CountingQueue` が数える |
| 試験のファイル | `crates/contract/src/cuda_dispatch_checked_device_tests.rs` の `pure_tests`（device に触らない）と `device` module |
| feature | `backend-cuda`・`native-blocking-wait`・`test-support` |
| `#[ignore]` | `device` module の試験は `requires a CUDA device`。`pure_tests` は device に触らず、ignore が無い |

### device に触らない試験（`pure_tests`）

| 入力 | ファイル | 試験 | 期待 |
| ---- | -------- | ---- | ---- |
| `dispatch_ex` の数を持つ偽の queue（上限 4000）・宣言 1 件（`F32`・slot 0）・16 バイトの束縛で `shape` が `[0]` | `cuda_dispatch_checked_device_tests.rs` | `counting_queue_counts_dispatch_ex_reached_through_the_default_body` | `InvalidArgument`（検査名は見ない）。包みの数も偽の queue の数も 0 |
| 同じ宣言で `shape` が `[4]` | `cuda_dispatch_checked_device_tests.rs` | `counting_queue_counts_dispatch_ex_reached_through_the_default_body` | 受理。包みの数も偽の queue の数も 1。続けて 2 回呼ぶと 2 |
| `backend_cuda.rs` のソース | `cuda_dispatch_checked_device_tests.rs` | `the_cuda_backend_does_not_override_dispatch_checked` | `fn dispatch_checked` の出現が 0 |

### device の要る試験（`device` module）

`CudaC` の `gemm_tiled` を、slot 0〜2 が `F32` の行列（`stride` が `[2, 1]`・alignment 4）、slot 3 が `U32` の `[3]` の宣言で作る。束縛は slot 0〜2 のバッファと slot 3 の定数 12 バイト（3 要素）。slot 0 のバッファの大きさは各行に書く。拒否の行は、包み越しの `dispatch_checked` の戻りが期待の全文と等しく、`dispatch_ex` の数が 0 で、包まない queue の戻りが包み越しと等しいことを見る。

| 入力 | ファイル | 試験 | 期待 |
| ---- | -------- | ---- | ---- |
| slot 0 と slot 2 の `shape` を `[0, 2]`・定数を `[0, 2, 2]` にする | `cuda_dispatch_checked_device_tests.rs` | `a_gemm_declared_with_a_zero_row_count_is_rejected_by_c8_without_calling_dispatch_ex` | 先頭 `C8` で拒否（バッファは 8 バイト） |
| 行数 1 の宣言と定数（同じ試験の対照） | `cuda_dispatch_checked_device_tests.rs` | `a_gemm_declared_with_a_zero_row_count_is_rejected_by_c8_without_calling_dispatch_ex` | 受理（バッファは 8 バイト） |
| slot 0 の offset が 4・alignment が 16（バッファは 64 バイト） | `cuda_dispatch_checked_device_tests.rs` | `c5_rejects_an_offset_that_is_not_a_multiple_of_the_declared_alignment` | 先頭 `C5` で拒否 |
| 有効な宣言（同じ試験の対照） | `cuda_dispatch_checked_device_tests.rs` | `c5_rejects_an_offset_that_is_not_a_multiple_of_the_declared_alignment` | 受理 |
| 定数が 8 バイトと 16 バイト（宣言から求めた大きさは 12 バイト）・バッファは 64 バイト | `cuda_dispatch_checked_device_tests.rs` | `c6_rejects_a_constant_whose_length_differs_from_the_declaration` | 先頭 `C6` で拒否（2 回） |
| 有効な宣言（同じ試験の対照） | `cuda_dispatch_checked_device_tests.rs` | `c6_rejects_a_constant_whose_length_differs_from_the_declaration` | 受理 |
| 宣言に無い束縛の slot 5・束縛の slot 0 を重ねる・宣言に無い定数の slot 6・定数の slot 3 を重ねる（バッファは 64 バイト） | `cuda_dispatch_checked_device_tests.rs` | `c7_rejects_undeclared_and_repeated_slots` | 先頭 `C7` で拒否（4 回） |
| 有効な宣言（同じ試験の対照） | `cuda_dispatch_checked_device_tests.rs` | `c7_rejects_undeclared_and_repeated_slots` | 受理 |
| slot 0 の `shape` を `[u64::MAX, 2]`（必要バイト数が `u64` をあふれる）・バッファは 8 バイト | `cuda_dispatch_checked_device_tests.rs` | `c8_rejects_a_required_size_that_overflows_u64` | 先頭 `C8` で拒否 |
| 有効な宣言（同じ試験の対照） | `cuda_dispatch_checked_device_tests.rs` | `c8_rejects_a_required_size_that_overflows_u64` | 受理 |
| slot 0 の宣言を `F32` の `[100]`（400 バイト）・バッファは 16 バイト | `cuda_dispatch_checked_device_tests.rs` | `operand_c4_rejects_a_binding_smaller_than_the_declared_bytes` | 先頭 `C4` で拒否 |
| 有効な宣言（同じ試験の対照） | `cuda_dispatch_checked_device_tests.rs` | `operand_c4_rejects_a_binding_smaller_than_the_declared_bytes` | 受理 |
| slot 0 の宣言を `Bool` の `[max_buffer_bytes + 1]`・バッファは 16 バイト | `cuda_dispatch_checked_device_tests.rs` | `operand_c8_rejects_a_declaration_one_byte_over_max_buffer_bytes` | 先頭 `C8` で拒否 |
| 有効な宣言（同じ試験の対照） | `cuda_dispatch_checked_device_tests.rs` | `operand_c8_rejects_a_declaration_one_byte_over_max_buffer_bytes` | 受理 |
| slot 0 の宣言を `Bool` の `[max_buffer_bytes]`・バッファは 16 バイト | `cuda_dispatch_checked_device_tests.rs` | `operand_c8_accepts_a_declaration_of_exactly_max_buffer_bytes_and_c4_stops_it` | 先頭 `C4` で拒否（`C8` は通る） |
| 有効な宣言（同じ試験の対照） | `cuda_dispatch_checked_device_tests.rs` | `operand_c8_accepts_a_declaration_of_exactly_max_buffer_bytes_and_c4_stops_it` | 受理 |
| slot 0 を 64 バイトのバッファの offset 16 で束縛・`shape` を `[13]`（52 バイト） | `cuda_dispatch_checked_device_tests.rs` | `operand_c4_counts_the_remaining_capacity_after_the_offset` | 先頭 `C4` で拒否（残りは 48 バイト） |
| 同じ束縛・`shape` を `[12]`（48 バイト） | `cuda_dispatch_checked_device_tests.rs` | `operand_c4_counts_the_remaining_capacity_after_the_offset` | 受理 |

存在しないハンドル（世代・device の識別子・大きさ・用途は 64 バイトのバッファのもので、識別子だけが `u64::MAX`）を slot 0 に束縛した入力。拒否の行は上と同じ見方で、対照の行は次のとおり。

- 対照: 存在しないハンドルを束縛した有効な宣言は、共通の層を通って `dispatch_ex` が 1 回呼ばれ、内側が `InvalidArgument` で拒む。包まない queue の戻りが包み越しと等しい。投入はしない

| 入力 | ファイル | 試験 | 期待 |
| ---- | -------- | ---- | ---- |
| 行数 0 の宣言（slot 0 と slot 2 の `shape` が `[0, 2]`・定数が `[0, 2, 2]`） | `cuda_dispatch_checked_device_tests.rs` | `operand_c8_rejects_a_zero_row_declaration_bound_to_a_missing_buffer_handle` | 先頭 `C8` で拒否 |
| 有効な宣言（同じ試験の対照） | `cuda_dispatch_checked_device_tests.rs` | `operand_c8_rejects_a_zero_row_declaration_bound_to_a_missing_buffer_handle` | 存在しないハンドルの対照 |
| slot 0 の offset が 4・alignment が 16 | `cuda_dispatch_checked_device_tests.rs` | `operand_c5_rejects_a_misaligned_offset_bound_to_a_missing_buffer_handle` | 先頭 `C5` で拒否 |
| 有効な宣言（同じ試験の対照） | `cuda_dispatch_checked_device_tests.rs` | `operand_c5_rejects_a_misaligned_offset_bound_to_a_missing_buffer_handle` | 存在しないハンドルの対照 |
| 定数が 8 バイトと 16 バイト | `cuda_dispatch_checked_device_tests.rs` | `operand_c6_rejects_a_constant_length_mismatch_with_a_missing_buffer_handle` | 先頭 `C6` で拒否（2 回） |
| 有効な宣言（同じ試験の対照） | `cuda_dispatch_checked_device_tests.rs` | `operand_c6_rejects_a_constant_length_mismatch_with_a_missing_buffer_handle` | 存在しないハンドルの対照 |
| 宣言に無い束縛の slot 5・束縛の slot 0 を重ねる・宣言に無い定数の slot 6・定数の slot 3 を重ねる | `cuda_dispatch_checked_device_tests.rs` | `operand_c7_rejects_undeclared_and_repeated_slots_with_a_missing_buffer_handle` | 先頭 `C7` で拒否（4 回） |
| 有効な宣言（同じ試験の対照） | `cuda_dispatch_checked_device_tests.rs` | `operand_c7_rejects_undeclared_and_repeated_slots_with_a_missing_buffer_handle` | 存在しないハンドルの対照 |
| slot 0 の `shape` を `[u64::MAX, 2]` | `cuda_dispatch_checked_device_tests.rs` | `operand_c8_rejects_an_overflowing_size_bound_to_a_missing_buffer_handle` | 先頭 `C8` で拒否 |
| 有効な宣言（同じ試験の対照） | `cuda_dispatch_checked_device_tests.rs` | `operand_c8_rejects_an_overflowing_size_bound_to_a_missing_buffer_handle` | 存在しないハンドルの対照 |

## ほかの試験

同じ入口を呼ぶ `crates/contract/src/backend_cuda.rs` のほかの module は、この頁の表では引かず、次の頁に書く。

- `lost_invalidation_device_tests`（`dispatch_checked`）: [cuda-device-lost.md](cuda-device-lost.md)
- `lost_pipeline_device_tests`（`create_pipeline_checked`）: [cuda-lost-pipeline.md](cuda-lost-pipeline.md)
- `requirement_pipeline_device_tests`（`create_pipeline_checked_with_requirements`）・`requirement_dispatch_device_tests`（`dispatch_checked`）: [cuda-capability-insufficient.md](cuda-capability-insufficient.md)

## 確かめ方

```sh
cargo test -p fandhe-silicon-contract --features backend-cuda,native-blocking-wait,test-support --lib checked_pipeline_device_tests
cargo test -p fandhe-silicon-contract --features backend-cuda,native-blocking-wait,test-support --lib declared_param
cargo test -p fandhe-silicon-contract --features backend-cuda,native-blocking-wait,test-support --lib cuda_dispatch_checked_device_tests
```

device に触らない試験は通り、`#[ignore]` の試験は ignored になる。device の要る試験は、ここでは流さない。

## 完了の条件の確かめ（6/6）

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-812。ポインタのみ）。

時点のコミットは `b36097cf70aeebfcdd1315af99c8e9640e525304`（4/6 のマージ。親は `fde92323f1b2a2c9e5dc36d796ea49fa774cff0f`）。
1/6 のマージは `7c94aa7316d7584437f7aac9531b2607348a3092`（親は `e7fb188cecd7da763aa5a9774971bb39a47bc517`）、2/6 のマージは `e7fb188cecd7da763aa5a9774971bb39a47bc517`（親は `c9cb6ec53c19bee62fc69d1b162e6e0438621376`）、3/6 のマージは `996e74a6d28c52b28e546982a5aa6da67a728a9a`（親は `01b2e9c70ef8aa0233d0ae46dbe22984920e8f27`）。
4/6 の commit の main の push の CI（run `48442139784`）は全体が `success` で、Linux のジョブ（`make verify (fmt + clippy + test)`、job `148797374812`）の `make verify` の段が (3) の出力を持つ。macOS のジョブ（`make verify + build-profiles (macos-latest)`、job `148800033593`）も `success`。この run は 1/6 から 4/6 までの試験と頁を含む。
試験の名前と件数は `git grep` で `b36097cf` から、差は `git show` で commit ごとに引いた。

| # | 確かめる項目 | 方法 | 結果 |
| - | ------------ | ---- | ---- |
| 1 | 試験の名前 | この頁の表の試験の名前を重複なしで並べ、`git grep -n -e "fn <名前>(" … b36097cf -- crates/contract/src/backend_cuda.rs crates/contract/src/cuda_dispatch_checked_device_tests.rs` で引く | 名前 44 本に対し 44 行。`backend_cuda.rs` が 28 行、`cuda_dispatch_checked_device_tests.rs` が 16 行 |
| 2 | `#[ignore = "requires a CUDA device"]` の行 | 上の 44 行それぞれの `fn` の行の直前の行を `git show b36097cf:<ファイル>` で見る | 直前の行に付くのは 30 本。残る 14 本は `declared_param_tests` の 12 本と `pure_tests` の 2 本で、device に触らない |
| 3 | device の無い環境の実行 | 上の run の Linux のジョブの `make verify` の段のうち、44 本の名前の行 | `ok` が 14 本（`declared_param_tests` の 12 本・`pure_tests` の 2 本）、`ignored, requires a CUDA device` が 30 本 |
| 4 | unsafe | 1/6〜3/6 の commit ごとに `git show -U0 --format= <commit> -- crates` の `+`・`-` の行で `unsafe` を含むものを数える。`git show --stat --format= <commit> -- crates/contract/tests/backend_cuda_unsafe_count.rs` | 3 commit とも 0 行。個数の試験のファイルの差は出力なし |
| 5 | 依存の記録 | `git show --stat --format= <commit> -- Cargo.toml Cargo.lock deps-approved.toml crates/*/Cargo.toml` | 1/6〜3/6 とも出力なし |
| 6 | 変えたファイル | `git show --stat --format= <commit>` | 1/6 は `crates/contract/src/backend_cuda.rs` に 60 行の追加、2/6 は `crates/contract/src/cuda_dispatch_checked_device_tests.rs` に 56 行の追加、3/6 は `backend_cuda.rs` に 66 行の追加。消した行は 0。4/6 は `CLAUDE.md`・`README.md`・この頁の 3 ファイルだけ |
| 7 | main の push の CI | `gh run view 48442139784 --json conclusion,headSha,jobs` | `conclusion` は `success`、`headSha` は `b36097cf70aeebfcdd1315af99c8e9640e525304`。`PR title (Conventional Commits)` の `skipped` 以外のジョブは `success` |

device の要る試験は `--ignored` を付けていない。

(1) の出力（`fn` の行だけ）。

```text
b36097cf:crates/contract/src/backend_cuda.rs:10861:    fn declared_count_mismatch_is_rejected_and_adds_no_pipeline() {
b36097cf:crates/contract/src/backend_cuda.rs:10874:    fn dimension_mismatch_is_rejected_and_adds_no_pipeline() {
b36097cf:crates/contract/src/backend_cuda.rs:10891:    fn rejection_comes_before_the_input_is_classified() {
b36097cf:crates/contract/src/backend_cuda.rs:10908:    fn matching_declaration_creates_a_pipeline_of_this_device() {
b36097cf:crates/contract/src/backend_cuda.rs:10960:    fn matching_declaration_with_ptx_input_creates_a_pipeline_of_this_device() {
b36097cf:crates/contract/src/backend_cuda.rs:10987:    fn with_requirements_declared_count_mismatch_is_rejected_and_adds_no_pipeline() {
b36097cf:crates/contract/src/backend_cuda.rs:11007:    fn with_requirements_dimension_mismatch_is_rejected_and_adds_no_pipeline() {
b36097cf:crates/contract/src/backend_cuda.rs:11031:    fn with_requirements_matching_declaration_creates_a_pipeline_of_this_device() {
b36097cf:crates/contract/src/backend_cuda.rs:20123:    fn a_buffer_param_is_eight_bytes() {
b36097cf:crates/contract/src/backend_cuda.rs:20129:    fn the_three_kernels_match_their_declarations() {
b36097cf:crates/contract/src/backend_cuda.rs:20147:    fn the_entry_test_declarations_pass_c1_and_c3() {
b36097cf:crates/contract/src/backend_cuda.rs:20165:    fn param_offsets_are_not_compared() {
b36097cf:crates/contract/src/backend_cuda.rs:20172:    fn an_eight_byte_m_is_rejected() {
b36097cf:crates/contract/src/backend_cuda.rs:20183:    fn a_count_mismatch_is_rejected() {
b36097cf:crates/contract/src/backend_cuda.rs:20208:    fn declarations_are_ordered_by_slot() {
b36097cf:crates/contract/src/backend_cuda.rs:20230:    fn duplicate_slots_keep_the_given_order() {
b36097cf:crates/contract/src/backend_cuda.rs:20245:    fn a_constant_matches_its_declared_bytes() {
b36097cf:crates/contract/src/backend_cuda.rs:20268:    fn an_overflowing_declaration_matches_only_a_buffer() {
b36097cf:crates/contract/src/backend_cuda.rs:20281:    fn the_c2_gate_names_the_entry() {
b36097cf:crates/contract/src/backend_cuda.rs:20304:    fn a_declared_type_is_not_compared_only_the_byte_size() {
b36097cf:crates/contract/src/backend_cuda.rs:20419:    fn the_three_kernels_pass_the_checked_entry() {
b36097cf:crates/contract/src/backend_cuda.rs:20447:    fn an_eight_byte_m_is_rejected_and_adds_no_pipeline() {
b36097cf:crates/contract/src/backend_cuda.rs:20464:    fn the_entry_with_requirements_also_rejects_an_eight_byte_m() {
b36097cf:crates/contract/src/backend_cuda.rs:20486:    fn a_declaration_shorter_than_the_kernel_is_rejected() {
b36097cf:crates/contract/src/backend_cuda.rs:20510:    fn an_old_driver_is_unsupported_before_compiling() {
b36097cf:crates/contract/src/backend_cuda.rs:20542:    fn a_declaration_of_another_type_with_the_same_bytes_passes_the_checked_entry() {
b36097cf:crates/contract/src/backend_cuda.rs:20586:    fn a_ptx_input_with_a_count_mismatch_is_rejected_before_loading() {
b36097cf:crates/contract/src/backend_cuda.rs:20609:    fn a_ptx_input_with_a_dimension_mismatch_is_rejected_before_loading() {
b36097cf:crates/contract/src/cuda_dispatch_checked_device_tests.rs:260:    fn counting_queue_counts_dispatch_ex_reached_through_the_default_body() {
b36097cf:crates/contract/src/cuda_dispatch_checked_device_tests.rs:285:    fn the_cuda_backend_does_not_override_dispatch_checked() {
b36097cf:crates/contract/src/cuda_dispatch_checked_device_tests.rs:376:    fn a_gemm_declared_with_a_zero_row_count_is_rejected_by_c8_without_calling_dispatch_ex() {
b36097cf:crates/contract/src/cuda_dispatch_checked_device_tests.rs:588:    fn c5_rejects_an_offset_that_is_not_a_multiple_of_the_declared_alignment() {
b36097cf:crates/contract/src/cuda_dispatch_checked_device_tests.rs:623:    fn c6_rejects_a_constant_whose_length_differs_from_the_declaration() {
b36097cf:crates/contract/src/cuda_dispatch_checked_device_tests.rs:666:    fn c7_rejects_undeclared_and_repeated_slots() {
b36097cf:crates/contract/src/cuda_dispatch_checked_device_tests.rs:738:    fn c8_rejects_a_required_size_that_overflows_u64() {
b36097cf:crates/contract/src/cuda_dispatch_checked_device_tests.rs:772:    fn operand_c4_rejects_a_binding_smaller_than_the_declared_bytes() {
b36097cf:crates/contract/src/cuda_dispatch_checked_device_tests.rs:804:    fn operand_c8_rejects_a_declaration_one_byte_over_max_buffer_bytes() {
b36097cf:crates/contract/src/cuda_dispatch_checked_device_tests.rs:845:    fn operand_c8_accepts_a_declaration_of_exactly_max_buffer_bytes_and_c4_stops_it() {
b36097cf:crates/contract/src/cuda_dispatch_checked_device_tests.rs:940:    fn operand_c8_rejects_a_zero_row_declaration_bound_to_a_missing_buffer_handle() {
b36097cf:crates/contract/src/cuda_dispatch_checked_device_tests.rs:971:    fn operand_c5_rejects_a_misaligned_offset_bound_to_a_missing_buffer_handle() {
b36097cf:crates/contract/src/cuda_dispatch_checked_device_tests.rs:1003:    fn operand_c6_rejects_a_constant_length_mismatch_with_a_missing_buffer_handle() {
b36097cf:crates/contract/src/cuda_dispatch_checked_device_tests.rs:1043:    fn operand_c7_rejects_undeclared_and_repeated_slots_with_a_missing_buffer_handle() {
b36097cf:crates/contract/src/cuda_dispatch_checked_device_tests.rs:1112:    fn operand_c8_rejects_an_overflowing_size_bound_to_a_missing_buffer_handle() {
b36097cf:crates/contract/src/cuda_dispatch_checked_device_tests.rs:1143:    fn operand_c4_counts_the_remaining_capacity_after_the_offset() {
```

(3) の出力（CI のログの時刻とジョブ名の前置きを省き、44 本の名前の行を名前の順に並べた）。

```text
test backend_cuda::checked_pipeline_device_tests::declared_count_mismatch_is_rejected_and_adds_no_pipeline ... ignored, requires a CUDA device
test backend_cuda::checked_pipeline_device_tests::dimension_mismatch_is_rejected_and_adds_no_pipeline ... ignored, requires a CUDA device
test backend_cuda::checked_pipeline_device_tests::matching_declaration_creates_a_pipeline_of_this_device ... ignored, requires a CUDA device
test backend_cuda::checked_pipeline_device_tests::matching_declaration_with_ptx_input_creates_a_pipeline_of_this_device ... ignored, requires a CUDA device
test backend_cuda::checked_pipeline_device_tests::rejection_comes_before_the_input_is_classified ... ignored, requires a CUDA device
test backend_cuda::checked_pipeline_device_tests::with_requirements_declared_count_mismatch_is_rejected_and_adds_no_pipeline ... ignored, requires a CUDA device
test backend_cuda::checked_pipeline_device_tests::with_requirements_dimension_mismatch_is_rejected_and_adds_no_pipeline ... ignored, requires a CUDA device
test backend_cuda::checked_pipeline_device_tests::with_requirements_matching_declaration_creates_a_pipeline_of_this_device ... ignored, requires a CUDA device
test backend_cuda::declared_param_device_tests::a_declaration_of_another_type_with_the_same_bytes_passes_the_checked_entry ... ignored, requires a CUDA device
test backend_cuda::declared_param_device_tests::a_declaration_shorter_than_the_kernel_is_rejected ... ignored, requires a CUDA device
test backend_cuda::declared_param_device_tests::a_ptx_input_with_a_count_mismatch_is_rejected_before_loading ... ignored, requires a CUDA device
test backend_cuda::declared_param_device_tests::a_ptx_input_with_a_dimension_mismatch_is_rejected_before_loading ... ignored, requires a CUDA device
test backend_cuda::declared_param_device_tests::an_eight_byte_m_is_rejected_and_adds_no_pipeline ... ignored, requires a CUDA device
test backend_cuda::declared_param_device_tests::an_old_driver_is_unsupported_before_compiling ... ignored, requires a CUDA device
test backend_cuda::declared_param_device_tests::the_entry_with_requirements_also_rejects_an_eight_byte_m ... ignored, requires a CUDA device
test backend_cuda::declared_param_device_tests::the_three_kernels_pass_the_checked_entry ... ignored, requires a CUDA device
test backend_cuda::declared_param_tests::a_buffer_param_is_eight_bytes ... ok
test backend_cuda::declared_param_tests::a_constant_matches_its_declared_bytes ... ok
test backend_cuda::declared_param_tests::a_count_mismatch_is_rejected ... ok
test backend_cuda::declared_param_tests::a_declared_type_is_not_compared_only_the_byte_size ... ok
test backend_cuda::declared_param_tests::an_eight_byte_m_is_rejected ... ok
test backend_cuda::declared_param_tests::an_overflowing_declaration_matches_only_a_buffer ... ok
test backend_cuda::declared_param_tests::declarations_are_ordered_by_slot ... ok
test backend_cuda::declared_param_tests::duplicate_slots_keep_the_given_order ... ok
test backend_cuda::declared_param_tests::param_offsets_are_not_compared ... ok
test backend_cuda::declared_param_tests::the_c2_gate_names_the_entry ... ok
test backend_cuda::declared_param_tests::the_entry_test_declarations_pass_c1_and_c3 ... ok
test backend_cuda::declared_param_tests::the_three_kernels_match_their_declarations ... ok
test cuda_dispatch_checked_device_tests::device::a_gemm_declared_with_a_zero_row_count_is_rejected_by_c8_without_calling_dispatch_ex ... ignored, requires a CUDA device
test cuda_dispatch_checked_device_tests::device::c5_rejects_an_offset_that_is_not_a_multiple_of_the_declared_alignment ... ignored, requires a CUDA device
test cuda_dispatch_checked_device_tests::device::c6_rejects_a_constant_whose_length_differs_from_the_declaration ... ignored, requires a CUDA device
test cuda_dispatch_checked_device_tests::device::c7_rejects_undeclared_and_repeated_slots ... ignored, requires a CUDA device
test cuda_dispatch_checked_device_tests::device::c8_rejects_a_required_size_that_overflows_u64 ... ignored, requires a CUDA device
test cuda_dispatch_checked_device_tests::device::operand_c4_counts_the_remaining_capacity_after_the_offset ... ignored, requires a CUDA device
test cuda_dispatch_checked_device_tests::device::operand_c4_rejects_a_binding_smaller_than_the_declared_bytes ... ignored, requires a CUDA device
test cuda_dispatch_checked_device_tests::device::operand_c5_rejects_a_misaligned_offset_bound_to_a_missing_buffer_handle ... ignored, requires a CUDA device
test cuda_dispatch_checked_device_tests::device::operand_c6_rejects_a_constant_length_mismatch_with_a_missing_buffer_handle ... ignored, requires a CUDA device
test cuda_dispatch_checked_device_tests::device::operand_c7_rejects_undeclared_and_repeated_slots_with_a_missing_buffer_handle ... ignored, requires a CUDA device
test cuda_dispatch_checked_device_tests::device::operand_c8_accepts_a_declaration_of_exactly_max_buffer_bytes_and_c4_stops_it ... ignored, requires a CUDA device
test cuda_dispatch_checked_device_tests::device::operand_c8_rejects_a_declaration_one_byte_over_max_buffer_bytes ... ignored, requires a CUDA device
test cuda_dispatch_checked_device_tests::device::operand_c8_rejects_a_zero_row_declaration_bound_to_a_missing_buffer_handle ... ignored, requires a CUDA device
test cuda_dispatch_checked_device_tests::device::operand_c8_rejects_an_overflowing_size_bound_to_a_missing_buffer_handle ... ignored, requires a CUDA device
test cuda_dispatch_checked_device_tests::pure_tests::counting_queue_counts_dispatch_ex_reached_through_the_default_body ... ok
test cuda_dispatch_checked_device_tests::pure_tests::the_cuda_backend_does_not_override_dispatch_checked ... ok
```

(4)・(5) の出力はどれも空。(6) の出力は上の表のファイルの行だけ。
