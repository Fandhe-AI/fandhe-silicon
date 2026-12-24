# CUDA の背後実装の `dispatch_checked` の宣言の照らしと `dispatch_ex` の呼び出しの数の試験（TASK-533）の所在と本リポの現状

TASK-533 の作業のうち、CUDA の device の上で、違反の宣言が `InvalidArgument` で返り、そのとき `dispatch_ex` が 1 回も呼ばれないことを数える試験の所在と、本リポで観測できる事実を置く。
spec の本文は転記しない（[spec-confidentiality](../.claude/rules/spec-confidentiality.md)）。

## 記録の所在

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-533。ポインタのみ）。内容・理由・経緯は本書に置かない。

## 所在

| 項目 | 事実 | 確かめ方 |
| ---- | ---- | -------- |
| 既定の本体 | `crates/core/src/execution/submit.rs` の `CommandQueue::dispatch_checked`。宣言を照らし、通ったときだけ `dispatch_ex` を 1 回呼ぶ（[dispatch-checked-default](dispatch-checked-default.md)） | 同左 |
| 照らしの文言 | `crates/core/src/execution/dispatch_check.rs`（先頭は `C4:`〜`C8:`） | [dispatch-operand-check](dispatch-operand-check.md) |
| CUDA の上限とパイプラインの生成 | `crates/contract/src/backend_cuda.rs` の `max_buffer_bytes` と `create_pipeline_checked`。`dispatch_checked` は上書きしない | 下の「試験（1/2）」の `the_cuda_backend_does_not_override_dispatch_checked` |
| 試験 | `crates/contract/src/cuda_dispatch_checked_device_tests.rs`（契約の crate の単体試験のビルドの中の module） | 下の「試験（1/2）」 |

## 試験（1/2）

module は `crates/contract/src/lib.rs` で、単体試験のビルドの `backend-cuda`・`native-blocking-wait`・`test-support` の feature の組で有効になる。

数える包み `CountingQueue` は、内側の `&dyn CommandQueue` へ口を渡し、`dispatch_ex` だけ呼び出しを数えてから渡す。`dispatch_checked` は上書きしないので、既定の本体が検査を通したときに呼ぶ `dispatch_ex` だけが数になる。

device に触らない試験（`pure_tests`）:

| 試験 | 照らす値 |
| ---- | -------- |
| `counting_queue_counts_dispatch_ex_reached_through_the_default_body` | 偽の queue を包む。拒まれる宣言は包みの数 0・偽の数 0、通る宣言は 1・1、続けて 2 回通すと 2・2 |
| `the_cuda_backend_does_not_override_dispatch_checked` | `backend_cuda.rs` のソースに `fn dispatch_checked` の字が 0 回 |

device の要る試験（`device`）。device の部分は別のスレッドで流して 60 秒で打ち切る:

| 試験 | 呼ぶ口 | 照らす値 |
| ---- | ------ | -------- |
| `a_gemm_declared_with_a_zero_row_count_is_rejected_by_c8_without_calling_dispatch_ex` | `create_pipeline_checked`（`CudaC` の GEMM）・`allocate`・包み越しと包まない `dispatch_checked`・`submit`・`wait_blocking`（10 秒まで）・`free` | 行数 0 の宣言の戻りが `InvalidArgument("C8: slot 0: shape contains a zero-length dimension")` で包みの数 0、包まない queue の戻りも同じ。行数 1 の宣言は `Ok` で数 1 になり完了する。出力は `dispatch-checked op=gemm-m0 code=C8 dispatch_ex_calls=0`・`dispatch-checked op=gemm-m1 code=none dispatch_ex_calls=1` |

| 項目 | 値 |
| ---- | -- |
| ファイル | `crates/contract/src/cuda_dispatch_checked_device_tests.rs` |
| feature | `backend-cuda`・`native-blocking-wait`・`test-support` |
| `#[ignore]` | `requires a CUDA device` |

## 試験（2/2）

同じファイルの `device` の module に、`#[ignore = "requires a CUDA device"]` 付きの 4 本を足す。どれも `m=1`・`n=2`・`k=2` の GEMM の宣言を元にし、包み越しと包まない queue の `dispatch_checked` の戻りが全文で等しく、包みの数が 0 のままであることを確かめる。最後に有効な呼び出しを 1 回通して数が 1 になることを確かめ、`submit` して `wait_blocking`（10 秒まで）で待つ。

| 試験 | 違反の入力 | 照らす値（`InvalidArgument` の全文）・出力の行 |
| ---- | ---------- | ---------------------------------------------- |
| `c5_rejects_an_offset_that_is_not_a_multiple_of_the_declared_alignment` | slot 0 の宣言の `alignment` を 16、束縛の `offset` を 4（バッファは 64 バイト） | `C5: slot 0: offset (4) is not a multiple of alignment (16)`・`dispatch-checked op=c5 code=C5 dispatch_ex_calls=0` |
| `c6_rejects_a_constant_whose_length_differs_from_the_declaration` | slot 3 の定数を 8 バイトと 16 バイト（別々の呼び出し） | `C6: slot 3: constant byte length (8) differs from expected bytes (12)`・`C6: slot 3: constant byte length (16) differs from expected bytes (12)`・`dispatch-checked op=c6 code=C6 dispatch_ex_calls=0` |
| `c7_rejects_undeclared_and_repeated_slots` | 宣言に無い slot 5 の束縛・slot 0 の束縛の重ね・宣言に無い slot 6 の定数・slot 3 の定数の重ね | `C7: slot 5: binding slot is not declared`・`C7: slot 0: binding slot is passed more than once`・`C7: slot 6: constant slot is not declared`・`C7: slot 3: constant slot is passed more than once`・`dispatch-checked op=c7 code=C7 dispatch_ex_calls=0` |
| `c8_rejects_a_required_size_that_overflows_u64` | slot 0 の shape を `[u64::MAX, 2]`（`F32`） | `C8: slot 0: required byte size overflows u64`・`dispatch-checked op=c8-overflow code=C8 dispatch_ex_calls=0` |

## 確かめ方

```bash
cargo test -p fandhe-silicon-contract --features backend-cuda,native-blocking-wait,test-support --lib cuda_dispatch_checked_device_tests
```

4 件が通り、19 件が `ignored` と数えられる。

## 段

| 段 | Issue |
| -- | ----- |
| 1/2 dispatch_ex の呼び出しを数える包みと GEMM の M=0 の宣言の拒否の試験 | #5019 |
| 2/2 C5・C6・C7・C8 のあふれの違反が dispatch_ex を呼ばない試験 | #5020 |
