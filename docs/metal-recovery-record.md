# Metal の回復の可否の試験と試験の対応（TASK-282）

Metal の背後実装で、呼び出しの誤り・失敗・ロストの後に device がどう続くかを確かめる試験の名前と、それぞれが照らす値を引く。
spec の本文は転記しない（[spec-confidentiality](../.claude/rules/spec-confidentiality.md)）。

## 記録の所在

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-282。ポインタのみ）。内容・理由・経緯は本書に置かない。

## 所在

確かめ方は `git grep -n "fn <名前>(" -- <ファイル>`。ファイルを付けないと、ほかの背後実装の同じ名前の試験にも当たる。
module の列が `-` でないものは `crates/contract/src/backend_metal.rs` の中の試験の module で、その外のファイルは `crates/contract/tests/` と `crates/core/tests/` の統合試験。

### 呼び出しの誤りの後

ファイルは `crates/contract/src/backend_metal.rs`、module は `call_error_recovery_device_tests`。
`state` が照らす数の組は、遅延解放の件数・再利用の取り出し回数・再利用の一覧の件数・確保 API の回数・`generation()`。

| 試験の関数 | 照らす値 |
| ---------- | -------- |
| `invalid_arguments_repeat_and_leave_the_counts_and_the_device_usable` | 長さ 0 と上限超えの `allocate`、`UPLOAD` の無いバッファへの `upload` が 2 回とも同じ `InvalidArgument`。数の組は前後で同じで、その後の往復が通る |
| `a_device_mismatch_repeats_and_leaves_the_counts_and_the_device_usable` | 別 device のバッファへの `upload`・`download_blocking` が `DeviceMismatch` |
| `an_unsupported_input_rejection_repeats_and_leaves_the_counts_and_the_device_usable` | `SpirV` などの入力の `create_pipeline` が `ArtifactRejected { kind: "unsupported-input" }` |
| `unsupported_operations_repeat_and_leave_the_counts_and_the_device_usable` | `Wgsl` の `create_pipeline`・`create_pipeline_checked` と、空でない wait の `submit` が `Unsupported`（`op` つき） |
| `a_capability_shortage_repeats_and_leaves_the_counts_and_the_device_usable` | `FaultInjecting` の能力不足の筋書きと要求の宣言が `CapabilityInsufficient`。差し込みのときは内側を呼ばない |
| `the_default_validation_report_hook_repeats_and_leaves_the_counts_and_the_device_usable` | `HookFault::ValidationReport` が `UnsupportedExtensionDefault { op: "simulate_validation_report" }` |
| `the_six_rejections_keep_the_one_held_release_and_the_device_usable` | 終わらない投入を 1 件持った状態で 6 種を拒否しても、遅延解放の件数が 1 のまま。門を開けると `Complete` になり、往復が通る |

### `request` の誤りと同一 GPU の判定不能の後

ファイルは `crates/contract/src/backend_metal.rs`、module は `request_error_recovery_device_tests`。

| 試験の関数 | 照らす値 |
| ---------- | -------- |
| `an_invalid_request_repeats_and_leaves_the_live_device_untouched` | `Profile::CpuOnly` と別 backend の `request_concrete` が 2 回とも同じ `InvalidCombination`。既存の device の数の組は変わらず、新しい `request` が通る |
| `an_undeterminable_same_gpu_check_repeats_and_leaves_the_live_device_untouched` | `physical_gpu_id()` が `None` のとき `check_same_physical_gpu` が `DeviceIdentityMismatch { reason: Undeterminable }`。関数に `ext-interop` が付く |

### 確保の上限の拒否の前後

ファイルは `crates/contract/src/backend_metal.rs`、module は `allocate_limit_device_tests`。

| 試験の関数 | 照らす値 |
| ---------- | -------- |
| `one_byte_over_the_limit_is_rejected_before_the_native_call` | `InvalidArgument` を返し、確保 API の回数は 0 |
| `one_byte_over_the_native_limit_is_rejected_before_the_native_call` | 同上（確保の上限の値が別の入力） |
| `an_allocation_at_the_limit_succeeds_with_one_native_call` | 上限ちょうどの確保が通り、確保 API の回数は 1 |
| `a_rejected_allocation_leaves_the_next_one_at_the_limit_working` | 拒否の後の上限ちょうどの確保が通る |

### 模擬の OOM の後

ファイルは `crates/contract/src/backend_metal.rs`、module は `oom_device_tests`。

| 試験の関数 | 照らす値 |
| ---------- | -------- |
| `the_third_allocation_fails_and_the_device_keeps_working` | `FaultScript::AllocationFails` で `AllocationFailed { requested_bytes: 16 }`。数の組は前後で同じで、その後の `allocate`・`submit`・コピーが値を保つ |

### 待ちの `Timeout` の後

ファイルは `crates/contract/src/backend_metal.rs`。

| module | 試験の関数 | 照らす値 |
| ------ | ---------- | -------- |
| `wait_device_tests` | `a_gated_copy_times_out_and_completes_after_the_gate_opens` | 門で止めたコピーの 100 ms の待ちが `Timeout`、`poll` は `Pending`。門を開けると `Complete` になり、書き先が一致する |
| `submission_state_device_tests` | `a_timeout_keeps_the_freed_source_of_a_gated_copy_held` | `Timeout` と `poll_ex` の `Pending` の後も遅延解放の件数は 1 で、解放しない。門を開けた後の `poll` で 0 になり、`Complete` |

### 完了不明の後に再試行しない

| ファイル | 試験の関数 | 照らす値 |
| -------- | ---------- | -------- |
| `crates/contract/tests/backend_metal_fault.rs` | `plain_submit_over_unknown_completion_is_not_retried` | `CompletionUnknown` を被せた `submit` で、内側の `submit` の回数が 1 のまま。次の投入の通し番号は 1 進む |
| `crates/contract/tests/backend_metal_completion_failures.rs` | `a_completion_unknown_wait_is_distinct_from_the_other_failures_over_the_metal_device`・`a_completion_unknown_poll_ex_stays_unknown_after_the_wait_limit_over_the_metal_device` | 完了不明の `Timeout`・`Unknown` が、ほかの失敗の値と区別される |
| `crates/core/tests/fault_no_auto_retry.rs`（device に触らない） | `plain_submit_is_not_retried_after_completion_is_unknown`・`submit_ex_not_idempotent_is_not_retried_after_completion_is_unknown`・`submit_ex_idempotent_safe_is_not_retried_after_completion_is_unknown` | 試験用の queue の上で、内側の `submit` が 1 回のまま |

### ロストの後の呼び直し

| ファイル | module | 試験の関数 | 照らす値 |
| -------- | ------ | ---------- | -------- |
| `crates/contract/tests/backend_metal_device_lost.rs` | - | `a_new_request_after_the_loss_round_trips_through_an_empty_submit` | 新しい device の世代のほうが大きい。確保・`upload`・空の `submit`・`download_blocking` が一致する。ロストした device の `allocate` は `DeviceLost` のまま |
| `crates/contract/src/backend_metal.rs` | `lost_invalidation_device_tests` | `a_new_request_after_the_loss_runs_a_dispatch_and_reads_back` | dispatch を含む往復が通る |

### 実行時エラーの後

| ファイル | module | 試験の関数 | 照らす値 |
| -------- | ------ | ---------- | -------- |
| `crates/contract/tests/backend_metal_runtime_error.rs` | - | `an_armed_runtime_error_fails_the_next_submission_with_its_description`・`the_device_keeps_working_after_the_injected_failure` | `HookFault::RuntimeError` で失敗にした投入で、`wait_blocking` が `BackendFailure`（`FailureClass::Runtime`）、`poll` が `Lost`、`poll_ex` が `RuntimeError`。世代は変わらず、その後の往復と投入が通る |
| `crates/contract/src/backend_metal.rs` | `loss_detection_device_tests` | `a_code_that_is_not_a_loss_keeps_the_device_usable` | 番号 0・1・3・8・9・10・12・99 で、`poll_ex` が `RuntimeError`、`poll` が `Lost`、`wait_blocking` が `BackendFailure`。世代と通知は変わらず、その後の確保と投入が通る |

### 実行時の `OutOfMemory`

ファイルは `crates/contract/src/backend_metal.rs`。

| module | 試験の関数 | 照らす値 |
| ------ | ---------- | -------- |
| `loss_code_constant_tests` | `the_other_metal_constants_are_not_loss_codes` | `OutOfMemory` を含む 7 つの定数は `is_device_loss_code` が偽 |
| `loss_detection_device_tests` | `the_out_of_memory_code_is_a_runtime_failure_and_keeps_the_device_usable` | `MTLCommandBufferError::OutOfMemory` の番号は `DEVICE_LOSS_CODES` に入らない。`poll_ex` が `RuntimeError`、`poll` が `Lost`。`wait_blocking` は `BackendFailure` で `AllocationFailed` ではなく、`failure_class()` が `Runtime`。世代・通知は変わらず、その後の確保と投入が通る |

## 差し込みの試験であること

これらは実際の OOM・実際の故障を起こす試験ではない。
模擬の OOM は `FaultInjecting` の `FaultScript::AllocationFails` が内側を呼ばずに返す値で、実行時エラーは `HookFault::RuntimeError` の仕込み、番号の失敗は試験のビルドだけの差し込みでコマンドバッファに番号を持たせたものを使う。

## cfg と feature

device に触る試験は `#[ignore]` 付き。`loss_code_constant_tests` と `crates/core/tests/fault_no_auto_retry.rs` は `#[ignore]` が無い。

| 置き場 | cfg・feature |
| ------ | ------------ |
| `call_error_recovery_device_tests`・`request_error_recovery_device_tests`・`oom_device_tests`・`loss_detection_device_tests`・`lost_invalidation_device_tests`・`wait_device_tests` | `all(test, feature = "native-blocking-wait", feature = "fault-injection")` |
| `submission_state_device_tests` | `all(test, feature = "native-blocking-wait")`。関数に `fault-injection` が付く |
| `allocate_limit_device_tests`・`loss_code_constant_tests` | `cfg(test)` だけ |
| 同一 GPU の判定不能の試験 | 上に加えて `ext-interop` |
| `backend_metal_fault` | `backend-metal`・`fault-injection` |
| `backend_metal_runtime_error`・`backend_metal_device_lost`・`backend_metal_completion_failures` | `backend-metal`・`fault-injection`・`native-blocking-wait` |
| `fault_no_auto_retry`（core） | `fault-injection` |

## 確かめ方

名前を 1 件ずつ引く。

```bash
B=crates/contract/src/backend_metal.rs
git grep -n "fn invalid_arguments_repeat_and_leave_the_counts_and_the_device_usable(" -- $B
git grep -n "fn a_device_mismatch_repeats_and_leaves_the_counts_and_the_device_usable(" -- $B
git grep -n "fn an_unsupported_input_rejection_repeats_and_leaves_the_counts_and_the_device_usable(" -- $B
git grep -n "fn unsupported_operations_repeat_and_leave_the_counts_and_the_device_usable(" -- $B
git grep -n "fn a_capability_shortage_repeats_and_leaves_the_counts_and_the_device_usable(" -- $B
git grep -n "fn the_default_validation_report_hook_repeats_and_leaves_the_counts_and_the_device_usable(" -- $B
git grep -n "fn the_six_rejections_keep_the_one_held_release_and_the_device_usable(" -- $B
git grep -n "fn an_invalid_request_repeats_and_leaves_the_live_device_untouched(" -- $B
git grep -n "fn an_undeterminable_same_gpu_check_repeats_and_leaves_the_live_device_untouched(" -- $B
git grep -n "fn one_byte_over_the_limit_is_rejected_before_the_native_call(" -- $B
git grep -n "fn one_byte_over_the_native_limit_is_rejected_before_the_native_call(" -- $B
git grep -n "fn an_allocation_at_the_limit_succeeds_with_one_native_call(" -- $B
git grep -n "fn a_rejected_allocation_leaves_the_next_one_at_the_limit_working(" -- $B
git grep -n "fn the_third_allocation_fails_and_the_device_keeps_working(" -- $B
git grep -n "fn a_gated_copy_times_out_and_completes_after_the_gate_opens(" -- $B
git grep -n "fn a_timeout_keeps_the_freed_source_of_a_gated_copy_held(" -- $B
git grep -n "fn a_new_request_after_the_loss_runs_a_dispatch_and_reads_back(" -- $B
git grep -n "fn a_code_that_is_not_a_loss_keeps_the_device_usable(" -- $B
git grep -n "fn the_other_metal_constants_are_not_loss_codes(" -- $B
git grep -n "fn the_out_of_memory_code_is_a_runtime_failure_and_keeps_the_device_usable(" -- $B
git grep -n "fn plain_submit_over_unknown_completion_is_not_retried(" -- crates/contract/tests/backend_metal_fault.rs
git grep -n "fn a_completion_unknown_wait_is_distinct_from_the_other_failures_over_the_metal_device(" -- crates/contract/tests/backend_metal_completion_failures.rs
git grep -n "fn a_completion_unknown_poll_ex_stays_unknown_after_the_wait_limit_over_the_metal_device(" -- crates/contract/tests/backend_metal_completion_failures.rs
git grep -n "fn plain_submit_is_not_retried_after_completion_is_unknown(" -- crates/core/tests/fault_no_auto_retry.rs
git grep -n "fn submit_ex_not_idempotent_is_not_retried_after_completion_is_unknown(" -- crates/core/tests/fault_no_auto_retry.rs
git grep -n "fn submit_ex_idempotent_safe_is_not_retried_after_completion_is_unknown(" -- crates/core/tests/fault_no_auto_retry.rs
git grep -n "fn a_new_request_after_the_loss_round_trips_through_an_empty_submit(" -- crates/contract/tests/backend_metal_device_lost.rs
git grep -n "fn an_armed_runtime_error_fails_the_next_submission_with_its_description(" -- crates/contract/tests/backend_metal_runtime_error.rs
git grep -n "fn the_device_keeps_working_after_the_injected_failure(" -- crates/contract/tests/backend_metal_runtime_error.rs
```

device の無い環境で流せる試験（`#[ignore]` が無いもの）。

```bash
cargo test -p fandhe-silicon-contract --features backend-metal,fault-injection --lib loss_code_constant_tests
cargo test -p fandhe-silicon-core --features fault-injection --test fault_no_auto_retry
```

device に触る試験は `-- --ignored` を付けて流す。macOS 以外では 0 件になる。

```bash
cargo test -p fandhe-silicon-contract --features backend-metal,fault-injection,native-blocking-wait --lib call_error_recovery_device_tests -- --ignored
cargo test -p fandhe-silicon-contract --features backend-metal,fault-injection,native-blocking-wait,ext-interop --lib request_error_recovery_device_tests -- --ignored
cargo test -p fandhe-silicon-contract --features backend-metal,fault-injection,native-blocking-wait --lib oom_device_tests -- --ignored
cargo test -p fandhe-silicon-contract --features backend-metal,fault-injection,native-blocking-wait --lib loss_detection_device_tests -- --ignored
cargo test -p fandhe-silicon-contract --features backend-metal,fault-injection,native-blocking-wait --test backend_metal_runtime_error -- --ignored
cargo test -p fandhe-silicon-contract --features backend-metal,fault-injection,native-blocking-wait --test backend_metal_device_lost -- --ignored
```

## 完了の条件の確かめ（TASK-282 の 5/6）

記録の正は private spec 側の記録に従う（ポインタのみ。TASK-282）。以下は時点のコミットに ref を付けて流したコマンドと出力。device の要る試験は流していない（`#[ignore]` のまま。macOS の CI でも ignored と出る）。

### squash と祖先

試験を足した 3 つの PR は #22121・#22124・#22126、この頁を足した PR は #22128。

```sh
gh pr view 22121 --json mergeCommit --jq .mergeCommit.oid
gh pr view 22124 --json mergeCommit --jq .mergeCommit.oid
gh pr view 22126 --json mergeCommit --jq .mergeCommit.oid
gh pr view 22128 --json mergeCommit --jq .mergeCommit.oid
git merge-base --is-ancestor 034a03b3 3e6cf2aa
git merge-base --is-ancestor 3e6cf2aa cea318e2
git merge-base --is-ancestor cea318e2 c4f4da42
git merge-base --is-ancestor c4f4da42 9f76bf6f
```

```text
034a03b328cedeb6e8613f093395eaa625108093
3e6cf2aa4687e0550c2e8aaf816e6fea09f50430
cea318e21063ea062ee4ce6df8cbe0b616393c35
c4f4da42bc612283a3a8844828f5ee704be27c83
```

後ろの 4 つは終了コード 0（前の squash は次の squash の祖先で、`c4f4da42` は CI の run の `9f76bf6f` の祖先）。

### 変更したファイル

```sh
git diff --name-only 034a03b3^ 034a03b3
git diff --name-only 3e6cf2aa^ 3e6cf2aa
git diff --name-only cea318e2^ cea318e2
git diff --name-only c4f4da42^ c4f4da42
```

```text
crates/contract/src/backend_metal.rs
crates/contract/src/backend_metal.rs
crates/contract/src/backend_metal.rs
CLAUDE.md
README.md
docs/metal-recovery-record.md
```

### 依存と unsafe

試験を足した 3 つの squash それぞれについて、次を流した。

```sh
git diff --stat <squash>^ <squash> -- Cargo.toml Cargo.lock deps-approved.toml crates/contract/Cargo.toml crates/contract/tests/backend_metal_unsafe_count.rs
git diff -U0 <squash>^ <squash> -- crates | grep '^+[^+]' | grep unsafe
```

`<squash>` は `034a03b3`・`3e6cf2aa`・`cea318e2`。6 回とも出力が空（依存の記録・manifest・`unsafe` の個数の試験に差が無く、足した行に `unsafe` が無い）。

### `#[ignore` を足した行の数

```sh
git diff -U0 <squash>^ <squash> -- crates | grep -c '^+[[:space:]]*#\[ignore'
```

```text
034a03b3 7
3e6cf2aa 2
cea318e2 1
```

### 試験の所在（時点のコミット）

試験を足した 3 つの PR の 10 本と module（時点のコミット `702b0356`）:

```sh
git grep -n -E 'fn (invalid_arguments_repeat_and_leave_the_counts_and_the_device_usable|a_device_mismatch_repeats_and_leaves_the_counts_and_the_device_usable|an_unsupported_input_rejection_repeats_and_leaves_the_counts_and_the_device_usable|unsupported_operations_repeat_and_leave_the_counts_and_the_device_usable|a_capability_shortage_repeats_and_leaves_the_counts_and_the_device_usable|the_default_validation_report_hook_repeats_and_leaves_the_counts_and_the_device_usable|the_six_rejections_keep_the_one_held_release_and_the_device_usable)\b|mod call_error_recovery_device_tests\b' 702b0356 -- crates/contract/src/backend_metal.rs
git grep -n -E 'fn (an_invalid_request_repeats_and_leaves_the_live_device_untouched|an_undeterminable_same_gpu_check_repeats_and_leaves_the_live_device_untouched)\b|mod request_error_recovery_device_tests\b' 702b0356 -- crates/contract/src/backend_metal.rs
git grep -n -E 'fn the_out_of_memory_code_is_a_runtime_failure_and_keeps_the_device_usable\b|mod loss_detection_device_tests\b' 702b0356 -- crates/contract/src/backend_metal.rs
```

```text
702b0356:crates/contract/src/backend_metal.rs:33432:    mod call_error_recovery_device_tests {
702b0356:crates/contract/src/backend_metal.rs:33721:        fn invalid_arguments_repeat_and_leave_the_counts_and_the_device_usable() {
702b0356:crates/contract/src/backend_metal.rs:33735:        fn a_device_mismatch_repeats_and_leaves_the_counts_and_the_device_usable() {
702b0356:crates/contract/src/backend_metal.rs:33750:        fn an_unsupported_input_rejection_repeats_and_leaves_the_counts_and_the_device_usable() {
702b0356:crates/contract/src/backend_metal.rs:33762:        fn unsupported_operations_repeat_and_leave_the_counts_and_the_device_usable() {
702b0356:crates/contract/src/backend_metal.rs:33774:        fn a_capability_shortage_repeats_and_leaves_the_counts_and_the_device_usable() {
702b0356:crates/contract/src/backend_metal.rs:33786:        fn the_default_validation_report_hook_repeats_and_leaves_the_counts_and_the_device_usable()
702b0356:crates/contract/src/backend_metal.rs:33799:        fn the_six_rejections_keep_the_one_held_release_and_the_device_usable() {
702b0356:crates/contract/src/backend_metal.rs:33826:    mod request_error_recovery_device_tests {
702b0356:crates/contract/src/backend_metal.rs:33912:        fn an_invalid_request_repeats_and_leaves_the_live_device_untouched() {
702b0356:crates/contract/src/backend_metal.rs:33955:        fn an_undeterminable_same_gpu_check_repeats_and_leaves_the_live_device_untouched() {
702b0356:crates/contract/src/backend_metal.rs:34310:    mod loss_detection_device_tests {
702b0356:crates/contract/src/backend_metal.rs:34503:        fn the_out_of_memory_code_is_a_runtime_failure_and_keeps_the_device_usable() {
```

頁の表にある既存の試験の所在:

```sh
git grep -n -E 'fn (one_byte_over_the_limit_is_rejected_before_the_native_call|one_byte_over_the_native_limit_is_rejected_before_the_native_call|an_allocation_at_the_limit_succeeds_with_one_native_call|a_rejected_allocation_leaves_the_next_one_at_the_limit_working|the_third_allocation_fails_and_the_device_keeps_working|a_gated_copy_times_out_and_completes_after_the_gate_opens|a_timeout_keeps_the_freed_source_of_a_gated_copy_held|a_new_request_after_the_loss_runs_a_dispatch_and_reads_back|a_code_that_is_not_a_loss_keeps_the_device_usable|the_other_metal_constants_are_not_loss_codes)\b' 702b0356 -- crates/contract/src/backend_metal.rs
git grep -n -E 'fn (plain_submit_over_unknown_completion_is_not_retried)\b' 702b0356 -- crates/contract/tests/backend_metal_fault.rs
git grep -n -E 'fn (a_completion_unknown_wait_is_distinct_from_the_other_failures_over_the_metal_device|a_completion_unknown_poll_ex_stays_unknown_after_the_wait_limit_over_the_metal_device)\b' 702b0356 -- crates/contract/tests/backend_metal_completion_failures.rs
git grep -n -E 'fn (plain_submit_is_not_retried_after_completion_is_unknown|submit_ex_not_idempotent_is_not_retried_after_completion_is_unknown|submit_ex_idempotent_safe_is_not_retried_after_completion_is_unknown)\b' 702b0356 -- crates/core/tests/fault_no_auto_retry.rs
git grep -n -E 'fn a_new_request_after_the_loss_round_trips_through_an_empty_submit\b' 702b0356 -- crates/contract/tests/backend_metal_device_lost.rs
git grep -n -E 'fn (an_armed_runtime_error_fails_the_next_submission_with_its_description|the_device_keeps_working_after_the_injected_failure)\b' 702b0356 -- crates/contract/tests/backend_metal_runtime_error.rs
```

```text
702b0356:crates/contract/src/backend_metal.rs:32878:        fn a_timeout_keeps_the_freed_source_of_a_gated_copy_held() {
702b0356:crates/contract/src/backend_metal.rs:33053:        fn a_gated_copy_times_out_and_completes_after_the_gate_opens() {
702b0356:crates/contract/src/backend_metal.rs:33244:        fn one_byte_over_the_limit_is_rejected_before_the_native_call() {
702b0356:crates/contract/src/backend_metal.rs:33260:        fn an_allocation_at_the_limit_succeeds_with_one_native_call() {
702b0356:crates/contract/src/backend_metal.rs:33271:        fn a_rejected_allocation_leaves_the_next_one_at_the_limit_working() {
702b0356:crates/contract/src/backend_metal.rs:33292:        fn one_byte_over_the_native_limit_is_rejected_before_the_native_call() {
702b0356:crates/contract/src/backend_metal.rs:33378:        fn the_third_allocation_fails_and_the_device_keeps_working() {
702b0356:crates/contract/src/backend_metal.rs:34014:        fn the_other_metal_constants_are_not_loss_codes() {
702b0356:crates/contract/src/backend_metal.rs:34260:        fn a_new_request_after_the_loss_runs_a_dispatch_and_reads_back() {
702b0356:crates/contract/src/backend_metal.rs:34470:        fn a_code_that_is_not_a_loss_keeps_the_device_usable() {
702b0356:crates/contract/tests/backend_metal_fault.rs:238:fn plain_submit_over_unknown_completion_is_not_retried() {
702b0356:crates/contract/tests/backend_metal_completion_failures.rs:113:fn a_completion_unknown_wait_is_distinct_from_the_other_failures_over_the_metal_device() {
702b0356:crates/contract/tests/backend_metal_completion_failures.rs:233:fn a_completion_unknown_poll_ex_stays_unknown_after_the_wait_limit_over_the_metal_device() {
702b0356:crates/core/tests/fault_no_auto_retry.rs:123:fn plain_submit_is_not_retried_after_completion_is_unknown() {
702b0356:crates/core/tests/fault_no_auto_retry.rs:131:fn submit_ex_not_idempotent_is_not_retried_after_completion_is_unknown() {
702b0356:crates/core/tests/fault_no_auto_retry.rs:141:fn submit_ex_idempotent_safe_is_not_retried_after_completion_is_unknown() {
702b0356:crates/contract/tests/backend_metal_device_lost.rs:190:fn a_new_request_after_the_loss_round_trips_through_an_empty_submit() {
702b0356:crates/contract/tests/backend_metal_runtime_error.rs:102:fn an_armed_runtime_error_fails_the_next_submission_with_its_description() {
702b0356:crates/contract/tests/backend_metal_runtime_error.rs:134:fn the_device_keeps_working_after_the_injected_failure() {
```

### main の push の CI

`c4f4da42` 自身の push の run は、後の push で `cancelled` になった。そのため後の push の成功の run を使う（`9f76bf6f` は `c4f4da42` の子孫）。

```sh
gh run view 48851428974 --json conclusion,headSha,event,headBranch
gh run view 48851428974 --json jobs --jq '.jobs[]|"\(.name) \(.conclusion)"'
gh run view 48851428974 --json jobs --jq '.jobs[].steps[]|select(.name|test("darwin-clippy"))|"\(.name) \(.conclusion)"'
```

```text
{"conclusion":"success","event":"push","headBranch":"main","headSha":"9f76bf6fedd807fc21dca0d2ba2a51edaf7c9d9f"}
wasm32 build + size + node (ubuntu-24.04-arm) success
hook script tests (ubuntu-latest) success
make verify (fmt + clippy + test) success
make deny (cargo-deny) success
make check (editorconfig-checker + shellcheck) success
PR title (Conventional Commits) skipped
hook script tests (macos-latest) success
make verify + build-profiles (macos-latest) success
ci-complete success
make darwin-clippy success
```

### macOS の CI のログ

run `48851428974` の macOS のジョブ（`make verify + build-profiles (macos-latest)`）のログに、次の行が出る（行頭のタイムスタンプとジョブ名の列は落とした）。device の要る試験は走らず ignored になる。

```sh
gh run view 48851428974 --log --job 150220246317 | grep -E 'the_six_rejections_keep_the_one_held_release_and_the_device_usable|the_out_of_memory_code_is_a_runtime_failure_and_keeps_the_device_usable'
```

```text
test backend_metal::imp::call_error_recovery_device_tests::the_six_rejections_keep_the_one_held_release_and_the_device_usable ... ignored, touches the Metal device; run only in a dedicated device session
test backend_metal::imp::loss_detection_device_tests::the_out_of_memory_code_is_a_runtime_failure_and_keeps_the_device_usable ... ignored, touches the Metal device; run only in a dedicated device session
```
