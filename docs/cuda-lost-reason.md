# CUDA の背後実装の明示の破棄と模擬のロストの通知の理由（TASK-293）の所在と本リポの現状

TASK-293 の作業のうち、CUDA の背後実装の明示の破棄と理由を指定した模擬のロストで通知に届く理由の試験の所在と、本リポで観測できる事実を置く。
spec の本文は転記しない（[spec-confidentiality](../.claude/rules/spec-confidentiality.md)）。

## 記録の所在

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-293。ポインタのみ）。内容・理由・経緯は本書に置かない。

## 所在

| 項目 | 事実 | 確かめ方 |
| ---- | ---- | -------- |
| 実装のファイル | `crates/contract/src/backend_cuda.rs` | 同左 |
| ロストの後の操作の拒否 | [cuda-device-lost](cuda-device-lost.md) | 同左 |
| 模擬のロストの理由と世代 | [cuda-simulated-device-lost](cuda-simulated-device-lost.md) | 同左 |
| 明示の破棄と `Drop` | [cuda-device-drop](cuda-device-drop.md) | 同左 |
| ハンドルの検証 | [cuda-handle-check](cuda-handle-check.md) | 同左 |
| ロストの後のパイプラインの生成と検証の報告の受け口 | [cuda-lost-pipeline](cuda-lost-pipeline.md) | 同左 |

## 通知の理由の device の要る試験（1/2）

どの試験も CUDA の device に触るので `#[ignore]` を付け、通常の確認では走らず `ignored` になる。どの試験も本体を別のスレッドで流し、30 秒以内に終わらなければ失敗とする。

| 試験 | 呼ぶ口 | 照らす値 |
| ---- | ------ | -------- |
| `destroy_notifies_destroyed_once_after_the_gated_completion_callback` | 具体型の device の `set_lost_callback`・`set_validation_callback`・`arm_gate`・`submit`・`poll`・`on_complete` と、`Box<dyn Device>` の `destroy` | 門で止めた投入の `poll` が `Pending` で、`on_complete` の登録の時点では何も受けていない。`destroy` の後に受けた列は、完了の callback の `Lost`、ロストの通知の `Destroyed` の 2 件をこの順で持ち、検証の報告の受け口の値は無い |
| `a_simulated_validation_error_loss_reaches_only_the_lost_callback` | 具体型の device の `set_lost_callback`・`set_validation_callback`・`fault_hooks` | 理由に `ValidationError("injected")` を指定した模擬のロストで世代が進み、続けて理由に `Unknown` を指定した模擬のロストでは世代が変わらない。受けた列はロストの通知の `ValidationError("injected")` の 1 件だけで、届けた報告の数と届けなかった報告の数は 0 |

| 置き場 | cfg・feature |
| ------ | ------------ |
| `crates/contract/src/backend_cuda.rs` の `lost_reason_device_tests` | `test`・`fault-injection` |

## 確かめ方

```sh
cargo test -p fandhe-silicon-contract --features backend-cuda,fault-injection --lib backend_cuda::lost_reason_device_tests
```

2 件が `ignored` になる。

## 完了の条件の確かめ（2/2）

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-293。ポインタのみ）。

時点のコミット: `3f5299ba`。`docs/spec` の gitlink は `8b7ee91d68bbe1e1e16c7028bc83d0bcba671fc8`。

| # | 確かめる項目 | 方法 | 結果 |
| - | ------------ | ---- | ---- |
| (1) | 試験の宣言 | `3f5299ba` の `crates/contract/src/backend_cuda.rs` の `lost_reason_device_tests` に `grep -c` を当てる | 出力 (1) |
| (2) | 試験の名前 | `git grep -n` で 22 個の関数名を 1 つずつ引く | 出力 (2) |
| (3) | 口の所在 | `git grep -n -F` で 4 つの字句を 1 つずつ引く | 出力 (3) |
| (4) | device に触らない試験 | `cargo test -p fandhe-silicon-contract` の 3 つの実行 | 出力 (4) |
| (5) | 依存と crates の差 | `3f5299ba^ 3f5299ba` の差 | 出力 (5) |
| (6) | CI | 1/2 のマージの後の main の push の run | 出力 (6) |

`3f5299ba^` は 1/2 の squash `3f5299ba` の親。(4) の `cargo test` は作業木で流した。

出力 (1):

```text
$ git show 3f5299ba:crates/contract/src/backend_cuda.rs | awk '/^mod lost_reason_device_tests \{$/{f=1} f{print} f&&/^}$/{exit}' | grep -c '^[[:space:]]*#\[test\]'
2
$ git show 3f5299ba:crates/contract/src/backend_cuda.rs | awk '/^mod lost_reason_device_tests \{$/{f=1} f{print} f&&/^}$/{exit}' | grep -c '^[[:space:]]*#\[ignore'
2
```

出力 (2):

```text
$ git grep -n "fn destroy_notifies_destroyed_once_after_the_gated_completion_callback(" 3f5299ba -- crates/contract/src/backend_cuda.rs 'crates/contract/tests/backend_cuda_*.rs'
3f5299ba:crates/contract/src/backend_cuda.rs:11529:    fn destroy_notifies_destroyed_once_after_the_gated_completion_callback() {
$ git grep -n "fn a_simulated_validation_error_loss_reaches_only_the_lost_callback(" 3f5299ba -- crates/contract/src/backend_cuda.rs 'crates/contract/tests/backend_cuda_*.rs'
3f5299ba:crates/contract/src/backend_cuda.rs:11560:    fn a_simulated_validation_error_loss_reaches_only_the_lost_callback() {
$ git grep -n "fn a_handle_from_before_the_loss_can_still_be_freed_once(" 3f5299ba -- crates/contract/src/backend_cuda.rs 'crates/contract/tests/backend_cuda_*.rs'
3f5299ba:crates/contract/src/backend_cuda.rs:5704:        fn a_handle_from_before_the_loss_can_still_be_freed_once() {
$ git grep -n "fn a_handle_that_differs_only_in_generation_is_rejected_and_ignored_by_free(" 3f5299ba -- crates/contract/src/backend_cuda.rs 'crates/contract/tests/backend_cuda_*.rs'
3f5299ba:crates/contract/tests/backend_cuda_device.rs:233:fn a_handle_that_differs_only_in_generation_is_rejected_and_ignored_by_free() {
$ git grep -n "fn a_lost_device_returns_device_lost_before_the_owner_check(" 3f5299ba -- crates/contract/src/backend_cuda.rs 'crates/contract/tests/backend_cuda_*.rs'
3f5299ba:crates/contract/tests/backend_cuda_wait_blocking.rs:336:fn a_lost_device_returns_device_lost_before_the_owner_check() {
$ git grep -n "fn a_simulated_loss_keeps_its_reason_and_calls_no_validation_callback(" 3f5299ba -- crates/contract/src/backend_cuda.rs 'crates/contract/tests/backend_cuda_*.rs'
3f5299ba:crates/contract/src/backend_cuda.rs:11409:    fn a_simulated_loss_keeps_its_reason_and_calls_no_validation_callback() {
$ git grep -n "fn a_token_from_before_the_loss_polls_and_completes_as_lost(" 3f5299ba -- crates/contract/src/backend_cuda.rs 'crates/contract/tests/backend_cuda_*.rs'
3f5299ba:crates/contract/src/backend_cuda.rs:5736:        fn a_token_from_before_the_loss_polls_and_completes_as_lost() {
$ git grep -n "fn a_wait_that_spans_the_loss_returns_device_lost(" 3f5299ba -- crates/contract/src/backend_cuda.rs 'crates/contract/tests/backend_cuda_*.rs'
3f5299ba:crates/contract/src/backend_cuda.rs:11142:    fn a_wait_that_spans_the_loss_returns_device_lost() {
$ git grep -n "fn another_devices_buffer_is_rejected_by_download_async_and_the_same_id_stays_intact(" 3f5299ba -- crates/contract/src/backend_cuda.rs 'crates/contract/tests/backend_cuda_*.rs'
3f5299ba:crates/contract/tests/backend_cuda_handle_check.rs:198:fn another_devices_buffer_is_rejected_by_download_async_and_the_same_id_stays_intact() {
$ git grep -n "fn destroy_after_a_simulated_loss_does_not_notify_again(" 3f5299ba -- crates/contract/src/backend_cuda.rs 'crates/contract/tests/backend_cuda_*.rs'
3f5299ba:crates/contract/src/backend_cuda.rs:6682:        fn destroy_after_a_simulated_loss_does_not_notify_again() {
$ git grep -n "fn destroy_notifies_destroyed_once(" 3f5299ba -- crates/contract/src/backend_cuda.rs 'crates/contract/tests/backend_cuda_*.rs'
3f5299ba:crates/contract/src/backend_cuda.rs:6673:        fn destroy_notifies_destroyed_once() {
$ git grep -n "fn destroy_steps_run_in_order(" 3f5299ba -- crates/contract/src/backend_cuda.rs 'crates/contract/tests/backend_cuda_*.rs'
3f5299ba:crates/contract/src/backend_cuda.rs:6515:    fn destroy_steps_run_in_order() {
$ git grep -n "fn drop_does_not_notify(" 3f5299ba -- crates/contract/src/backend_cuda.rs 'crates/contract/tests/backend_cuda_*.rs'
3f5299ba:crates/contract/src/backend_cuda.rs:6696:        fn drop_does_not_notify() {
$ git grep -n "fn each_reason_reaches_the_callback_once_and_the_generation_moves_once(" 3f5299ba -- crates/contract/src/backend_cuda.rs 'crates/contract/tests/backend_cuda_*.rs'
3f5299ba:crates/contract/src/backend_cuda.rs:5674:        fn each_reason_reaches_the_callback_once_and_the_generation_moves_once() {
$ git grep -n "fn freeing_unknown_or_forged_handles_is_ignored_and_keeps_own_buffers(" 3f5299ba -- crates/contract/src/backend_cuda.rs 'crates/contract/tests/backend_cuda_*.rs'
3f5299ba:crates/contract/tests/backend_cuda_handle_check.rs:227:fn freeing_unknown_or_forged_handles_is_ignored_and_keeps_own_buffers() {
$ git grep -n "fn the_listed_operations_are_lost_through_the_public_device(" 3f5299ba -- crates/contract/src/backend_cuda.rs 'crates/contract/tests/backend_cuda_*.rs'
3f5299ba:crates/contract/tests/backend_cuda_device_lost.rs:100:fn the_listed_operations_are_lost_through_the_public_device() {
$ git grep -n "fn the_listed_operations_issue_nothing_after_the_loss(" 3f5299ba -- crates/contract/src/backend_cuda.rs 'crates/contract/tests/backend_cuda_*.rs'
3f5299ba:crates/contract/src/backend_cuda.rs:10988:    fn the_listed_operations_issue_nothing_after_the_loss() {
$ git grep -n "fn tokens_from_before_a_simulated_loss_poll_lost(" 3f5299ba -- crates/contract/src/backend_cuda.rs 'crates/contract/tests/backend_cuda_*.rs'
3f5299ba:crates/contract/tests/backend_cuda_poll.rs:184:fn tokens_from_before_a_simulated_loss_poll_lost() {
$ git grep -n "fn two_devices_do_not_accept_each_others_buffers(" 3f5299ba -- crates/contract/src/backend_cuda.rs 'crates/contract/tests/backend_cuda_*.rs'
3f5299ba:crates/contract/tests/backend_cuda_device.rs:105:fn two_devices_do_not_accept_each_others_buffers() {
$ git grep -n "fn two_losses_call_the_callback_once_and_move_the_generation_once(" 3f5299ba -- crates/contract/src/backend_cuda.rs 'crates/contract/tests/backend_cuda_*.rs'
3f5299ba:crates/contract/src/backend_cuda.rs:10966:    fn two_losses_call_the_callback_once_and_move_the_generation_once() {
$ git grep -n "fn unknown_or_forged_handles_are_rejected_by_upload_and_both_downloads(" 3f5299ba -- crates/contract/src/backend_cuda.rs 'crates/contract/tests/backend_cuda_*.rs'
3f5299ba:crates/contract/tests/backend_cuda_handle_check.rs:149:fn unknown_or_forged_handles_are_rejected_by_upload_and_both_downloads() {
$ git grep -n "fn upload_to_a_freed_handle_is_rejected_as_invalid_argument(" 3f5299ba -- crates/contract/src/backend_cuda.rs 'crates/contract/tests/backend_cuda_*.rs'
3f5299ba:crates/contract/tests/backend_cuda_device.rs:175:fn upload_to_a_freed_handle_is_rejected_as_invalid_argument() {
```

出力 (3):

```text
$ git grep -n -F 'fn arm_gate(' 3f5299ba -- crates/contract/src/backend_cuda.rs
3f5299ba:crates/contract/src/backend_cuda.rs:3382:    fn arm_gate(&self) -> Result<(), ContractError> {
$ git grep -n -F 'fn on_complete(' 3f5299ba -- crates/contract/src/backend_cuda.rs
3f5299ba:crates/contract/src/backend_cuda.rs:3800:    fn on_complete(&self, token: SubmitToken, callback: Box<dyn FnOnce(CompletionState) + Send>) {
$ git grep -n -F 'let callbacks = d.lock_submissions().take_all_callbacks();' 3f5299ba -- crates/contract/src/backend_cuda.rs
3f5299ba:crates/contract/src/backend_cuda.rs:3242:            let callbacks = d.lock_submissions().take_all_callbacks();
$ git grep -n -F '.lose_catching(DeviceLostReason::Destroyed, &d.generation, &NEXT_GENERATION)' 3f5299ba -- crates/contract/src/backend_cuda.rs
3f5299ba:crates/contract/src/backend_cuda.rs:3258:                .lose_catching(DeviceLostReason::Destroyed, &d.generation, &NEXT_GENERATION)
```

出力 (4):

```text
$ cargo test -p fandhe-silicon-contract --features backend-cuda,fault-injection --lib backend_cuda::lost_reason_device_tests 2>&1 | grep -E '^(running|test result:)|\.\.\. ignored, requires a CUDA device$'
running 2 tests
test backend_cuda::lost_reason_device_tests::a_simulated_validation_error_loss_reaches_only_the_lost_callback ... ignored, requires a CUDA device
test backend_cuda::lost_reason_device_tests::destroy_notifies_destroyed_once_after_the_gated_completion_callback ... ignored, requires a CUDA device
test result: ok. 0 passed; 0 failed; 2 ignored; 0 measured; 192 filtered out; finished in 0.00s
$ cargo test -p fandhe-silicon-contract --features backend-cuda,fault-injection --lib backend_cuda::teardown_tests 2>&1 | grep -E '^(running|test result:)'
running 7 tests
test result: ok. 7 passed; 0 failed; 0 ignored; 0 measured; 187 filtered out; finished in 0.00s
$ cargo test -p fandhe-silicon-contract --features backend-cuda --test backend_cuda_unsafe_count 2>&1 | grep -E '^(running|test result:)'
running 1 test
test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.04s
```

出力 (5):

```text
$ git diff --stat 3f5299ba^ 3f5299ba -- Cargo.lock deps-approved.toml Cargo.toml crates/contract/Cargo.toml crates/core crates/contract/tests
$ git diff --name-only 3f5299ba^ 3f5299ba -- crates
crates/contract/src/backend_cuda.rs
```

出力 (6):

```text
$ gh run list --branch main --event push --commit 3f5299ba6a0ae3ab0b7264d966731ff68e26cbf1 --workflow ci.yml --json databaseId --jq '.[].databaseId'
44992911282
$ gh run view 44992911282 --json conclusion,headSha,jobs --jq '.conclusion, .headSha, (.jobs[]|select(.name|test("^make (verify|deny)"))|"\(.name): \(.conclusion)")'
success
3f5299ba6a0ae3ab0b7264d966731ff68e26cbf1
make verify + build-profiles (macos-latest): success
make verify (fmt + clippy + test): success
make deny (cargo-deny): success
$ gh run view 44992911282 --json jobs --jq '.jobs[]|select(.name=="make verify (fmt + clippy + test)")|.databaseId'
137117677731
$ gh run view 44992911282 --job 137117677731 --log | grep -oE 'test [a-z_:]*(destroy_notifies_destroyed_once_after_the_gated_completion_callback|a_simulated_validation_error_loss_reaches_only_the_lost_callback) \.\.\. (ok|ignored, requires a CUDA device)' | sort | uniq -c
      2 test backend_cuda::lost_reason_device_tests::a_simulated_validation_error_loss_reaches_only_the_lost_callback ... ignored, requires a CUDA device
      2 test backend_cuda::lost_reason_device_tests::destroy_notifies_destroyed_once_after_the_gated_completion_callback ... ignored, requires a CUDA device
```

## 段

| 段 | 内容 | Issue |
| -- | ---- | ----- |
| 1/2 | 明示の破棄と理由を指定した模擬のロストの通知の device の要る試験を足す | #4166 |
| 2/2 | 完了の条件の確かめ | #4167 |

## 今の値の補い（TASK-191 の追加）

記録時点の表と既存の節は書き換えない。以下は、明示の破棄で待っている完了の callback に渡す値を替えた後の値（説明は [cuda-device-drop](cuda-device-drop.md)）。

| 表の行 | 前の値 → 今の値 |
| ------ | --------------- |
| 「通知の理由の device の要る試験（1/2）」の `destroy_notifies_destroyed_once_after_the_gated_completion_callback` | 完了の callback の `Lost` → `Cancelled`。ロストの通知の `Destroyed` と、受けた列の順は同じ |
| `lost_reason_device_tests` の本数 | 2 本 → 4 本 |
