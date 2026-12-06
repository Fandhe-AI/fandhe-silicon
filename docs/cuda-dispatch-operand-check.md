# CUDA の背後実装の dispatch の宣言の照らしの device の要る試験（TASK-459）の所在と本リポの現状

TASK-459 の作業のうち、CUDA の device の上で `CommandQueue::dispatch_checked` の既定の本体が容量の足りない束縛と上限を超える宣言を拒む試験の所在と、本リポで観測できる事実を置く。
spec の本文は転記しない（[spec-confidentiality](../.claude/rules/spec-confidentiality.md)）。

## 記録の所在

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-459。ポインタのみ）。内容・理由・経緯は本書に置かない。

## 所在

| 項目 | 事実 |
| ---- | ---- |
| 既定の本体 | `crates/core/src/execution/submit.rs` の `CommandQueue::dispatch_checked`。CUDA の背後実装は上書きしない（[dispatch-checked-default.md](dispatch-checked-default.md)・[dispatch-operand-check.md](dispatch-operand-check.md)） |
| 文言 | `C4: slot {slot}: required bytes ({req}) exceed remaining buffer capacity ({remaining})`・`C8: slot {slot}: required bytes ({req}) exceed max_buffer_bytes ({max})` |
| CUDA の上限 | `crates/contract/src/backend_cuda.rs` の `max_buffer_bytes` |
| 試験のファイル | `crates/contract/src/cuda_dispatch_checked_device_tests.rs` の `device` module |
| feature | `backend-cuda`・`native-blocking-wait`・`test-support` |
| `#[ignore]` | `requires a CUDA device` |

関連: [cuda-dispatch-checked.md](cuda-dispatch-checked.md)。

## 試験（1/3）

どの試験も、正しい GEMM の宣言で作ったパイプラインと、slot 0 が 16 バイトの束縛を使う。違反の宣言は `dispatch_checked` にだけ渡す。

| 試験 | 呼ぶ口 | 入力 | 照らす値 |
| ---- | ------ | ---- | -------- |
| `operand_c4_rejects_a_binding_smaller_than_the_declared_bytes` | `create_pipeline_checked`（`CudaC` の GEMM）・`allocate`・包み越しと包まない `dispatch_checked`・`submit`・`wait_blocking`（10 秒まで）・`free` | slot 0 の宣言を `F32` の `[100]`（400 バイト）にする | `InvalidArgument` の全文 `C4: slot 0: required bytes (400) exceed remaining buffer capacity (16)`、`dispatch_ex` の数 0、包まない queue の戻りと等しい。陽性対照は数 1 と完了 |
| `operand_c8_rejects_a_declaration_one_byte_over_max_buffer_bytes` | 同上 | slot 0 の宣言を `Bool` の `[max_buffer_bytes + 1]` にする | `InvalidArgument` の全文 `C8: slot 0: required bytes (max_buffer_bytes + 1) exceed max_buffer_bytes (max_buffer_bytes)`、数 0。陽性対照は数 1 と完了 |
| `operand_c8_accepts_a_declaration_of_exactly_max_buffer_bytes_and_c4_stops_it` | 同上 | slot 0 の宣言を `Bool` の `[max_buffer_bytes]` にする | `InvalidArgument` の全文 `C4: slot 0: required bytes (max_buffer_bytes) exceed remaining buffer capacity (16)`、数 0。上限ちょうどの宣言は C8 を通り、容量 16 バイトの束縛のため C4 で止まる。陽性対照は数 1 と完了 |

## 確かめ方

```sh
cargo test -p fandhe-silicon-contract --features backend-cuda,native-blocking-wait,test-support --lib cuda_dispatch_checked_device_tests
cargo clippy -p fandhe-silicon-contract --all-targets --features backend-cuda,native-blocking-wait,test-support -- -D warnings
```

device に触らない 2 件が通り、8 件が ignored になる。

## 段

| 段 | 内容 | Issue |
| -- | ---- | ----- |
| 1/3 | 容量不足の C4 と上限の C8 の試験 | #4861 |
