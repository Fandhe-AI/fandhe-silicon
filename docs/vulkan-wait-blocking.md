# Vulkan の背後実装の `wait_blocking`（TASK-600）の所在と本リポの現状

TASK-600 の作業のうち、Vulkan の背後実装の `CommandQueue::wait_blocking` の所在と、本リポで観測できる事実を置く。
spec の本文は転記しない（[spec-confidentiality](../.claude/rules/spec-confidentiality.md)）。

## 記録の所在

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-600。ポインタのみ）。内容・理由・経緯は本書に置かない。

## 所在

| 項目 | 事実 | 確かめ方 |
| ---- | ---- | -------- |
| `wait_blocking` | `crates/contract/src/backend_vulkan.rs` の `impl CommandQueue for VulkanDevice` の `wait_blocking`（feature `native-blocking-wait`） | `git grep -n "fn wait_blocking" -- crates/contract/src/backend_vulkan.rs` |
| 待つ前の段と印 | 同じファイルの `Submissions::wait_step`・`Submissions::mark_wait_failure`・`Submissions::restore_held`・`enum WaitStep`・`enum WaitFailure` | `git grep -n "fn wait_step\|fn mark_wait_failure\|fn restore_held\|enum WaitStep\|enum WaitFailure" -- crates/contract/src/backend_vulkan.rs` |
| 待ちの部品 | 同じファイルの `check_wait_token`・`unissued_wait_error`・`wait_timeout_nanos`・`wait_fence_result`・`wait_slice_nanos`・`wait_in_slices`・`WAIT_SLICE` | `git grep -n "fn wait_in_slices\|const WAIT_SLICE" -- crates/contract/src/backend_vulkan.rs` |
| 投入済みの表と回収 | [vulkan-command-submit](vulkan-command-submit.md) | 同左 |
| 門 | [vulkan-fault-gate](vulkan-fault-gate.md) | 同左 |
| 模擬のロスト | [vulkan-simulated-device-lost](vulkan-simulated-device-lost.md) | 同左 |
| 単体試験 | 同じファイルの `mod wait_value_tests` | 下の「待つ前の照らしと待ちの部品（1/3）」 |

## 待つ前の照らしと待ちの部品（1/3）

`wait_blocking` は投入済みの表の錠を握ったまま、次の順に照らす。どれにも当たらなければ待つ。

| 順 | 照らすこと | 返す値 |
| -- | ---------- | ------ |
| 1 | 投入済みの表の回収 | 返す値なし |
| 2 | ロスト済み | 呼んだ時点の `generation()` の `DeviceLost` |
| 3 | 別 device の印 | `DeviceMismatch`（表に触らない） |
| 4 | 世代違いの印 | 印の世代の `DeviceLost` |
| 5 | 払い出していない番号（0 を含む） | 待たずに `InvalidArgument("wait_blocking: sequence <n> was not returned by submit on this device (last returned: <最後の番号>)")` |
| 6 | 待ちが失敗した番号 | その失敗の値（最初の値のまま） |
| 7 | fence の状態の取得が `VK_ERROR_DEVICE_LOST` で回収された番号 | `DeviceLost`。この呼び出しの中で device をロストへ移し、移した後の `generation()` を載せる |
| 8 | 回収済みの番号 | `Ok(())` |

待ちは `vkWaitForFences`（fence 1 つ・`waitAll` 真）。

| ビルド | 待ち方 |
| ------ | ------ |
| `fault-injection` なし | 1 回。`None` は `u64::MAX` ナノ秒。`Some(d)` で `d` が `u64` のナノ秒に収まらないときも `u64::MAX` ナノ秒の 1 回の待ちになる |
| `fault-injection` あり | 1 回 `WAIT_SLICE`（50 ms）以下の小分けを繰り返す。締め切りは呼んだ時点に `timeout` を足した時点。`None` と、`Instant` に足せない期限は締め切りなし。小分けの前ごとに門の錠を取って門の見張りが残した失敗を見て、残っていれば `BackendFailure { op: "wait_blocking", .. }` を待たずに返す。門の見張りが signal の再試行の間に門の錠を握っていると、その照らしは錠を待つので、`Timeout` は締め切りより遅れて返ることがある（遅れは見張りの再試行の間の有限の時間） |

| 待ちの結果 | 返す値 | その番号の後の扱い |
| ---------- | ------ | ------------------ |
| 完了 | `Ok(())` | 投入済みの表を回収する |
| `VK_TIMEOUT`（締め切りまで待った） | `Timeout` | 変わらない（待ち直せる） |
| `VK_ERROR_DEVICE_LOST` | `DeviceLost`。この呼び出しの中で device をロストへ移し（理由 `Unknown` の通知 1 回）、移した後の `generation()` を載せる | 後の `wait_blocking` は移した後の世代の `DeviceLost`、`poll` は `Lost` |
| ほかの失敗 | `BackendFailure { op: "wait_for_fences", backend: Vulkan, detail: <VkResult の Debug> }` | 印を付ける（`WaitFailure::Marked`）。後の `wait_blocking` は同じ値、`poll` は `Lost` |
| 門の見張りが残した失敗（`fault-injection`） | `BackendFailure { op: "wait_blocking", .. }` | 変わらない |

同じ印は、`vkQueueSubmit` がメモリ不足のほかの失敗を返した投入の番号にも付く（[vulkan-command-submit](vulkan-command-submit.md) の「今の値の補い（base eae6f9e4b）」）。印を付けると、その番号の fence と command buffer を投入済みの表から外して `Submissions::held` に移す。後の回収（`Submissions::reclaim`）は、`held` の 1 件ごとにその投入自身の fence の状態を取り、完了のものだけを表の資源と同じ解放（`release_submitted`）に渡す。未完了・状態の取得の失敗・`VK_ERROR_DEVICE_LOST` は残し、device のロストを知っている間（`VK_ERROR_DEVICE_LOST` の観測か模擬のロストの後。同じ回収の照らしで観測した分を含む）は完了のものも残し、`Drop` が `held` を表に戻してから、表の資源と同じく queue の仕事を待って解放する（待てなければ漏らす）。回収は印の付いた番号を越えて続き、`watermark` も進む。印の付いた番号は `watermark` 以下でも、`poll` は `Lost`、`wait_blocking` は最初の値を返す（印は `watermark` より先に照らす）。

世代を取り直すのは、待ち自身が見つけたロストの値だけ（`with_moved_generation`）。印の世代の `DeviceLost`（順 4）と、`Ok`・`Timeout`・`BackendFailure` は、待ちの後に見つけたロストで置き換えない。

手放した番号を使ったバッファ・描画先などは使用中でなくなる。印は消さないので、次の値は手放す前後で変わらない。

| 口 | 値 |
| -- | -- |
| `wait_blocking`・`wait_device` | 最初の失敗の値 |
| `poll`・`poll_device` | `Lost`（`poll_device` は、ほかに未完了があれば `Pending`） |
| `download_async`（その投入が使ったバッファ） | `BackendFailure { op: "download_async", .. }` |

`download_blocking`（長さ 0 を除く）は、手放す前は待たずに使用中の `InvalidArgument`（`download_blocking` 自身の待ちが失敗した投入も同じ印を持つ）、手放した後は `BackendFailure { op: "download_blocking", .. }`。どちらの読み出しも、後の投入が全体を上書きして成功しても失敗のまま。解決先の台帳は、印の付いた投入の完了を確かめた状態にしないので、問合せの結果の解決先は、手放す前後とも先に `InvalidArgument` になる（上の 2 つの読み出しの値は当たらない）。

### 試験

| 試験 | 確かめること |
| ---- | ------------ |
| `wait_step_rejects_zero_and_unissued_numbers_with_the_last_issued_number` | 0・最後の番号 + 1・`u64::MAX` は `Unissued`、`last` は最後に払い出した番号（無ければ 0） |
| `wait_step_covers_pending_reclaimed_failed_and_marked_numbers` | 回収済みは `Done`、失敗の集合は渡した世代の `DeviceLost`、未完了は `Wait`、印の番号は印の値 |
| `only_the_loss_found_by_the_wait_takes_the_moved_generation` | 待つ前の世代を載せた `DeviceLost` だけが移した後の世代になり、印の世代の `DeviceLost`・`Ok`・`Timeout`・`BackendFailure` は変わらない |
| `a_marked_number_keeps_the_first_value_and_reads_as_lost` | 2 回印を付けても最初の値のまま。`state_of` は `Lost` |
| `a_marked_number_is_held_aside_and_later_numbers_are_reclaimed` | 1 つ目と 3 つ目が完了し、未完了の 2 つ目に印があると、回収は 1 つ目と 3 つ目を手放し `watermark` は 3、2 つ目は `held` に残る。2 つ目は `Lost` と印の値、3 つ目は `Complete` と `Done` |
| `a_held_submission_is_released_once_its_own_fence_completes` | 待避した資源は自身の状態が完了のときに 1 回だけ手放し、`state_of`・`wait_step`・`unfinished_sequences` の値は変わらない |
| `a_held_submission_stays_on_loss_or_a_failed_status_query` | `ERROR_DEVICE_LOST` とほかの状態の取得の失敗では手放さない |
| `a_held_submission_stays_while_the_loss_is_known` | ロストを知っていれば完了した待避の資源も手放さない。同じ回収の照らしが立てた印も拾う |
| `held_resources_return_to_the_table_for_drop` | 印の付いた番号の資源は表から外れ、`restore_held` で表に戻る |
| `the_pre_wait_check_puts_lost_before_the_owner_check` | ロスト済みなら別 device の印でも呼んだ時点の世代の `DeviceLost`。ほかは `DeviceMismatch`・印の世代の `DeviceLost`・`Ok` |
| `the_unissued_error_names_the_requested_and_last_numbers` | `InvalidArgument` の字句 |
| `the_timeout_becomes_nanoseconds_and_saturates` | `None` と `Duration::MAX` は `u64::MAX`、100 ms は 100,000,000、0 は 0 |
| `the_fence_wait_result_maps_to_contract_values` | 完了・`TIMEOUT`・`ERROR_DEVICE_LOST` は印なし（`Unmarked`）、`ERROR_OUT_OF_HOST_MEMORY`・`ERROR_OUT_OF_DEVICE_MEMORY`・`ERROR_UNKNOWN` は印あり（`Marked`）の `BackendFailure` |
| `each_slice_is_capped_by_the_slice_and_the_remaining_time` | `WAIT_SLICE` は 50 ms。小分けは残りと 50 ms の小さい方 |
| `sliced_waits_time_out_when_a_slice_reaches_the_deadline` | 120 ms の期限は 50・50・20 ms の 3 回で `Timeout`。0 の期限は 0 の 1 回で `Timeout` |
| `sliced_waits_without_a_limit_continue_until_the_fence_signals` | 締め切りなしは完了まで 50 ms の小分けを続ける |
| `a_gate_failure_between_slices_ends_the_wait_with_its_value` | 3 回目の見張りの照らしで失敗が見えると、2 回待った後にその値を印なしで返す |
| `a_gate_failure_before_the_first_slice_returns_without_waiting` | 最初の照らしで失敗が見えると待たずに返す |
| `sliced_waits_map_lost_and_other_failures_like_a_single_wait` | 小分けの中の `ERROR_DEVICE_LOST`・ほかの失敗の写しは 1 回の待ちと同じ |
| `a_deadline_that_cannot_be_represented_waits_without_a_limit` | 足せない期限は締め切りなしと同じ |

## 確かめ方

```bash
cargo test -p fandhe-silicon-contract --features backend-vulkan --lib backend_vulkan::wait_value_tests
```

20 件が通る。

## device の要る試験（2/3）

公開の口（`Device::queue`・`Device::fault_hooks`・`Device::generation`）だけを呼ぶ統合の試験。どの試験も本体を別のスレッドで流し、30 秒で打ち切る。

| 試験 | 呼ぶ口 | 照らす値 |
| ---- | ------ | -------- |
| `a_gated_submission_times_out_and_completes_after_the_gate_opens` | 門を仕込んで空の投入をし、`wait_blocking(Some(100 ms))`・`poll` を呼び、門を開けて `wait_blocking(None)`・`poll` を呼ぶ | 門を開ける前は `Timeout`・`Pending`、開けた後は `Ok(())`・`Complete` |
| `a_waited_submission_waits_ok_again_and_polls_complete` | 空の投入に `wait_blocking(None)`、続けて `wait_blocking(Some(0))`・`poll` を呼ぶ | `Ok(())`・`Ok(())`・`Complete` |
| `a_wait_without_a_limit_ends_when_the_gate_expires` | 門を仕込んで空の投入をし、門を開けずに `wait_blocking(None)`・`poll` を呼ぶ | `Ok(())`・`Complete` |
| `unissued_sequences_are_rejected_without_waiting` | 完了した印の番号を 0・最後の番号 + 1・`u64::MAX` に替えた印に、`None`・`Some(0)`・`Some(5 s)` で `wait_blocking` を呼ぶ | 9 通りとも `InvalidArgument("wait_blocking: sequence <n> was not returned by submit on this device (last returned: <最後の番号>)")` で、どれも 1 秒より早く戻る |
| `a_token_of_another_device_is_a_mismatch` | 1 つ目の device の印を 2 つ目の device の `wait_blocking(None)` に渡し、続けて 1 つ目の device に渡す | `DeviceMismatch`、続けて `Ok(())` |
| `tokens_after_a_simulated_loss_wait_device_lost` | 完了した印・門で止めた印・別の device の印を用意し、`simulate_device_lost(DeviceLostReason::Unknown)` の後に `Some(0)`・`None` で `wait_blocking` を呼び、門を開けて門で止めた印にもう一度呼ぶ | どれも `DeviceLost { generation: <ロストの後の generation()> }` |

| 項目 | 値 |
| ---- | -- |
| ファイル | `crates/contract/tests/backend_vulkan_wait_blocking.rs` |
| `required-features` | `backend-vulkan`・`fault-injection`・`native-blocking-wait`（`crates/contract/Cargo.toml` の `[[test]]`） |
| `#[ignore]` | `requires a Vulkan device` |

```bash
cargo test -p fandhe-silicon-contract --features backend-vulkan,fault-injection,native-blocking-wait --test backend_vulkan_wait_blocking
```

6 件が `ignored` と数えられる。

## 完了の条件の確かめ（3/3）

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-600。ポインタのみ）。

時点のコミット: `560fceec`。`docs/spec` の gitlink は `63d91e189356fd75dee8b20811f8ba563bee4ce1`。

| # | 確かめる項目 | 方法 | 結果 |
| - | ------------ | ---- | ---- |
| (1) | 試験の宣言 | `crates/contract/tests/backend_vulkan_wait_blocking.rs` の行頭の `#[test]`・`#[ignore` を `grep -c` で数える | `#[test] 6`・`#[ignore 6` |
| (2) | 本体と部品の所在 | `git grep -n` で `fn wait_blocking`・`fn wait_step(`・`fn wait_in_slices`・`const WAIT_SLICE`・`mod wait_value_tests` を `crates/contract/src/backend_vulkan.rs` に当てる | 下の出力 (2) |
| (3) | device に触らない試験 | `--lib backend_vulkan::wait_value_tests`（`backend-vulkan`）・`--test backend_vulkan_wait_blocking`（`backend-vulkan,fault-injection,native-blocking-wait`）・`--test backend_vulkan_unsafe_count`（`backend-vulkan`）を流す | 下の出力 (3) |
| (4) | 依存 0 と `[[test]]` の 1 節 | `370c0e4c` から HEAD までの `Cargo.lock`・`deps-approved.toml`・`Cargo.toml` の差分、`crates/contract/Cargo.toml` の差分の行、`make deps-check` | 下の出力 (4) |
| (5) | unsafe の数 | `370c0e4c` と HEAD の `backend_vulkan.rs` の `unsafe` の行数と `backend_vulkan_unsafe_count.rs` の `block` | 下の出力 (5) |
| (6) | CI | 時点のコミットの main の push の run のジョブの conclusion と headSha、`verify` のログの 6 本の `ignored` の行 | 下の出力 (6) |

(4)・(5) の `370c0e4c` は、1/3 の 1 つ前のコミット。

出力 (2):

```text
$ git grep -n "fn wait_blocking" -- crates/contract/src/backend_vulkan.rs
crates/contract/src/backend_vulkan.rs:2704:    fn wait_blocking(
$ git grep -n "fn wait_step(" -- crates/contract/src/backend_vulkan.rs
crates/contract/src/backend_vulkan.rs:1366:    fn wait_step(&self, sequence: u64, generation: u64) -> WaitStep {
$ git grep -n "fn wait_in_slices" -- crates/contract/src/backend_vulkan.rs
crates/contract/src/backend_vulkan.rs:1502:fn wait_in_slices(
$ git grep -n "const WAIT_SLICE" -- crates/contract/src/backend_vulkan.rs
crates/contract/src/backend_vulkan.rs:1482:const WAIT_SLICE: std::time::Duration = std::time::Duration::from_millis(50);
$ git grep -n "mod wait_value_tests" -- crates/contract/src/backend_vulkan.rs
crates/contract/src/backend_vulkan.rs:4259:mod wait_value_tests {
```

出力 (3):

```text
$ cargo test -p fandhe-silicon-contract --features backend-vulkan --lib backend_vulkan::wait_value_tests
test result: ok. 16 passed; 0 failed; 0 ignored; 0 measured; 75 filtered out; finished
$ cargo test -p fandhe-silicon-contract --features backend-vulkan,fault-injection,native-blocking-wait --test backend_vulkan_wait_blocking
test result: ok. 0 passed; 0 failed; 6 ignored; 0 measured; 0 filtered out; finished
$ cargo test -p fandhe-silicon-contract --features backend-vulkan --test backend_vulkan_unsafe_count
test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished
```

出力 (4):

```text
$ git diff --stat 370c0e4c..HEAD -- Cargo.lock deps-approved.toml Cargo.toml
$ git diff -U0 370c0e4c..HEAD -- crates/contract/Cargo.toml | grep '^[-+]' | grep -v -e '^+++ ' -e '^--- '
+[[test]]
+name = "backend_vulkan_wait_blocking"
+required-features = ["backend-vulkan", "fault-injection", "native-blocking-wait"]
+
$ make deps-check
終了コード 0
```

出力 (5):

```text
$ git show 370c0e4c:crates/contract/src/backend_vulkan.rs | grep -c unsafe
41
$ git show HEAD:crates/contract/src/backend_vulkan.rs | grep -c unsafe
42
$ git show HEAD:crates/contract/tests/backend_vulkan_unsafe_count.rs | grep 'block:'
            block: 41,
```

出力 (6):

```text
$ gh run view 46452740753 --json conclusion,headSha,jobs --jq '"\(.conclusion) \(.headSha)", (.jobs[]|select(.name=="make verify (fmt + clippy + test)" or .name=="make verify + build-profiles (macos-latest)" or .name=="make deny (cargo-deny)")|"\(.name) \(.conclusion)")'
success 560fceecd7eb70943aa067d61f7d66de5eb5f13c
make deny (cargo-deny) success
make verify (fmt + clippy + test) success
make verify + build-profiles (macos-latest) success
$ gh run view 46452740753 --job 141967352575 --log | grep -oE 'test (a_gated_submission_times_out_and_completes_after_the_gate_opens|a_waited_submission_waits_ok_again_and_polls_complete|a_wait_without_a_limit_ends_when_the_gate_expires|unissued_sequences_are_rejected_without_waiting|a_token_of_another_device_is_a_mismatch|tokens_after_a_simulated_loss_wait_device_lost) \.\.\. ignored, requires a Vulkan device' | sort | uniq -c
      2 test a_gated_submission_times_out_and_completes_after_the_gate_opens ... ignored, requires a Vulkan device
      2 test a_token_of_another_device_is_a_mismatch ... ignored, requires a Vulkan device
      2 test a_wait_without_a_limit_ends_when_the_gate_expires ... ignored, requires a Vulkan device
      2 test a_waited_submission_waits_ok_again_and_polls_complete ... ignored, requires a Vulkan device
      2 test tokens_after_a_simulated_loss_wait_device_lost ... ignored, requires a Vulkan device
      2 test unissued_sequences_are_rejected_without_waiting ... ignored, requires a Vulkan device
```

## 段

| 段 | 内容 | Issue |
| -- | ---- | ----- |
| 1/3 | wait_blocking を fence の待ちで実装する | #10593 |
| 2/3 | wait_blocking の device の要る試験を ignore 付きで足す | #10594 |
| 3/3 | 完了の条件の確かめ | #10595 |

## 今の値の補い（base 8da468ea）

- 「待つ前の照らしと待ちの部品（1/3）」の表の照らしの前に、`wait_blocking` は `check_not_lost` を通す（投入済みの表の錠は、空いていればその中で取って放す）。ロスト済みなら、呼んだ時点の世代の `DeviceLost` を返す
- 同じ表の順 2 は、ビルドによらず、模擬のロストの後と実際のロストの検出（[vulkan-device-loss-detection](vulkan-device-loss-detection.md)）の後に当たる
- 確かめ方: `grep -n 'fn wait_blocking' -A12 crates/contract/src/backend_vulkan.rs`、`grep -n 'fn observe_wait' crates/contract/src/backend_vulkan.rs`

## device 全体の完了の確かめと待ち（TASK-1891）

`impl Device for VulkanDevice`（`crates/contract/src/backend_vulkan.rs`）が `poll_device` と、feature `native-blocking-wait` のビルドで `wait_device` を上書きする。値の集め方と待つ順は共通の `fold_device_poll`・`wait_each`（`crates/core/src/execution/device_wide.rs`）。

対象は、呼んだ時点で投入済みの表に残る番号と、待ちの失敗の印の付いた番号（`Submissions::unfinished_sequences`）。写した後の投入は入らない。

| 状態 | `poll_device` | `wait_device` |
| ---- | ------------- | ------------- |
| ロスト済み | `Lost` | 呼んだ時点の世代の `DeviceLost`（待たない） |
| 対象が無い | `Complete` | `Ok` |
| 未完了がある | `Pending` | 完了まで待つ。期限を過ぎれば `Timeout`（`Duration::ZERO` でも 1 回は確かめる） |
| 待ちの失敗の印の付いた投入がある | 未完了が無ければ `Lost`。印の残る間は同じ | 残りを待った後に、番号の最も小さい失敗の値 |

- 対象が無いときも、保留の解放と登録済みの通知先の駆動を 1 回行う。ほかの操作が先に回収した投入の通知先はここで呼ばれる
- 投入済みの表の錠は、1 つの印の待ちの間は `wait_blocking` と同じく握り、印と印の間では放す。試験用の門の見張りのスレッドは、この錠を取らない
- 印ごとの確かめと待ちは、値・通知先の駆動・時刻の記録が `poll_ex`・`wait_blocking` と同じ
- 解決を含む投入でも、`poll_device`・`wait_device` は解決先を確かめた状態にしない。`wait_device` が `Ok` を返した後も、その投入の印で `poll`・`poll_ex` の `Complete` か `wait_blocking` の `Ok` を受けるまで、解決先は拒まれる。回収の済んだ投入でも、後から呼べば確かめた状態になる（試験は `tests/backend_vulkan_query_set.rs` の `device_wide_calls_leave_the_destination_unconfirmed`。`#[ignore]`）

| 試験（`crates/contract/src/backend_vulkan.rs`） | `#[ignore]` |
| ---- | ----------- |
| `unfinished_sequences_lists_the_table_and_the_marked_numbers_in_order` | なし |
| `device_wide_device_tests` の 10 本 | あり |

```sh
cargo test -p fandhe-silicon-contract --features backend-vulkan --lib unfinished_sequences
cargo test -p fandhe-silicon-contract --features backend-vulkan,native-blocking-wait,fault-injection --lib device_wide_device_tests -- --ignored
```

## device 全体の完了の確かめと待ちの確かめ（TASK-1891 の 2/2）

TASK-1891 の 1/2 が足したものを引いた出力を置く。時点のコミット（`git rev-parse origin/main`）は `4c49ec609b0d4302fa5fe047ce608c5591ee412c` で、1/2 の squash（`81ec5b2f`）を祖先に持つ。
記録の正は private spec 側の記録に従う（ポインタのみ）。

### 宣言の所在

```sh
git grep -n -E 'fn (poll_device|wait_device|unfinished_sequences|unfinished_tokens)\(' 4c49ec60 -- crates/contract/src/backend_vulkan.rs
```

```text
4c49ec60:crates/contract/src/backend_vulkan.rs:2740:    fn unfinished_sequences(&self) -> Vec<u64> {
4c49ec60:crates/contract/src/backend_vulkan.rs:4164:    fn poll_device(&self) -> CompletionStateEx {
4c49ec60:crates/contract/src/backend_vulkan.rs:4184:    fn wait_device(&self, timeout: Option<std::time::Duration>) -> Result<(), ContractError> {
4c49ec60:crates/contract/src/backend_vulkan.rs:5696:    fn unfinished_tokens(&self) -> Vec<SubmitToken> {
```

### 試験の結果

Linux で流した。`test result` の行は `finished` の後の時間を省く。

```sh
cargo test -p fandhe-silicon-contract --no-default-features --features backend-vulkan,native-blocking-wait,fault-injection --lib unfinished_sequences
```

```text
test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 530 filtered out; finished
```

```sh
cargo test -p fandhe-silicon-contract --no-default-features --features backend-vulkan,native-blocking-wait,fault-injection --lib device_wide_device_tests
```

```text
test result: ok. 0 passed; 0 failed; 7 ignored; 0 measured; 524 filtered out; finished
```

### 1/2 の差の範囲

```sh
git diff --name-only 81ec5b2f^ 81ec5b2f
```

```text
README.md
crates/contract/src/backend_vulkan.rs
docs/repo-structure/docs-cuda-vulkan.md
docs/vulkan-on-complete.md
docs/vulkan-wait-blocking.md
```

### CI の run

main への push の run `51940493270`。head（`c6dd2942`）は 1/2 の squash を祖先に持つ（`git merge-base --is-ancestor 81ec5b2f c6dd2942` が終了コード 0）。

```sh
gh run view 51940493270 --json conclusion,headSha
```

```text
{"conclusion":"success","headSha":"c6dd29429884f0b168138f36359a61a8f54cc6ec"}
```

### 流していない試験

`#[ignore]` の 7 本（`device_wide_device_tests`）は、この節では流していない。
