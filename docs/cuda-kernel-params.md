# CUDA の背後実装のカーネルの仮引数の位置と大きさの取り出し（TASK-532）の所在と本リポの現状

TASK-532 の作業のうち、CUDA の背後実装がカーネルの仮引数の数と、仮引数ごとの位置と大きさを取り出す部分の所在と、本リポで観測できる事実を置く。
spec の本文は転記しない（[spec-confidentiality](../.claude/rules/spec-confidentiality.md)）。

## 記録の所在

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-532。ポインタのみ）。内容・理由・経緯は本書に置かない。

## 所在

| 項目 | 事実 | 確かめ方 |
| ---- | ---- | -------- |
| 値の型 | `crates/contract/src/backend_cuda.rs` の非公開の `KernelParam`。欄は `offset` と `size` の 2 つ（どちらもバイト数） | 同左 |
| 1 つの番号の問合せ | 非公開の関数 `kernel_param_info`。`cuFuncGetParamInfo` を呼ぶ。`kernel_param_size` は、この関数の値から大きさだけを返す | 同左 |
| 版の照らし | 非公開の関数 `kernel_param_info_gate` | 同左 |
| 並びの組み立て | 非公開の関数 `collect_kernel_params`。device にも CUDA の API にも触らない | 同左 |
| device の口 | `CudaDevice` の非公開のメソッド `kernel_params`。関数を受け、保持した driver の版を `kernel_param_info_gate` に照らし、仮引数の並びを返す | 同左 |
| device に触らない試験 | `backend_cuda.rs` の `kernel_param_tests` module の 5 本 | 下の「確かめ方」 |
| device の要る試験 | `backend_cuda.rs` の `kernel_param_device_tests` module の 4 本 | 下の「device の要る試験（2/3）」 |

## 仮引数の位置と大きさの取り出し（1/3）

### 版の照らし

`kernel_param_info_gate` は、保持した driver の版（`cuDriverGetVersion` の値）を次の値に写す。

| 保持した driver の版 | 返す値 |
| -------------------- | ------ |
| 12040 より小さい（0 と負の値を含む） | `Unsupported`（`op` は `kernel_params`） |
| 12040 以上 | `Ok(())` |

### 並びの組み立て

- `collect_kernel_params` は、番号 0 から順に問合せの閉包を呼び、最初に `None` を返した番号で止めて、それより前の値を番号の順に並べて返す。閉包を呼ぶのは、仮引数の数に 1 を足した回数。
- 閉包が失敗を返したら、その番号で止めて失敗をそのまま返す。
- 番号 0 から 32764 までの 32765 回を問うても `None` が返らなければ、`BackendFailure`（`op` は `cuFuncGetParamInfo`、`detail` は `the kernel reports more than 32764 parameters`）。
- 並べる値は `offset` と `size` だけで、仮引数の型は持たない。

### device に触らない試験

| 試験 | 照らす値 |
| ---- | -------- |
| `kernel_param_tests::the_device_entry_takes_a_function_and_returns_the_params` | `kernel_params` が `fn(&CudaDevice, &CudaFunction) -> Result<Vec<KernelParam>, ContractError>` に当てはまる |
| `kernel_param_tests::the_gate_passes_from_driver_12040` | 12039・0・-1 が `op` が `kernel_params` の `Unsupported`、12040・13000 が `Ok(())` |
| `kernel_param_tests::params_are_collected_up_to_the_first_missing_index` | 6 つの値の後に `None` を返す閉包で 6 つの並びを返し、問うた番号が 0〜6。最初に `None` を返す閉包で空の並びを返し、問うた番号が 0 だけ |
| `kernel_param_tests::a_query_failure_stops_and_is_returned_as_is` | 番号 1 で失敗を返す閉包で、その失敗を返し、問うた番号が 0 と 1 |
| `kernel_param_tests::a_kernel_past_the_query_limit_is_a_backend_failure` | 常に値を返す閉包で上の `BackendFailure` を返し、閉包を 32765 回呼ぶ。番号 32764 で `None` を返す閉包で 32764 個の並びを返す |

### 確かめ方

```bash
cargo test -p fandhe-silicon-contract --features backend-cuda --lib backend_cuda::kernel_param_tests
cargo test -p fandhe-silicon-contract --features backend-cuda --test backend_cuda_unsafe_count
```

1 本目は `5 passed; 0 failed; 0 ignored` になる。

## device の要る試験（2/3）

どれも `#[ignore = "requires a CUDA device"]` が付き、本体を別のスレッドで流して 30 秒で打ち切る。
`CudaC` の入力で、slot を 0 から仮引数の数だけ並べた配置のパイプラインを `create_pipeline` で作り、パイプラインの表に置いた関数を `kernel_params` に渡す。

| 試験 | 入口名 | 照らす並び（`offset`・`size`） |
| ---- | ------ | ------------------------------ |
| `kernel_param_device_tests::gemm_params_are_three_buffers_and_three_u32` | `gemm_main` | (0, 8)・(8, 8)・(16, 8)・(24, 4)・(28, 4)・(32, 4) |
| `kernel_param_device_tests::relu_params_are_two_buffers_and_one_u32` | `elementwise_relu_main` | (0, 8)・(8, 8)・(16, 4) |
| `kernel_param_device_tests::topk_params_are_three_buffers_and_two_u32` | `topk_partial_main` | (0, 8)・(8, 8)・(16, 8)・(24, 4)・(28, 4) |

`kernel_param_device_tests::an_old_driver_version_is_unsupported` は、`elementwise_relu_main` の関数を作った後に、開いた device の保持した driver の版を 12039 にし、`kernel_params` が `Unsupported`（`op` は `kernel_params`）を返すことを照らす。

```bash
cargo test -p fandhe-silicon-contract --features backend-cuda --lib backend_cuda::kernel_param_device_tests
```

`0 passed; 0 failed; 4 ignored` になる。

## 完了の条件の確かめ（3/3）

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-532。ポインタのみ）。

時点のコミット: `761bf72e`。`docs/spec` の gitlink は `65e105d83a3d045f75ef0249555130d4ac13f27d`。

| # | 確かめる項目 | 方法 | 結果 |
| - | ------------ | ---- | ---- |
| (1) | 試験の宣言 | `761bf72e` の `backend_cuda.rs` の `kernel_param_tests` と `kernel_param_device_tests` に `grep -c` を当てる | 出力 (1) |
| (2) | 受け手の試験の名前 | `git grep -n` で 9 個の関数名を 1 つずつ引く | 出力 (2) |
| (3) | 取り出しの所在 | `git grep -n` で 4 つの関数名を引く | 出力 (3) |
| (4) | device に触らない試験 | `cargo test -p fandhe-silicon-contract` の 3 つの実行 | 出力 (4) |
| (5) | 依存 | 1/3 と 2/3 の squash の、それぞれの親との差と `make deps-check` の終了コード | 出力 (5) |
| (6) | unsafe | `5120b8ee^` と `761bf72e` の `backend_cuda.rs` の `grep -c unsafe` と個数の試験 | 出力 (6) |
| (7) | CI | 2/3 のマージの後の main の push の run | 出力 (7) |

`5120b8ee^` は 1/3 の squash `5120b8ee` の親。(4) の 3 つの `cargo test` と (5) の `make deps-check` と (6) の個数の試験の `cargo test` は作業木で流した。(4) は出力の行を `sort` で並べる。

出力 (1):

```text
$ git show 761bf72e:crates/contract/src/backend_cuda.rs | awk '/^mod kernel_param_tests \{$/{f=1} f{print} f&&/^}$/{exit}' | grep -c '^[[:space:]]*#\[test\]'
5
$ git show 761bf72e:crates/contract/src/backend_cuda.rs | awk '/^mod kernel_param_tests \{$/{f=1} f{print} f&&/^}$/{exit}' | grep -c '^[[:space:]]*#\[ignore'
0
$ git show 761bf72e:crates/contract/src/backend_cuda.rs | awk '/^mod kernel_param_device_tests \{$/{f=1} f{print} f&&/^}$/{exit}' | grep -c '^[[:space:]]*#\[test\]'
4
$ git show 761bf72e:crates/contract/src/backend_cuda.rs | awk '/^mod kernel_param_device_tests \{$/{f=1} f{print} f&&/^}$/{exit}' | grep -c '^[[:space:]]*#\[ignore'
4
```

出力 (2):

```text
$ git grep -n "fn the_device_entry_takes_a_function_and_returns_the_params(" 761bf72e -- crates
761bf72e:crates/contract/src/backend_cuda.rs:14436:    fn the_device_entry_takes_a_function_and_returns_the_params() {
$ git grep -n "fn the_gate_passes_from_driver_12040(" 761bf72e -- crates
761bf72e:crates/contract/src/backend_cuda.rs:14443:    fn the_gate_passes_from_driver_12040() {
$ git grep -n "fn params_are_collected_up_to_the_first_missing_index(" 761bf72e -- crates
761bf72e:crates/contract/src/backend_cuda.rs:14457:    fn params_are_collected_up_to_the_first_missing_index() {
$ git grep -n "fn a_query_failure_stops_and_is_returned_as_is(" 761bf72e -- crates
761bf72e:crates/contract/src/backend_cuda.rs:14485:    fn a_query_failure_stops_and_is_returned_as_is() {
$ git grep -n "fn a_kernel_past_the_query_limit_is_a_backend_failure(" 761bf72e -- crates
761bf72e:crates/contract/src/backend_cuda.rs:14506:    fn a_kernel_past_the_query_limit_is_a_backend_failure() {
$ git grep -n "fn gemm_params_are_three_buffers_and_three_u32(" 761bf72e -- crates
761bf72e:crates/contract/src/backend_cuda.rs:14613:    fn gemm_params_are_three_buffers_and_three_u32() {
$ git grep -n "fn relu_params_are_two_buffers_and_one_u32(" 761bf72e -- crates
761bf72e:crates/contract/src/backend_cuda.rs:14634:    fn relu_params_are_two_buffers_and_one_u32() {
$ git grep -n "fn topk_params_are_three_buffers_and_two_u32(" 761bf72e -- crates
761bf72e:crates/contract/src/backend_cuda.rs:14648:    fn topk_params_are_three_buffers_and_two_u32() {
$ git grep -n "fn an_old_driver_version_is_unsupported(" 761bf72e -- crates
761bf72e:crates/contract/src/backend_cuda.rs:14667:    fn an_old_driver_version_is_unsupported() {
```

出力 (3):

```text
$ git grep -n "fn kernel_param_info\b\|fn kernel_param_info_gate\|fn collect_kernel_params\|fn kernel_params(" 761bf72e -- crates/contract/src/backend_cuda.rs
761bf72e:crates/contract/src/backend_cuda.rs:2171:fn kernel_param_info(
761bf72e:crates/contract/src/backend_cuda.rs:2215:fn kernel_param_info_gate(driver_version: i32) -> Result<(), ContractError> {
761bf72e:crates/contract/src/backend_cuda.rs:2231:fn collect_kernel_params(
761bf72e:crates/contract/src/backend_cuda.rs:4309:    fn kernel_params(&self, function: &CudaFunction) -> Result<Vec<KernelParam>, ContractError> {
```

出力 (4):

```text
$ cargo test -p fandhe-silicon-contract --features backend-cuda --lib backend_cuda::kernel_param_tests 2>&1 | grep -E '^(running|test result:)|(the_device_entry_takes_a_function_and_returns_the_params|the_gate_passes_from_driver_12040|params_are_collected_up_to_the_first_missing_index|a_query_failure_stops_and_is_returned_as_is|a_kernel_past_the_query_limit_is_a_backend_failure) \.\.\. ok$' | sort
running 5 tests
test backend_cuda::kernel_param_tests::a_kernel_past_the_query_limit_is_a_backend_failure ... ok
test backend_cuda::kernel_param_tests::a_query_failure_stops_and_is_returned_as_is ... ok
test backend_cuda::kernel_param_tests::params_are_collected_up_to_the_first_missing_index ... ok
test backend_cuda::kernel_param_tests::the_device_entry_takes_a_function_and_returns_the_params ... ok
test backend_cuda::kernel_param_tests::the_gate_passes_from_driver_12040 ... ok
test result: ok. 5 passed; 0 failed; 0 ignored; 0 measured; 172 filtered out; finished in 0.00s
$ cargo test -p fandhe-silicon-contract --features backend-cuda --lib backend_cuda::kernel_param_device_tests 2>&1 | grep -E '^(running|test result:)|\.\.\. ignored, requires a CUDA device$' | sort
running 4 tests
test backend_cuda::kernel_param_device_tests::an_old_driver_version_is_unsupported ... ignored, requires a CUDA device
test backend_cuda::kernel_param_device_tests::gemm_params_are_three_buffers_and_three_u32 ... ignored, requires a CUDA device
test backend_cuda::kernel_param_device_tests::relu_params_are_two_buffers_and_one_u32 ... ignored, requires a CUDA device
test backend_cuda::kernel_param_device_tests::topk_params_are_three_buffers_and_two_u32 ... ignored, requires a CUDA device
test result: ok. 0 passed; 0 failed; 4 ignored; 0 measured; 173 filtered out; finished in 0.00s
$ cargo test -p fandhe-silicon-contract --features backend-cuda --lib backend_cuda::dispatch_record_tests 2>&1 | grep -E '^(running|test result:)'
running 9 tests
test result: ok. 9 passed; 0 failed; 0 ignored; 0 measured; 168 filtered out; finished in 0.00s
```

出力 (5):

```text
$ git diff --stat 5120b8ee^ 5120b8ee -- Cargo.lock deps-approved.toml Cargo.toml crates/contract/Cargo.toml
$ git diff --stat 761bf72e^ 761bf72e -- Cargo.lock deps-approved.toml Cargo.toml crates/contract/Cargo.toml
$ make deps-check > /dev/null 2>&1; echo "exit=$?"
exit=0
```

出力 (6):

```text
$ git show 5120b8ee^:crates/contract/src/backend_cuda.rs | grep -c unsafe
10
$ git show 761bf72e:crates/contract/src/backend_cuda.rs | grep -c unsafe
10
$ cargo test -p fandhe-silicon-contract --features backend-cuda --test backend_cuda_unsafe_count 2>&1 | grep -E '^(running|test result:)'
running 1 test
test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.04s
```

出力 (7):

```text
$ gh run list --branch main --event push --commit 761bf72e53505ae25de5ff07fe2f660efb40ebbc --workflow ci.yml --json databaseId --jq '.[].databaseId'
46650881529
$ gh run view 46650881529 --json conclusion,headSha,jobs --jq '.conclusion, .headSha, (.jobs[]|select(.name|test("^make (verify|deny)"))|"\(.name): \(.conclusion)")'
success
761bf72e53505ae25de5ff07fe2f660efb40ebbc
make verify (fmt + clippy + test): success
make deny (cargo-deny): success
make verify + build-profiles (macos-latest): success
$ gh run view 46650881529 --json jobs --jq '.jobs[]|select(.name=="make verify (fmt + clippy + test)")|.databaseId'
142654757333
$ gh run view 46650881529 --job 142654757333 --log | grep -oE 'test [a-z_:]*(an_old_driver_version_is_unsupported|gemm_params_are_three_buffers_and_three_u32|relu_params_are_two_buffers_and_one_u32|topk_params_are_three_buffers_and_two_u32) \.\.\. (ok|ignored, requires a CUDA device)' | sort | uniq -c
      6 test backend_cuda::kernel_param_device_tests::an_old_driver_version_is_unsupported ... ignored, requires a CUDA device
      6 test backend_cuda::kernel_param_device_tests::gemm_params_are_three_buffers_and_three_u32 ... ignored, requires a CUDA device
      6 test backend_cuda::kernel_param_device_tests::relu_params_are_two_buffers_and_one_u32 ... ignored, requires a CUDA device
      6 test backend_cuda::kernel_param_device_tests::topk_params_are_three_buffers_and_two_u32 ... ignored, requires a CUDA device
```

## 段

| 段 | 内容 | Issue |
| -- | ---- | ----- |
| 1/3 | カーネルの仮引数の位置と大きさの取り出しを実装する | #13472 |
| 2/3 | 仮引数の位置と大きさの device の要る試験を足す | #13473 |
| 3/3 | 完了の条件の確かめ | #13474 |
