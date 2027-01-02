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

## 現状（3/6）

CUDA の同梱のカーネルと、記録先に積む口。この節の試験は、入口の表の「引数の境目の試験」の列（下の 5/6 の試験）を除いて、どれも device を使わない。カーネルの NVRTC でのコンパイルと CUDA の device での実行は、この段の確かめに含まない。

### 口と能力

| 項目 | 事実 | 試験（`backend_cuda::complex_ops::tests`） |
| ---- | ---- | ------------------------------------------ |
| 口 | `CudaDevice` の `Device::complex` は `Some`。`record_complex` は記録先に積むだけで、投入も待ちもしない | — |
| 照らす順 | ロスト、提供しない組（`Unsupported`）、引数（`validate_complex_operands`）、段階の不足（`CapabilityInsufficient`）、記録先。記録先の手前までは `admit_complex` が照らす | `admit_complex_refuses_in_order`（下の節） |
| 記録 | 全部の dispatch を内部の記録先に積めた後、`OpenEncoders::move_records` で利用者の記録先へまとめて移す。移せないときはどちらの列も変えない | `move_records_appends_in_order_and_changes_nothing_on_refusal` |
| 起動の分け方 | 1 block 256 thread。block 数が `max_dispatch_dims[0]` を超えれば分ける。定数は `n`・`base_group` の 16 バイト | `launch_plan_covers_the_blocks_without_gaps`・`params_bytes_follow_the_declared_layout` |
| パイプライン | （演算, 精度）ごとに `complex_pipelines` の表に 1 つ。`CudaCOptions::with_fmad(false)` で作り、出どころは `Bundled` | — |
| 能力の鍵 | 単体の試験のビルドでは、f32 の鍵は compute capability 7.5 以上で `S2`（未満は `Unsupported`）、f16 の鍵は `SHADER_F16` の値に従い、bf16・f64 の鍵は `S0`。ほかのビルドでは 12 件とも `S0` | `complex_query_answers_by_precision_and_build`・`the_device_capability_rules_answer_the_complex_keys` |

### 入口ごとに照らした結果

[bundled-kernel-review](bundled-kernel-review.md) の 4 点。ソースは `backend_cuda/complex_kernels.cu`。入口名は `fandhe_complex_<演算>_<f32|f16>`。

全部の入口に共通の事実は次のとおり。

- 添字 `i` は `fandhe_complex_index` が 64 ビットで計算し、読み書きは全部 `if (i < p.n)` の中にある。`p.n` は `validate_complex_operands` を通った要素数。
- 束縛は、入力を slot 0 から順、出力、`Params` の順。入力は `const` で宣言する。
- バリアと threadgroup のメモリは使わない。

| 入口（f32・f16） | 範囲（`i < p.n` の中） | 終わること | 束縛（入力の後に出力と定数） | 要る機能 | 引数の境目の試験（5/6。device が要る） |
| ---------------- | ---------------------- | ---------- | ---------------------------- | -------- | ---------------- |
| `real`・`imag` | `a[2i]` か `a[2i+1]` を読み、`out[i]` に書く | 繰り返しなし | 入力 1 | `COMPLEX_CORE_*`。`record_complex` が断る | `parts_and_sign_operations_match_the_reference_bits` |
| `from_parts` | `re[i]`・`im[i]` を読み、`out[2i+1]` まで書く | 繰り返しなし | 入力 2 | 同上 | `parts_and_sign_operations_match_the_reference_bits` |
| `eq`・`ne` | `a`・`b` の `[2i+1]` まで読み、`out[i]` に 1 バイト書く | f16 の変換の繰り返しは 10 回以下。f32 は無し | 入力 2 | `COMPLEX_COMPARE_*`。同上 | `comparisons_match_the_reference_truth_values` |
| `add`・`sub`・`mul`・`div` | `a`・`b`・`out` の `[2i+1]` まで | 同上 | 入力 2 | `COMPLEX_MATH_*`。同上 | `arithmetic_and_magnitude_stay_within_the_tolerance`・`arithmetic_on_special_values_follows_the_formula_or_the_class` |
| `neg`・`conj` | `a`・`out` の `[2i+1]` まで | 繰り返しなし | 入力 1 | 同上 | `parts_and_sign_operations_match_the_reference_bits` |
| `abs` | `a[2i+1]` まで読み、`out[i]` に書く | f16 の変換の繰り返しは 10 回以下。f32 は無し | 入力 1 | 同上 | `arithmetic_and_magnitude_stay_within_the_tolerance`・`arithmetic_on_special_values_follows_the_formula_or_the_class` |

f16 の 2 つの変換の関数は、接頭辞を除いて `native_kernels.cu` と同じ（`conversion_functions_match_the_native_kernels_except_the_prefix`）。

## 現状（4/6）

`backend_cuda::complex_ops::tests` の試験。どれも CUDA の device を使わない。カーネルはソースの文字列を照らすだけなので、NVRTC でのコンパイルと device での結果はこれらの試験では分からない。

| 項目 | 事実 | 試験 |
| ---- | ---- | ---- |
| 入口の表とソース | 12 演算 × f32・f16 の入口名は 24 個で互いに違い、ソースの入口の宣言と 1 対 1。`Read`・`Write` と bf16・f64 は入口が無い | `entry_table_and_source_are_one_to_one` |
| ソースの字句と範囲 | `#include`・`float2`・`cuComplex`・`fma` が無い。1 block の thread 数と添字の式が口の値と合う。どの入口も、ポインタの引数は名前の直後が `[` の形でだけ使い、`[` は 1 つだけの `if (i < p.n)` の中にあり、添字は要素ごとの成分が 1 つの配列が `i`、複素数の配列が `2 * i`・`2 * i + 1` | `kernel_source_keeps_every_access_inside_the_element_count` |
| 起動の分け方 | block の上限と要素数の境で、起動は 0 から隙間と重なりなく続き、block 数は 1 以上上限以下で、合計は要素数を 256 で割って切り上げた値 | `launch_plan_holds_at_the_boundary_sizes` |
| 断る順と鍵 | ロスト、`Unsupported`、引数、段階の不足の順。鍵は演算の区分と精度の組。引数を 1 か所変えると `InvalidArgument` | `admit_complex_refuses_in_order`・`admit_complex_asks_the_key_of_the_class_and_precision`・`admit_complex_checks_the_operands_it_is_given` |
| 能力の値 | 走らせられるビルドでは、f16 の鍵は `SHADER_F16` が `S2` 以上なら `S2`、ほかはその値のまま。ビルドの可否・f32 の値・f16 の値は、それぞれ対応する鍵の答えだけを変える | `complex_query_follows_every_shader_f16_level`・`each_complex_query_input_changes_only_its_own_keys` |

## 現状（5/6）

CUDA の device が要る試験。`backend_cuda::complex_ops_device_tests`（`crates/contract/src/backend_cuda/complex_ops_device_tests.rs`）にあり、feature `backend-cuda` と `test-support` で組み込む。下の表の 8 本は ignore 属性付きで、この段では流しておらず、結果は載せていない。

| 試験 | 確かめること |
| ---- | ------------ |
| `a_user_kernel_reads_and_writes_declared_complex_values` | `DType::ComplexF32`・`ComplexF16` で引数を宣言した利用者のカーネルが、複素数を逆順に書き写し、実部を別のバッファへ書いた値がビット列で一致 |
| `parts_and_sign_operations_match_the_reference_bits` | 取り出し・組み立て・符号反転・共役が、特別な値と生成した値で CPU 参照と成分のビット列で一致（NaN どうしは一致） |
| `comparisons_match_the_reference_truth_values` | `Eq`・`Ne` の出力のバイトが CPU 参照の真偽と一致 |
| `arithmetic_and_magnitude_stay_within_the_tolerance` | 生成した値の四則と絶対値が、下の式の範囲 |
| `arithmetic_on_special_values_follows_the_formula_or_the_class` | 特別な値の四則と絶対値が、下の式の対象の要素は式の範囲、対象外の要素は成分ごとの 0・+∞・−∞・NaN・ほかの有限の別で一致 |
| `the_bytes_around_an_offset_output_are_unchanged` | offset を付けた 1・2・4・8 バイトの要素の出力で、範囲の前後のバイトが変わらない |
| `split_launches_match_the_reference` | device の上限を下げて 2,049 要素の加算を 3 回の起動に分けた結果が、下の式の範囲 |
| `refused_calls_leave_the_encoder_and_output_unchanged` | 断られた呼び出しは `InvalidArgument` で、記録先に何も積まず、投入の後もバッファの全バイトが変わらない |

要素数は 1・255・256・257・65,537（分割は 2,049、拒みは 4）。特別な値は ±0・±∞・NaN・最小の非正規化数・最小の正規化数・最大の有限値・1。

四則と絶対値の式は、1 要素の差の大きさを `d`、参照の大きさを `r` として次のとおり。実部と虚部は別々に比べない。

- f32: `d <= 32 * 2^-24 * r`
- f16: `d <= (32 * 2^-24 + 2 * 2^-11) * r`
- どちらも、`d` がその型の最小の正規化数より小さければ通る。

式の対象外は、入力か CPU 参照の出力に無限大・NaN がある要素（あふれを含む）と、除算で除数が 0 か式の分母が f32 であふれる要素。取り出しと符号・比較・許容の範囲・特別な値の 4 本（上の表の 2〜5 行目）は、比べた要素・ビット列で違った要素・式の対象外の要素の数を印字する。

判定の関数と入力の生成は、device の要らない 5 本（`the_tolerance_accepts_the_boundary_and_rejects_beyond`・`the_judges_reject_one_changed_element`・`generated_inputs_stay_inside_the_formula`・`the_formula_excludes_non_finite_zero_divisor_and_overflow`・`differences_are_counted_in_elements`）が確かめる。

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
cargo test -p fandhe-silicon-contract --features backend-cuda --lib complex_ops
cargo test -p fandhe-silicon-contract --features backend-cuda --lib pipeline_origin_tests
cargo test -p fandhe-silicon-contract --features backend-cuda --lib gate_rejects_lists_with_a_dispatch_only_when_closed
cargo test -p fandhe-silicon-contract --features backend-cuda,test-support --lib complex_ops_device_tests
```

次のコマンドは CUDA の device が要る。

```bash
cargo test -p fandhe-silicon-contract --features backend-cuda,test-support --lib -- --ignored --test-threads=1 --nocapture complex_ops_device_tests
```
