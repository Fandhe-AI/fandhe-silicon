# CUDA の背後実装の WGSL の入力（TASK-537）の確かめの記録

[CUDA の背後実装の WGSL の入力](./cuda-wgsl-input.md) の 4/4 の確かめの記録。記録した時点の値で、後の変更に合わせて書き換えない。
「確かめ方」と「試験の一覧と件数」は、その頁の節を指す。
spec の本文は転記しない（[spec-confidentiality](../.claude/rules/spec-confidentiality.md)）。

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
