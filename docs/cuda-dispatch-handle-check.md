# CUDA の背後実装の dispatch に渡すハンドルの拒否の試験（TASK-456）の所在と本リポの現状

TASK-456 の作業のうち、CUDA の背後実装の `dispatch`・`dispatch_ex` に、別の device のハンドル・ロストの後のハンドル・表に無いバッファ・解放の後のバッファを渡す device の要る試験の所在と、本リポで観測できる事実を置く。
spec の本文は転記しない（[spec-confidentiality](../.claude/rules/spec-confidentiality.md)）。

## 記録の所在

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-456。ポインタのみ）。内容・理由・経緯は本書に置かない。

## 所在

| 項目 | 事実 | 確かめ方 |
| ---- | ---- | -------- |
| 口 | `crates/contract/src/backend_cuda.rs` の `impl CommandQueue for CudaDevice` の `dispatch_ex`。`dispatch` は共通の crate の既定の本体が `dispatch_ex` を呼ぶ。照らす順は [cuda-dispatch-record](cuda-dispatch-record.md)・[cuda-dispatch-check](cuda-dispatch-check.md) | `git grep -n -F "fn dispatch_ex(" -- crates/contract/src/backend_cuda.rs` |
| バッファのハンドルの照らし | 同じファイルの `check_transfer_operand`。`dispatch_ex` は `InvalidArgument` の文に `dispatch_ex: ` を前置する | `git grep -n -F "check_transfer_operand(" -- crates/contract/src/backend_cuda.rs` |
| 解放の後の投入の拒否 | 同じファイルの `plan_transfers` | `git grep -n -F "a bound buffer was freed before submit" -- crates/contract/src/backend_cuda.rs` |
| 試験 | 同じファイルの `dispatch_handle_device_tests` と、下の表の既存の試験 | 下の「確かめ方」 |

## 現状と前提の確認（1/4）

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-456。ポインタのみ）。この節には、頁の試験が立つ実物の名前と、`git grep` の確かめ方だけを置く。

| 前提 | 頁 | 実物 | 確かめ方 |
| ---- | -- | ---- | -------- |
| TASK-23 | [test-frame](test-frame.md) | `crates/core/src/test_frame.rs`（`crates/core/src/lib.rs` の `pub mod test_frame`） | `git grep -n -F "pub mod test_frame;" -- crates/core/src/lib.rs` |
| TASK-160 | [cuda-device-request](cuda-device-request.md) | `crates/contract/src/backend_cuda.rs` の `impl DeviceProvider for CudaDeviceProvider` の `request` | `git grep -n -F "impl DeviceProvider for CudaDeviceProvider" -- crates/contract/src/backend_cuda.rs` |
| TASK-188 | [cuda-device-lost](cuda-device-lost.md) | 同じファイルの `simulate_device_lost` | `git grep -n -F "fn simulate_device_lost(" -- crates/contract/src/backend_cuda.rs` |
| TASK-188 | [cuda-device-lost](cuda-device-lost.md) | 同じファイルの `lost_invalidation_device_tests` | `git grep -n -F "mod lost_invalidation_device_tests" -- crates/contract/src/backend_cuda.rs` |
| TASK-293 | [cuda-lost-reason](cuda-lost-reason.md) | 同じファイルの `lost_reason_device_tests` | `git grep -n -F "mod lost_reason_device_tests" -- crates/contract/src/backend_cuda.rs` |
| TASK-343 | [cuda-handle-check](cuda-handle-check.md) | `crates/contract/tests/backend_cuda_handle_check.rs` | `git ls-files crates/contract/tests/backend_cuda_handle_check.rs` |
| TASK-805 | [cuda-dispatch-record](cuda-dispatch-record.md) | 同じ `backend_cuda.rs` の `impl CommandQueue for CudaDevice` の `dispatch_ex` | `git grep -n -F "impl CommandQueue for CudaDevice" -- crates/contract/src/backend_cuda.rs` |
| TASK-434 | [metal-dispatch-handle-check](metal-dispatch-handle-check.md) | `crates/contract/src/backend_metal.rs` の `imp::dispatch_check_device_tests` | `git grep -n -F "mod dispatch_check_device_tests" -- crates/contract/src/backend_metal.rs` |

## device の要る試験（2/4・3/4）

device に触る試験で、どれも `#[ignore = "requires a CUDA device"]` を付ける。どの試験も本体を別のスレッドで流し、30 秒以内に終わらなければ失敗とする。カーネルは試験が CUDA C で渡し、1 回の dispatch が 4 バイトの数え先に 4 を足す。ハンドルの写しと、払い出していない識別子のハンドルは `BufferHandle::__backend_new` で作る。

拒む呼び出しは、どの入力でも `dispatch` と `dispatch_ex` の両方で行う。

| 試験 | 入力 | 照らす値 |
| ---- | ---- | -------- |
| `another_devices_handles_are_rejected_by_dispatch_and_the_same_ids_stay_intact` | 2 つの device で、最初のバッファと最初のパイプラインを 1 つずつ作る（バッファの識別子もパイプラインの内部 id も 2 つの device で同じ）。通る dispatch を 1 件記録した記録先に、別の device のバッファ・別の device のパイプライン・その両方を渡す | どれも `DeviceMismatch` で、記録は 1 件のまま。投入した後の数え先は、自 device のものが 4 だけ増え、別の device のものは変わらない |
| `dispatch_after_a_loss_returns_device_lost_before_checking_the_handles` | 通る dispatch を 1 件記録した後に模擬のロストを起こし、その記録先に、ロストの前に作った自 device のパイプラインとバッファ・別の device のバッファ・別の device のパイプライン・`free` の前に写したバッファのハンドルを渡す | どれもロストの後の `generation()` の `DeviceLost` で、記録は 1 件のまま。別の device の数え先は変わらない |
| `unknown_and_freed_buffers_are_rejected_by_dispatch_before_recording` | 通る dispatch を 1 件記録した記録先に、識別子 0 と `u64::MAX` のハンドルと、`free` の前に写したハンドルを渡す。解放したバッファの実体は、呼ぶ前に別のバッファが再利用している | どれも `InvalidArgument` の `dispatch_ex: unknown buffer handle` で、記録は 1 件のまま。投入した後の数え先は、記録した 1 件の分だけ増え、再利用したバッファの値は変わらない |
| `submit_rejects_a_bound_buffer_freed_and_reused_after_recording` | dispatch を 2 件記録した後に、2 件目のバッファを `free` し、その実体を別のバッファが再利用してから投入する | `submit` は `InvalidArgument` の `a bound buffer was freed before submit (binding slot 0)` で、投入の数は進まない。1 件目の数え先と再利用したバッファの値は変わらない。再利用したバッファを束縛し直した dispatch は投入でき、値が 4 増える |

同じ口の近い入力を照らす既存の試験（どれも `crates/contract/src/backend_cuda.rs`）:

| 試験 | module | 照らす値 |
| ---- | ------ | -------- |
| `dispatch_and_dispatch_ex_reject_a_pipeline_of_another_device_with_the_same_id` | `dispatch_check_device_tests` | 別の device の同じ内部 id のパイプラインは `DeviceMismatch` で、記録先の前の記録は変わらない |
| `dispatch_and_dispatch_ex_reject_a_pipeline_of_another_device_before_recording` | `dispatch_device_tests` | 別の device のパイプラインは `DeviceMismatch` で、空の記録先に何も足さない |
| `the_listed_operations_issue_nothing_after_the_loss` | `lost_invalidation_device_tests` | 模擬のロストの後は、`dispatch`・`dispatch_ex` を含む並べた操作が `DeviceLost` を返す |
| `submit_rejects_a_bound_buffer_freed_before_submit_and_enqueues_nothing` | `dispatch_device_tests` | 記録の後に `free` したバッファを含む投入は slot を含む `InvalidArgument` で、同じ記録先の前のクリアも積まない |

| 項目 | 値 |
| ---- | -- |
| module | `dispatch_handle_device_tests`（`crates/contract/src/backend_cuda.rs`） |
| `cfg` | `#[cfg(all(test, feature = "native-blocking-wait", feature = "fault-injection"))]` |

## 確かめ方

```bash
cargo test -p fandhe-silicon-contract --features backend-cuda,fault-injection,native-blocking-wait --lib backend_cuda::dispatch_handle_device_tests
cargo test -p fandhe-silicon-contract --test backend_cuda_unsafe_count
```

device の無い環境では、1 本目は 4 件が `ignored` と数えられる。device のある環境では `-- --ignored` を付けて流す。

## 完了の条件の確かめ（4/4）

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-456。ポインタのみ）。

時点のコミット: `0b5ee30b`。1/4 の squash は `9af75249`、2/4・3/4 の squash は `1a249607`（どちらも `0b5ee30b` の祖先）。

| # | 確かめる項目 | 方法 | 結果 |
| - | ------------ | ---- | ---- |
| (1) | 試験の宣言 | `0b5ee30b` の `backend_cuda.rs` の `dispatch_handle_device_tests` に `grep -c` を当てる | 出力 (1) |
| (2) | 試験の名前 | `git grep -n` で 4 個の関数名を引く（行番号は出力のとおりで、名前で引く） | 出力 (2) |
| (3) | 照らしの所在 | `git grep -n -F` で関数名 2 つと 3 つの字句を引く | 出力 (3) |
| (4) | 型検査 | `backend-cuda,fault-injection,native-blocking-wait` の clippy の終了コード | 出力 (4) |
| (5) | 依存 | 1/4 と 2/4・3/4 の squash の、それぞれの親との依存のファイルの差と `make deps-check` の終了コード | 出力 (5) |
| (6) | unsafe | 個数の試験と、2/4・3/4 の squash の `crates` の差の `unsafe` を含む増減の行の数 | 出力 (6) |
| (7) | 変えたファイル | 2/4・3/4 の squash と 1/4 の squash の、それぞれの親との差のファイル名 | 出力 (7) |
| (8) | CI | 2 つの squash を祖先に持つ main の push の run の conclusion と、`dispatch_handle_device_tests` の `ignored` の行 | 出力 (8) |

(4) の `cargo clippy` と (5) の `make deps-check` と (6) の個数の試験の `cargo test` は作業木で流した。1/4 の squash の push の run は後の push で打ち切られたので、(8) は 2 つの squash を祖先に持つ後の main の run を引く。

出力 (1):

```text
$ git show 0b5ee30b:crates/contract/src/backend_cuda.rs | awk '/^mod dispatch_handle_device_tests \{$/{f=1} f{print} f&&/^}$/{exit}' | grep -c '^[[:space:]]*#\[test\]'
4
$ git show 0b5ee30b:crates/contract/src/backend_cuda.rs | awk '/^mod dispatch_handle_device_tests \{$/{f=1} f{print} f&&/^}$/{exit}' | grep -c -F '#[ignore = "requires a CUDA device"]'
4
```

出力 (2):

```text
$ git grep -n -e "fn another_devices_handles_are_rejected_by_dispatch_and_the_same_ids_stay_intact(" -e "fn dispatch_after_a_loss_returns_device_lost_before_checking_the_handles(" -e "fn unknown_and_freed_buffers_are_rejected_by_dispatch_before_recording(" -e "fn submit_rejects_a_bound_buffer_freed_and_reused_after_recording(" 0b5ee30b -- crates/contract/src/backend_cuda.rs
0b5ee30b:crates/contract/src/backend_cuda.rs:14568:    fn another_devices_handles_are_rejected_by_dispatch_and_the_same_ids_stay_intact() {
0b5ee30b:crates/contract/src/backend_cuda.rs:14607:    fn dispatch_after_a_loss_returns_device_lost_before_checking_the_handles() {
0b5ee30b:crates/contract/src/backend_cuda.rs:14648:    fn unknown_and_freed_buffers_are_rejected_by_dispatch_before_recording() {
0b5ee30b:crates/contract/src/backend_cuda.rs:14682:    fn submit_rejects_a_bound_buffer_freed_and_reused_after_recording() {
```

出力 (3):

```text
$ git grep -n -F -e 'fn check_transfer_operand(' -e 'fn plan_transfers(' -e '"dispatch_ex: {msg}"' -e '"unknown buffer handle".into(),' -e '"a bound buffer was freed before submit (binding slot {slot})"' 0b5ee30b -- crates/contract/src/backend_cuda.rs
0b5ee30b:crates/contract/src/backend_cuda.rs:2039:            "dispatch_ex: {msg}"
0b5ee30b:crates/contract/src/backend_cuda.rs:2142:            "dispatch_ex: {msg}"
0b5ee30b:crates/contract/src/backend_cuda.rs:2193:fn check_transfer_operand(operand: TransferOperand) -> Result<TransferEntry, ContractError> {
0b5ee30b:crates/contract/src/backend_cuda.rs:2204:            "unknown buffer handle".into(),
0b5ee30b:crates/contract/src/backend_cuda.rs:2592:fn plan_transfers(
0b5ee30b:crates/contract/src/backend_cuda.rs:2608:                        "a bound buffer was freed before submit (binding slot {slot})"
0b5ee30b:crates/contract/src/backend_cuda.rs:5356:                                ContractError::InvalidArgument(format!("dispatch_ex: {msg}"))
```

出力 (4):

```text
$ cargo clippy -p fandhe-silicon-contract --all-targets --features backend-cuda,fault-injection,native-blocking-wait -- -D warnings > /dev/null 2>&1; echo "exit=$?"
exit=0
```

出力 (5):

```text
$ git diff --stat 9af75249^ 9af75249 -- Cargo.toml Cargo.lock deps-approved.toml crates/contract/Cargo.toml
$ git diff --stat 1a249607^ 1a249607 -- Cargo.toml Cargo.lock deps-approved.toml crates/contract/Cargo.toml
$ make deps-check > /dev/null 2>&1; echo "exit=$?"
exit=0
```

出力 (6):

```text
$ cargo test -p fandhe-silicon-contract --test backend_cuda_unsafe_count 2>&1 | grep -E '^(running|test result:)'
running 1 test
test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.07s
$ git diff -U0 1a249607^ 1a249607 -- crates | grep '^[-+]' | grep -v -e '^--- ' -e '^+++ ' | grep -c unsafe
0
```

出力 (7):

```text
$ git diff --name-only 1a249607^ 1a249607
CLAUDE.md
README.md
crates/contract/src/backend_cuda.rs
docs/cuda-dispatch-handle-check.md
$ git diff --name-only 9af75249^ 9af75249
CLAUDE.md
README.md
docs/cuda-dispatch-handle-check.md
```

出力 (8):

```text
$ git merge-base --is-ancestor 9af75249 0b5ee30b; echo "exit=$?"
exit=0
$ git merge-base --is-ancestor 1a249607 0b5ee30b; echo "exit=$?"
exit=0
$ gh run view 47943204949 --json conclusion,headSha --jq '.conclusion, .headSha'
success
0b5ee30be01c88643471565fd45eb814847a0c50
$ gh run view 47943204949 --json jobs --jq '.jobs[] | select(.name | test("verify|deny")) | "\(.name)\t\(.conclusion)"'
make deny (cargo-deny)	success
make verify (fmt + clippy + test)	success
make verify + build-profiles (macos-latest)	success
$ gh run view 47943204949 --job 147062019061 --log | grep -oE 'backend_cuda::dispatch_handle_device_tests::[a-z_0-9]+ \.\.\. ignored, requires a CUDA device' | sort | uniq -c
      2 backend_cuda::dispatch_handle_device_tests::another_devices_handles_are_rejected_by_dispatch_and_the_same_ids_stay_intact ... ignored, requires a CUDA device
      2 backend_cuda::dispatch_handle_device_tests::dispatch_after_a_loss_returns_device_lost_before_checking_the_handles ... ignored, requires a CUDA device
      2 backend_cuda::dispatch_handle_device_tests::submit_rejects_a_bound_buffer_freed_and_reused_after_recording ... ignored, requires a CUDA device
      2 backend_cuda::dispatch_handle_device_tests::unknown_and_freed_buffers_are_rejected_by_dispatch_before_recording ... ignored, requires a CUDA device
```

## 段

| 段 | 内容 | Issue |
| -- | ---- | ----- |
| 1/4 | 前提の実物の所在の節を足す | #4847 |
| 2/4 | 別の device のハンドルとロストの後のハンドルの device の要る試験を ignore 付きで足す | #4848 |
| 3/4 | 表に無いバッファと解放の後のバッファの device の要る試験を ignore 付きで足す | #4849 |
| 4/4 | 完了の条件の確かめ | #4850 |
