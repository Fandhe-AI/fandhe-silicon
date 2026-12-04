# CUDA の背後実装の確保の上限と模擬の OOM の後の継続の試験（TASK-341）の所在と本リポの現状

TASK-341 の作業のうち、CUDA の背後実装の確保の上限の device の要る試験と、模擬の OOM の後の継続の device の要る試験の所在と、本リポで観測できる事実を置く。
spec の本文は転記しない（[spec-confidentiality](../.claude/rules/spec-confidentiality.md)）。

## 記録の所在

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-341。ポインタのみ）。内容・理由・経緯は本書に置かない。

## 所在

| 項目 | 事実 | 確かめ方 |
| ---- | ---- | -------- |
| 実装のファイル | `crates/contract/src/backend_cuda.rs` | 同左 |
| 確保の上限の検査 | `allocate` が共通の `validate_allocation_size` を呼ぶ。再利用の一覧と確保の手順は [cuda-buffer-pool](cuda-buffer-pool.md) | `git grep -n -F "validate_allocation_size(byte_len, self.limits.max_buffer_bytes)?;" -- crates/contract/src/backend_cuda.rs` |
| メモリ不足の写し方 | `allocation_failure` が、driver のメモリ不足の値を `AllocationFailed { requested_bytes }` にする。device に触らない試験は `driver_failures_carry_the_call_name_and_the_debug_text` | `git grep -n "allocation_failure" -- crates/contract/src/backend_cuda.rs` |
| 確保の回数 | `CudaDevice` の欄 `native_allocation_calls` と、試験専用の口 `test_native_allocation_calls`（どちらも `#[cfg(test)]`。製品のビルドには無い）。試験が照らすのは、上限で拒んだ `allocate`・再利用の一覧から取り出した `allocate`・デコレータが失敗を返した確保では増えず、新しいバッファを作った `allocate` で 1 増えること | `git grep -n "native_allocation_calls" -- crates/contract/src/backend_cuda.rs` |
| 故障の差し込み | `crates/core/src/fault/decorator.rs` の `FaultInjecting`・`FaultScript::AllocationFails`（`allocate_with`） | `git grep -n "AllocationFails" -- crates/core/src/fault/decorator.rs` |
| 試験 | `backend_cuda.rs` の `allocate_limit_device_tests`・`oom_device_tests` | 下の「確かめ方」 |

## 上限の確保の device の要る試験（2/6・3/6）

device に触る試験で、どれも `#[ignore = "requires a CUDA device"]` を付ける。device は `open_device` で作った具体型で、`max_buffer_bytes` を 1 MiB（1,048,576 バイト）に下げる。捕捉した上限が 1 MiB より小さい device では、上限を書き換えずに失敗する。

| 試験 | 呼ぶ口 | 照らす値 |
| ---- | ------ | -------- |
| `one_byte_over_the_limit_is_rejected_without_the_native_call` | 上限 + 1 バイトの `allocate` | `limits().max_buffer_bytes` と `CommandQueue::max_buffer_bytes` は 1,048,576。`allocate` は共通の `validate_allocation_size` の拒否の値（`InvalidArgument`）。確保の回数は 0。バッファの表・再利用の一覧・解放の保留は 0 件 |
| `a_rejected_allocation_leaves_the_next_one_at_the_limit_working` | 上限 + 1 バイトの `allocate` を 2 回と、上限ちょうどの `allocate` を 1 回 | 上限 + 1 バイトの 2 回は上の `InvalidArgument` で、確保の回数は 0。上限ちょうどの確保は `Ok` で、`size()` は 1,048,576、確保の回数は 1、バッファの表は 1 件・再利用の一覧と解放の保留は 0 件 |

| 項目 | 値 |
| ---- | -- |
| module | `allocate_limit_device_tests`（`crates/contract/src/backend_cuda.rs`） |
| `cfg` | `#[cfg(test)]` |

## 模擬の OOM の後の継続の device の要る試験（4/6・5/6）

デコレータの層で失敗を差し込む試験で、device の確保の失敗の経路は通らない（`AllocationFails` のデコレータは内側の device を呼ばずに `AllocationFailed` を返す）。

device に触る試験で、`#[ignore = "requires a CUDA device"]` を付ける。device は `open_device` で作った具体型で、故障の差し込みのデコレータ `FaultInjecting` を 2 つかぶせる（筋書きが `PassThrough` のものと `AllocationFails` のもの）。確保はどれも 16 バイトで、デコレータの `allocate_with` 越しに呼ぶ。投入は `PassThrough` の `submit_with` 越しに呼ぶ。`wait_blocking` は 5 秒の上限つきで呼ぶ。

`oom_device_tests` の `the_third_allocation_fails_and_the_device_keeps_working`。表の「4 つの数」は (解放の保留の件数, 再利用の一覧から取り出した回数, 再利用の一覧の件数, 確保の回数)。

| 順 | 呼ぶ口 | 照らす値 |
| -- | ------ | -------- |
| 1 | `PassThrough` 越しに 1 回目の確保をする | 4 つの数は (0, 0, 0, 1) |
| 2 | 1 回目のバッファを `free` し、stream を同期する | 4 つの数は (0, 0, 1, 1) |
| 3 | `PassThrough` 越しに 2 回目の確保をする | 4 つの数は (0, 1, 0, 1) |
| 4 | `AllocationFails` 越しに 3 回目の確保をする | `AllocationFailed { requested_bytes: 16 }`。4 つの数は 3 と同じ |
| 5 | `PassThrough` 越しに 4 回目の確保をする | `Ok` で、`size()` は 16。4 つの数は (0, 1, 0, 2) |
| 6 | 2 回目のバッファに 0 から 15 の並びを `upload` し、2 回目から 4 回目へのコピーを 1 つ持つ投入をして、`wait_blocking`・`poll`・`download_blocking` を呼ぶ | `wait_blocking` は `Ok(())`、`poll` は `Complete`、4 回目のバッファの読み戻しは 0 から 15 の並びと一致する。`PassThrough` の `submit_call_count()` は 1、`AllocationFails` の `submit_call_count()` は 0 |

| 項目 | 値 |
| ---- | -- |
| module | `oom_device_tests`（`crates/contract/src/backend_cuda.rs`） |
| `cfg` | `#[cfg(all(test, feature = "native-blocking-wait", feature = "fault-injection"))]` |

## 確かめ方

```bash
cargo test -p fandhe-silicon-contract --features backend-cuda --lib backend_cuda::allocate_limit_device_tests
cargo test -p fandhe-silicon-contract --features backend-cuda,fault-injection,native-blocking-wait --lib backend_cuda::oom_device_tests
cargo test -p fandhe-silicon-contract --test backend_cuda_unsafe_count
```

device の無い環境では、1 本目は 2 件、2 本目は 1 件が `ignored` と数えられる。device のある環境では `-- --ignored` を付けて流す。

## 段

| 段 | 内容 | Issue |
| -- | ---- | ----- |
| 2/6・3/6 | 上限の確保の device の要る試験を ignore 付きで足す | #4438・#4439 |
| 4/6・5/6 | 模擬の OOM の後の継続の device の要る試験を ignore 付きで足す | #4440・#4441 |
