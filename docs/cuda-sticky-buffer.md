# CUDA の背後実装の sticky error の差し込みの後のバッファの操作の試験の対応（TASK-564）の所在と本リポの現状

TASK-564 の作業のうち、CUDA の背後実装で、試験のビルドの差し替えで driver の結果に sticky error を差し込んで device をロストへ移した後のバッファの操作を照らす試験の所在と、本リポで観測できる事実を置く。
spec の本文は転記しない（[spec-confidentiality](../.claude/rules/spec-confidentiality.md)）。

## 記録の所在

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-564。ポインタのみ）。内容・理由・経緯は本書に置かない。

## 所在

| 項目 | 事実 | 確かめ方 |
| ---- | ---- | -------- |
| 実装のファイル | `crates/contract/src/backend_cuda.rs` | `git grep -n -F "mod sticky_buffer_device_tests" -- crates/contract/src/backend_cuda.rs` |
| 差し込みの口 | `struct DriverInjection` の `arm`。`#[cfg(test)]` のビルドだけ | `git grep -n -F "fn arm(" -- crates/contract/src/backend_cuda.rs` |
| ロストへ移す所 | `enter_lost_if_sticky`。判定と理由は [cuda-sticky-error](cuda-sticky-error.md) | `git grep -n -F "fn enter_lost_if_sticky" -- crates/contract/src/backend_cuda.rs` |
| `free` と解放の保留 | `impl MemoryOps for CudaDevice` の `free`・`pending_release_count`、関数 `hold_or_release` | `git grep -n -F "fn hold_or_release" -- crates/contract/src/backend_cuda.rs` |
| 保留の回収 | `release_finished` と、それを呼ぶ `poll` | `git grep -n -F "fn release_finished" -- crates/contract/src/backend_cuda.rs` |
| 門 | `arm_gate`・`open_gate` | `git grep -n -F "fn arm_gate" -- crates/contract/src/backend_cuda.rs` |
| 作り直し | `CudaDeviceProvider` の `request` | `git grep -n -F "fn request(" -- crates/contract/src/backend_cuda.rs` |
| 通知の理由 | `sticky_lost_reason` | `git grep -n -F "fn sticky_lost_reason" -- crates/contract/src/backend_cuda.rs` |

## 試験の置き場

| 置き場 | cfg・feature | `#[ignore]` |
| ------ | ------------ | ----------- |
| `crates/contract/src/backend_cuda.rs` の `sticky_error_device_tests` | `test`・`fault-injection`・`native-blocking-wait`（module は `backend-cuda` の下） | `requires a CUDA device` |
| 同ファイルの `sticky_buffer_device_tests` | 同上 | 同上 |

どの試験も本体を別のスレッドで流し、60 秒以内に終わらなければ失敗とする。

## 試験と入力の対応

| 入力 | 入口 | 試験 | 期待の値 |
| ---- | ---- | ---- | -------- |
| 差し込みの前に確保した `h` を、`submit` の `record_event` に `CUDA_ERROR_LAUNCH_FAILED` を差し込んでロストへ移した後に使う | `upload`・`download_blocking`（同じ試験で `allocate`・`create_pipeline`・`submit`・`wait_blocking`・`poll`・`on_complete` も） | `backend_cuda.rs` の `sticky_error_device_tests::after_a_sticky_error_every_operation_returns_device_lost` | 2 回繰り返してもどれも移した後の世代の `DeviceLost { generation }`（`poll` は `Lost`）。世代は動かず、通知の列は `CUDA_ERROR_LAUNCH_FAILED` の理由の 1 件 |
| 3 つ確保して 1 つ目に書き、`arm_gate` の後に 1 つ目から 2 つ目へのコピーを投入して門で止め、`record_event` に `CUDA_ERROR_ILLEGAL_ADDRESS` を差し込んだ空の `submit` でロストへ移した後に `free` する | `free`・`pending_release_count`・`poll`・`open_gate` | `sticky_buffer_device_tests::a_buffer_freed_after_a_sticky_error_is_held_until_its_submission_is_confirmed` | 空の `submit` は `DeviceLost { generation }` で、世代は前より大きい。ロストの直後の数は `Some(0)`。投入に使っていない 3 つ目の `free` の後も `Some(0)`。1 つ目・2 つ目の `free` の後は `Some(2)`。ロストの前の印の写しの `poll` は `Lost` で、数は `Some(2)` のまま。`open_gate` の後の `poll` はどの回も `Lost` で、数は 10 秒より前に `Some(0)`。通知の列は `sticky_lost_reason(CUDA_ERROR_ILLEGAL_ADDRESS)` の 1 件 |
| 同じ差し込みでロストへ移した後、(i) ロストした device を残したまま、(ii) 別の device をロストへ移して破棄（`drop`）した後に、`CudaDeviceProvider::request`（`ComputeOnly`・`ProductIndependent`）で作る | `request`・`allocate`・`upload`・`download_blocking` | `sticky_buffer_device_tests::a_device_requested_after_a_sticky_error_round_trips_a_buffer` | 作った device の世代はロストした device の世代より大きい。64 バイトの並びの往復で読み戻した値は書いた値と同じで、往復の後も世代は作った時の値。(i) ではロストした device の `allocate` は同じ世代の `DeviceLost` で、その世代は変わらず、通知は 1 件のまま |

試験が照らすのは、作り直した device で往復が通ることまでで、差し込みが実際のコンテキストの復旧を保証するかは照らさない。

## 確かめ方

```bash
cargo test -p fandhe-silicon-contract --features backend-cuda,fault-injection,native-blocking-wait --lib backend_cuda::sticky_buffer_device_tests
cargo test -p fandhe-silicon-contract --features backend-cuda,fault-injection,native-blocking-wait --lib backend_cuda::sticky_error_device_tests::after_a_sticky_error_every_operation_returns_device_lost
cargo clippy -p fandhe-silicon-contract --all-targets --features backend-cuda,fault-injection,native-blocking-wait -- -D warnings
```

device の要る試験は `ignored` と数えられる。
