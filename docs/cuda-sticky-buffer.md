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

## 完了の条件の確かめ（3/3）

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-564。ポインタのみ）。

時点のコミット: `92dab066`。`docs/spec` の gitlink は `c4ee3ed818c59c8c453ffd15c8642bbc4910c2cb`。

| # | 確かめる項目 | 方法 | 結果 |
| - | ------------ | ---- | ---- |
| (1) | 試験の宣言 | 試験を足したコミットの差に `grep -c` を当てる | 出力 (1) |
| (2) | 足した試験の名前 | `git grep -n` で module と 2 つの関数を引く | 出力 (2) |
| (3) | 頁が引く既存の試験と口 | `git grep -n` で 1 つずつ引き、頁の表の行を引く | 出力 (3) |
| (4) | device に触らない試験 | `cargo test -p fandhe-silicon-contract` の 3 つの実行 | 出力 (4) |
| (5) | 依存の差 | `12dfc30d 82d6a5b0` の差と `make deps-check` | 出力 (5) |
| (6) | unsafe の数と本体の差 | `12dfc30d 82d6a5b0` の差と `unsafe` の行の数 | 出力 (6) |
| (7) | CI | 2/3 のマージの後の main の push の run | 出力 (7) |

試験を足した 1/3 の squash は `82d6a5b0`、その親は `12dfc30d`。頁を足した 2/3 の squash は `4aac3be0`。(4) の `cargo test` と (5) の `make deps-check` は作業木で流した。

出力 (1):

```text
$ git diff -U0 12dfc30d 82d6a5b0 -- crates | grep '^+' | grep -cE '^\+[[:space:]]*#\[test\]'
2
$ git diff -U0 12dfc30d 82d6a5b0 -- crates | grep '^+' | grep -cE '^\+[[:space:]]*#\[ignore'
2
```

出力 (2):

```text
$ git grep -n "mod sticky_buffer_device_tests" 92dab066 -- crates
92dab066:crates/contract/src/backend_cuda.rs:22195:mod sticky_buffer_device_tests {
$ git grep -n "fn a_buffer_freed_after_a_sticky_error_is_held_until_its_submission_is_confirmed" 92dab066 -- crates
92dab066:crates/contract/src/backend_cuda.rs:22287:    fn a_buffer_freed_after_a_sticky_error_is_held_until_its_submission_is_confirmed() {
$ git grep -n "fn a_device_requested_after_a_sticky_error_round_trips_a_buffer" 92dab066 -- crates
92dab066:crates/contract/src/backend_cuda.rs:22337:    fn a_device_requested_after_a_sticky_error_round_trips_a_buffer() {
```

出力 (3):

```text
$ git grep -n "fn after_a_sticky_error_every_operation_returns_device_lost" 92dab066 -- crates/contract/src/backend_cuda.rs
92dab066:crates/contract/src/backend_cuda.rs:19150:    fn after_a_sticky_error_every_operation_returns_device_lost() {
$ git grep -n "fn hold_or_release<" 92dab066 -- crates/contract/src/backend_cuda.rs
92dab066:crates/contract/src/backend_cuda.rs:3555:fn hold_or_release<B>(
$ git grep -n "fn release_finished" 92dab066 -- crates/contract/src/backend_cuda.rs
92dab066:crates/contract/src/backend_cuda.rs:4906:    fn release_finished(&self) {
$ git grep -n "fn enter_lost_if_sticky" 92dab066 -- crates/contract/src/backend_cuda.rs
92dab066:crates/contract/src/backend_cuda.rs:4060:    fn enter_lost_if_sticky(
$ git grep -n "fn sticky_lost_reason(" 92dab066 -- crates/contract/src/backend_cuda.rs
92dab066:crates/contract/src/backend_cuda.rs:504:fn sticky_lost_reason(code: cudarc::driver::sys::CUresult) -> Option<DeviceLostReason> {
$ git grep -n "fn arm_gate" 92dab066 -- crates/contract/src/backend_cuda.rs
92dab066:crates/contract/src/backend_cuda.rs:5453:    fn arm_gate(&self) -> Result<(), ContractError> {
$ git grep -c -F "sticky_buffer_device_tests::" 92dab066 -- docs/cuda-sticky-buffer.md
92dab066:docs/cuda-sticky-buffer.md:2
```

出力 (4):

```text
$ cargo test -p fandhe-silicon-contract --features backend-cuda,fault-injection,native-blocking-wait --lib backend_cuda::sticky_buffer_device_tests 2>&1 | grep -E '^(running|test result:)'
running 2 tests
test result: ok. 0 passed; 0 failed; 2 ignored; 0 measured; 466 filtered out; finished in 0.00s
$ cargo test -p fandhe-silicon-contract --features backend-cuda,fault-injection,native-blocking-wait --lib backend_cuda::sticky_error_device_tests::after_a_sticky_error_every_operation_returns_device_lost 2>&1 | grep -E '^(running|test result:)'
running 1 test
test result: ok. 0 passed; 0 failed; 1 ignored; 0 measured; 467 filtered out; finished in 0.00s
$ cargo test -p fandhe-silicon-contract --test backend_cuda_unsafe_count 2>&1 | grep -E '^(running|test result:)'
running 1 test
test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.09s
```

出力 (5):

```text
$ git diff --stat 12dfc30d 82d6a5b0 -- Cargo.lock deps-approved.toml Cargo.toml crates/contract/Cargo.toml
$ make deps-check; echo "exit=$?"
exit=0
```

出力 (6):

```text
$ git diff -U0 12dfc30d 82d6a5b0 -- crates | grep '^[-+]' | grep -v -e '^+++ ' -e '^--- ' | grep -c unsafe
0
$ git show 12dfc30d:crates/contract/src/backend_cuda.rs | grep -c unsafe
10
$ git show 82d6a5b0:crates/contract/src/backend_cuda.rs | grep -c unsafe
10
$ git diff --stat 12dfc30d 82d6a5b0 -- crates/contract/tests/backend_cuda_unsafe_count.rs crates/core
```

出力 (7):

```text
$ gh run list --branch main --event push --commit 4aac3be0296a541b60b64581d9ade7beefc3ff95 --workflow ci.yml --json databaseId --jq '.[].databaseId'
48454166878
$ gh run view 48454166878 --json conclusion,headSha,jobs --jq '.conclusion, .headSha, (.jobs[]|select(.name|test("^make (verify|deny)"))|"\(.name): \(.conclusion)")'
success
4aac3be0296a541b60b64581d9ade7beefc3ff95
make deny (cargo-deny): success
make verify (fmt + clippy + test): success
make verify + build-profiles (macos-latest): success
$ gh run view 48454166878 --job 148839556120 --log | grep -oE 'test backend_cuda::sticky_buffer_device_tests::[a-z_]+ \.\.\. ignored[^[:cntrl:]]*' | sort | uniq -c
      2 test backend_cuda::sticky_buffer_device_tests::a_buffer_freed_after_a_sticky_error_is_held_until_its_submission_is_confirmed ... ignored, requires a CUDA device
      2 test backend_cuda::sticky_buffer_device_tests::a_device_requested_after_a_sticky_error_round_trips_a_buffer ... ignored, requires a CUDA device
```
