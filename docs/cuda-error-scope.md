# CUDA の device でのエラーの範囲の試験（TASK-1453）の所在と本リポの現状

TASK-1453 の作業のうち、CUDA の背後実装の device が返すエラーがエラーの範囲（`ErrorScope`）へ写ることを照らす試験の所在と、本リポで観測できる事実を置く。
spec の本文は転記しない（[spec-confidentiality](../.claude/rules/spec-confidentiality.md)）。

## 記録の所在

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-1453。ポインタのみ）。内容・理由・経緯は本書に置かない。

## 所在

| 項目 | 事実 | 確かめ方 |
| ---- | ---- | -------- |
| 試験のファイル | `crates/contract/src/backend_cuda.rs` | 同左 |
| device に触らない試験の module | `error_scope_tests` | `git grep -n -F "mod error_scope_tests" -- crates/contract/src/backend_cuda.rs` |
| device に触る試験の module | `error_scope_device_tests` | `git grep -n -F "mod error_scope_device_tests" -- crates/contract/src/backend_cuda.rs` |
| 3 種類の範囲を開いて閉じる補助 | `caught`。戻り値と、3 つの範囲が閉じたときの値・数えた残りの件数を返す | `git grep -n -F "fn caught<" -- crates/contract/src/backend_cuda.rs` |
| 包んだ device の中の具体型への道 | `concrete`。結果の差し替えとロストの通知の登録だけに使う | `git grep -n -F "fn concrete(" -- crates/contract/src/backend_cuda.rs` |
| 範囲の部品 | [error-scope-capture](error-scope-capture.md)・[error-scope-device](error-scope-device.md) | 同左 |
| sticky error の判定 | [cuda-sticky-error](cuda-sticky-error.md) | 同左 |

## 試験（2/4）

試験は `request_device` が返す包んだ device から始め、操作は `memory()`・`queue()` から呼ぶ。範囲に入るのは、包みを通った呼び出しが返した `Err` の複製である。

| 操作 | 返る値 | 捕捉する範囲 |
| ---- | ------ | ------------ |
| 長さ 0 の `allocate` | `InvalidArgument` | `Validation` |
| バッファの終端を越える `upload` | `InvalidArgument` | `Validation` |
| 別の device が確保したバッファへの `upload` | `DeviceMismatch` | `Validation` |
| `alloc_zeros` の結果を `CUDA_ERROR_OUT_OF_MEMORY` に差し替えた後の `allocate(64, ..)` | `AllocationFailed { requested_bytes: 64 }` | `OutOfMemory` |
| `record_event` の結果を `CUDA_ERROR_INVALID_VALUE` に差し替えた後の空の投入 | `BackendFailure { op: "record_event", backend: Cuda, .. }` | `Internal` |
| `record_event` の結果を `CUDA_ERROR_LAUNCH_FAILED` に差し替えた後の空の投入 | `DeviceLost { generation }`（移した後の世代） | どれも捕捉しない。ロストの通知が 1 回 |

結果の差し替えは試験のビルドの差し替えで、呼び出しの後に結果だけを置き換える。

| 試験 | 照らす値 |
| ---- | -------- |
| `error_scope_tests::driver_failures_map_to_the_filter_of_their_kind` | `allocation_failure` の値が `AllocationFailed { requested_bytes: 64 }` で `ErrorFilter::of` が `OutOfMemory`。`backend_failure` の値が `BackendFailure` で `Internal`。device に触らない |
| `error_scope_device_tests::rejected_calls_are_captured_by_the_validation_scope` | 上の `Validation` の 3 行を 1 行ずつ新しい範囲で照らし、範囲の値が戻り値と等しく、ほかの 2 つの範囲は `None`。続けて 2 件起こすと範囲の値は最初の 1 件で、`suppressed_count` は 1 |
| `error_scope_device_tests::a_failed_allocation_is_captured_by_the_out_of_memory_scope` | 戻り値と `OutOfMemory` の範囲が同じ値。ほかの 2 つは `None`。差し替えの無い次の `allocate` は通る |
| `error_scope_device_tests::a_failed_driver_call_is_captured_by_the_internal_scope` | 戻り値と `Internal` の範囲が同じ値で、`op` は `record_event`。ほかの 2 つは `None`。世代は変わらず、次の空の投入の `wait_blocking` は `Ok(())` |
| `error_scope_device_tests::a_sticky_error_is_reported_as_lost_and_enters_no_scope` | 戻り値が `DeviceLost { generation: generation() }` で、世代は前より大きい。3 つの範囲はどれも `(None, 0)`。ロストの通知は 1 回で、理由は `CUDA_ERROR_LAUNCH_FAILED` の値。`take_uncaptured_errors()` は空 |
| `error_scope_device_tests::errors_outside_a_scope_are_only_returned` | 範囲を開く前と閉じた後に起こしたエラーは戻り値だけで返り、間に開いた範囲は `None`。保持は空で、登録した通知の関数は 0 回 |

| 置き場 | cfg・feature | `#[ignore]` | 本体の上限 |
| ------ | ------------ | ----------- | ---------- |
| `error_scope_tests` | `test` | 付けない | なし |
| `error_scope_device_tests` | `test`・`fault-injection`・`native-blocking-wait` | 5 本とも `requires a CUDA device` | 60 秒（別のスレッドで流す） |

## 確かめ方

```sh
cargo test -p fandhe-silicon-contract --features backend-cuda --lib backend_cuda::error_scope_tests
cargo test -p fandhe-silicon-contract --features backend-cuda,fault-injection,native-blocking-wait --lib backend_cuda::error_scope_device_tests
```

1 行目は 1 件が通り、2 行目は 5 件が `ignored` になる。
