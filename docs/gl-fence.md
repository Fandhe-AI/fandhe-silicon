# GL の背後実装の fence（TASK-2692・TASK-2693）

GL の背後実装の、完了した値と、待っている sync の一覧を持つ部品（fence）の所在と、模擬で確かめた動きを置く。
対応は TASK-2692・TASK-2693（private spec 側の記録に従う。ポインタのみ）。

## 所在

| 項目 | 事実 | 確かめ方 |
| ---- | ---- | -------- |
| 値と一覧 | `crates/contract/src/backend_gl/fence.rs` の `Fence`。完了した値と、値の小さい順の待っている sync の一覧を持つ。子モジュールは非公開で、`#![forbid(unsafe_code)]` | 同ファイル |
| sync の呼び出し | `crates/contract/src/backend_gl/gl.rs` の `Current::create_sync`・`sync_signaled`・`client_wait_sync`・`delete_sync`（[gl-backend-skeleton](gl-backend-skeleton.md)） | 同ファイル |
| GL との関係 | `Fence` は、作成・状態・使用中か・削除を、呼ぶ側が渡す関数で受ける。`wait` は、context の順番を取って sync の呼び出しを使う | 同ファイルの署名 |
| 呼ぶ所 | device が 1 つ持ち、投入のたびに signal する（[gl-submit](gl-submit.md)） | `git grep -lE 'fence::\|Fence(::\|<)\|\.create_sync\(' -- crates/contract/src/backend_gl ':!crates/contract/src/backend_gl/fence.rs' ':!crates/contract/src/backend_gl/gl.rs'` の出力が `device/submission.rs` だけ |
| 試験 | `backend_gl::fence::tests` と `backend_gl::gl::tests` | 下のコマンド |

## 値と一覧の動き（`backend_gl::fence::tests`）

| 操作 | 動き | 試験 |
| ---- | ---- | ---- |
| 作る（`new`） | 完了した値は 0、一覧は空 | `a_new_fence_is_at_zero_with_nothing_pending` |
| signal する（`signal`） | 渡された関数で sync を作り、値とともに一覧へ足す。作る関数の失敗はそのまま返し、一覧は変えない | `a_signal_adds_one_pending_sync`・`a_failed_creation_is_returned_and_adds_nothing` |
| 増えない値の signal | 前に signal した値と完了した値より大きくなければ、作る関数を呼ばずに `InvalidArgument` | `a_value_that_does_not_grow_is_rejected_before_creating_a_sync` |
| 値を問い合わせる（`latest`） | 古い順に確かめ、最初の完了していない sync で止める。完了した値は保ち、小さくならない | `a_query_stops_at_the_first_sync_that_is_not_signaled`・`a_query_keeps_the_completed_value` |
| 待つ相手を探す（`waiting`） | 完了した値以下なら相手なし。そうでなければ、値が待つ値以上の最初の sync の参照と、待つ値を返す。その値以上の signal が無ければ、そう返す | `a_wait_is_for_the_first_sync_at_or_above_the_value` |
| 待った値を保つ（`complete`） | `waiting` が返した相手を受け、その待つ値を完了した値にする。値は小さくならない | `a_waited_value_is_kept_as_completed` |
| 待つ側の参照 | `waiting` の参照がある間、共有の参照の保守は相手を消さない | `a_waiter_keeps_its_partner_out_of_maintenance` |
| 模擬の GL の状態で問い合わせる | 最初の完了していない sync より後ろは、状態を読まない | `a_query_reads_no_gl_sync_after_the_first_unsignaled_one` |
| 保守する（`maintain`） | 完了した値を進め、その値以下の sync を削除の関数へ渡す。使用中の sync は残す | `maintenance_deletes_only_completed_syncs`・`maintenance_keeps_a_sync_in_use_until_it_is_released` |
| 共有の参照の保守（`maintain_shared`） | ほかに参照がある sync は消さず、参照が無くなった後の保守で消す | `a_sync_that_a_waiter_holds_is_not_deleted` |
| 破棄する（`destroy`） | 一覧の sync を全部、削除の関数へ渡す | `destroying_deletes_every_pending_sync` |
| 共有の参照の破棄（`destroy_shared`） | ほかに参照がある sync は、削除の関数へ渡さない。ほかは渡す | `destroying_leaves_a_sync_that_a_waiter_holds` |

## 待ち（`backend_gl::fence::tests` の `wait`）

`wait` は、context・順番を取る関数・上限の時間・待つ相手を返す関数・完了を受ける関数を受ける。fence の持ち方は決めない。

| 項目 | 動き | 試験 |
| ---- | ---- | ---- |
| 相手の要らない値 | 完了した値以下なら `Completed`、その値以上の signal が無ければ `NotSignaled` を返し、順番を取らない | `a_wait_that_needs_no_sync_takes_no_turn` |
| 区切り | `glClientWaitSync` 1 回に 10 ミリ秒以下を渡し、そのつど順番を取り直して、呼んだ後に放す | `a_wait_is_cut_into_slices_that_add_up_to_the_timeout`・`the_turn_and_the_fence_are_free_between_slices` |
| 渡す時間の合計 | 指定が無ければ `u32::MAX`、あっても `u32::MAX` に切り詰め、さらに `i32::MAX` ナノ秒以下。順番を待った時間は入れない。指定が 0 でも 1 回は呼ぶ | `a_wait_is_cut_into_slices_that_add_up_to_the_timeout`・`no_timeout_and_a_huge_one_wait_for_the_largest_signed_total` |
| 次の区切りの前 | 順番を待っているスレッドがあれば、そのうちの 1 つが順番を取るまで、長くても 10 ミリ秒、取り直さない。無いときと、順番がもう取られているときは、すぐ取り直しに行く。この時間は、渡す時間の合計に入れない | `another_thread_gets_the_turn_between_slices` |
| 完了 | 後の区切りで完了しても同じで、待った値を完了した値にする | `a_signal_in_a_later_slice_completes_the_value` |
| 時間切れ | 途中の区切りの時間切れでは続け、合計を渡し終えたら `TimedOut` | `a_wait_is_cut_into_slices_that_add_up_to_the_timeout` |
| 待てない・知らない値 | `Failed`・`Unexpected` をそこで返し、値を進めない | `a_failed_or_unknown_result_ends_the_wait_without_completing` |
| 順番を取れない | 取り口の失敗をそのまま返し、GL の関数を呼ばない | `a_turn_that_does_not_come_ends_the_wait_with_no_call` |
| 待つ間に context が使えなくなる | 取り口の失敗を返し、以後は GL の関数を呼ばない。壊した fence の sync は残る | `a_context_lost_while_waiting_ends_the_wait_and_calls_nothing_more` |
| 待つ間に fence を壊す | 最後の参照になった待ちが、順番を取り直して sync を消す | `a_waiter_deletes_the_sync_of_a_fence_destroyed_during_the_wait` |
| 消す順番を取れない | sync を残し、待った結果はそのまま返す | `a_waiter_leaves_the_sync_when_it_gets_no_turn_to_delete_it` |
| 2 つの待ちが同時に終える | sync を消すのは 1 回 | `two_waiters_that_let_go_at_once_delete_the_sync_once` |
| 違う context の sync | `OtherContext` を返し、待ちも削除も GL の関数を呼ばない | `a_sync_of_another_context_is_neither_waited_nor_deleted` |

待った後に `glGetError` は読まない。コマンドは `cargo test -p fandhe-silicon-contract --no-default-features --features backend-gl --lib backend_gl::fence`。

## sync の呼び出し（`backend_gl::gl::tests`）

| 操作 | 動き | 試験 |
| ---- | ---- | ---- |
| 作る（`create_sync`） | `glFenceSync` に `GL_SYNC_GPU_COMMANDS_COMPLETE` と旗 0 を渡す | `driver_syncs_pass_their_names` |
| 作れない | 返った名前が null なら `None` | `a_null_sync_is_no_object` |
| 状態を読む（`sync_signaled`） | `glGetSynciv` の値が `GL_SIGNALED` のときだけ `Some(true)`。値が書かれなければ `Some(false)` | `a_sync_is_signaled_only_when_the_driver_says_so` |
| 待つ（`client_wait_sync`） | `glClientWaitSync` に `GL_SYNC_FLUSH_COMMANDS_BIT` と、`i32::MAX` を超えない時間を渡す | `a_wait_flushes_and_passes_at_most_the_largest_signed_timeout` |
| 待った結果 | `ALREADY_SIGNALED`・`CONDITION_SATISFIED` は `Signaled`、`TIMEOUT_EXPIRED` は `TimedOut`、`WAIT_FAILED` は `Failed`、ほかの値は `Unexpected` | `a_wait_tells_the_four_results_and_any_other_apart` |
| 送り出す・終わるまで待つ（`flush`・`finish`） | `glFlush`・`glFinish` を呼ぶ | `flush_and_finish_reach_their_own_functions` |
| 消す（`delete_sync`） | `glDeleteSync` に名前を渡す | `driver_syncs_pass_their_names` |
| 模擬の待ち | 名前と時間を順に記録し、失敗の差し込みは `Failed` | `simulated_waits_are_logged_with_their_names_and_timeouts` |
| 違う context の印 | 状態の読みは `None`、待ちは `OtherContext`、消す呼び出しは渡した sync を返し、どれも GL の関数を呼ばない | `a_sync_of_another_function_table_reaches_no_gl_function`・`a_sync_of_another_simulation_reaches_no_gl_function` |
| スレッドの間で渡す | `SyncObject` は `Send` かつ `Sync` | `a_sync_can_move_between_threads` |
| 模擬: 作る呼び出しへの失敗の差し込み | null と同じに扱う（`None`） | `simulated_syncs_are_logged_with_their_names` |
| 模擬: 状態の読みへの失敗の差し込み | `Some(false)` を返す | 同上 |
| 模擬の記録 | 呼び出しを、名前とともに順に記録する | 同上 |

コマンドは `cargo test -p fandhe-silicon-contract --no-default-features --features backend-gl --lib backend_gl::fence` と、同じ組の `--lib backend_gl::gl`。

試験は模擬の関数だけを使う。本物の GL の context での結果は、この頁に無い。

## 完了の条件の確かめ（TASK-2692 の 3/3）

private spec 側の記録に従う（ポインタのみ）。
時点のコミット: `562a459a22dc2f56b786ba61326756e2c4fe919b`。手元の確かめは、このコミットにこの頁の変更を当てた作業木で流した。

| # | 確かめる項目 | 方法 | 結果 |
| - | ------------ | ---- | ---- |
| 1 | 1/3 の squash と PR | `git merge-base --is-ancestor 5385fbac <時点のコミット>` | `5385fbac`（#23204）。終了コード 0 |
| 2 | 2/3 の squash と PR | `git merge-base --is-ancestor 47e680d3 <時点のコミット>` | `47e680d3`（#23301）。終了コード 0 |
| 3 | `backend-gl` だけの組の単体試験と `unsafe` の個数の試験（手元） | `cargo test -p fandhe-silicon-contract --no-default-features --features backend-gl --lib --test backend_gl_unsafe_count --test common_unsafe_count_samples` | 終了コード 0。`--lib` は 305 passed、`backend_gl_unsafe_count` は 1 passed、`common_unsafe_count_samples` は 16 passed。どれも 0 failed |
| 4 | 動きの 2 つの表の試験（手元） | 表の試験の名前と、この頁のコマンド 2 本の出力にある試験の名前との照らし | 表の 16 個がすべてあり、ok。2 本はどちらも終了コード 0（`backend_gl::fence` は 11 passed、`backend_gl::gl` は 24 passed。0 failed） |
| 5 | main の push の CI | `gh run view 52117198703` と `git merge-base --is-ancestor 47e680d3 fb67c5e93e89c03eae0f82223ba26ed26aab9778` | run `52117198703`（headSha `fb67c5e93e89c03eae0f82223ba26ed26aab9778`）は completed / success。祖先の確かめは終了コード 0 |

## 完了の条件の確かめ（TASK-2693 の 4/4）

private spec 側の記録に従う（ポインタのみ）。
時点のコミット: `fe1e133f0db1dacb59861f5a6d783b60b7bc49d3`。手元の確かめは、このコミットにこの頁の変更を当てた作業木で流した。

| # | 確かめる項目 | 方法 | 結果 |
| - | ------------ | ---- | ---- |
| 1 | 1/4・2/4・3/4 の squash と PR | `git merge-base --is-ancestor <squash> <時点のコミット>` | `d0e07c63`（#23312）・`80e65be0`（#23318）・`273606fa`（#23322）。どれも終了コード 0 |
| 2 | この頁のコマンド 2 本（手元） | `backend-gl` だけの組の `--lib backend_gl::fence` と `--lib backend_gl::gl` | どちらも終了コード 0。順に 28 passed・31 passed。どちらも 0 failed |
| 3 | `docs/gl-device.md` の context の順番のコマンド（手元） | `backend-gl` だけの組の `--lib backend_gl::context` | 終了コード 0。14 passed、0 failed |
| 4 | この頁の表と、`gl-device.md` の「context の順番」の表の試験 | 表の試験の名前と、2・3 の出力にある試験の名前との照らし | この頁の 38 個と `gl-device.md` の 14 個がすべてあり、ok |
| 5 | main の push の CI | `gh run view 52149762328` と `git merge-base --is-ancestor 273606fa 273606fa7c007459481da2ed513678ff93d09885` | run `52149762328`（headSha `273606fa7c007459481da2ed513678ff93d09885`）は completed / success。祖先の確かめは終了コード 0 |

## 関連

- [gl-backend-skeleton](gl-backend-skeleton.md)
- [gl-device](gl-device.md)
- [gl-submit](gl-submit.md)
