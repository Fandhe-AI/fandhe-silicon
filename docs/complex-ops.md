# 複素数の演算で使う型・参照・検査と、CUDA の同梱のカーネルの作り方（TASK-2803）

## 記録の所在

private spec 側の記録に従う（ポインタのみ）。`docs/spec/05-tasks.md` の TASK-2803。

## 現状（1/6）

base は `e7abb1f7`。コードと公開テストが示す事実だけを置く。

### 値の型と演算の種類

型は `crates/core/src/complex.rs` にある。並びと変換の細目は [complex-types](complex-types.md)。

| 項目 | 事実 |
| ---- | ---- |
| 値の型と `BYTE_SIZE` | `Complex32`（8）・`Complex64`（16）・`ComplexBinary16`（4）・`ComplexBfloat16`（4）。直列化の並びは実部、虚部の順 |
| 区分と演算の種類 | `ComplexClass`（3 値）と `ComplexOp`（14 値）。対応は `ComplexOp::class` |
| 試験 | `byte_size_and_layout`・`op_classes_cover_all_values`。`crates/core/tests/complex_bytes.rs` の `complex_bytes_round_trip`・`complex_slice_bytes_length_cases`・`complex_parts_extract_exactly` |
| `DType` | `crates/core/src/execution.rs`。値は `F32`・`F16`・`U32`・`I32`・`Bool` の 5 つ（この base の時点。2/6 で足した値は下の節）で、大きさは `DType::byte_size` |

### CPU 参照

`crates/core/src/parity/complex_reference.rs`（feature `test-support`）。

| 項目 | 事実 |
| ---- | ---- |
| 演算の関数 | `real_parts`・`imag_parts`・`from_parts`・`equal`・`not_equal`・`add`・`subtract`・`multiply`・`divide`・`negate`・`conjugate`・`abs` |
| 16 bit の変換 | `f32_to_bfloat16_bits`・`bfloat16_bits_to_f32`。`parity/binary16.rs` の `binary16_bits_to_f32`・`f32_to_binary16_bits` |
| 計算 | 16 bit の 2 型は f32 で計算して 1 回丸める。積と和はまとめない。`divide` は `\|c\| >= \|d\|` かどうかで分ける。二項の関数と `from_parts` は、長さが違うと `ReferenceError::LengthMismatch` |
| 試験 | `crates/core/tests/complex_reference.rs` の `complex_equality_cases`・`complex_math_cases`・`complex_narrow_types_round_once`・`complex_negate_conjugate_bits`・`complex_divide_by_zero_does_not_panic`・`complex_abs_special_cases` |

### 入口と引数の検査（core）

| 関数と場所（`crates/core/src/`） | 動き | 試験 |
| -------------------------------- | ---- | ---- |
| `entry_gate.rs` の `admit_entry` | ロスト、入口の鍵が `Unsupported`、引数の検査、段階の不足、要求の順に照らす（[entry-gate](entry-gate.md)） | `admit_lost_comes_first`・`admit_unsupported_skips_arguments`・`admit_argument_error_precedes_level`・`admit_s0_is_insufficient`・`admit_order_by_removing_one_cause_at_a_time` |
| `memory/buffer_check.rs` の `validate_buffer_range` | 終端の `u64` のあふれ、確保長の超過の順に拒む | `buffer_check_range_within_allocation_passes`・`buffer_check_range_one_byte_over_is_rejected`・`buffer_check_range_end_overflow_is_rejected` |
| `shape_check.rs` の `StridedRegion::end_bytes`・`validate_strided_region` | 終端を `checked_*` で求め、確保長に照らす | `complex_element_size`・`buffer_boundary`・`product_overflow`・`sum_overflow` |

### CUDA の同梱のカーネルの作り方

`crates/contract/src/backend_cuda.rs`。前例は N・G のカーネル（[cuda-native-kernels](cuda-native-kernels.md)・[bundled-kernel-review](bundled-kernel-review.md)）。

| 項目 | 事実 | 試験 |
| ---- | ---- | ---- |
| ソース | `backend_cuda/native_kernels.cu` を `include_str!` で `NATIVE_KERNELS_CU` に持つ。入口名は `kernel_entry` が返す | `entry_names_cover_both_routes`・`cuda_source_declares_the_native_entries_without_headers` |
| feature | `native_run`・`native_pipeline`・`NativeKernelOps::run` は `native-blocking-wait` のビルドにある | — |
| 作成 | `native_pipeline` が `PipelineInput::CudaC` と `PipelineOrigin::Bundled` を `create_pipeline_requiring` に渡し、（操作, 経路）ごとに `native_pipelines` の表に 1 つ持つ | `native_kernel_device_tests::pipelines_record_where_they_came_from`（`#[ignore]`、CUDA の device が要る） |
| 起動の分け方 | `native_launch_plan` は 1 block 256 thread で、block 数が `max_dispatch_dims[0]` を超えれば分ける。定数は `native_params_bytes` の 32 バイト | `launch_plans_cover_each_stage_without_gaps`・`launch_plans_split_by_the_block_limit_without_gaps`・`params_bytes_follow_the_declared_layout` |
| 照らす順 | `precheck_native_run` は、ロスト、要求の値、別の device のバッファ、走らせられない経路の順 | `precheck_orders_lost_values_foreign_buffers_then_capability` |
| 記録と投入 | `NativeKernelOps::run` は、照らしとパイプラインの用意の後に `CommandQueue::dispatch_ex` で積み、`submit` を 1 回呼んで `wait_blocking` で待つ（[cuda-dispatch-record](cuda-dispatch-record.md)） | `both_routes_match_the_cpu_reference_values`・`native_route_changes_the_output_range_and_writes_the_marker`（どちらも `#[ignore]`、CUDA の device が要る） |
| 添字 | 要素ごとのアクセスは `i < p.n`（atomic の加算の 0 化は `i < p.m`）の条件の中にある。総和は `n` 以上の添字の値を 0 とし、block ごとに `out[g]` を書く | — |
| 16 bit の変換 | CUDA C の `fandhe_native_bits16_to_f32`・`fandhe_native_f32_to_bits16`（整数の演算）。試験が照らすのは同じ手順の Rust の写し | `emulated_f16_to_f32_matches_the_exact_value_for_every_bit_pattern`・`emulated_f32_to_f16_matches_the_exact_rounding_on_boundaries_and_samples` |
| 積和をまとめない指定 | `CudaCOptions::with_fmad(false)` を `PipelineInput::CudaCWithOptions` で渡すと、`backend_cuda/nvrtc_options.rs` の `nvrtc_options` が `--fmad=false` を足す（[cuda-cudac-options](cuda-cudac-options.md)）。`native_pipeline` は `CudaC` を渡すので、この指定を使わない | `fmad_true_adds_nothing_and_false_adds_one` |
| 投入の門 | `DISPATCH_EXECUTION_ENABLED` は `cfg!(test)`、`PRODUCT_RUNNABLE_ORIGINS` は空。製品のビルドでは dispatch の記録を含む `submit` が `Unsupported` | `the_product_list_is_empty_and_refuses_every_origin`・`only_listed_origins_pass_and_one_refused_pipeline_refuses_all`・`gate_rejects_lists_with_a_dispatch_only_when_closed` |

## 現状（2/6）

共通の crate（`crates/core`）の、複素数の演算を記録先に積む口と、その周り。

| 項目 | 事実 | 試験 |
| ---- | ---- | ---- |
| 口 | `complex::ComplexOps::record_complex` が、記録先・`ComplexOp`・`ComplexPrecision`・要素数・入力の列・出力を受ける。`Device::complex` の既定は `None` | `complex_defaults_to_none` |
| 精度 | `ComplexPrecision` は `F16`・`Bf16`・`F32`・`F64`。1 要素は成分の 2 倍 | `exact_sizes_pass_and_one_byte_short_is_rejected` |
| 能力の鍵 | `cap:COMPLEX_<区分>_<精度>` の 12 件（`COMPLEX_CAPABILITY_KEYS`・`complex_feature`） | `crates/core/tests/complex_capability_keys.rs` |
| 引数の形 | 入力は、`Real`・`Imag`・`Abs`・`Neg`・`Conj` が 1 本、`FromParts`・`Eq`・`Ne`・`Add`・`Sub`・`Mul`・`Div` が 2 本。`Real`・`Imag`・`Abs` の出力と `FromParts` の入力は成分 1 つ、`Eq`・`Ne` の出力は 1 バイト | `exact_sizes_pass_and_one_byte_short_is_rejected` |
| 引数の検査 | `validate_complex_operands`。受けない演算（`Read`・`Write`）、要素数 0、引数ごと（入力、出力の順）の offset の倍数・あふれ・範囲の超過、出力と入力の重なり、入力の本数の順に `InvalidArgument` | `checks_are_applied_in_a_fixed_order`・`zero_count_misalignment_and_overflow_are_rejected`・`output_must_not_overlap_an_input_of_the_same_buffer`・`input_count_and_unrecorded_operations_are_rejected` |
| 包み | `ScopedDevice` は `complex.record_complex` の 1 行を記録し、失敗を範囲へ写す。`STRICT_WEBGPU_COMPLIANCE` の下では中を呼ばず `Unsupported` | `a_complex_operation_is_written_with_its_numbers`・`every_operation_copies_one_failure_once`・`strict_rejects_only_the_listed_operations_before_the_inner_device` |
| 試験用の device | `CpuOnly` は `None`。ほかは引数を照らし、通れば `Unsupported` | `crates/core/tests/complex_ops_stub.rs` |
| `DType` | `ComplexF32`（8 バイト）と `ComplexF16`（4 バイト）を足して 7 値。集約の演算は複素数を受けない | `execution_dtype_has_seven_variants`・`execution_dtype_byte_sizes`。集約は `crates/core/tests/collective_match.rs` の `malformed_ranges_and_types_are_rejected` と `crates/core/tests/collective_ops.rs` の `references_reject_unusable_inputs` |

## 確かめ方

名前の所在は `grep -rn <名前> crates/core crates/contract` で引ける。次の試験は device なしで流れる。

```bash
cargo test -p fandhe-silicon-core --lib complex
cargo test -p fandhe-silicon-core --test complex_capability_keys
cargo test -p fandhe-silicon-core --features test-support --test complex_ops_stub
cargo test -p fandhe-silicon-core --test device_trace_ops --test scoped_device_scopes --test scoped_device_strict
cargo test -p fandhe-silicon-core --test query_set_device_default complex_defaults_to_none
cargo test -p fandhe-silicon-core --lib execution_dtype_has_seven_variants
cargo test -p fandhe-silicon-core --test execution_operand_spec execution_dtype_byte_sizes
cargo test -p fandhe-silicon-core --features test-support --test collective_match malformed_ranges_and_types_are_rejected
cargo test -p fandhe-silicon-core --features test-support --test collective_ops references_reject_unusable_inputs
cargo test -p fandhe-silicon-core --features test-support --test complex_bytes --test complex_reference
cargo test -p fandhe-silicon-core --lib entry_gate
cargo test -p fandhe-silicon-core --lib buffer_check
cargo test -p fandhe-silicon-core --lib shape_check
cargo test -p fandhe-silicon-contract --features backend-cuda,native-blocking-wait --lib native_kernel_tests
cargo test -p fandhe-silicon-contract --features backend-cuda --lib nvrtc_options
cargo test -p fandhe-silicon-contract --features backend-cuda --lib pipeline_origin_tests
cargo test -p fandhe-silicon-contract --features backend-cuda --lib gate_rejects_lists_with_a_dispatch_only_when_closed
```
