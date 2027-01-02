# CUDA の背後実装の sticky error を受けたときのロストへの移し（TASK-194）の所在と本リポの現状

TASK-194 の作業のうち、CUDA の背後実装が CUDA の呼び出しの sticky error を受けたときに device をロストへ移す経路の所在と、本リポで観測できる事実を置く。
spec の本文は転記しない（[spec-confidentiality](../.claude/rules/spec-confidentiality.md)）。

## 記録の所在

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-194。ポインタのみ）。内容・理由・経緯は本書に置かない。

## 所在

| 項目 | 事実 | 確かめ方 |
| ---- | ---- | -------- |
| 実装のファイル | `crates/contract/src/backend_cuda.rs` | 同左 |
| sticky error の判定 | `sticky_error`。13 の値に表の行（名前と説明）を返し、ほかは `None`。driver を呼ばない | `git grep -n -F "fn sticky_error(" -- crates/contract/src/backend_cuda.rs` |
| ロストの理由 | `sticky_lost_reason`。`Unrecoverable("<CUresult の名前>: <説明>")` | `git grep -n -F "fn sticky_lost_reason(" -- crates/contract/src/backend_cuda.rs` |
| ロストへ移す 1 か所 | `CudaDevice::enter_lost_if_sticky` | `git grep -n -F "fn enter_lost_if_sticky(" -- crates/contract/src/backend_cuda.rs` |
| 通知を錠の外で呼ぶ所 | `CudaDevice::deliver_lost`。操作の先頭で作る `LostDelivery` と `drive_callbacks` から呼ばれる | `git grep -n -F -e "fn deliver_lost(" -e "struct LostDelivery" -- crates/contract/src/backend_cuda.rs` |
| ロストの後の操作の拒否 | [cuda-device-lost](cuda-device-lost.md) | 同左 |

## sticky error の判定とロストへの移し（1/2）

sticky error に当たる値は次の 13（TASK-194・TASK-2974）。

`CUDA_ERROR_ILLEGAL_ADDRESS`・`CUDA_ERROR_LAUNCH_TIMEOUT`・`CUDA_ERROR_ASSERT`・`CUDA_ERROR_HARDWARE_STACK_ERROR`・`CUDA_ERROR_ILLEGAL_INSTRUCTION`・`CUDA_ERROR_MISALIGNED_ADDRESS`・`CUDA_ERROR_INVALID_ADDRESS_SPACE`・`CUDA_ERROR_INVALID_PC`・`CUDA_ERROR_LAUNCH_FAILED`・`CUDA_ERROR_MPS_CLIENT_TERMINATED`・`CUDA_ERROR_EXTERNAL_DEVICE`・`CUDA_ERROR_CONTAINED`（226）・`CUDA_ERROR_TENSOR_MEMORY_LEAK`（721）

背後実装が直に呼ぶ関数の状態の値は整数で受ける（`crates/contract/src/backend_cuda/status.rs`）。この 13 値のほかの値では、device をロストにしない。

| 場面 | 動き |
| ---- | ---- |
| sticky error を受けた呼び出し | 世代を取り直してからロスト済みにし、その時点で登録されていた通知先を取り出す。受けた呼び出しは移した後の世代の `DeviceLost { generation }` を返す（`poll` は `Lost`） |
| 通知 | 操作が device の錠を放してから、通知先を `Unrecoverable` の理由で 1 回呼び、登録の世代が古い完了の callback を `Lost` で 1 回ずつ呼ぶ |
| sticky error でない失敗 | 今までの値のまま（`submit` の `record_event` の `CUDA_ERROR_INVALID_VALUE` は `BackendFailure`）。ロスト済みにならず、世代は変わらず、通知は届かない |
| ロストの後の操作 | 今の世代の `DeviceLost`（`poll` は `Lost`）。世代は動かず、通知は増えない |

device に触らない試験（`sticky_error_tests`）:

| 試験 | 照らす値 |
| ---- | -------- |
| `sticky_error_covers_the_thirteen_codes_and_not_the_others` | 13 の値は空でない 1 行の英語の説明、成功・引数・メモリ不足・成果物・context・起動の資源・不明などの 16 の値は `None` |
| `the_sticky_rows_do_not_repeat` | 表の値と名前が重複しない |
| `sticky_lost_reason_carries_the_name_and_the_description` | 13 の値のうち 11 の値の理由が `Unrecoverable("<名前>: <説明>")`。`CUDA_ERROR_ILLEGAL_ADDRESS` は `"CUDA_ERROR_ILLEGAL_ADDRESS: a kernel accessed an invalid memory address"`。16 の値は `None` |
| `mark_keeps_the_callback_until_the_notice_is_taken` | 別の錠を持ったまま移しても通知先は呼ばれず、世代は源の値に進む。通知を取り出して呼ぶと 1 回届き、2 回目の取り出しは `None` |
| `mark_is_once_and_a_later_callback_is_not_noticed` | 2 回目の移しは `Ok(false)` で世代と通知を変えない。移した後に登録した通知先は通知に入らない |
| `mark_with_an_exhausted_source_changes_nothing` | 源が尽きていれば `Err` で、ロスト済みにならず世代も通知も変わらない。登録は残る |
| `injection_replaces_one_matching_result_only` | 試験のビルドの差し替えは、名前の合う呼び出しの結果を 1 回だけ仕込んだ値の失敗にする |

`status.rs` の試験（device に触らない）:

| 試験 | 照らす値 |
| ---- | -------- |
| `the_two_numbered_statuses_lose_the_device` | 226・721 の理由が、名前と説明を持つ |
| `an_unknown_status_keeps_its_number_and_does_not_lose_the_device` | 13 値に無く名前も持たない数は、数を載せた失敗になり、sticky error にならない |

device の要る試験（`sticky_error_device_tests`）。どの試験も CUDA の device に触るので `#[ignore]` を付け、通常の確認では走らず `ignored` になる。どの試験も本体を別のスレッドで流し、60 秒以内に終わらなければ失敗とする。CUDA の呼び出しの結果を試験のビルドの差し替えで置き換える。

| 試験 | 差し込む所 | 照らす値 |
| ---- | ---------- | -------- |
| `a_sticky_error_on_each_call_path_returns_device_lost_and_notifies_once` | `allocate` の `alloc_zeros`・`synchronize`、`upload` の `memcpy_htod`、`download_blocking` の `memcpy_dtoh`・`synchronize`、`create_pipeline` の `bind_to_thread`・`cuModuleLoadData`・`cuModuleGetFunction`、`submit` の `record_event`、dispatch を記録した `submit` の `bind_to_thread`・`cuFuncGetParamInfo`・`device_ptr`・`cuLaunchKernel`、コピーの `submit` の `memcpy_dtod`、クリアの `submit` の `memset_zeros`、門を仕込んだ `submit` の `launch_host_function`、門で止めた投入の `wait_blocking` の `event_synchronize`（`CUDA_ERROR_ILLEGAL_ADDRESS`） | 17 通りとも `Err(DeviceLost { generation: generation() })` で、世代が前より大きく、通知の列が `CUDA_ERROR_ILLEGAL_ADDRESS` の理由の 1 件 |
| `a_sticky_error_while_freeing_loses_the_device` | `free` の `memset_zeros`・`record_event`（`CUDA_ERROR_ILLEGAL_ADDRESS`） | `free` の後に、世代が前より大きく、ロスト済みで、通知の列がその理由の 1 件。その後の `allocate` は `DeviceLost` |
| `after_a_sticky_error_every_operation_returns_device_lost` | `submit` の `record_event`（`CUDA_ERROR_LAUNCH_FAILED`） | 受けた投入は `DeviceLost`。門で止めた前の投入に登録した完了の callback は、通知の後に `Lost` を 1 回受ける。その後の `allocate`・`upload`・`download_blocking`・`create_pipeline`・`submit`・`wait_blocking` は同じ世代の `DeviceLost`、`poll` は `Lost`、`on_complete` は `Lost` を 1 回。2 回繰り返しても世代と通知の列は変わらない |
| `a_sticky_error_from_the_event_query_loses_the_device` | 門で止めた投入の `poll` の完了の問い合わせ（`CUDA_ERROR_MISALIGNED_ADDRESS`） | `poll` は `Lost`、世代が前より大きく、通知の列がその理由の 1 件、その後の `allocate` は `DeviceLost` |
| `every_sticky_code_is_reported_with_its_own_name` | `submit` の `record_event`（13 の値を 1 つずつ） | どれも `DeviceLost` で、通知の列がその値の理由の 1 件 |
| `a_non_sticky_error_keeps_the_device` | `submit` の `record_event`（`CUDA_ERROR_INVALID_VALUE`） | `BackendFailure { op: "record_event", backend: Cuda }` で、ロスト済みにならず、世代が変わらず、通知は届かず、次の投入と `wait_blocking` が通る |

| 置き場 | cfg・feature |
| ------ | ------------ |
| `crates/contract/src/backend_cuda.rs` の `sticky_error_tests` | `test` |
| `crates/contract/src/backend_cuda.rs` の `sticky_error_device_tests` | `test`・`fault-injection`・`native-blocking-wait` |

## 確かめ方

```sh
cargo test -p fandhe-silicon-contract --features backend-cuda --lib backend_cuda::sticky_error_tests
cargo test -p fandhe-silicon-contract --features backend-cuda,fault-injection,native-blocking-wait --lib backend_cuda::sticky_error_device_tests
```

1 行目は 6 件が通り、2 行目は 6 件が `ignored` になる。`status.rs` の試験は `--lib backend_cuda::status` で流す。

## 完了の条件の確かめ（2/2）

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-194。ポインタのみ）。

時点のコミット: `6e5548f3`。`docs/spec` の gitlink は `8b7ee91d68bbe1e1e16c7028bc83d0bcba671fc8`。

| # | 確かめる項目 | 方法 | 結果 |
| - | ------------ | ---- | ---- |
| (1) | 試験の宣言 | `6e5548f3` の `crates/contract/src/backend_cuda.rs` の `sticky_error_tests` と `sticky_error_device_tests` に `grep -c` を当てる | 出力 (1) |
| (2) | 試験の名前 | `git grep -n` で 12 の関数名を 1 つずつ引く | 出力 (2) |
| (3) | 口の所在 | `git grep -n -F` と `git show` で 5 つの頭と 2 つの字句を引く | 出力 (3) |
| (4) | device に触らない試験 | `cargo test -p fandhe-silicon-contract` の 3 つの実行 | 出力 (4) |
| (5) | 依存と crates の差 | `6e5548f3^ 6e5548f3` の差 | 出力 (5) |
| (6) | CI | 1/2 のマージの後の main の push の run | 出力 (6) |

`6e5548f3^` は 1/2 の squash `6e5548f3` の親。(4) の `cargo test` は作業木で流した。

出力 (1):

```text
$ git show 6e5548f3:crates/contract/src/backend_cuda.rs | awk '/^mod sticky_error_tests \{$/{f=1} f{print} f&&/^}$/{exit}' | grep -c '^[[:space:]]*#\[test\]'
6
$ git show 6e5548f3:crates/contract/src/backend_cuda.rs | awk '/^mod sticky_error_tests \{$/{f=1} f{print} f&&/^}$/{exit}' | grep -c '^[[:space:]]*#\[ignore'
0
$ git show 6e5548f3:crates/contract/src/backend_cuda.rs | awk '/^mod sticky_error_device_tests \{$/{f=1} f{print} f&&/^}$/{exit}' | grep -c '^[[:space:]]*#\[test\]'
6
$ git show 6e5548f3:crates/contract/src/backend_cuda.rs | awk '/^mod sticky_error_device_tests \{$/{f=1} f{print} f&&/^}$/{exit}' | grep -c '^[[:space:]]*#\[ignore'
6
```

出力 (2):

```text
$ git grep -n "fn sticky_error_description_covers_the_eleven_codes_and_not_the_others(" 6e5548f3 -- crates/contract/src/backend_cuda.rs
6e5548f3:crates/contract/src/backend_cuda.rs:12191:    fn sticky_error_description_covers_the_eleven_codes_and_not_the_others() {
$ git grep -n "fn sticky_lost_reason_carries_the_name_and_the_description(" 6e5548f3 -- crates/contract/src/backend_cuda.rs
6e5548f3:crates/contract/src/backend_cuda.rs:12206:    fn sticky_lost_reason_carries_the_name_and_the_description() {
$ git grep -n "fn mark_keeps_the_callback_until_the_notice_is_taken(" 6e5548f3 -- crates/contract/src/backend_cuda.rs
6e5548f3:crates/contract/src/backend_cuda.rs:12230:    fn mark_keeps_the_callback_until_the_notice_is_taken() {
$ git grep -n "fn mark_is_once_and_a_later_callback_is_not_noticed(" 6e5548f3 -- crates/contract/src/backend_cuda.rs
6e5548f3:crates/contract/src/backend_cuda.rs:12264:    fn mark_is_once_and_a_later_callback_is_not_noticed() {
$ git grep -n "fn mark_with_an_exhausted_source_changes_nothing(" 6e5548f3 -- crates/contract/src/backend_cuda.rs
6e5548f3:crates/contract/src/backend_cuda.rs:12286:    fn mark_with_an_exhausted_source_changes_nothing() {
$ git grep -n "fn injection_replaces_one_matching_result_only(" 6e5548f3 -- crates/contract/src/backend_cuda.rs
6e5548f3:crates/contract/src/backend_cuda.rs:12313:    fn injection_replaces_one_matching_result_only() {
$ git grep -n "fn a_sticky_error_on_each_call_path_returns_device_lost_and_notifies_once(" 6e5548f3 -- crates/contract/src/backend_cuda.rs
6e5548f3:crates/contract/src/backend_cuda.rs:12618:    fn a_sticky_error_on_each_call_path_returns_device_lost_and_notifies_once() {
$ git grep -n "fn a_sticky_error_while_freeing_loses_the_device(" 6e5548f3 -- crates/contract/src/backend_cuda.rs
6e5548f3:crates/contract/src/backend_cuda.rs:12654:    fn a_sticky_error_while_freeing_loses_the_device() {
$ git grep -n "fn after_a_sticky_error_every_operation_returns_device_lost(" 6e5548f3 -- crates/contract/src/backend_cuda.rs
6e5548f3:crates/contract/src/backend_cuda.rs:12685:    fn after_a_sticky_error_every_operation_returns_device_lost() {
$ git grep -n "fn a_sticky_error_from_the_event_query_loses_the_device(" 6e5548f3 -- crates/contract/src/backend_cuda.rs
6e5548f3:crates/contract/src/backend_cuda.rs:12745:    fn a_sticky_error_from_the_event_query_loses_the_device() {
$ git grep -n "fn every_sticky_code_is_reported_with_its_own_name(" 6e5548f3 -- crates/contract/src/backend_cuda.rs
6e5548f3:crates/contract/src/backend_cuda.rs:12773:    fn every_sticky_code_is_reported_with_its_own_name() {
$ git grep -n "fn a_non_sticky_error_keeps_the_device(" 6e5548f3 -- crates/contract/src/backend_cuda.rs
6e5548f3:crates/contract/src/backend_cuda.rs:12812:    fn a_non_sticky_error_keeps_the_device() {
```

出力 (3):

```text
$ git grep -n -F 'fn sticky_error_description(' 6e5548f3 -- crates/contract/src/backend_cuda.rs
6e5548f3:crates/contract/src/backend_cuda.rs:429:fn sticky_error_description(code: cudarc::driver::sys::CUresult) -> Option<&'static str> {
$ git grep -n -F 'fn sticky_lost_reason(' 6e5548f3 -- crates/contract/src/backend_cuda.rs
6e5548f3:crates/contract/src/backend_cuda.rs:451:fn sticky_lost_reason(code: cudarc::driver::sys::CUresult) -> Option<DeviceLostReason> {
$ git grep -n -F 'fn enter_lost_if_sticky(' 6e5548f3 -- crates/contract/src/backend_cuda.rs
6e5548f3:crates/contract/src/backend_cuda.rs:2728:    fn enter_lost_if_sticky(
$ git grep -n -F 'fn deliver_lost(' 6e5548f3 -- crates/contract/src/backend_cuda.rs
6e5548f3:crates/contract/src/backend_cuda.rs:2787:    fn deliver_lost(&self) -> Option<Box<dyn std::any::Any + Send>> {
$ git grep -n -F 'struct LostDelivery' 6e5548f3 -- crates/contract/src/backend_cuda.rs
6e5548f3:crates/contract/src/backend_cuda.rs:2673:struct LostDelivery<'a>(&'a CudaDevice);
$ git show 6e5548f3:crates/contract/src/backend_cuda.rs | grep -c -F 'let _deliver = self.lost_delivery();'
10
$ git show 6e5548f3:crates/contract/src/backend_cuda.rs | grep -c -F 'self.driver_result('
17
```

出力 (4):

```text
$ cargo test -p fandhe-silicon-contract --features backend-cuda --lib backend_cuda::sticky_error_tests 2>&1 | grep -E '^(running|test result:)'
running 6 tests
test result: ok. 6 passed; 0 failed; 0 ignored; 0 measured; 151 filtered out; finished in 0.00s
$ cargo test -p fandhe-silicon-contract --features backend-cuda,fault-injection,native-blocking-wait --lib backend_cuda::sticky_error_device_tests 2>&1 | grep -E '^(running|test result:)|\.\.\. ignored, requires a CUDA device$'
running 6 tests
test backend_cuda::sticky_error_device_tests::a_non_sticky_error_keeps_the_device ... ignored, requires a CUDA device
test backend_cuda::sticky_error_device_tests::a_sticky_error_from_the_event_query_loses_the_device ... ignored, requires a CUDA device
test backend_cuda::sticky_error_device_tests::a_sticky_error_on_each_call_path_returns_device_lost_and_notifies_once ... ignored, requires a CUDA device
test backend_cuda::sticky_error_device_tests::a_sticky_error_while_freeing_loses_the_device ... ignored, requires a CUDA device
test backend_cuda::sticky_error_device_tests::after_a_sticky_error_every_operation_returns_device_lost ... ignored, requires a CUDA device
test backend_cuda::sticky_error_device_tests::every_sticky_code_is_reported_with_its_own_name ... ignored, requires a CUDA device
test result: ok. 0 passed; 0 failed; 6 ignored; 0 measured; 243 filtered out; finished in 0.00s
$ cargo test -p fandhe-silicon-contract --features backend-cuda --test backend_cuda_unsafe_count 2>&1 | grep -E '^(running|test result:)'
running 1 test
test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.04s
```

出力 (5):

```text
$ git diff --stat 6e5548f3^ 6e5548f3 -- Cargo.lock deps-approved.toml Cargo.toml crates/contract/Cargo.toml crates/core crates/contract/tests
$ git diff --name-only 6e5548f3^ 6e5548f3 -- crates
crates/contract/src/backend_cuda.rs
```

出力 (6):

```text
$ gh run list --branch main --event push --commit 6e5548f389ba3c607d308531c3b32cc593baa7ec --workflow ci.yml --json databaseId --jq '.[].databaseId'
45021849299
$ gh run view 45021849299 --json conclusion,headSha,jobs --jq '.conclusion, .headSha, (.jobs[]|select(.name|test("^make (verify|deny)"))|"\(.name): \(.conclusion)")'
success
6e5548f389ba3c607d308531c3b32cc593baa7ec
make deny (cargo-deny): success
make verify (fmt + clippy + test): success
make verify + build-profiles (macos-latest): success
$ gh run view 45021849299 --json jobs --jq '.jobs[]|select(.name=="make verify (fmt + clippy + test)")|.databaseId'
137206291143
$ gh run view 45021849299 --job 137206291143 --log | grep -oE 'test [a-z_:]*sticky_error_(device_)?tests::[a-z_]+ \.\.\. (ok|ignored, requires a CUDA device)' | sort | uniq -c
      2 test backend_cuda::sticky_error_device_tests::a_non_sticky_error_keeps_the_device ... ignored, requires a CUDA device
      2 test backend_cuda::sticky_error_device_tests::a_sticky_error_from_the_event_query_loses_the_device ... ignored, requires a CUDA device
      2 test backend_cuda::sticky_error_device_tests::a_sticky_error_on_each_call_path_returns_device_lost_and_notifies_once ... ignored, requires a CUDA device
      2 test backend_cuda::sticky_error_device_tests::a_sticky_error_while_freeing_loses_the_device ... ignored, requires a CUDA device
      2 test backend_cuda::sticky_error_device_tests::after_a_sticky_error_every_operation_returns_device_lost ... ignored, requires a CUDA device
      2 test backend_cuda::sticky_error_device_tests::every_sticky_code_is_reported_with_its_own_name ... ignored, requires a CUDA device
      6 test backend_cuda::sticky_error_tests::injection_replaces_one_matching_result_only ... ok
      6 test backend_cuda::sticky_error_tests::mark_is_once_and_a_later_callback_is_not_noticed ... ok
      6 test backend_cuda::sticky_error_tests::mark_keeps_the_callback_until_the_notice_is_taken ... ok
      6 test backend_cuda::sticky_error_tests::mark_with_an_exhausted_source_changes_nothing ... ok
      6 test backend_cuda::sticky_error_tests::sticky_error_description_covers_the_eleven_codes_and_not_the_others ... ok
      6 test backend_cuda::sticky_error_tests::sticky_lost_reason_carries_the_name_and_the_description ... ok
```

## 段

| 段 | 内容 | Issue |
| -- | ---- | ----- |
| 1/2 | sticky error を受けた呼び出しで device をロストへ移し、device の要る試験を足す | #3872 |
| 2/2 | 完了の条件の確かめ | #3873 |
