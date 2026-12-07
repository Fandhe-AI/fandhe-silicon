# Vulkan の背後実装の `on_complete` の所在と本リポの現状

TASK-601 の作業のうち、所在と本リポで観測できる事実を置く。
spec の本文は転記しない（[spec-confidentiality](../.claude/rules/spec-confidentiality.md)）。

## 記録の所在

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-601。ポインタのみ）。内容・理由・経緯は本書に置かない。

## 所在

| 項目 | 事実 | 確かめ方 |
| ---- | ---- | -------- |
| 登録の表 | `crates/contract/src/backend_vulkan.rs` の `Registrations`。`QueueState` の欄 `registrations`（投入済みの表と同じ錠の中） | `grep -n 'registrations' crates/contract/src/backend_vulkan.rs` |
| 表を扱う関数 | 同ファイルの `register_or_settle`・`take_ready`・`take_stale`・`take_remaining`・`run_callbacks`・`drive_locked`。どれも資源の型 `G` に依らない | `grep -n 'fn register_or_settle\|fn take_ready\|fn take_stale\|fn take_remaining\|fn run_callbacks\|fn drive_locked' crates/contract/src/backend_vulkan.rs` |
| 戻る時に呼ぶ印 | 同ファイルの `OnReturn`。`VulkanDevice::drive_on_return`・`sweep_on_loss` が作る | `grep -n 'OnReturn' crates/contract/src/backend_vulkan.rs` |
| `on_complete` | 同ファイルの `CommandQueue for VulkanDevice` | `grep -n 'fn on_complete' crates/contract/src/backend_vulkan.rs` |
| 検証の報告の受け口 | 同ファイルの `impl ValidationIntake for VulkanDevice`。欄 `validation`（`ValidationReporter`） | `grep -n 'ValidationIntake' crates/contract/src/backend_vulkan.rs` |
| 試験 | 同ファイルの `on_complete_tests` | 下の「確かめ方」 |

公開する名前は増やしていない。

## 登録と駆動

登録の値は `poll` と同じ判定（`Submissions::state_of`）。`Pending` は通知先に渡さない。

| 登録の時点 | 動き |
| ---------- | ---- |
| 回収した番号（失敗でないもの）・完了した投入 | `on_complete` の呼び出しの中で `Complete` を 1 回。登録しない |
| 失敗として回収した番号・待ちが失敗して印の付いた番号・払い出していない番号・0 | `on_complete` の呼び出しの中で `Lost` を 1 回。登録しない |
| 別の device の印・世代違いの印・ロストした device | `on_complete` の呼び出しの中で `Lost` を 1 回。登録しない |
| 終わっていない投入 | 登録して戻る |

登録したものは、次の呼び出しの中で終端と分かった時に、その呼び出しを行ったスレッドで 1 回呼ぶ。

- `submit`・`submit_many`・`poll`・`poll_ex`・`allocate`・`on_complete`
- `wait_blocking`（feature `native-blocking-wait` の下）
- device の破棄

呼ぶのは、投入済みの表の錠とバッファの表の錠を放した後で、呼び出しが戻る前。通知先が panic しても残りは 1 回ずつ呼ばれ、最初の panic を呼び出しの最後に伝える。ほかの panic で巻き戻している最中は、通知先の panic を捨てる。

駆動は fence の状態を取得するだけで、待ちのスレッドは持たず、完了を待つ呼び出しも足さない。`wait_blocking` が待つ間は投入済みの表の錠を握るので、その間の `on_complete`・`poll` は待たされる。

## ロストの後と `Drop`

- ロストへ移った直後に、世代がロストの前の登録へ `Lost` を 1 回ずつ呼ぶ。ロストへ移る場所は、模擬のロスト（`simulate_device_lost`。feature `fault-injection` の下）と、下位の呼び出しの失敗の印を拾う `settle_observed_loss`
- `allocate` は先頭で駆動を通す。`submit`・`submit_many`・`poll` は、先頭のロストの照らし（`check_not_lost`）で早く戻る道では駆動を通さず、照らしの中のロストの確定と世代の古い登録の掃き出しだけが走る。`poll` は持ち主の合わない印でも、ロストしていなければ駆動を通してから `Lost` を返し、答えを決める観測と同じ錠の中で終端の登録を外して、答えが終端ならその登録を戻る前に呼ぶ。`wait_blocking` はどの道でも駆動を通してから結果を返し、待ちの結果（`Ok`・`Timeout`・失敗）を駆動が観測したロストで置き換えない
- ロストの前の駆動で終端を渡して表から外れた登録は、呼び直さない
- `Drop` は、device の queue の待ちの後に、残る登録を 1 回ずつ呼ぶ。待ちを確かめられなかったときは全部 `Lost`、そうでなければ `poll` と同じ判定の値で、終わっていないものは `Lost`。待ちか判定でロストを観測していたら全部 `Lost`。呼んだ後に fence・command buffer・資源を解放する。通知先の panic は捨てる。ロストの通知は呼ばない

## 検証の報告の受け口

| 操作 | 置き場 | 動き |
| ---- | ------ | ---- |
| `set_validation_callback` | `VulkanDevice` の `ValidationIntake` の実装 | 登録を受け付ける |
| 登録の保持 | 欄 `validation`（`ValidationReporter`） | 登録していれば置き換えて保持する |
| 報告 | なし | この背後実装からは呼ばれない |

## 確かめ方

```bash
cargo test -p fandhe-silicon-contract --features backend-vulkan --lib on_complete_tests
```

device に触らない試験で、偽の資源の表に対して次を照らす。

| 試験 | 照らす値 |
| ---- | -------- |
| `a_terminal_registration_is_returned_at_once_and_not_stored` | 回収した番号・失敗の番号・待ちが失敗した番号・0・払い出していない番号・持ち主違い・ロストした device の値がその場で返り、表は空 |
| `a_pending_registration_is_stored_and_called_once_by_the_drive` | 終わっていない投入は登録され、終わらない間は呼ばれず、終わった後の駆動で `Complete` が 1 回、2 回目の駆動で増えない |
| `a_stale_sweep_calls_lost_once` | 世代の古い登録に `Lost` が 1 回、掃き出しの後の駆動で増えない |
| `a_drive_after_a_generation_change_gives_lost` | 世代が進んだ後の駆動は、登録に `Lost` を渡す |
| `the_rest_are_called_when_one_panics_and_the_first_panic_is_returned` | 2 つが panic しても 3 つとも 1 回ずつ呼ばれ、返る中身は最初のもの |
| `callbacks_run_after_the_lock_is_released` | 通知先の中で同じ表の錠を取れる |
| `a_panicking_lost_notice_still_sweeps_and_resumes_its_panic` | ロストの通知先が panic しても掃き出しは呼び切られ、通知先の panic が続く |
| `a_late_panic_is_dropped_while_another_panic_unwinds` | 巻き戻しの最中は、戻る時の panic を捨てる |
| `drop_gives_lost_to_pending_and_to_everything_when_unsettled` | `Drop` の判定。待ちを確かめられなければ全部 `Lost`、そうでなければ終わっていないものが `Lost` |
| `settled_drop_passes_completed_registrations_their_value` | `Drop` で完了したものは `Complete` |
| `the_vulkan_device_takes_a_validation_callback` | `VulkanDevice` が `ValidationIntake` を実装する |

## 試験（2/3）

device の要る試験を足した。どれも `#[ignore = "requires a Vulkan device"]` 付きで、CI では流れない。

| 試験 | 呼ぶ口 | 照らす値 |
| ---- | ------ | -------- |
| `a_reclaimed_token_calls_back_complete_once_inside_the_call` | 回収済みの印を `on_complete` に渡す | 呼び出しの中で `Complete` を 1 回、呼ばれたスレッドは呼び出し元、続けて `poll` と投入を呼んでも 1 件のまま |
| `foreign_and_unissued_tokens_call_back_lost_once_inside_the_call` | 別の device の印・払い出していない番号の印・番号 0 の印を渡す | どれも呼び出しの中で `Lost` を 1 回、通し番号は登録で進まず次の投入で 1 だけ進む、駆動を重ねても 1 件のまま |
| `a_gated_registration_calls_back_complete_once_from_the_driving_call` | 門で止めた投入を登録し、門を開けて `poll` | 開けるまで呼ばれず、`Complete` がちょうど 1 回（`Pending` なし）、呼ばれたスレッドは `poll` を呼んだスレッド |
| `a_registration_gets_lost_once_when_the_device_is_lost_afterwards` | 登録の後に模擬のロスト | `Lost` が 1 回、続く `poll`・`wait_blocking`・破棄で増えない |
| `a_registration_that_got_complete_is_not_called_again_after_the_loss` | `Complete` を受けた後に模擬のロスト | `Complete` のまま、続く `poll`・`wait_blocking`・破棄で呼び直されない |
| `registrations_after_the_loss_call_back_lost_once_inside_the_call` | ロストの後に回収済みの印と門で止めた印を渡す | どちらも呼び出しの中で `Lost` を 1 回、続く駆動で増えない |
| `the_validation_callback_is_not_called_by_normal_operations`（lib） | 登録した検証の報告の関数のあとに確保・書き込み・投入・`poll`・`on_complete`・解放 | 関数は呼ばれず、`delivered_count` と `undelivered_count` は 0。登録し直しても同じ |
| `a_registration_left_at_drop_is_called_once_by_the_dropping_thread`（lib） | 門で止めた投入を登録したまま device を破棄 | 登録の表の件数は 1 から、破棄で 1 回呼ばれ `Pending` でなく、呼ばれたスレッドは破棄したスレッド |

| 項目 | 値 |
| ---- | -- |
| 統合の試験 | `crates/contract/tests/backend_vulkan_on_complete.rs`（6 件）。`required-features` は `backend-vulkan`・`fault-injection`・`native-blocking-wait` |
| lib の試験 | `on_complete_device_tests`（`crates/contract/src/backend_vulkan.rs`）。`#[cfg(test)]`。破棄の試験は `fault-injection` の下 |
| `#[ignore]` | `requires a Vulkan device` |

```bash
cargo test -p fandhe-silicon-contract --features backend-vulkan,fault-injection,native-blocking-wait --test backend_vulkan_on_complete
cargo test -p fandhe-silicon-contract --features backend-vulkan,fault-injection,native-blocking-wait --lib backend_vulkan::on_complete_device_tests
```

統合の試験は 6 件、lib の試験は 2 件が `ignored` と数えられる（`fault-injection` を外すと lib は 1 件）。
