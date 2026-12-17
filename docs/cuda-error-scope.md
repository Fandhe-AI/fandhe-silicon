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

## 完了の条件の確かめ（4/4）

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-1453。ポインタのみ）。

時点のコミット: `24ee3b5d`（試験と頁を足した 2/4 の squash）。

| # | 確かめる項目 | 方法 | 結果 |
| - | ------------ | ---- | ---- |
| (1) | 試験の宣言の件数 | `24ee3b5d` の `crates/contract/src/backend_cuda.rs` から 2 つの module を `awk` で切り出し、行頭の `#[test]` と `#[ignore` を `grep -c` で数える | 出力 (1) |
| (2) | 試験の名前 | `git grep -n` で 6 つの関数名を 1 つずつ引く | 出力 (2) |
| (3) | 試験の実行 | `cargo test -p fandhe-silicon-contract` の 3 つの実行 | 出力 (3) |
| (4) | `unsafe` と依存の差 | `24ee3b5d^ 24ee3b5d` の差 | 出力 (4) |
| (5) | CI | 2/4 の PR の run と、squash の push の run | 出力 (5) |

`24ee3b5d^` は 2/4 の squash `24ee3b5d` の親。(3) の `cargo test` は作業木で流した。作業木の `backend_cuda.rs` は `24ee3b5d` と同じ内容である。

出力 (1):

```text
$ git show 24ee3b5d:crates/contract/src/backend_cuda.rs | awk '/^mod error_scope_tests \{$/{f=1} f{print} f&&/^}$/{exit}' | grep -c '^[[:space:]]*#\[test\]'
1
$ git show 24ee3b5d:crates/contract/src/backend_cuda.rs | awk '/^mod error_scope_tests \{$/{f=1} f{print} f&&/^}$/{exit}' | grep -c '^[[:space:]]*#\[ignore'
0
$ git show 24ee3b5d:crates/contract/src/backend_cuda.rs | awk '/^mod error_scope_device_tests \{$/{f=1} f{print} f&&/^}$/{exit}' | grep -c '^[[:space:]]*#\[test\]'
5
$ git show 24ee3b5d:crates/contract/src/backend_cuda.rs | awk '/^mod error_scope_device_tests \{$/{f=1} f{print} f&&/^}$/{exit}' | grep -c '^[[:space:]]*#\[ignore'
5
```

出力 (2):

```text
$ git grep -n "fn driver_failures_map_to_the_filter_of_their_kind(" 24ee3b5d -- crates/contract/src/backend_cuda.rs
24ee3b5d:crates/contract/src/backend_cuda.rs:24935:    fn driver_failures_map_to_the_filter_of_their_kind() {
$ git grep -n "fn rejected_calls_are_captured_by_the_validation_scope(" 24ee3b5d -- crates/contract/src/backend_cuda.rs
24ee3b5d:crates/contract/src/backend_cuda.rs:25078:    fn rejected_calls_are_captured_by_the_validation_scope() {
$ git grep -n "fn a_failed_allocation_is_captured_by_the_out_of_memory_scope(" 24ee3b5d -- crates/contract/src/backend_cuda.rs
24ee3b5d:crates/contract/src/backend_cuda.rs:25124:    fn a_failed_allocation_is_captured_by_the_out_of_memory_scope() {
$ git grep -n "fn a_failed_driver_call_is_captured_by_the_internal_scope(" 24ee3b5d -- crates/contract/src/backend_cuda.rs
24ee3b5d:crates/contract/src/backend_cuda.rs:25156:    fn a_failed_driver_call_is_captured_by_the_internal_scope() {
$ git grep -n "fn a_sticky_error_is_reported_as_lost_and_enters_no_scope(" 24ee3b5d -- crates/contract/src/backend_cuda.rs
24ee3b5d:crates/contract/src/backend_cuda.rs:25193:    fn a_sticky_error_is_reported_as_lost_and_enters_no_scope() {
$ git grep -n "fn errors_outside_a_scope_are_only_returned(" 24ee3b5d -- crates/contract/src/backend_cuda.rs
24ee3b5d:crates/contract/src/backend_cuda.rs:25235:    fn errors_outside_a_scope_are_only_returned() {
```

出力 (3):

```text
$ cargo test -p fandhe-silicon-contract --features backend-cuda --lib backend_cuda::error_scope_tests 2>&1 | grep -E '^(running|test result:)|\.\.\. (ok|ignored)'
running 1 test
test backend_cuda::error_scope_tests::driver_failures_map_to_the_filter_of_their_kind ... ok
test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 466 filtered out; finished in 0.00s
$ cargo test -p fandhe-silicon-contract --features backend-cuda,fault-injection,native-blocking-wait --lib backend_cuda::error_scope_device_tests 2>&1 | grep -E '^(running|test result:)|\.\.\. ignored, requires a CUDA device$'
running 5 tests
test backend_cuda::error_scope_device_tests::a_failed_allocation_is_captured_by_the_out_of_memory_scope ... ignored, requires a CUDA device
test backend_cuda::error_scope_device_tests::a_failed_driver_call_is_captured_by_the_internal_scope ... ignored, requires a CUDA device
test backend_cuda::error_scope_device_tests::a_sticky_error_is_reported_as_lost_and_enters_no_scope ... ignored, requires a CUDA device
test backend_cuda::error_scope_device_tests::errors_outside_a_scope_are_only_returned ... ignored, requires a CUDA device
test backend_cuda::error_scope_device_tests::rejected_calls_are_captured_by_the_validation_scope ... ignored, requires a CUDA device
test result: ok. 0 passed; 0 failed; 5 ignored; 0 measured; 634 filtered out; finished in 0.00s
$ cargo test -p fandhe-silicon-contract --all-features --test scoped_provider_wiring --test backend_cuda_unsafe_count 2>&1 | grep -E '^(running|test result:)'
running 1 test
test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.13s
running 2 tests
test result: ok. 2 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.27s
```

出力 (4):

```text
$ git diff --numstat 24ee3b5d^ 24ee3b5d
1	0	README.md
352	0	crates/contract/src/backend_cuda.rs
58	0	docs/cuda-error-scope.md
1	0	docs/repo-structure/docs-cuda-vulkan.md
$ git diff 24ee3b5d^ 24ee3b5d -- crates/contract/src/backend_cuda.rs | grep -E '^[+-][^+-]' | grep -c unsafe
0
$ git diff --stat 24ee3b5d^ 24ee3b5d -- Cargo.lock deps-approved.toml Cargo.toml crates/contract/Cargo.toml
$ git show 24ee3b5d^:crates/contract/src/backend_cuda.rs | grep -c unsafe
11
$ git show 24ee3b5d:crates/contract/src/backend_cuda.rs | grep -c unsafe
11
```

出力 (5):

```text
$ gh run list --branch main --event push --commit 24ee3b5d4ad4a42fea9bcb90dd9273b3f1456165 --workflow ci.yml --json databaseId,conclusion --jq '.[]|"\(.databaseId) \(.conclusion)"'
50124491771 cancelled
$ gh run view 50121618873 --json conclusion,headSha,event,jobs --jq '.conclusion, .headSha, .event, (.jobs[]|select(.name|test("^make (verify|deny)|^ci-complete"))|"\(.name): \(.conclusion)")'
success
efe76c3b1f2f58d55eceacf17284fd7c14bb6827
pull_request
make deny (cargo-deny): success
make verify (fmt + clippy + test): success
ci-complete: success
$ gh run view 50121618873 --job 154544992635 --log | grep -oE 'test [a-z_:]*error_scope_(device_)?tests::[a-z_]+ \.\.\. (ok|ignored, requires a CUDA device)' | sort | uniq -c
      2 test backend_cuda::error_scope_device_tests::a_failed_allocation_is_captured_by_the_out_of_memory_scope ... ignored, requires a CUDA device
      2 test backend_cuda::error_scope_device_tests::a_failed_driver_call_is_captured_by_the_internal_scope ... ignored, requires a CUDA device
      2 test backend_cuda::error_scope_device_tests::a_sticky_error_is_reported_as_lost_and_enters_no_scope ... ignored, requires a CUDA device
      2 test backend_cuda::error_scope_device_tests::errors_outside_a_scope_are_only_returned ... ignored, requires a CUDA device
      2 test backend_cuda::error_scope_device_tests::rejected_calls_are_captured_by_the_validation_scope ... ignored, requires a CUDA device
      6 test backend_cuda::error_scope_tests::driver_failures_map_to_the_filter_of_their_kind ... ok
$ git rev-parse efe76c3b1f2f58d55eceacf17284fd7c14bb6827:crates/contract/src/backend_cuda.rs 24ee3b5d:crates/contract/src/backend_cuda.rs
9a5f6748312d325ebb5e5bf2b81d8f0a7d04fd00
9a5f6748312d325ebb5e5bf2b81d8f0a7d04fd00
```
```

squash の push の run は後の push で `cancelled` になったため、(5) は PR の head `efe76c3b` の run を使う。`crates/contract/src/backend_cuda.rs` の blob は PR の head と squash で同じ（`9a5f6748`）。macOS の 2 つの job は `skipped`。
