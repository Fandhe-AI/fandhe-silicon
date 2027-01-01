# Vulkan の背後実装の試験用の門

TASK-332 の作業のうち、Vulkan の背後実装の試験用の門 `arm_gate`・`open_gate` の所在と、本リポで観測できる事実を置く。
spec の本文は転記しない（[spec-confidentiality](../.claude/rules/spec-confidentiality.md)）。

## 記録の所在

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-332。ポインタのみ）。内容・理由・経緯は本書に置かない。

## 所在

| 項目 | 事実 | 確かめ方 |
| ---- | ---- | -------- |
| 実装 | `crates/contract/src/backend_vulkan.rs` の 1 ファイル | `crates/contract/src/backend_vulkan.rs` |
| 口 | `VulkanDevice` の `FaultHooks` の `arm_gate`・`open_gate` | `grep -n 'fn arm_gate\|fn open_gate' crates/contract/src/backend_vulkan.rs` |
| cfg | feature `backend-vulkan` と `fault-injection`、かつ `not(target_arch = "wasm32")`。Apple の target では `backend-vulkan-portability` も要る（[vulkan-apple-build](vulkan-apple-build.md)） | `crates/contract/src/lib.rs` |
| 非公開の型と関数 | `GateValues`・`GateInner`・`signal_gate`・`spawn_gate_expiry`・`gate_available`・`GATE_EXPIRY` | `grep -n 'struct GateValues\|struct GateInner\|fn signal_gate\|fn spawn_gate_expiry\|fn gate_available\|const GATE_EXPIRY' crates/contract/src/backend_vulkan.rs` |
| 試験 | 同じファイルの `gate_value_tests` module。device に触らない | `cargo test -p fandhe-silicon-contract --features backend-vulkan,fault-injection --lib backend_vulkan::gate_value_tests` |

## 門の仕込みと開け（1/3）

### 門を使える device

- feature `fault-injection` のビルドだけで、device の作成のときに実効の版が 1.2 以上かつ variant が 0 なら `get_physical_device_features2`（`pNext` に `VkPhysicalDeviceTimelineSemaphoreFeatures`）で機能を取得する
- 機能がある device だけ、`create_device` の `pNext` に同じ型で `timeline_semaphore` を有効にして作る。拡張は有効にしない
- 上の条件を満たす device が門を使える。満たさない device は `arm_gate` が `Unsupported` を返す

### arm_gate と open_gate

| 呼び出し | 条件 | 返す値と状態 |
| -------- | ---- | ------------ |
| `arm_gate` | 門を使えない device | `Unsupported { op: "arm_gate", backend: Vulkan }` |
| `arm_gate` | 門を使える device で最初の呼び出し | 初めの値 0 の timeline semaphore を 1 つ作って `Ok`。門を仕込む |
| `arm_gate` | semaphore の作成に失敗 | `BackendFailure { op: "arm_gate" }`。状態は変わらない |
| `arm_gate` | 2 回目以降 | semaphore を作り直さず、門を仕込んで `Ok` |
| `open_gate` | 仕込みがあり、積んだ値が開けた値より大きい | 仕込みを外し、積んだ最大の値まで CPU から signal して `Ok` |
| `open_gate` | 開けていない値が無い、または門を使えない device | `Ok`。何度呼んでもよい |
| `open_gate` | signal の失敗 | `BackendFailure { op: "open_gate" }` |

### 投入で門を待つ条件と値の進み方

- 投入は `submit` と `submit_many` のどちらも `submit_empty` を通る。投入の表の錠、次に門の錠の順に取る
- 仕込みが無い投入は、これまでの形のまま投入する
- 仕込みがあり、semaphore があれば、見張りのスレッドを起こしてから、`SubmitInfo` に門の semaphore を 1 つ（段は `ALL_COMMANDS`、`pNext` の `VkTimelineSemaphoreSubmitInfo` が待ちの値を持つ）つないで投入する

| 場合 | 門の値の状態 | 返す値 |
| ---- | ------------ | ------ |
| 投入が成功 | 仕込みを外し、積んだ最大の値を投入の値にする | 印 |
| `queue_submit` が失敗 | 仕込みを残し、積んだ最大の値を投入の値にする（値は使い回さない） | 投入の失敗の値 |
| 見張りのスレッドを起こせない | 値は進めず、仕込みも残す | `BackendFailure { op: "submit" または "submit_many" }`（文字列の頭は `gate expiry thread could not start: `） |
| 値が尽きた、または semaphore が無い | 値は進めない | `BackendFailure`（文字列は `gate is not available`） |
| 投入の前に拒む呼び出し（空でない `wait`・別 device の記録先・空の列など） | 門に触らず、仕込みは残る | これまでの拒む値 |

- `submit_many` の列は 1 つの門を待つ
- 作った fence と command buffer は、見張りを起こせないとき・値が尽きたときにその場で解放する

### 見張りのスレッド

- 名前は `vulkan-gate-expiry`。`GATE_EXPIRY`（500 ms）だけ眠り、門の錠だけを取る
- 値の門が閉じたままなら、その値まで CPU から signal する。失敗したときは 20 ms 空けて最大 3 回まで試す
- 3 回とも失敗したときは最後の失敗を門の錠の中の `expiry_failure` に残す。残っている間は、後続の `arm_gate`・`open_gate`・投入が `BackendFailure` を返す

### Drop

- 最初に門の錠を取り、開けていない値があれば signal して、device と semaphore を錠から外す
- signal に失敗したときは、投入の表を手放し、command pool・device・instance も破棄せずに手放す。`vkDeviceWaitIdle` は呼ばない
- 今の待ちと解放の後、手放していなければ、取り出した semaphore を 1 回だけ破棄する

### 試験

| 試験 | 確かめること |
| ---- | ------------ |
| `retry_gate_signal_stops_at_the_first_success` | 2 回目で成功する signal は、2 回呼んで `Ok(())` |
| `retry_gate_signal_returns_the_last_failure_after_the_limit` | 3 回とも失敗する signal は、3 回呼んで最後の失敗を返す |
| `gate_expiry_failure_is_reported_as_a_backend_failure` | `expiry_failure` が無ければ `Ok`。残っていれば `BackendFailure { op: "arm_gate", .. }` |
| `gate_values_without_an_arm_wait_for_nothing` | 仕込まなければ `next_wait` は `Ok(None)` |
| `gate_values_arm_twice_make_one_gate_and_issue_clears_the_arm` | 2 回の `arm` は `Ok(Some(1))`。`issue(1)` で `Ok(None)`、次の `arm` で `Ok(Some(2))` |
| `gate_values_skip_keeps_the_arm_and_consumes_the_value` | `skip(1)` の後の `next_wait` は `Ok(Some(2))` |
| `gate_values_open_all_without_issued_gates_is_none_and_clears_the_arm` | 積んだ門が無ければ `open_all` は `None`。仕込みは外れる |
| `gate_values_open_all_returns_the_highest_issued_value_once` | 2 つ積んで仕込んだ後の `open_all` は `Some(2)`。仕込みが外れ、`opened(2)` の後は `None` |
| `gate_values_expire_opens_only_a_closed_gate` | `expire` は閉じたままの値だけ `Some`。開けた値は `None` |
| `gate_values_opened_never_lowers` | `opened` は開けた値を下げない |
| `gate_values_next_wait_fails_when_the_values_run_out` | 積んだ値が `u64::MAX` のとき `next_wait` は `Err(())` |
| `gate_available_requires_variant_zero_version_1_2_and_the_feature` | 1.2・1.3 で機能ありは `true`。1.2 で機能なし・1.1・variant が 0 でない版は `false` |
| `gate_expiry_is_500_ms` | `GATE_EXPIRY` は 500 ms |

## 確かめ方

```text
cargo test -p fandhe-silicon-contract --features backend-vulkan,fault-injection --lib backend_vulkan
cargo test -p fandhe-silicon-contract --features backend-vulkan --test backend_vulkan_unsafe_count
```

- 1 行目は `failed` が 0。device の要る試験は `ignored` と数えられる
- 2 行目は 1 passed。個数テストの `block` は 39

## device の要る試験（2/3）

module `gate_device_tests` は feature `fault-injection` を付けたときだけコンパイルされる。どれも device が要る試験として無視の印を付けてあり、`ComputeOnly`・`ProductIndependent` の device を開く。口は `fandhe_silicon_core::fault::inject(device.fault_hooks(), HookFault::ArmGate)`・`HookFault::OpenGate` から呼ぶ。完了は `poll` を上限 30 秒で回して確かめ、投入する記録先は空のまま。

| 試験 | 照らす値 |
| ---- | -------- |
| `an_armed_gate_holds_a_submission_pending_until_open_gate` | 仕込んでから `submit` した印の `poll` は、`GATE_EXPIRY / 4` の間ずっと `Pending`。`open_gate` の後、`GATE_EXPIRY / 2` 未満で `Complete` に届く。続けてもう 1 回の `open_gate` も `Ok(())` |
| `a_gate_opened_before_the_submission_lets_it_complete` | 仕込んで `open_gate` してから `submit` した印は、`submit` の前から測って `GATE_EXPIRY / 2` 未満で `Complete` に届く |
| `an_unopened_gate_completes_no_sooner_than_the_gate_expiry` | 仕込んでから `submit` し、開けずに待つと、`submit` の前から測った `Complete` に届くまでの時間は `GATE_EXPIRY` 以上 |
| `a_rejected_submission_leaves_the_gate_armed_for_the_next_one` | 仕込んだ後の空でない `wait` の `submit` は `Unsupported { backend: Vulkan, .. }`。次の `submit` の印の `poll` は `GATE_EXPIRY / 4` の間ずっと `Pending`。`open_gate` の後、`submit` の前から測って `GATE_EXPIRY / 2` 未満で `Complete` に届く |
| `dropping_the_device_opens_the_gate_without_waiting_for_the_expiry` | 仕込んで `submit` し、印が `Pending` のまま device を `drop` すると、`GATE_EXPIRY / 2` より短い時間で返る |

### 確かめ方

```bash
cargo test -p fandhe-silicon-contract --features backend-vulkan,fault-injection --lib backend_vulkan::gate_device_tests -- --ignored --test-threads=1
```

device の無い環境で `--ignored` を付けずに流すと、`0 passed; 0 failed; 5 ignored` と数えられる。

## 完了の条件の確かめ（3/3）

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-332。ポインタのみ）。

時点のコミット: `30e5bce4`

`docs/spec` の gitlink: `63d91e189356fd75dee8b20811f8ba563bee4ce1`

| # | 確かめ | コマンド | 結果 |
| - | ------ | -------- | ---- |
| 1 | 試験の宣言の数 | `backend_vulkan.rs` の行頭の `#[test]`・`#[ignore` を `grep -c` で数える | 90・18 |
| 2 | 門の試験の名前 | `git grep -n -E 'fn (<18 本の名前>)\(' -- crates/contract/src/backend_vulkan.rs` | 18 行（`gate_value_tests` 13 本・`gate_device_tests` 5 本） |
| 3 | 4 つの関数の所在 | `git grep -n -E 'fn (arm_gate\|open_gate\|signal_gate\|spawn_gate_expiry)\(' -- crates/contract/src/backend_vulkan.rs` | `signal_gate` 1066・`spawn_gate_expiry` 1100・`arm_gate` 1847・`open_gate` 1883（`impl FaultHooks for VulkanDevice` の中）。4553 行目の `open_gate` は `gate_device_tests` の試験の補助 |
| 4 | 単体試験 | `cargo test -p fandhe-silicon-contract --features backend-vulkan,fault-injection --lib backend_vulkan` | `71 passed; 0 failed; 12 ignored`、終了コード 0 |
| 5 | `gate_device_tests` の宣言 | `cargo test -p fandhe-silicon-contract --features backend-vulkan,fault-injection --lib backend_vulkan::gate_device_tests` | `0 passed; 0 failed; 5 ignored`、終了コード 0 |
| 6 | 個数テスト | `cargo test -p fandhe-silicon-contract --features backend-vulkan --test backend_vulkan_unsafe_count` | `1 passed`、終了コード 0。`block` は 39 |
| 7 | 依存と crates の差 | `git diff --stat 2a00fec1^ 30e5bce4 -- Cargo.lock deps-approved.toml crates/core \| wc -l` | 0 |
| 8 | CI | `gh run view 46391224684 --json conclusion,headSha,jobs` | `conclusion` は `success`、`headSha` は時点のコミットの完全な SHA。`make verify (fmt + clippy + test)`・`make verify + build-profiles (macos-latest)`・`make deny (cargo-deny)` は `success` |

### 出力

```text
$ grep -c '^ *#\[test\]' crates/contract/src/backend_vulkan.rs
90
$ grep -c '^ *#\[ignore' crates/contract/src/backend_vulkan.rs
18
$ (行 4) test result: ok. 71 passed; 0 failed; 12 ignored; 0 measured; 13 filtered out
$ (行 5) test result: ok. 0 passed; 0 failed; 5 ignored; 0 measured; 91 filtered out
$ (行 6) test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out
$ (行 7) 0
```

行 2 の 18 行は次の関数。

```text
4395 retry_gate_signal_stops_at_the_first_success
4414 retry_gate_signal_returns_the_last_failure_after_the_limit
4429 gate_expiry_failure_is_reported_as_a_backend_failure
4440 gate_values_without_an_arm_wait_for_nothing
4446 gate_values_arm_twice_make_one_gate_and_issue_clears_the_arm
4458 gate_values_skip_keeps_the_arm_and_consumes_the_value
4467 gate_values_open_all_without_issued_gates_is_none_and_clears_the_arm
4475 gate_values_open_all_returns_the_highest_issued_value_once
4489 gate_values_expire_opens_only_a_closed_gate
4498 gate_values_opened_never_lowers
4506 gate_values_next_wait_fails_when_the_values_run_out
4514 gate_available_requires_variant_zero_version_1_2_and_the_feature
4527 gate_expiry_is_500_ms
4584 an_armed_gate_holds_a_submission_pending_until_open_gate
4602 a_gate_opened_before_the_submission_lets_it_complete
4615 an_unopened_gate_completes_no_sooner_than_the_gate_expiry
4627 a_rejected_submission_leaves_the_gate_armed_for_the_next_one
4654 dropping_the_device_opens_the_gate_without_waiting_for_the_expiry
```

device の要る試験は流していない。`ignored` と数えられる値だけを記録する。

## 解放の保留の数（4/6）

| 項目 | 事実 | 確かめ方 |
| ---- | ---- | -------- |
| 口 | `impl MemoryOps for VulkanDevice` の `pending_release_count`。既定の `None` を上書きする | `git grep -n "fn pending_release_count" -- crates/contract/src/backend_vulkan.rs` |
| 試験 | `pending_release_count_tests`（`crates/contract/src/backend_vulkan.rs`。`#[cfg(test)]`） | 下のコマンド |

device に触らない試験 1 本が、解放を保留するバッファの一覧の数え方を照らす。

| 試験 | 照らす値 |
| ---- | -------- |
| `each_held_buffer_counts_once_even_for_the_same_submission` | 同じ投入の番号で積んだ 2 つと別の番号の 1 つで数が 3。終わった番号の 2 つを外すと 1 |

```bash
cargo test -p fandhe-silicon-contract --features backend-vulkan --lib pending_release_count_tests
```

## 解放の保留の数の device の要る試験（5/6）

公開の口（`Device::memory`・`Device::queue`・`Device::fault_hooks`）だけを呼ぶ統合の試験。どの試験も本体を別のスレッドで流し、30 秒で打ち切る。バッファは 64 バイト。

| 試験 | 呼ぶ口 | 照らす値 |
| ---- | ------ | -------- |
| `a_freed_copy_source_is_counted_until_the_gated_copy_completes` | 門を仕込んでコピーを投入し、コピーに使っていないバッファと元を `free` し、門を開けて `Complete` まで `poll` し、空の投入をしてから、先に `download_blocking` を呼び、先を `free` する | 数は始めに `Some(0)`、使っていないバッファの `free` の後も `Some(0)`、元の `free` の後に `Some(1)`。門を開ける前の `poll` は `Pending` で数は `Some(1)` のまま。`Complete` の後の空の投入の後に `Some(0)`。`download_blocking` の内容は元に書いた内容と同じ。先の `free` の後も `Some(0)` |
| `reading_the_count_does_not_release_held_buffers` | 門で止めたコピーの元を `free` し、門を開け、先の `download_blocking` を通るまで繰り返してから `pending_release_count` を 2 回呼び、`poll` を呼ぶ | 先の `download_blocking` は、通るまで `InvalidArgument("buffer is in use by an unfinished submission")` で、通ると元に書いた内容。その後の数は 2 回とも `Some(1)`。`poll` は `Complete` で、その後の数は `Some(0)` |

| 項目 | 値 |
| ---- | -- |
| ファイル | `crates/contract/tests/backend_vulkan_pending_release.rs` |
| `required-features` | `backend-vulkan`・`fault-injection`・`native-blocking-wait`（`crates/contract/Cargo.toml` の `[[test]]`） |
| `#[ignore]` | `requires a Vulkan device` |

```bash
cargo test -p fandhe-silicon-contract --features backend-vulkan,fault-injection,native-blocking-wait --test backend_vulkan_pending_release
```

2 件が `ignored` と数えられる。

## 完了の条件の確かめ（6/6）

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-332。ポインタのみ）。

時点のコミット: `551d0aa4`

`docs/spec` の gitlink: `65e105d83a3d045f75ef0249555130d4ac13f27d`

| # | 確かめ | コマンド | 結果 |
| - | ------ | -------- | ---- |
| 1 | 試験の宣言の数 | `backend_vulkan.rs` の行頭の `#[test]`・`#[ignore`、`tests/backend_vulkan_pending_release.rs` の `#[test]`・`#[ignore` を `grep -c` で数える | 123・19・2・2 |
| 2 | 試験の名前 | `git grep -n -E 'fn (each_held_buffer_counts_once_even_for_the_same_submission\|a_freed_copy_source_is_counted_until_the_gated_copy_completes\|reading_the_count_does_not_release_held_buffers)\(' -- crates/contract/src/backend_vulkan.rs crates/contract/tests/backend_vulkan_pending_release.rs` | 3 行（`backend_vulkan.rs` 6699・`backend_vulkan_pending_release.rs` 131・166） |
| 3 | 口の所在 | `git grep -n 'fn pending_release_count' -- crates/contract/src/backend_vulkan.rs` | 1 行（2921。`impl MemoryOps for VulkanDevice` の中） |
| 4 | 単体試験 | `cargo test -p fandhe-silicon-contract --features backend-vulkan --lib pending_release_count_tests` | `1 passed; 0 failed; 0 ignored`、終了コード 0 |
| 5 | 統合の試験の宣言 | `cargo test -p fandhe-silicon-contract --features backend-vulkan,fault-injection,native-blocking-wait --test backend_vulkan_pending_release` | `0 passed; 0 failed; 2 ignored`、終了コード 0 |
| 6 | 個数テスト | `cargo test -p fandhe-silicon-contract --features backend-vulkan --test backend_vulkan_unsafe_count` | `1 passed`、終了コード 0。`block` は 44 |
| 7 | 依存と crates の差 | `git diff --stat 8f87f662^ 551d0aa4 -- Cargo.lock deps-approved.toml crates/core \| wc -l` | 0 |
| 8 | CI | `gh run view 46571894734 --json conclusion,headSha,jobs` | `conclusion` は `success`、`headSha` は時点のコミットの完全な SHA。`make verify (fmt + clippy + test)`・`make verify + build-profiles (macos-latest)`・`make deny (cargo-deny)` は `success` |

### 出力

```text
$ grep -c '^ *#\[test\]' crates/contract/src/backend_vulkan.rs
123
$ grep -c '^ *#\[ignore' crates/contract/src/backend_vulkan.rs
19
$ grep -c '^#\[test\]' crates/contract/tests/backend_vulkan_pending_release.rs
2
$ grep -c '^#\[ignore' crates/contract/tests/backend_vulkan_pending_release.rs
2
$ (行 4) test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 101 filtered out
$ (行 5) test result: ok. 0 passed; 0 failed; 2 ignored; 0 measured; 0 filtered out
$ (行 6) test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out
$ (行 7) 0
```

device の要る試験は流していない。`ignored` と数えられる値だけを記録する。
