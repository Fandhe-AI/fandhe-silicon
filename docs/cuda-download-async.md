# CUDA の背後実装の `download_async`（TASK-344）の所在と本リポの現状

TASK-344 の作業のうち、CUDA の背後実装の `MemoryOps::download_async` の所在と、本リポで観測できる事実を置く。
spec の本文は転記しない（[spec-confidentiality](../.claude/rules/spec-confidentiality.md)）。

## 記録の所在

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-344。ポインタのみ）。内容・理由・経緯は本書に置かない。

## 所在

実装は `crates/contract/src/backend_cuda.rs`（`backend-cuda` feature）にある。

| 項目 | 事実 | 確かめ方 |
| ---- | ---- | -------- |
| 口 | `impl MemoryOps for CudaDevice` の `download_async`。待つ投入が無ければ呼び出しの中で読んで callback を 1 回呼び、あれば登録して戻る | `git grep -n "fn download_async" -- crates/contract/src/backend_cuda.rs` |
| 呼び出しの時点の検査 | `CudaDevice::begin_async_read`（検査・待つ投入の判定・登録を表の錠の中で 1 回に行う）・`begin_read`（範囲の検査と結果の領域の確保）。結果は `AsyncStart`（`Registered`・`Now`・`Failed`）。`Now` は `finish_read` で読む | `git grep -n "fn begin_async_read\|fn begin_read\|enum AsyncStart\|fn finish_read" -- crates/contract/src/backend_cuda.rs` |
| 待つ投入 | `Submissions::read_waits`（そのバッファを使う投入のうち、呼び出しの中の回収の後も表に残るもの・`wait_blocking` の待ちが失敗したもの・解決の書き込みが残るものの全部と、最も新しい番号（最後に使った投入）が失敗していればそれ（全体を書いた `upload` が打ち消した番号は除く）。範囲が空の読み出しは何も見ず、対応付けは範囲が空でも見る）と `judge_waits`（未完了があれば待ち、次に失敗が 1 つでもあれば `Failed`）。`wait_target`・`async_wait_target` は、`download_blocking` が転送の前に stream の直近の投入を待つのに使う | `git grep -n "fn read_waits\|fn judge_waits\|fn wait_target\|fn async_wait_target" -- crates/contract/src/backend_cuda.rs` |
| 登録簿 | `ReadbackWait`（待つ読み戻し 1 件）・`ReadbackJudgement`（`Ready`・`Failed`・`Lost`）。`Submissions` の `register_readback`・`take_due_readbacks`・`take_stale_readbacks`・`take_readbacks_of`・`take_all_readbacks` | `git grep -n "struct ReadbackWait\|enum ReadbackJudgement\|fn register_readback\|fn take_due_readbacks\|fn take_stale_readbacks\|fn take_readbacks_of\|fn take_all_readbacks" -- crates/contract/src/backend_cuda.rs` |
| 配達 | `drive_callbacks`・`drive_callbacks_blocking`・`drive_callbacks_catching`（駆動の本体）・`deliver_readbacks`・`run_readbacks`。転送は `readback_stream`（device ごとの別の stream）・`enqueue_transfer`・`start_transfer`、完了の確かめは `take_finished_transfers`・`finish_in_flight` | `git grep -n "fn drive_callbacks\|fn deliver_readbacks\|fn run_readbacks\|fn readback_stream\|fn enqueue_transfer\|fn start_transfer\|fn take_finished_transfers\|fn finish_in_flight" -- crates/contract/src/backend_cuda.rs` |
| 印 | `ReadbackMarks`（バッファの識別子ごとの読み戻しの数）・`ReadbackMark`（`Drop` で外す guard） | `git grep -n "struct ReadbackMarks\|struct ReadbackMark" -- crates/contract/src/backend_cuda.rs` |
| 取り消し | `free`（待ちの読み戻しと積んだ転送を取り消す） | `git grep -n "fn free" -- crates/contract/src/backend_cuda.rs` |
| 破棄・`Drop` | `Device::destroy` の上書き・`fail_readbacks`・`fail_in_flight`・`settle_readbacks_on_drop`・`impl Drop for CudaDevice` | `git grep -n "fn destroy\|fn fail_readbacks\|fn fail_in_flight\|fn settle_readbacks_on_drop\|impl Drop for CudaDevice" -- crates/contract/src/backend_cuda.rs` |
| 試験 | 下の「試験」の節 | — |

## 呼び出しの時点の値

`download_async` は callback を 1 回だけ呼ぶ。次の表は、呼び出しの中で決まる場合を上から順に並べる。callback は錠を持たずに呼ぶ。

| 順 | 条件 | callback の値 | 呼ぶ時点 | 受ける試験 |
| -- | ---- | ------------- | -------- | ---------- |
| 1 | device がロストしている | `DeviceLost` | 呼び出しの中 | `download_async_after_a_loss_delivers_device_lost_once` |
| 2 | `DOWNLOAD` の無い用途 | `InvalidArgument` | 呼び出しの中 | `download_async_without_download_usage_calls_back_once_with_invalid_argument` |
| 3 | 範囲が確保長を超える・`u64` であふれる | `InvalidArgument` | 呼び出しの中 | `download_async_beyond_the_length_calls_back_inside_the_call_with_invalid_argument`・`download_async_beyond_the_length_gives_invalid_argument_without_native_blocking_wait` |
| 4 | offset か長さが 4 の倍数でない（長さ 0 でも offset を見る） | `InvalidArgument` | 呼び出しの中 | `misaligned_ranges_are_rejected_and_leave_the_contents_unchanged` |
| 5 | 範囲が空 | `Ok(空の Vec)`。待つ投入の有無によらず登録も転送もしない | 呼び出しの中 | `download_async_with_an_empty_range_calls_back_once_with_empty_bytes`・`download_async_of_zero_length_calls_back_with_an_empty_vec`・`only_a_mapping_watches_uses_for_an_empty_range` |
| 6 | 待つ投入が無い（このバッファを使う投入が全部、呼んだ時点で終わっていて、最後に使った投入が成功している。呼ぶ前に終わって失敗した投入は、後の投入が使っていれば見ない。最後に使った投入が失敗していても、その後に確保の全体を書く `upload` が成功していれば、ここに当たる。`wait_blocking` の待ちが失敗した投入は除く） | 書いた値の `Ok(Vec)`。device の stream の転送と同期まで呼び出しの中で終える | 呼び出しの中 | `download_async_calls_back_once_with_the_same_bytes`・`download_async_calls_back_once_with_the_written_bytes`・`download_async_calls_back_once_without_native_blocking_wait`・`read_waits_skips_finished_uses_and_keeps_wait_failures` |
| 7 | このバッファを使う投入に未完了のものがある | 登録して戻る。callback は呼ばない | 駆動の点（次の節） | `download_async_returns_before_a_gated_writer_finishes_and_delivers_after_the_gate_opens`・`a_read_back_waits_for_every_use_not_only_the_newest` |

- このバッファを使う投入に未完了のものが無くても、次のどれかに当たれば、呼び出しの中で `BackendFailure`（長さ 0 の読み出しを除く）。
  最後に使った投入が失敗して終わっている（`a_failed_last_use_fails_a_read_started_after_it_finished`）。
  `wait_blocking` の待ちが失敗した投入を使う（`read_waits_skips_finished_uses_and_keeps_wait_failures`）。この失敗は、
  確保の全体を書く `upload` が成功した後も残る（`a_whole_upload_does_not_hide_a_wait_failure`）。回収がほかの
  未完了の投入で止まって表に残った、このバッファの投入が、全部終わっていて失敗を含む
  （`a_failed_use_behind_another_buffers_pending_one_is_judged_at_once`）。
- 行 2〜4 の値は、`download_blocking` の検査と同じ順・同じ値で、GPU へ何も積まない。
- 行 6 の同期は device の stream の同期で、先にその stream に積まれた別のバッファの投入の完了も待つ。
- 行 7 では、登録のときにそのバッファの印を 1 つ足す。

## 駆動の点

登録した読み戻しは、`drive_callbacks*` を呼ぶ次の口の中で、呼んだスレッドが戻る前に配る。基盤は待ちのスレッドも完了ハンドラも使わない。

| 口 | 駆動 |
| -- | ---- |
| `allocate`・`submit`・`submit_many`・`poll`（`poll_ex` は `poll` を呼ぶ）・`on_complete`・`poll_device` | `drive_callbacks`。投入の終端が分かった読み戻しの転送を積み、積んだ転送のうち完了したものだけを配る |
| `wait_blocking`・`wait_device`（どちらも feature `native-blocking-wait` の下）、期限なし | `drive_callbacks_blocking`。積んだ転送の完了を待ってから配る |
| `wait_blocking`・`wait_device`、期限つき | `drive_callbacks`。完了したものだけを配る |

配達の判定は次のとおり。

| 判定 | callback の値 | 受ける試験 |
| ---- | ------------- | ---------- |
| 待つ投入が全部完了（`Ready`） | 別の stream に積んだ転送の後に `Ok(Vec)` を 1 回 | `a_wait_whose_sequence_completed_is_due_ready`・`a_pending_wait_is_kept_until_its_sequence_completes` |
| 待つ投入が全部終端し、1 つでも失敗（`Failed`） | 読まず、成功の値を渡さず、`BackendFailure { op: "download_async", .. }` を 1 回。device はロストへ移らない。資源は解放しない | `a_wait_whose_sequence_failed_is_due_failed`・`a_read_back_fails_when_an_earlier_use_fails_and_the_later_one_succeeds`・`a_failed_writer_gives_a_backend_failure_and_not_the_bytes`・`a_failed_earlier_writer_fails_the_read_back_after_a_later_one_succeeds` |
| 登録の後にロスト（登録の世代が古い） | `DeviceLost { generation }` を 1 回。ロストの確かめを先に行う | `a_wait_of_an_older_generation_is_due_lost`・`taking_stale_removes_only_older_generations`・`a_waiting_download_async_gets_device_lost_once_after_a_loss`・`a_simulated_loss_hands_device_lost_to_a_waiting_read_back_once` |

- 命令を積む段に入ってから失敗した投入（番号を払い出さない。カーネルが走り続けることがある）があった device では、読み戻しの転送を積む前に、その
  stream を device の stream の今の先頭に続ける（`backend_cuda/unnumbered_work.rs` の `UnnumberedWork`・`follow`。TASK-2070 のポインタ）。
  何も積まないうちの失敗（番号の枯渇・開始の event の記録の失敗など）も、積んだかを区別せずにこれに当たる。
  呼び出しは待たない。GPU の上では、先に積まれた別のバッファの投入の終わりも待つ。この扱いは、その device の間は続く。続けられなければ
  転送を積まず、`BackendFailure { op: "join_stream", .. }` を渡す。
- 利用者が基盤のどの呼び出しも行わない間は、callback は呼ばれない。同じ device の複数の callback の順は決めない。
- callback が panic しても残りを呼び切り、最初の panic は呼び切った後に再送出する（`run_readbacks`）。
- 積んだ転送の終わりを確かめられないときは、固定した host の領域・領域の写し・バッファの印のどれも落とさずに手放す。

## 待ちの間の拒否と取り消し

登録した読み戻しが配達を待つ間、そのバッファには印が残る。

| 操作 | 値 | 受ける試験 |
| ---- | -- | ---------- |
| `upload`（印のあるバッファ） | `InvalidArgument` | `upload_and_submit_are_rejected_while_a_read_back_waits` |
| `submit`・`submit_many`（印のあるバッファを記録した記録先） | `InvalidArgument` | `upload_and_submit_are_rejected_while_a_read_back_waits` |
| ほかの `download_async`・`download_blocking` | 拒まない。ほかの `download_async` は登録して戻る | `upload_and_submit_are_rejected_while_a_read_back_waits`・`other_read_backs_of_a_buffer_under_download_blocking_are_not_rejected` |
| ほかのバッファへの操作 | 拒まない | `upload_and_submit_are_rejected_while_a_read_back_waits` |
| `free`（印のあるバッファ） | 待ちを取り消し、`free` の中で callback を `InvalidArgument` で 1 回。ロストの後は `DeviceLost`。成功の値は渡さず、後の駆動でも増えない | `free_cancels_a_waiting_download_async_once_with_invalid_argument`・`free_during_the_wait_calls_back_once_with_invalid_argument`・`free_after_a_loss_cancels_a_waiting_download_async_with_device_lost`・`free_inside_a_completion_callback_cancels_the_taken_read_back_once`・`taking_for_a_buffer_removes_only_that_buffers_waits` |

- 印は `ReadbackMarks` が数える。登録した読み戻しは配達のときに印を外す。`readback_marks_count_nested_readers_and_clear_on_drop`・`readback_marks_report_only_marked_ids` が数え方を照らす。
- `download_blocking` の最中に `free` したバッファは解放を保留し、読み戻しは解放の前の内容を返す。`freeing_a_buffer_under_download_blocking_holds_it_until_the_read_ends` が照らす。

## 破棄と `Drop` の値

| 操作 | 未配達の読み戻しの値 | 受ける試験 |
| ---- | -------------------- | ---------- |
| `destroy` | 登録した読み戻しも積んだ転送も、待つ投入の完了を待たずに `DeviceLost { generation }` で 1 回ずつ。その後に同期する | `destroying_the_device_hands_device_lost_to_a_waiting_read_back_once`・`taking_all_returns_every_wait_once` |
| `Drop`（同期を確かめた） | 判定の値（`Ready` は読んだ値、`Failed` は `BackendFailure`、世代が進んだものは `DeviceLost`）で 1 回ずつ | `dropping_the_device_after_the_gate_opens_hands_the_bytes_once`・`teardown_judges_each_wait_after_a_confirmed_sync` |
| `Drop`（同期を確かめられない） | `DeviceLost` で 1 回ずつ。資源は解放しない | `teardown_delivers_lost_without_a_confirmed_sync`・`settled_on_drop_releases_only_when_confirmed`・`finish_parts_drops_in_order_then_unmarks_when_settled`・`finish_parts_keeps_everything_and_the_mark_when_not_settled`・`settled_on_drop_into_inner_leaves_the_decision_to_the_caller` |

- `Drop` から panic は外へ出さない。`destroy` の callback が panic したときは、解放の後に最初の panic を再送出する。
- `Drop` はロストの通知を呼ばない。

## 試験

名前は `crates/contract/src/backend_cuda.rs` と `crates/contract/tests/` の実在の関数。device に触る試験は `#[ignore]` を付け、`#[ignore]` の理由は `requires a CUDA device` に揃える。

### device に触らない単体試験

module `readback_wait_tests`（`#[cfg(test)]`）。

| 試験 | 照らす値 |
| ---- | -------- |
| `a_read_back_fails_when_an_earlier_use_fails_and_the_later_one_succeeds` | 先の投入の失敗と後の投入の成功の順でも `Failed` |
| `a_read_back_waits_for_every_use_not_only_the_newest` | 後の投入だけが完了した間は配らない |
| `read_waits_skips_finished_uses_and_keeps_wait_failures` | 呼ぶ前に終わって失敗した投入は後の投入が使っていれば見ず、待ちが失敗した番号は見る |
| `a_failed_last_use_fails_a_read_started_after_it_finished` | 最後に使った投入の失敗は、回収済みでも `Failed` |
| `only_a_whole_upload_over_a_known_failed_last_use_marks_it` | 打ち消すのは、失敗の分かった最後の使いの後に全体を書く `upload` だけ（一部・長さ 0 は打ち消さない） |
| `a_marked_failure_is_not_seen_until_a_later_use_fails` | 打ち消した失敗は読み出しが見ず、使用中の判定は変わらず、後の投入の失敗は見る |
| `a_whole_upload_does_not_hide_a_wait_failure` | 待ちの失敗だけがある番号には打ち消しの印が付かず、失敗の集合にも入って印が付いても、読み出しと対応付けは `Failed` |
| `a_later_use_hides_an_earlier_finished_failure` | 後の投入が使うと、前の失敗は見ない |
| `a_failed_use_behind_a_pending_one_is_still_watched` | 回収が止まった後ろの失敗した投入も見て `Failed` |
| `only_a_mapping_watches_uses_for_an_empty_range` | 範囲が空の読み出しは投入を見ず、対応付けは見る |
| `a_failed_use_behind_another_buffers_pending_one_is_judged_at_once` | ほかのバッファの未完了で回収が止まった後ろの失敗は、呼び出しの時点で `Failed` |
| `a_blocking_read_succeeds_only_when_every_use_succeeded` | 待つ読み出しは、全部の投入が成功したときだけ成功 |
| `a_wait_target_is_none_without_a_last_submission` | 最後に使った投入が無ければ待つ先が無い |
| `a_wait_target_is_none_for_a_completed_or_failed_sequence` | 完了・失敗で終端の投入は待たない |
| `a_wait_target_is_the_sequence_while_it_is_pending` | 未完了の間は直近の番号が待つ先になる |
| `an_empty_read_back_has_no_wait_target_even_while_a_sequence_is_pending` | 範囲が空なら未完了の投入があっても待たず、投入の状態を見ない |
| `a_non_empty_read_back_keeps_the_wait_target` | 範囲が空でなければ `wait_target` と同じ |
| `a_pending_wait_is_kept_until_its_sequence_completes` | 未完了の間は表に残り、完了すると配達の対象になる |
| `a_wait_whose_sequence_completed_is_due_ready` | 完了した投入を待つものは `Ready` |
| `a_wait_whose_sequence_failed_is_due_failed` | 失敗した投入を待つものは `Failed` |
| `a_wait_of_an_older_generation_is_due_lost` | 登録の世代が小さければ `Lost`、大きければ表に残る |
| `taking_for_a_buffer_removes_only_that_buffers_waits` | 識別子と世代が一致するものだけを外す |
| `taking_stale_removes_only_older_generations` | 世代の古いものだけを外し、残りの順を保つ |
| `taking_all_returns_every_wait_once` | 全部を 1 度だけ返し、2 回目は空 |
| `teardown_judges_each_wait_after_a_confirmed_sync` | 同期を確かめた破棄では完了・失敗・世代の進みを判定し、表が空になる |
| `teardown_delivers_lost_without_a_confirmed_sync` | 同期を確かめられなければ `Lost` |

module `tests` の関連分。

| 試験 | 照らす値 |
| ---- | -------- |
| `settled_on_drop_releases_only_when_confirmed` | 終わりを確かめたときだけ解放する |
| `finish_parts_drops_in_order_then_unmarks_when_settled` | 確かめたときは写し・領域を順に落としてから印を外す |
| `finish_parts_keeps_everything_and_the_mark_when_not_settled` | 確かめられないときは何も落とさず印も外さない |
| `settled_on_drop_into_inner_leaves_the_decision_to_the_caller` | 中身を取り出した後の判断は呼ぶ側に残る |
| `readback_marks_count_nested_readers_and_clear_on_drop` | 同じ識別子の印の数を数え、`Drop` で外す |
| `readback_marks_report_only_marked_ids` | `first_marked` は印のある識別子だけを返す |
| `every_way_a_submission_ends_without_a_number_leaves_the_mark` | 投入が開始・積み込み・終了・使いの記録のどこで失敗・panic しても、番号の無い仕事の印が立つ |
| `a_numbered_submission_neither_leaves_nor_clears_the_mark` | 番号を払い出した投入は、その印を立てず、下ろさない |
| `a_transfer_follows_only_when_marked_and_stops_if_it_cannot` | 印があるときだけ続ける呼び出しを 1 回行い、その失敗を返す |
| `tests/backend_cuda_work_order_source.rs` の 3 本 | 見張りを積み込みより前に作り、使いを記録した後に外すこと、続ける呼び出しが転送より前にあること、印を下ろす所が無いこと（ソースの字句） |

### device の要る単体試験

| 置き場 | 試験 | 照らす値 |
| ------ | ---- | -------- |
| `transfer_device_tests`（`native-blocking-wait`） | `download_async_without_download_usage_calls_back_once_with_invalid_argument` | `DOWNLOAD` の無い確保で callback が 1 回 `InvalidArgument` |
| 同上 | `download_async_with_an_empty_range_calls_back_once_with_empty_bytes` | 範囲が空で戻った時点に 1 回 `Ok(空)`、印を残さない |
| `readback_wait_device_tests`（`native-blocking-wait`・`fault-injection`） | `free_cancels_a_waiting_download_async_once_with_invalid_argument` | `free` の中で 1 回 `InvalidArgument`、後の駆動で増えない |
| 同上 | `free_after_a_loss_cancels_a_waiting_download_async_with_device_lost` | ロストの後の `free` は `DeviceLost` を 1 回 |
| 同上 | `free_inside_a_completion_callback_cancels_the_taken_read_back_once` | 投入完了の callback の中の `free` が、配達へ取り出した読み戻しも 1 回 `InvalidArgument` で取り消す |
| 同上 | `download_async_after_a_loss_delivers_device_lost_once` | ロストの後の呼び出しで 1 回 `DeviceLost` |
| 同上 | `a_waiting_download_async_gets_device_lost_once_after_a_loss` | 待つ間にロストへ移ると次の駆動で 1 回 `DeviceLost` |
| 同上 | `other_read_backs_of_a_buffer_under_download_blocking_are_not_rejected` | 別の `download_blocking` と `download_async` を拒まず、`download_async` は登録して戻り、`wait_blocking` の中で 1 回同じ値を受ける |
| 同上 | `freeing_a_buffer_under_download_blocking_holds_it_until_the_read_ends` | 読み戻しの最中の `free` は保留に回り、終わった後の回収で保留が 0 |
| 同上 | `other_operations_do_not_wait_for_a_download_blocking_in_progress` | 読み戻しの最中でも、ほかの操作はその終わりを待たずに戻る |
| 同上 | `a_failed_writer_gives_a_backend_failure_and_not_the_bytes` | 書き手の失敗で 1 回 `BackendFailure`、書き込み前の値は渡さず、ロストへ移らない |
| 同上 | `a_failed_earlier_writer_fails_the_read_back_after_a_later_one_succeeds` | 先の書き手だけの失敗で、後の書き手が成功しても `BackendFailure` |
| 同上 | `reads_after_a_failed_last_use_fail_until_a_later_use_succeeds` | 最後に使った投入の失敗の後は、一部だけの `upload` の後でも 3 つの読み出しが `BackendFailure`、全体の `upload` の後は読め、後の投入の成功でも読める |
| 同上 | `download_blocking_fails_after_an_earlier_use_failed_and_a_later_one_succeeded` | 先の投入の待ちの失敗の後、後の投入が成功しても `download_blocking` は `BackendFailure`、ロストへ移らない |
| `unnumbered_work_device_tests`（`fault-injection`） | `a_read_back_sees_a_kernel_whose_submission_failed_at_the_end_event` | 終了の event の記録が失敗した投入のカーネルの語が、後の `download_async`・`map_async` に見える |
| 同上 | `a_read_back_sees_a_kernel_whose_launch_reported_a_failure` | 起動が失敗を返した投入の、積まれていたカーネルの語が、後の `download_async`・`map_async` に見える |
| 同上 | `a_read_back_that_cannot_follow_a_failed_submission_fails` | 続ける呼び出しが失敗すると、callback が `op` が `join_stream` の `BackendFailure` を 1 回受ける |

### 結合試験

公開の口だけから呼ぶ。

| 置き場 | 試験 | 照らす値 |
| ------ | ---- | -------- |
| `tests/backend_cuda_download_async.rs`（`backend-cuda`・`fault-injection`・`native-blocking-wait`） | `download_async_calls_back_once_with_the_written_bytes` | 待つ投入が無ければ戻った直後に 1 回、書いた値 |
| 同上 | `download_async_returns_before_a_gated_writer_finishes_and_delivers_after_the_gate_opens` | 書き手が未完了の間は呼ばれず、門を開けて待つと 1 回だけ書き手の値 |
| 同上 | `download_async_beyond_the_length_calls_back_inside_the_call_with_invalid_argument` | 範囲外は呼び出しの中で 1 回 `InvalidArgument`、ちょうどは `Ok` |
| 同上 | `download_async_of_zero_length_calls_back_with_an_empty_vec` | 長さ 0 は書き手が未完了でも呼び出しの中で 1 回 `Ok(空)` |
| 同上 | `upload_and_submit_are_rejected_while_a_read_back_waits` | 待ちの間の `upload`・`submit`・`submit_many` は `InvalidArgument`、ほかのバッファと別の `download_async` は拒まない |
| 同上 | `free_during_the_wait_calls_back_once_with_invalid_argument` | 待ちの間の `free` で 1 回 `InvalidArgument` |
| 同上 | `a_simulated_loss_hands_device_lost_to_a_waiting_read_back_once` | 模擬のロストで 1 回、新しい世代の `DeviceLost` |
| 同上 | `destroying_the_device_hands_device_lost_to_a_waiting_read_back_once` | 破棄で 1 回 `DeviceLost` |
| 同上 | `dropping_the_device_after_the_gate_opens_hands_the_bytes_once` | 門が開いた後の `Drop` で 1 回、書いた値 |
| `tests/backend_cuda_download_async_without_blocking_wait.rs`（`backend-cuda`。`native-blocking-wait` が有効な組では中身が空） | `download_async_calls_back_once_without_native_blocking_wait` | `native-blocking-wait` 無しでも 1 回、書いた値 |
| 同上 | `download_async_beyond_the_length_gives_invalid_argument_without_native_blocking_wait` | 同じ組で範囲外は 1 回 `InvalidArgument` |
| `tests/backend_cuda_device.rs` | `download_async_calls_back_once_with_the_same_bytes` | `upload` した内容を 1 回受ける |

## 確かめ方

```bash
cargo test -p fandhe-silicon-contract --features backend-cuda --lib readback_wait_tests
cargo test -p fandhe-silicon-contract --features backend-cuda,fault-injection,native-blocking-wait --test backend_cuda_download_async
cargo test -p fandhe-silicon-contract --features backend-cuda --test backend_cuda_download_async_without_blocking_wait
cargo test -p fandhe-silicon-contract --features backend-cuda --test backend_cuda_unsafe_count
```

device の要る試験は `ignored` と数えられる。

## 完了の条件の確かめ

[cuda-download-async-completion](cuda-download-async-completion.md) に置く。
