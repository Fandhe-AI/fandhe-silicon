# CUDA の背後実装の誤りの後・ロストの後・実行時エラーの後の継続（TASK-294）の所在と、本リポの現状の事実

TASK-294 の作業のうち、CUDA の背後実装が呼び出しの誤り・模擬のロスト・差し込んだ実行時エラーの後も使い続けられることを照らす試験の所在と、本リポで観測できる事実を置く。
spec の本文は転記しない（[spec-confidentiality](../.claude/rules/spec-confidentiality.md)）。

## 記録の所在

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-294。ポインタのみ）。内容・理由・経緯は本書に置かない。

## 所在

| 項目 | 事実 | 確かめ方 |
| ---- | ---- | -------- |
| 実装のファイル | `crates/contract/src/backend_cuda.rs` | 同左 |
| 試験の module | `recovery_device_tests`・`recovery_after_loss_device_tests` | `git grep -n -F -e "mod recovery_device_tests" -e "mod recovery_after_loss_device_tests" -- crates/contract/src/backend_cuda.rs` |
| 試験専用の値を返す関数 | `generation`・`test_native_allocation_calls`・`test_pool_len`・`pending_release_count`。同じファイルの中の試験からだけ呼べる | `git grep -n -F -e "fn test_native_allocation_calls(" -e "fn test_pool_len(" -e "fn pending_release_count(" -- crates/contract/src/backend_cuda.rs` |
| 同じ形の統合試験 | 実行時エラーの差し込みと、ロストの後の `request` の往復 | `git grep -n -F -e "FaultScript::RuntimeError" -e "CudaDeviceProvider::request" -- crates/contract/tests/backend_cuda_completion_failures.rs crates/contract/tests/backend_cuda_device_lost.rs` |

## device の要る試験（1/3）

どの試験も CUDA の device に触るので `#[ignore = "requires a CUDA device"]` を付け、通常の確認では走らず `ignored` になる。どの試験も本体を別のスレッドで流し、30 秒以内に終わらなければ失敗とする。

| 試験 | 呼ぶ口 | 照らす値 |
| ---- | ------ | -------- |
| `a_call_error_is_repeated_identically_and_leaves_the_counters_unchanged` | `allocate(0, ..)`・`upload` を `UPLOAD` の無い用途へ・`download_blocking` を `DOWNLOAD` の無い用途へ・投入していない device への `wait_blocking`・`create_pipeline` に `Msl` | どの誤りも 2 回続けて同じ `Err` を返す。`allocate(0, ..)` は `InvalidArgument("allocation length must not be zero")`、`upload`・`download_blocking` は口の名前で始まる `InvalidArgument`、`wait_blocking` は `InvalidArgument("wait_blocking: sequence 1 was not returned by submit on this device (last returned: 0)")`、`Msl` は `ArtifactRejected { kind: "unsupported-input", .. }`。世代・確保の呼び出し数・再利用の一覧の件数・`pending_release_count` の値は誤りの前後で同じで、その後の確保・upload・download の往復が同じバイトを返す |
| `an_injected_runtime_error_does_not_lose_the_device_and_the_next_submission_works` | `FaultInjecting` に `FaultScript::RuntimeError` をかぶせた `poll_ex_with`・`poll_with`・`wait_blocking_with` | `CompletionStateEx::RuntimeError`・`CompletionState::Lost`・`BackendFailure { op: "wait_blocking", backend: Cuda, detail: "injected" }`。内側の device の世代は変わらず、かぶせない `wait_blocking` は `Ok(())`、`poll_ex` は `Complete`、続けた投入と往復も通る |
| `after_a_simulated_loss_a_re_requested_device_round_trips_and_the_lost_callback_fires_once` | `HookFault::DeviceLost`・`open_device` | 通知が `Unrecoverable("injected loss")` で 1 回だけ届く。作り直した device の世代は古い device より大きく、往復と空の記録先の `submit`・`wait_blocking` が通る。古い device の `allocate` は `DeviceLost { generation }` で、通知は 1 回のまま |

| 置き場 | cfg・feature |
| ------ | ------------ |
| `crates/contract/src/backend_cuda.rs` の `recovery_device_tests` | `test`・`fault-injection`・`native-blocking-wait` |

## device の要る試験（2/3）

どの試験も CUDA の device に触るので `#[ignore = "requires a CUDA device"]` を付け、通常の確認では走らず `ignored` になる。どの試験も本体を別のスレッドで流し、30 秒以内に終わらなければ失敗とする。

| 試験 | 呼ぶ口 | 照らす値 |
| ---- | ------ | -------- |
| `a_lost_device_invalidates_its_buffers_and_a_new_context_has_a_higher_generation` | `HookFault::DeviceLost`・`free`・`allocate`・`submit`・`open_device` | ロストの後の `free` は、投入に使っていないバッファを再利用の一覧へ 1 件足し、`pending_release_count` は `Some(0)` のまま。古い device の `allocate`・`submit` は `DeviceLost { generation }`（古い device の世代）。作り直した device の世代は古い device より大きく、往復が通る。古い device は失われたまま |
| `a_second_loss_of_the_old_device_does_not_affect_the_new_device` | `HookFault::DeviceLost` を古い device へ 2 度・`set_lost_callback` | 古い device の通知は 1 件のまま。作り直した device の世代は変わらず、往復が通り、その通知は届かない |
| `buffers_of_the_old_device_are_rejected_by_the_new_device` | 古い device のハンドルを作り直した device の `upload` へ | `Err(ContractError::DeviceMismatch)`。作り直した device の `id` は古い device と異なり、再利用の一覧の件数と `pending_release_count` は変わらない |

| 置き場 | cfg・feature |
| ------ | ------------ |
| `crates/contract/src/backend_cuda.rs` の `recovery_after_loss_device_tests` | `test`・`fault-injection`・`native-blocking-wait` |

## 確かめ方

```sh
cargo test -p fandhe-silicon-contract --features backend-cuda,fault-injection,native-blocking-wait --lib backend_cuda::recovery_device_tests
cargo test -p fandhe-silicon-contract --features backend-cuda,fault-injection,native-blocking-wait --lib backend_cuda::recovery_after_loss_device_tests
```

CUDA の device の無い環境では どちらの module も 3 件が `ignored` と数えられる。

## 段

| 段 | Issue |
| -- | ----- |
| 1/3 | `#4170` |
| 2/3 | `#4171` |
| 3/3 | `#4172` |

## 完了の条件の確かめ（3/3）

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-294。ポインタのみ）。以下は時点のコミットに ref を付けて流したコマンドと出力。

### 時点のコミット

```text
2c8080817e0c303fe6f602dfac72018def09e2dc
```

### 試験の名前

device の要る試験 6 本。

```sh
git grep -n -F -e "fn a_call_error_is_repeated_identically_and_leaves_the_counters_unchanged(" -e "fn an_injected_runtime_error_does_not_lose_the_device_and_the_next_submission_works(" -e "fn after_a_simulated_loss_a_re_requested_device_round_trips_and_the_lost_callback_fires_once(" -e "fn a_lost_device_invalidates_its_buffers_and_a_new_context_has_a_higher_generation(" -e "fn a_second_loss_of_the_old_device_does_not_affect_the_new_device(" -e "fn buffers_of_the_old_device_are_rejected_by_the_new_device(" 2c808081 -- crates/contract/src/backend_cuda.rs
```

```text
2c808081:crates/contract/src/backend_cuda.rs:19404:    fn a_call_error_is_repeated_identically_and_leaves_the_counters_unchanged() {
2c808081:crates/contract/src/backend_cuda.rs:19486:    fn an_injected_runtime_error_does_not_lose_the_device_and_the_next_submission_works() {
2c808081:crates/contract/src/backend_cuda.rs:19527:    fn after_a_simulated_loss_a_re_requested_device_round_trips_and_the_lost_callback_fires_once() {
2c808081:crates/contract/src/backend_cuda.rs:19645:    fn a_lost_device_invalidates_its_buffers_and_a_new_context_has_a_higher_generation() {
2c808081:crates/contract/src/backend_cuda.rs:19673:    fn a_second_loss_of_the_old_device_does_not_affect_the_new_device() {
2c808081:crates/contract/src/backend_cuda.rs:19703:    fn buffers_of_the_old_device_are_rejected_by_the_new_device() {
```

### ignore の数

1/3 の前の main（`22d3328e`）と 2/3 のマージ（`2c808081`）で、同じコマンドを流した。

```sh
git grep -c -F '#[ignore = "requires a CUDA device"]' 22d3328e -- crates/contract/src/backend_cuda.rs
git grep -c -F '#[ignore = "requires a CUDA device"]' 2c808081 -- crates/contract/src/backend_cuda.rs
```

```text
22d3328e:crates/contract/src/backend_cuda.rs:156
2c808081:crates/contract/src/backend_cuda.rs:162
```

device の無い CI（main の push の run `47647981937` のジョブ `make verify (fmt + clippy + test)` のステップ `make verify`）のログでは、6 本が次の行で数えられた。

```text
test backend_cuda::recovery_after_loss_device_tests::a_lost_device_invalidates_its_buffers_and_a_new_context_has_a_higher_generation ... ignored, requires a CUDA device
test backend_cuda::recovery_after_loss_device_tests::a_second_loss_of_the_old_device_does_not_affect_the_new_device ... ignored, requires a CUDA device
test backend_cuda::recovery_after_loss_device_tests::buffers_of_the_old_device_are_rejected_by_the_new_device ... ignored, requires a CUDA device
test backend_cuda::recovery_device_tests::a_call_error_is_repeated_identically_and_leaves_the_counters_unchanged ... ignored, requires a CUDA device
test backend_cuda::recovery_device_tests::after_a_simulated_loss_a_re_requested_device_round_trips_and_the_lost_callback_fires_once ... ignored, requires a CUDA device
test backend_cuda::recovery_device_tests::an_injected_runtime_error_does_not_lose_the_device_and_the_next_submission_works ... ignored, requires a CUDA device
```

### 個数の試験と依存の記録の差

個数の試験のファイル（glob）と依存の記録に、1/3 の前の main から 2/3 のマージまでの差は無い。

```sh
git diff --stat 22d3328e 2c808081 -- ':(glob)crates/contract/tests/backend_cuda_*_count.rs' Cargo.lock deps-approved.toml
```

出力は空。変更ファイルは段ごとに次のとおり（`5f62ac79` は 1/3 のマージで、その親 `5f62ac79^` は上の `22d3328e`。`2c808081` は 2/3 のマージ）。

```sh
git diff --name-only 5f62ac79^ 5f62ac79
```

```text
CLAUDE.md
README.md
crates/contract/src/backend_cuda.rs
docs/cuda-recovery.md
```

```sh
git diff --name-only 2c808081^ 2c808081
```

```text
CLAUDE.md
README.md
crates/contract/src/backend_cuda.rs
docs/cuda-recovery.md
```

### CI の run

```sh
gh run view 47647981937 -R Fandhe-AI/fandhe-silicon --json conclusion,headSha
```

```json
{"conclusion":"success","headSha":"2c8080817e0c303fe6f602dfac72018def09e2dc"}
```
