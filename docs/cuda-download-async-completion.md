# CUDA の背後実装の `download_async`（TASK-344）の完了の条件の確かめ

所在と現状の事実は [cuda-download-async](cuda-download-async.md)。

## 完了の条件の確かめ

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-344。ポインタのみ）。

時点のコミット: `15c208aa`。`docs/spec` の gitlink は `97ad58229d78caaa8b42e37db531e9bc5f00ebe7`。

| # | 確かめる項目 | 方法 | 結果 |
| - | ------------ | ---- | ---- |
| (1) | 試験の宣言 | `15c208aa` と 1 本目の子の 1 つ前のコミット `e3fb5541` の `crates/contract/src/backend_cuda.rs` の `readback_wait_tests`・`readback_wait_device_tests`・`transfer_device_tests` と、2 つの統合の試験のファイルに、awk と `grep -c '^[[:space:]]*#\[test\]'`・`grep -c '^[[:space:]]*#\[ignore'` を当てる | 出力 (1) |
| (2) | 登録して戻る | 試験の名前ごとの `git grep -n "fn <名前>(" -- crates` | 出力 (2)。`download_async_calls_back_once_with_the_written_bytes`・`download_async_calls_back_once_with_the_same_bytes`・`download_async_returns_before_a_gated_writer_finishes_and_delivers_after_the_gate_opens`・`a_wait_target_is_the_sequence_while_it_is_pending` |
| (3) | 配達の駆動の点 | 同上 | 出力 (2)。`a_wait_whose_sequence_completed_is_due_ready`・`a_pending_wait_is_kept_until_its_sequence_completes` |
| (4) | 呼び出しの時点の検査 | 同上 | 出力 (2)。`download_async_beyond_the_length_calls_back_inside_the_call_with_invalid_argument`・`download_async_without_download_usage_calls_back_once_with_invalid_argument`・`download_async_of_zero_length_calls_back_with_an_empty_vec`・`download_async_with_an_empty_range_calls_back_once_with_empty_bytes` |
| (5) | 待ちの間の拒否 | 同上 | 出力 (2)。`upload_and_submit_are_rejected_while_a_read_back_waits`・`other_read_backs_of_a_buffer_under_download_blocking_are_not_rejected` |
| (6) | `free` の取り消し | 同上 | 出力 (2)。`free_cancels_a_waiting_download_async_once_with_invalid_argument`・`free_during_the_wait_calls_back_once_with_invalid_argument`・`free_after_a_loss_cancels_a_waiting_download_async_with_device_lost`・`free_inside_a_completion_callback_cancels_the_taken_read_back_once`・`taking_for_a_buffer_removes_only_that_buffers_waits` |
| (7) | 失敗とロストの値 | 同上 | 出力 (2)。`a_wait_whose_sequence_failed_is_due_failed`・`a_failed_writer_gives_a_backend_failure_and_not_the_bytes`・`a_wait_of_an_older_generation_is_due_lost`・`download_async_after_a_loss_delivers_device_lost_once`・`a_simulated_loss_hands_device_lost_to_a_waiting_read_back_once` |
| (8) | 破棄と `Drop` | 同上 | 出力 (2)。`destroying_the_device_hands_device_lost_to_a_waiting_read_back_once`・`taking_all_returns_every_wait_once`・`dropping_the_device_after_the_gate_opens_hands_the_bytes_once`・`teardown_judges_each_wait_after_a_confirmed_sync`・`teardown_delivers_lost_without_a_confirmed_sync`・`settled_on_drop_releases_only_when_confirmed`・`finish_parts_drops_in_order_then_unmarks_when_settled`・`finish_parts_keeps_everything_and_the_mark_when_not_settled` |
| (9) | device に触らない試験と `ignored` の数え | 出力 (3) のコマンドの `running` と `test result:` の行 | 出力 (3) |
| (10) | unsafe の個数テストと差 | `cargo test -p fandhe-silicon-contract --features backend-cuda --test backend_cuda_unsafe_count`、`e3fb5541..15c208aa` の個数テストの差の行、2 つのコミットの `backend_cuda.rs` の `grep -c unsafe` | 出力 (3) の最後の実行と出力 (4) |
| (11) | 依存の差と `make deps-check` | `git diff --stat e3fb5541..15c208aa -- Cargo.lock deps-approved.toml Cargo.toml`、`crates/contract/Cargo.toml` の追加・削除の行数、`make deps-check` の終了コード | 出力 (4) |
| (12) | CI | `gh run view 49285591429 --json conclusion,headSha,jobs`（`15c208aa` の main の push の run）、`git merge-base --is-ancestor b22faf66 15c208aa`、`verify` のジョブのログの試験の行 | conclusion `success`、headSha `15c208aa325a13ed1bcf87b1c3daaf70502c8312`。`make verify (fmt + clippy + test)`・`make verify + build-profiles (macos-latest)`・`make deny (cargo-deny)`・`ci-complete` が `success`。`b22faf66`（7/8 のマージ）は `15c208aa` の祖先（終了コード 0）。ログの行は出力 (5) |

`e3fb5541` は 1 本目の子の 1 つ前のコミット。(3) の `cargo test` と (4) の `make deps-check` は作業木で流した。

出力 (1)。

```text
$ (T = 15c208aa, B = e3fb5541)
readback_wait_tests e3fb5541 test=0 ignore=0
readback_wait_tests 15c208aa test=14 ignore=0
readback_wait_device_tests e3fb5541 test=2 ignore=2
readback_wait_device_tests 15c208aa test=10 ignore=10
transfer_device_tests e3fb5541 test=8 ignore=8
transfer_device_tests 15c208aa test=9 ignore=9
crates/contract/tests/backend_cuda_download_async.rs 15c208aa test=9 ignore=9
crates/contract/tests/backend_cuda_download_async_without_blocking_wait.rs 15c208aa test=2 ignore=2
```

出力 (2)。

```text
$ git grep -n "fn download_async_calls_back_once_with_the_written_bytes(" -- crates
crates/contract/tests/backend_cuda_download_async.rs:134:fn download_async_calls_back_once_with_the_written_bytes() {
$ git grep -n "fn download_async_calls_back_once_with_the_same_bytes(" -- crates
crates/contract/tests/backend_cuda_device.rs:148:fn download_async_calls_back_once_with_the_same_bytes() {
crates/contract/tests/backend_metal_device.rs:534:fn download_async_calls_back_once_with_the_same_bytes() {
$ git grep -n "fn download_async_returns_before_a_gated_writer_finishes_and_delivers_after_the_gate_opens(" -- crates
crates/contract/tests/backend_cuda_download_async.rs:154:fn download_async_returns_before_a_gated_writer_finishes_and_delivers_after_the_gate_opens() {
$ git grep -n "fn a_wait_whose_sequence_completed_is_due_ready(" -- crates
crates/contract/src/backend_cuda.rs:28177:    fn a_wait_whose_sequence_completed_is_due_ready() {
$ git grep -n "fn a_pending_wait_is_kept_until_its_sequence_completes(" -- crates
crates/contract/src/backend_cuda.rs:28156:    fn a_pending_wait_is_kept_until_its_sequence_completes() {
$ git grep -n "fn a_wait_target_is_the_sequence_while_it_is_pending(" -- crates
crates/contract/src/backend_cuda.rs:28121:    fn a_wait_target_is_the_sequence_while_it_is_pending() {
$ git grep -n "fn download_async_beyond_the_length_calls_back_inside_the_call_with_invalid_argument(" -- crates
crates/contract/tests/backend_cuda_download_async.rs:184:fn download_async_beyond_the_length_calls_back_inside_the_call_with_invalid_argument() {
$ git grep -n "fn download_async_without_download_usage_calls_back_once_with_invalid_argument(" -- crates
crates/contract/src/backend_cuda.rs:12182:    fn download_async_without_download_usage_calls_back_once_with_invalid_argument() {
$ git grep -n "fn download_async_of_zero_length_calls_back_with_an_empty_vec(" -- crates
crates/contract/tests/backend_cuda_download_async.rs:211:fn download_async_of_zero_length_calls_back_with_an_empty_vec() {
$ git grep -n "fn download_async_with_an_empty_range_calls_back_once_with_empty_bytes(" -- crates
crates/contract/src/backend_cuda.rs:12206:    fn download_async_with_an_empty_range_calls_back_once_with_empty_bytes() {
$ git grep -n "fn upload_and_submit_are_rejected_while_a_read_back_waits(" -- crates
crates/contract/tests/backend_cuda_download_async.rs:254:fn upload_and_submit_are_rejected_while_a_read_back_waits() {
$ git grep -n "fn other_read_backs_of_a_buffer_under_download_blocking_are_not_rejected(" -- crates
crates/contract/src/backend_cuda.rs:12573:    fn other_read_backs_of_a_buffer_under_download_blocking_are_not_rejected() {
$ git grep -n "fn free_cancels_a_waiting_download_async_once_with_invalid_argument(" -- crates
crates/contract/src/backend_cuda.rs:12419:    fn free_cancels_a_waiting_download_async_once_with_invalid_argument() {
$ git grep -n "fn free_during_the_wait_calls_back_once_with_invalid_argument(" -- crates
crates/contract/tests/backend_cuda_download_async.rs:324:fn free_during_the_wait_calls_back_once_with_invalid_argument() {
$ git grep -n "fn free_after_a_loss_cancels_a_waiting_download_async_with_device_lost(" -- crates
crates/contract/src/backend_cuda.rs:12450:    fn free_after_a_loss_cancels_a_waiting_download_async_with_device_lost() {
$ git grep -n "fn free_inside_a_completion_callback_cancels_the_taken_read_back_once(" -- crates
crates/contract/src/backend_cuda.rs:12480:    fn free_inside_a_completion_callback_cancels_the_taken_read_back_once() {
$ git grep -n "fn taking_for_a_buffer_removes_only_that_buffers_waits(" -- crates
crates/contract/src/backend_cuda.rs:28236:    fn taking_for_a_buffer_removes_only_that_buffers_waits() {
$ git grep -n "fn a_wait_whose_sequence_failed_is_due_failed(" -- crates
crates/contract/src/backend_cuda.rs:28194:    fn a_wait_whose_sequence_failed_is_due_failed() {
$ git grep -n "fn a_failed_writer_gives_a_backend_failure_and_not_the_bytes(" -- crates
crates/contract/src/backend_cuda.rs:12762:    fn a_failed_writer_gives_a_backend_failure_and_not_the_bytes() {
$ git grep -n "fn a_wait_of_an_older_generation_is_due_lost(" -- crates
crates/contract/src/backend_cuda.rs:28211:    fn a_wait_of_an_older_generation_is_due_lost() {
$ git grep -n "fn download_async_after_a_loss_delivers_device_lost_once(" -- crates
crates/contract/src/backend_cuda.rs:12518:    fn download_async_after_a_loss_delivers_device_lost_once() {
$ git grep -n "fn a_simulated_loss_hands_device_lost_to_a_waiting_read_back_once(" -- crates
crates/contract/tests/backend_cuda_download_async.rs:354:fn a_simulated_loss_hands_device_lost_to_a_waiting_read_back_once() {
$ git grep -n "fn destroying_the_device_hands_device_lost_to_a_waiting_read_back_once(" -- crates
crates/contract/tests/backend_cuda_download_async.rs:388:fn destroying_the_device_hands_device_lost_to_a_waiting_read_back_once() {
$ git grep -n "fn taking_all_returns_every_wait_once(" -- crates
crates/contract/src/backend_cuda.rs:28272:    fn taking_all_returns_every_wait_once() {
$ git grep -n "fn dropping_the_device_after_the_gate_opens_hands_the_bytes_once(" -- crates
crates/contract/tests/backend_cuda_download_async.rs:414:fn dropping_the_device_after_the_gate_opens_hands_the_bytes_once() {
$ git grep -n "fn teardown_judges_each_wait_after_a_confirmed_sync(" -- crates
crates/contract/src/backend_cuda.rs:28291:    fn teardown_judges_each_wait_after_a_confirmed_sync() {
$ git grep -n "fn teardown_delivers_lost_without_a_confirmed_sync(" -- crates
crates/contract/src/backend_cuda.rs:28319:    fn teardown_delivers_lost_without_a_confirmed_sync() {
$ git grep -n "fn settled_on_drop_releases_only_when_confirmed(" -- crates
crates/contract/src/backend_cuda.rs:9497:    fn settled_on_drop_releases_only_when_confirmed() {
$ git grep -n "fn finish_parts_drops_in_order_then_unmarks_when_settled(" -- crates
crates/contract/src/backend_cuda.rs:9521:    fn finish_parts_drops_in_order_then_unmarks_when_settled() {
$ git grep -n "fn finish_parts_keeps_everything_and_the_mark_when_not_settled(" -- crates
crates/contract/src/backend_cuda.rs:9547:    fn finish_parts_keeps_everything_and_the_mark_when_not_settled() {
```

出力 (3)。

```text
$ cargo test -p fandhe-silicon-contract --features backend-cuda --lib readback_wait_tests
running 14 tests
test result: ok. 14 passed; 0 failed; 0 ignored; 0 measured; 440 filtered out; finished in 0.00s
$ cargo test -p fandhe-silicon-contract --features backend-cuda --lib readback_marks
running 2 tests
test result: ok. 2 passed; 0 failed; 0 ignored; 0 measured; 452 filtered out; finished in 0.00s
$ cargo test -p fandhe-silicon-contract --features backend-cuda --lib settled_on_drop
running 2 tests
test result: ok. 2 passed; 0 failed; 0 ignored; 0 measured; 452 filtered out; finished in 0.00s
$ cargo test -p fandhe-silicon-contract --features backend-cuda --lib finish_parts
running 2 tests
test result: ok. 2 passed; 0 failed; 0 ignored; 0 measured; 452 filtered out; finished in 0.00s
$ cargo test -p fandhe-silicon-contract --features backend-cuda,fault-injection,native-blocking-wait --test backend_cuda_download_async
running 9 tests
test result: ok. 0 passed; 0 failed; 9 ignored; 0 measured; 0 filtered out; finished in 0.00s
$ cargo test -p fandhe-silicon-contract --features backend-cuda --test backend_cuda_download_async_without_blocking_wait
running 2 tests
test result: ok. 0 passed; 0 failed; 2 ignored; 0 measured; 0 filtered out; finished in 0.00s
$ cargo test -p fandhe-silicon-contract --features backend-cuda,fault-injection,native-blocking-wait --lib readback_wait_device_tests
running 10 tests
test result: ok. 0 passed; 0 failed; 10 ignored; 0 measured; 611 filtered out; finished in 0.00s
$ cargo test -p fandhe-silicon-contract --features backend-cuda,fault-injection,native-blocking-wait --lib transfer_device_tests::download_async
running 2 tests
test result: ok. 0 passed; 0 failed; 2 ignored; 0 measured; 619 filtered out; finished in 0.00s
$ cargo test -p fandhe-silicon-contract --features backend-cuda --test backend_cuda_unsafe_count
running 1 test
test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.11s
```

出力 (4)。

```text
$ git diff --stat e3fb5541..15c208aa -- Cargo.lock deps-approved.toml Cargo.toml
$ git diff -U0 e3fb5541..15c208aa -- crates/contract/Cargo.toml | grep -c '^+[^+]'
9
$ git diff -U0 e3fb5541..15c208aa -- crates/contract/Cargo.toml | grep -c '^-[^-]'
0
$ git diff -U0 e3fb5541..15c208aa -- crates/contract/tests/backend_cuda_unsafe_count.rs | grep '^[+-][^+-]'
-            block: 8,
+            block: 9,
$ git show e3fb5541:crates/contract/src/backend_cuda.rs | grep -c unsafe
10
$ git show 15c208aa:crates/contract/src/backend_cuda.rs | grep -c unsafe
11
$ make deps-check; echo $?
0
```

出力 (5)。

```text
$ gh run view 49285591429 --json conclusion,headSha
{"conclusion":"success","headSha":"15c208aa325a13ed1bcf87b1c3daaf70502c8312"}
$ git merge-base --is-ancestor b22faf66 15c208aa; echo $?
0
      2 test a_simulated_loss_hands_device_lost_to_a_waiting_read_back_once ... ignored, requires a CUDA device
      2 test backend_cuda::readback_wait_device_tests::a_failed_writer_gives_a_backend_failure_and_not_the_bytes ... ignored, requires a CUDA device
      2 test backend_cuda::readback_wait_device_tests::freeing_a_buffer_under_download_blocking_holds_it_until_the_read_ends ... ignored, requires a CUDA device
      2 test backend_cuda::readback_wait_device_tests::other_operations_do_not_wait_for_a_download_blocking_in_progress ... ignored, requires a CUDA device
      2 test backend_cuda::readback_wait_device_tests::other_read_backs_of_a_buffer_under_download_blocking_are_not_rejected ... ignored, requires a CUDA device
      2 test backend_cuda::transfer_device_tests::download_async_with_an_empty_range_calls_back_once_with_empty_bytes ... ignored, requires a CUDA device
      2 test backend_cuda::transfer_device_tests::download_async_without_download_usage_calls_back_once_with_invalid_argument ... ignored, requires a CUDA device
      2 test destroying_the_device_hands_device_lost_to_a_waiting_read_back_once ... ignored, requires a CUDA device
      2 test download_async_calls_back_once_with_the_written_bytes ... ignored, requires a CUDA device
      4 test download_async_calls_back_once_without_native_blocking_wait ... ignored, requires a CUDA device
      2 test download_async_returns_before_a_gated_writer_finishes_and_delivers_after_the_gate_opens ... ignored, requires a CUDA device
      2 test dropping_the_device_after_the_gate_opens_hands_the_bytes_once ... ignored, requires a CUDA device
      2 test free_during_the_wait_calls_back_once_with_invalid_argument ... ignored, requires a CUDA device
      2 test upload_and_submit_are_rejected_while_a_read_back_waits ... ignored, requires a CUDA device
```
