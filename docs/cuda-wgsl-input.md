# CUDA の背後実装の WGSL の入力（TASK-537）の所在と本リポの現状

CUDA の背後実装が `PipelineInput::Wgsl` を受ける入口、カーネルへ渡す引数の絞り込み、診断の現状を置く。
spec の本文は転記しない（[spec-confidentiality](../.claude/rules/spec-confidentiality.md)）。

## 記録の所在

private spec 側の記録に従う（ポインタのみ）。

## 所在

実装は `crates/contract/src/backend_cuda.rs`。関数と module は `git grep -n '<名前>' -- crates` で引く。

| 項目 | 事実 | 確かめ方 |
| ---- | ---- | -------- |
| 入口 | `create_pipeline_requiring` が `Wgsl`・`WgslWithOptions`（`wgsl_request` が選ぶ）を `translate_wgsl` で CUDA C にしてから `build_pipeline` へ渡す。変換の口は `wgsl_translator`、拒否の理由の前置きは `mark_translated_rejection` | `git grep -n -e 'fn create_pipeline_requiring' -e 'fn build_pipeline' -e 'fn translate_wgsl' -e 'fn wgsl_translator' -e 'fn mark_translated_rejection' crates/contract/src/backend_cuda.rs` |
| 引数と記録 | `declared_in_slots`・`check_translated_params`・`check_dispatch_record`・`RecordedArg` の `BufferLength`・`DispatchRecord` の `unpassed`・`PipelineEntry` の `wgsl`（`WgslKernelFacts`）・`check_wgsl_dispatch`・`plan_transfers` | `git grep -n -e 'declared_in_slots' -e 'fn check_translated_params' -e 'BufferLength {' -e 'fn check_dispatch_record' -e 'unpassed:' -e 'struct WgslKernelFacts' -e 'fn check_wgsl_dispatch' -e 'fn plan_transfers' crates/contract/src/backend_cuda.rs` |
| 診断 | `wgsl_diagnostics`（`compile_diagnostics` の `Wgsl` の分岐が呼ぶ） | `git grep -n 'wgsl_diagnostics' crates/contract/src/backend_cuda.rs` |
| core の口 | `validate_compute_for_slots`・`compile_diagnostics_for_slots`・`check_entry_point_name` | `git grep -n -e 'fn validate_compute_for_slots' -e 'fn compile_diagnostics_for_slots' -e 'fn check_entry_point_name' crates/core/src/wgsl` |
| feature | 契約の crate の `backend-cuda` は `wgsl` を含む | `git grep -n '^backend-cuda' crates/contract/Cargo.toml` |

関連の頁は [cuda-create-pipeline](./cuda-create-pipeline.md)・[cuda-dispatch-record](./cuda-dispatch-record.md)・[compile-diagnostics](./compile-diagnostics.md)・[wgsl-syntax](./wgsl-syntax.md)・[cuda-capability-query](./cuda-capability-query.md)。

## 段の順

4 つの作る操作（`create_pipeline`・`create_pipeline_with_requirements`・`create_pipeline_checked`・`create_pipeline_checked_with_requirements`）は、`create_pipeline_requiring` の 1 つの本体を通る。
`checked` の 2 つは、その本体に入る前（ロストの照らしより前）に、`validate_declared_operands` で全部の宣言を配置に照らす。

`Wgsl`・`WgslWithOptions` の入力は、本体の中で次の順に進み、失敗した段で止まる。`Wgsl` の選択は既定（検査は 2 つともあり）。

| 順 | 段 | 所在 |
| -- | -- | ---- |
| 1 | ロストの照らし | `create_pipeline_requiring` の `check_not_lost` |
| 2 | 要求のまとめ | `translate_wgsl` の `merge_requirements` |
| 3 | 変換の口の有無。続けて選択 | `translate_wgsl` の `__backend_check_wgsl_options` |
| 4 | 配置の `slots` の重複。続けて、まとめた能力の要求（空なら問い合わせない） | `translate_wgsl` の `check_unique_slots`・`check_requirements` |
| 5 | 検証（定数は空の列。入口名の NUL はこの中で照らす） | `translate_wgsl` の `validate_compute_for_slots` |
| 6 | バッファの型の最小の大きさと整列（`WgslKernelFacts::new`）、変換の順 | `translate_wgsl` |
| 7 | `CudaC` の入力と同じ本体（C2 の版の下限、NVRTC、モジュールの読み込み、入口名の判定、関数の取り出し、C2、表への登録） | `build_pipeline` |

- 要求・`slots`・能力の照らしは 1 回だけで、7 では照らし直さない。ほかの入力は、7 の前に `accept_pipeline_request` で同じ順に照らす
- `c2_gate` は 7 で照らすので、変換より後になる
- 変換の口が受け取るのは、検証を通った型 `ValidatedCompute` だけで、ソースの文字列は受け取らない
- 変換の口（`wgsl_translator`）は、単体試験のビルドでは `CudaDevice` の欄、ほかのビルドでは `wgsl_translator_of`。後者は `Wgsl` だけに core の変換を返す
- 3〜6 で止まる呼び出しは、NVRTC と driver を呼ばず、パイプラインの表を変えない（device の要る試験 `inputs_that_stop_before_compilation_change_nothing` は、検証の拒否・受けない束縛・入口名の NUL・変換の失敗で、`a_shortage_comes_before_validation_on_both_paths` は、能力の不足と `slots` の重複で照らす）

## 失敗の値

| 段 | 条件 | 値 |
| -- | ---- | -- |
| 3 | 変換の口が無い。単体試験のほかのビルドでは `WgslWithOptions`（選択もソースも読まない） | `Unsupported { op: "create_pipeline", backend: Cuda }` |
| 3 | 選択がループの打ち切りなし（ソースは読まない） | `InvalidCombination` |
| 4 | `slots` の重複 | `InvalidArgument` |
| 4 | 能力の要求の不足（最初の 1 件） | `CapabilityInsufficient`。ソースは読まない |
| 5 | 入口名に NUL がある | `InvalidArgument` |
| 5 | 検証の拒否（構文・型・入口名・束縛の番号・上限など） | `ArtifactRejected { kind: "wgsl" }` |
| 5 | 受けない束縛（下の「受けない束縛」の `binding_array` の場合を除く） | `Unsupported { op: "create_pipeline", backend: Cuda }` |
| 6 | 最小の大きさと整列が求められない型のバッファがある（変換の口は呼ばない） | `ArtifactRejected { kind: "wgsl-translate" }`。`reason` は `the memory layout of a storage buffer type is not defined` |
| 6 | 変換の失敗 | `ArtifactRejected { kind: "wgsl-translate" }`。`reason` は変換が返した固定の英語の句だけ |
| 7 | 変換の後の `cuda-c`・`module`・`function` の拒否 | `kind` は変えず、`reason` の頭に `translated from WGSL: ` が付く |
| 7 | ほかの失敗 | `CudaC` の入力と同じ値（前置きは付かない） |

`CudaC`・`CudaCWithOptions`・`Ptx` の入力は、前置きの対象ではない。

## 受けない束縛

入口点から届く `var` のうち受けるのは、`var<private>`・`var<workgroup>` と、`@group(0)` の `var<storage>`（`binding_array` を除く）だけ（`validate_compute_for_slots`）。
ほかが 1 つでもあれば `Unsupported`（公開テストは `var<uniform>`・`@group(1)`・テクスチャ・サンプラー・`binding_array` などで照らす）。
受けない `var` のうち宣言の順で最初の 1 つが `binding_array` で、要素の種類が要る機能が足りなければ、`Unsupported` ではなく機能名が載る `ArtifactRejected { kind: "wgsl" }`（[wgsl-validation](wgsl-validation.md) の「束縛と上限」）。
受ける束縛だけのソースで、`@binding(n)` の `n` が `slots` に無ければ `ArtifactRejected { kind: "wgsl" }`。
`slots` だけにある番号は拒否しない。

## 仮引数の約束

変換の口が返す CUDA C の入口の仮引数は、次の 3 つの並びで、ほかは無い。

1. `WgslKernelFacts` の `buffers`（入口点から届くバッファの番号の昇順）の順の、バッファのポインタ
2. 同じ順・同じ数の `unsigned long long`。値は、そのポインタから確保の終わりまでのバイト数（確保の長さ − `offset`）
3. 走らせるスレッドの [総数](./launch-attributes.md) の `unsigned long long` 3 つ（x・y・z の順）

`Wgsl` から作るパイプラインは、表の `wgsl` に、この番号と、番号ごとの最小の大きさ・整列、`@workgroup_size` を持つ。
`create_pipeline_checked` の 2 つの C2（`check_translated_params`）は、仮引数の数がバッファの数の 2 倍 + 3 であること、ポインタが `declared_in_slots` で絞ったバッファの番号の宣言に合うこと（`check_declared_params`）、長さと総数がどれも 8 バイトであることを、この順に照らす。

| 食い違い | 値（`InvalidArgument`） |
| -------- | ----------------------- |
| 仮引数の数 | `C2: the kernel takes <n> parameters but <m> buffers of the WGSL source need a pointer and a length each, followed by 3 thread totals` |
| 長さの仮引数の大きさ | `C2: slot <slot>: kernel parameter <i> takes <size> bytes, which is not the 8 bytes of a buffer length` |
| 総数の仮引数の大きさ | `C2: kernel parameter <i> takes <size> bytes, which is not the 8 bytes of a thread total` |

長さと総数は基盤が計算し、`dispatch_ex` では渡せない。

## 投入の照らしと、渡さない束縛

`dispatch_ex`・`dispatch_with_attributes`・`dispatch_indirect_ex`・`dispatch_threads_ex` が通る `record_dispatch` は、パイプラインの `wgsl` を `check_dispatch_record` に渡す。
そこで、`wgsl` の番号（下の `wgsl_buffer_slots`）で記録を組み立て、最後に `check_wgsl_dispatch` で照らす（[大きさ・整列・スレッド数の照らし](./wgsl-cuda-c.md)）。

- 束縛と定数の slot の照らしは、配置の `slots` の全部に対して行う
- `wgsl_buffer_slots` の番号へ定数を渡すと `InvalidArgument`（`dispatch_ex: slot <n> is a buffer in the WGSL source`）。順は slot の照らしの後、空の定数の照らしの前
- 記録の `args` に入るのは、`wgsl_buffer_slots` の番号の束縛と、同じ順の長さ（`BufferLength`）と、総数 3 つ（`ThreadTotal`）だけ
- 長さは、表の長さ（一時資源では領域の中の場所の長さ）から `offset` を引いた値。渡さない束縛の長さは入らない。`offset` が長さを超える束縛は、`check_dispatch_extents` が先に断る
- ほかの束縛は `DispatchRecord` の `unpassed` に slot の昇順で入る。`TransferRecord::buffers`・`TransferJob::buffer_ids` に数え、`plan_transfers` の解放済みの照らしにも入る（`args` が先）
- ほかの定数は記録しない
- `Wgsl`・`WgslWithOptions` 以外から作ったパイプラインは `wgsl` が `None` で、全部の束縛と定数が `args` に入り、長さも総数も入らない。`check_wgsl_dispatch` も通らない
- 利用者のカーネルを走らせる門 `DISPATCH_EXECUTION_ENABLED` は `cfg!(test)`

## 診断

`compile_diagnostics` の `Wgsl` の入力は、ロスト、入口名の NUL、`slots` の重複、検証の順に照らす（`wgsl_diagnostics` は `check_entry_point_name`・`check_unique_slots`・`compile_diagnostics_for_slots`）。
変換の口・NVRTC・driver を呼ばず、パイプラインを作らない。

| 条件 | 値 |
| ---- | -- |
| ロスト | `DeviceLost` |
| 入口名の NUL・`slots` の重複 | `InvalidArgument` |
| 検証の拒否 | `Ok` の一覧（`Error` の診断） |
| 受けない束縛 | `Unsupported { op: "compile_diagnostics", backend: Cuda }`。機能の足りない `binding_array` は `Ok` の一覧（上の「受けない束縛」） |
| 検証を通る | `Ok` の空の一覧 |

## 試験の一覧と件数

件数は base `a0de330e` の行頭の `#[test]`・`#[ignore` の属性の行で数える。

| 場所 | 件数 | `cfg` / feature | device |
| ---- | ---- | --------------- | ------ |
| `wgsl_input_tests` | 8（`ignore` 0）。base の後に `a_declared_shortage_is_returned_before_the_source_is_read` を足した | `cfg(test)` | 触らない |
| `wgsl_input_device_tests` | 5（全部 `ignore`）。base の後に `a_shortage_comes_before_validation_on_both_paths` を足した | `cfg(test)` | 要る |
| `wgsl_dispatch_device_tests` | 3（全部 `ignore`） | `cfg(test)` と `native-blocking-wait` | 要る |
| `dispatch_record_tests` の `wgsl_record_drops_unused_constants`・`wgsl_record_keeps_unused_buffers_apart`・`unused_buffers_count_as_touched`・`plan_rejects_a_freed_unused_buffer_with_its_slot`・`wgsl_record_rejects_a_constant_for_a_buffer_slot`・`wgsl_record_without_buffer_slots_passes_nothing` | 6 | `cfg(test)` | 触らない |
| `declared_param_tests::declarations_are_narrowed_to_the_buffer_slots` | 1 | `cfg(test)` | 触らない |
| `compile_diagnostics_tests::wgsl_is_validated_in_order` | 1 | `cfg(test)` | 触らない |
| `crates/contract/tests/backend_cuda_compile_diagnostics.rs` の `empty_wgsl_returns_one_error` と `lost_device_returns_device_lost` の `Wgsl` のケース | 2 | `backend-cuda,fault-injection` | 要る |
| `crates/contract/tests/backend_cuda_dispatch_gate.rs` の `backend_cuda_wgsl_requirements_are_passed_to_the_translation`（base の後に足した） | 1 | 無し | 触らない |

device の要る試験が照らすこと。

| 試験 | 照らすこと |
| ---- | ---------- |
| `inputs_that_stop_before_compilation_change_nothing` | 検証の拒否・`var<uniform>`・入口名の NUL・変換の失敗が 4 つの作る操作で同じ値になり、NVRTC と driver の呼び出しの回数と表が変わらない |
| `a_rejection_of_the_translated_source_is_prefixed` | 変換の後の CUDA C の拒否の理由に前置きが付く |
| `the_translated_source_is_compiled_once` | NVRTC の呼び出しは 1 回で、渡すソースは変換の返した文字列 |
| `wgsl_diagnostics_compile_nothing` | 変換の口が無くても診断が返り、NVRTC と driver を呼ばず、表を変えない |
| `requirement_errors_come_before_validation` | 要求の誤りが `Wgsl` の検証より先に返る |
| `a_shortage_comes_before_validation_on_both_paths` | `create_pipeline_with_requirements` と `create_pipeline_checked_with_requirements` で、能力の不足が検証より先に返る。`slots` の重複が能力より先に返ることは `create_pipeline_with_requirements` だけで照らす。どちらでも NVRTC と driver の呼び出しの回数と表が変わらない |
| `every_creation_path_dispatches_the_translated_kernel` | 4 つの作る操作のパイプラインの投入が期待の値を書く |
| `a_slot_missing_from_the_source_is_not_passed_to_the_kernel` | ソースに無い番号への定数と別のバッファを渡しても出力が正しく、そのバッファは変わらない |
| `a_constant_for_a_buffer_of_the_source_is_rejected` | バッファの番号への定数を断り、同じ記録先への正しい投入は通る |

## 確かめ方

CUDA の device に触らない。

```bash
cargo test -p fandhe-silicon-contract --features backend-cuda,native-blocking-wait --lib backend_cuda::wgsl_
cargo test -p fandhe-silicon-contract --features backend-cuda --lib backend_cuda::dispatch_record_tests
cargo test -p fandhe-silicon-contract --features backend-cuda --lib backend_cuda::declared_param_tests
cargo test -p fandhe-silicon-contract --features backend-cuda --lib backend_cuda::compile_diagnostics_tests
cargo test -p fandhe-silicon-contract --features backend-cuda,fault-injection --test backend_cuda_compile_diagnostics
cargo test -p fandhe-silicon-contract --features backend-cuda --test backend_cuda_unsafe_count
cargo test -p fandhe-silicon-contract --test backend_cuda_dispatch_gate
```

CUDA の device のある環境では、device の要る試験を次で流す。

```bash
cargo test -p fandhe-silicon-contract --features backend-cuda,native-blocking-wait --lib backend_cuda::wgsl_ -- --ignored --nocapture
cargo test -p fandhe-silicon-contract --features backend-cuda,fault-injection --test backend_cuda_compile_diagnostics -- --ignored --nocapture empty_wgsl_returns_one_error lost_device_returns_device_lost
```

## 確かめ（4/4）

対象は 1/4（PR #22923、squash `ac625447`）・2/4（PR #22941、squash `7c9aca1f`）・3/4（PR #22952、squash `a0de330e`）。CUDA の device の要る試験は流していない。

| # | 確かめる項目 | 方法 | 結果 |
| - | ------------ | ---- | ---- |
| (1) | 試験の宣言 | `a0de330e` の `backend_cuda.rs` の 3 つの module の `#[test]`・`#[ignore` の属性の行を数える | 出力 (1) |
| (2) | device に触らない試験 | 「確かめ方」の device に触らないコマンド | 出力 (2) |
| (3) | 依存 | 3 つの squash の親との差と `make deps-check` の終了コード | 出力 (3)。`Cargo.lock`・`deps-approved.toml` の差は無く、1/4 は `backend-cuda` の feature の列に `wgsl` を足す |
| (4) | unsafe | 3 つの squash の親との差の `unsafe` を含む行を数える | 出力 (4)。どれも 0 行 |
| (5) | CI | `a0de330e` の main の push の run | 出力 (5)。success |

出力 (1):

```text
$ for m in wgsl_input_tests wgsl_input_device_tests wgsl_dispatch_device_tests; do for p in '#\[test\]' '#\[ignore'; do echo "$m $p $(git show a0de330e:crates/contract/src/backend_cuda.rs | awk "/^mod $m \\{\$/{f=1} f{print} f&&/^}\$/{exit}" | grep -c "^[[:space:]]*$p")"; done; done
wgsl_input_tests #\[test\] 8
wgsl_input_tests #\[ignore 0
wgsl_input_device_tests #\[test\] 5
wgsl_input_device_tests #\[ignore 5
wgsl_dispatch_device_tests #\[test\] 3
wgsl_dispatch_device_tests #\[ignore 3
```

出力 (2)（`running`・`test result:`・試験ごとの行を抜き、各実行の中を `sort` で並べる。実行の順は「確かめ方」の順）:

```text
running 16 tests
test backend_cuda::wgsl_dispatch_device_tests::a_constant_for_a_buffer_of_the_source_is_rejected ... ignored, requires a CUDA device
test backend_cuda::wgsl_dispatch_device_tests::a_slot_missing_from_the_source_is_not_passed_to_the_kernel ... ignored, requires a CUDA device
test backend_cuda::wgsl_dispatch_device_tests::every_creation_path_dispatches_the_translated_kernel ... ignored, requires a CUDA device
test backend_cuda::wgsl_input_device_tests::a_rejection_of_the_translated_source_is_prefixed ... ignored, requires a CUDA device
test backend_cuda::wgsl_input_device_tests::inputs_that_stop_before_compilation_change_nothing ... ignored, requires a CUDA device
test backend_cuda::wgsl_input_device_tests::requirement_errors_come_before_validation ... ignored, requires a CUDA device
test backend_cuda::wgsl_input_device_tests::the_translated_source_is_compiled_once ... ignored, requires a CUDA device
test backend_cuda::wgsl_input_device_tests::wgsl_diagnostics_compile_nothing ... ignored, requires a CUDA device
test backend_cuda::wgsl_input_tests::accepted_input_goes_to_the_cuda_c_path ... ok
test backend_cuda::wgsl_input_tests::inputs_that_fail_validation_are_not_translated ... ok
test backend_cuda::wgsl_input_tests::only_rejections_of_the_translated_source_are_prefixed ... ok
test backend_cuda::wgsl_input_tests::the_dispatch_input_passes_only_its_two_buffers ... ok
test backend_cuda::wgsl_input_tests::the_earlier_stage_wins ... ok
test backend_cuda::wgsl_input_tests::the_translated_buffer_slots_select_the_kernel_arguments ... ok
test backend_cuda::wgsl_input_tests::translation_failure_carries_only_the_returned_phrase ... ok
test backend_cuda::wgsl_input_tests::without_a_translator_the_input_is_not_read ... ok
test result: ok. 8 passed; 0 failed; 8 ignored; 0 measured; 607 filtered out; finished in 0.00s
running 16 tests
test backend_cuda::dispatch_record_tests::gate_rejects_lists_with_a_dispatch_only_when_closed ... ok
test backend_cuda::dispatch_record_tests::kernel_params_pass_when_count_and_sizes_match ... ok
test backend_cuda::dispatch_record_tests::kernel_params_reject_size_and_count_mismatches ... ok
test backend_cuda::dispatch_record_tests::plan_rejects_a_freed_bound_buffer_with_its_slot ... ok
test backend_cuda::dispatch_record_tests::plan_rejects_a_freed_unused_buffer_with_its_slot ... ok
test backend_cuda::dispatch_record_tests::record_keeps_the_offset_without_an_upper_check ... ok
test backend_cuda::dispatch_record_tests::record_names_the_first_empty_constant_when_several_are_empty ... ok
test backend_cuda::dispatch_record_tests::record_orders_buffers_and_constants_by_slot_and_sums_shared_memory ... ok
test backend_cuda::dispatch_record_tests::record_rejects_a_shared_memory_total_that_overflows ... ok
test backend_cuda::dispatch_record_tests::record_rejects_an_empty_constant_with_its_slot ... ok
test backend_cuda::dispatch_record_tests::record_rejects_duplicate_unknown_and_missing_slots_in_this_order ... ok
test backend_cuda::dispatch_record_tests::unused_buffers_count_as_touched ... ok
test backend_cuda::dispatch_record_tests::wgsl_record_drops_unused_constants ... ok
test backend_cuda::dispatch_record_tests::wgsl_record_keeps_unused_buffers_apart ... ok
test backend_cuda::dispatch_record_tests::wgsl_record_rejects_a_constant_for_a_buffer_slot ... ok
test backend_cuda::dispatch_record_tests::wgsl_record_without_buffer_slots_passes_nothing ... ok
test result: ok. 16 passed; 0 failed; 0 ignored; 0 measured; 530 filtered out; finished in 0.00s
running 13 tests
test backend_cuda::declared_param_tests::a_buffer_param_is_eight_bytes ... ok
test backend_cuda::declared_param_tests::a_constant_matches_its_declared_bytes ... ok
test backend_cuda::declared_param_tests::a_count_mismatch_is_rejected ... ok
test backend_cuda::declared_param_tests::a_declared_type_is_not_compared_only_the_byte_size ... ok
test backend_cuda::declared_param_tests::an_eight_byte_m_is_rejected ... ok
test backend_cuda::declared_param_tests::an_overflowing_declaration_matches_only_a_buffer ... ok
test backend_cuda::declared_param_tests::declarations_are_narrowed_to_the_buffer_slots ... ok
test backend_cuda::declared_param_tests::declarations_are_ordered_by_slot ... ok
test backend_cuda::declared_param_tests::duplicate_slots_keep_the_given_order ... ok
test backend_cuda::declared_param_tests::param_offsets_are_not_compared ... ok
test backend_cuda::declared_param_tests::the_c2_gate_names_the_entry ... ok
test backend_cuda::declared_param_tests::the_entry_test_declarations_pass_c1_and_c3 ... ok
test backend_cuda::declared_param_tests::the_three_kernels_match_their_declarations ... ok
test result: ok. 13 passed; 0 failed; 0 ignored; 0 measured; 533 filtered out; finished in 0.00s
running 12 tests
test backend_cuda::compile_diagnostics_tests::a_compiler_failure_is_returned_after_one_call ... ok
test backend_cuda::compile_diagnostics_tests::a_log_becomes_the_parsed_diagnostics ... ok
test backend_cuda::compile_diagnostics_tests::bad_include_paths_are_rejected_without_a_call ... ok
test backend_cuda::compile_diagnostics_tests::cuda_c_calls_the_compiler_once_without_a_list ... ok
test backend_cuda::compile_diagnostics_tests::duplicate_slots_are_rejected_after_nul_without_a_call ... ok
test backend_cuda::compile_diagnostics_tests::log_outcome_maps_each_nvrtc_result ... ok
test backend_cuda::compile_diagnostics_tests::nul_bytes_are_rejected_source_first_without_a_call ... ok
test backend_cuda::compile_diagnostics_tests::only_the_create_pipeline_unsupported_is_renamed ... ok
test backend_cuda::compile_diagnostics_tests::options_input_calls_the_compiler_once_with_the_assembled_list ... ok
test backend_cuda::compile_diagnostics_tests::other_languages_are_rejected_without_a_call ... ok
test backend_cuda::compile_diagnostics_tests::ptx_is_unsupported_without_a_call ... ok
test backend_cuda::compile_diagnostics_tests::wgsl_is_validated_in_order ... ok
test result: ok. 12 passed; 0 failed; 0 ignored; 0 measured; 534 filtered out; finished in 0.00s
running 12 tests
test diagnostic_line_handles_location_and_multibyte_messages ... ok
test diagnostics_leave_no_handle_behind ... ignored, requires a CUDA device
test duplicate_slots_are_invalid_argument ... ignored, requires a CUDA device
test empty_wgsl_returns_one_error ... ignored, requires a CUDA device
test header_with_include_path_returns_an_empty_list ... ignored, requires a CUDA device
test lost_device_returns_device_lost ... ignored, requires a CUDA device
test missing_header_returns_error_diagnostics ... ignored, requires a CUDA device
test nul_bytes_are_invalid_argument ... ignored, requires a CUDA device
test outcome_name_maps_each_result_shape ... ok
test uncompilable_cuda_c_returns_error_diagnostics ... ignored, requires a CUDA device
test unsupported_inputs_are_rejected_without_a_list ... ignored, requires a CUDA device
test valid_cuda_c_returns_an_empty_list ... ignored, requires a CUDA device
test result: ok. 2 passed; 0 failed; 10 ignored; 0 measured; 0 filtered out; finished in 0.00s
running 1 test
test backend_cuda_unsafe_count_matches_expected ... ok
test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.14s
```

出力 (3):

```text
$ for c in ac625447 7c9aca1f a0de330e; do echo "== $c"; git diff --stat $c^ $c -- Cargo.lock deps-approved.toml; git diff -U0 $c^ $c -- Cargo.toml crates/contract/Cargo.toml crates/core/Cargo.toml | grep '^[-+]backend-cuda'; done
== ac625447
-backend-cuda = ["contract-core", "dep:cudarc"]
+backend-cuda = ["contract-core", "dep:cudarc", "wgsl"]
== 7c9aca1f
== a0de330e
$ make deps-check > /dev/null 2>&1; echo "exit=$?"
exit=0
```

出力 (4):

```text
$ for c in ac625447 7c9aca1f a0de330e; do echo "$c $(git diff -U0 $c^ $c -- crates | grep '^[-+]' | grep -v -e '^--- ' -e '^+++ ' | grep -c unsafe)"; done
ac625447 0
7c9aca1f 0
a0de330e 0
```

出力 (5)（各試験の行はジョブのログに複数回出る。先頭の数は回数）:

```text
$ gh run view 51395477406 --json conclusion,headSha,jobs --jq '.conclusion, .headSha, (.jobs[]|select(.name|test("^make (verify|deny)"))|"\(.name): \(.conclusion)")'
success
a0de330e445b172c384639049063340fe01f7be9
make verify (fmt + clippy + test): success
make deny (cargo-deny): success
make verify + build-profiles (macos-latest): success
$ gh run view --job 158819675513 --log | grep -oE 'backend_cuda::wgsl_(input_tests|input_device_tests|dispatch_device_tests)::[a-z_0-9]+ \.\.\. (ok|ignored, requires a CUDA device)' | sort | uniq -c
      2 backend_cuda::wgsl_dispatch_device_tests::a_constant_for_a_buffer_of_the_source_is_rejected ... ignored, requires a CUDA device
      2 backend_cuda::wgsl_dispatch_device_tests::a_slot_missing_from_the_source_is_not_passed_to_the_kernel ... ignored, requires a CUDA device
      2 backend_cuda::wgsl_dispatch_device_tests::every_creation_path_dispatches_the_translated_kernel ... ignored, requires a CUDA device
      6 backend_cuda::wgsl_input_device_tests::a_rejection_of_the_translated_source_is_prefixed ... ignored, requires a CUDA device
      6 backend_cuda::wgsl_input_device_tests::inputs_that_stop_before_compilation_change_nothing ... ignored, requires a CUDA device
      6 backend_cuda::wgsl_input_device_tests::requirement_errors_come_before_validation ... ignored, requires a CUDA device
      6 backend_cuda::wgsl_input_device_tests::the_translated_source_is_compiled_once ... ignored, requires a CUDA device
      6 backend_cuda::wgsl_input_device_tests::wgsl_diagnostics_compile_nothing ... ignored, requires a CUDA device
      6 backend_cuda::wgsl_input_tests::accepted_input_goes_to_the_cuda_c_path ... ok
      6 backend_cuda::wgsl_input_tests::inputs_that_fail_validation_are_not_translated ... ok
      6 backend_cuda::wgsl_input_tests::only_rejections_of_the_translated_source_are_prefixed ... ok
      6 backend_cuda::wgsl_input_tests::the_dispatch_input_passes_only_its_two_buffers ... ok
      6 backend_cuda::wgsl_input_tests::the_earlier_stage_wins ... ok
      6 backend_cuda::wgsl_input_tests::the_translated_buffer_slots_select_the_kernel_arguments ... ok
      6 backend_cuda::wgsl_input_tests::translation_failure_carries_only_the_returned_phrase ... ok
      6 backend_cuda::wgsl_input_tests::without_a_translator_the_input_is_not_read ... ok
```

## 段

| 段 | 題 | Issue |
| -- | -- | ----- |
| 1/4 | WGSL の入力の入口を配線する | #14114 |
| 2/4 | WGSL のパイプラインに渡す引数をバッファの番号に絞る | #14115 |
| 3/4 | WGSL の診断と device の要る試験を足す | #14116 |
| 4/4 | 頁と完了の条件の確かめ | #14118 |

## 今の値の補い（TASK-1629。base 5bb65330）

「試験の一覧と件数」の表と「確かめ（4/4）」は書き換えない。以下はこの変更の後の値。

| 表の行 | 前の値 → 今の値 |
| ------ | --------------- |
| `wgsl_dispatch_device_tests` | 3 → 7（全部 `ignore`） |
| `wgsl_input_device_tests` | 5 → 7（全部 `ignore`） |
| `wgsl_input_tests` | 8 → 24 |
| `wgsl_compute_device_tests`（feature `test-support` も要る。[wgsl-cuda-c](./wgsl-cuda-c.md)） | 0 → 9（全部 `ignore`） |
| `dispatch_record_tests` の行 | 6 本の並び → `wgsl_record_appends_the_lengths_in_the_order_of_the_pointers`・`a_record_of_another_input_has_no_lengths`・`wgsl_record_rejects_an_offset_beyond_the_buffer` を足した 9 本 |
| `declared_param_tests` の行 | 1 本 → `translated_params_are_pointers_followed_by_lengths` を足した 2 本 |

足した device の要る試験。

| 試験 | 照らすこと |
| ---- | ---------- |
| `the_kernel_receives_the_lengths_after_the_pointers` | カーネルが受け取った 2 つの長さをバッファに書き、`offset` が 0 のときと 0 でないときで「確保の長さ − `offset`」と一致する |
| `a_kernel_without_the_lengths_or_the_totals_is_not_launched` | 長さか総数の仮引数を持たないカーネルを、宣言つきの作成は C2 で、宣言の無い作成の後は `submit` で断り、バッファは変わらない |
| `a_dispatch_that_does_not_fit_the_source_is_rejected` | 大きさ・整列・スレッド数・共有メモリの合わない投入と、`@workgroup_size(4)` への簡易版の `dispatch` を記録の時点で断り、記録先を変えず、続く正しい投入は通る |
| `the_simple_dispatch_runs_a_workgroup_size_of_one` | `@workgroup_size(1)` の WGSL から作ったパイプラインが、簡易版の `dispatch` で期待の値を書く |
