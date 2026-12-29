# GL の背後実装の投入と待ち（TASK-2694）

GL の背後実装が、記録した命令を実行して投入の印を返す関数と、完了を待つ関数、それを呼ぶ公開の操作の所在と、模擬で確かめた動きを置く。
対応は TASK-2694（private spec 側の記録に従う。ポインタのみ）。

## 所在

| 項目 | 事実 | 確かめ方 |
| ---- | ---- | -------- |
| 投入と状態の問合せ | `crates/contract/src/backend_gl/device/submission.rs` の `GlDevice::submit_recorded`・`submission_state`。`#![forbid(unsafe_code)]` の `device.rs` の子で、公開の項目を持たない | 同ファイル |
| 待ちと周期 | 同じファイルの `wait_submission`・`wait_idle`・`timestamp_period` | 同ファイル |
| 呼ぶ所 | 公開の `CommandQueue` の `submit`・`submit_many`・`poll`・`poll_ex`・`on_complete`・`wait_blocking` と、`Device` の `poll_device`・`wait_device`（[device 全体の確かめと待ち](#device-全体の確かめと待ち)）。`wait_idle` と `timestamp_period` を呼ぶのは試験だけで、`query_sets()` は `None` のまま | `grep -rnE '\.(submit_recorded\|submission_state\|wait_to_the_end\|device_state\|wait_for_device\|wait_idle\|timestamp_period)\(' crates/contract/src/backend_gl` |
| 投入の表 | `Submissions`。番号・完了を確かめた番号・fence（[gl-fence](gl-fence.md)）・失敗を控えた投入を持つ | 同ファイル |
| 命令 | 製品の命令は、束縛の組の資源を束縛する `Bind`（[gl-bind-group](gl-bind-group.md)）、問合せの 4 つ（[gl-query-set](gl-query-set.md)）、用途の遷移の barrier の 2 つ（[gl-transition](gl-transition.md)）、下の「バッファの 0 クリアとコピー」の命令。`Bind` を含む投入は断る。動きは、問合せの命令と、試験の命令（バッファを束縛する命令と、使ったことだけを残す命令）で確かめる | `crates/contract/src/backend_gl/encoder.rs` の `Command` |

## 投入

試験は `backend_gl::device::submission::tests`。

| 事実 | 試験 |
| ---- | ---- |
| 渡した順に記録先を実行する。記録先ごとに、device の vertex array object を束縛し直してから命令を流す | `recordings_run_in_order_and_are_followed_by_the_signal_and_a_flush`・`device::query_sets` の `a_submission_begins_ends_and_times_its_queries_in_order` |
| 全部の命令の後に、完了した sync を消し、新しい sync を作り、`glFlush` を呼び、`glGetError` を読み切る | 同上・`a_submission_deletes_the_completed_syncs_before_its_signal` |
| 印の通し番号は 1 から増える。断った投入は番号を使わない | `a_submission_refused_by_its_arguments_calls_nothing` |
| `after` の印の持ち主（`DeviceMismatch`・`DeviceLost`）、空の列（`InvalidArgument`）、空でない `wait`（`Unsupported`）、記録中でない記録先（`InvalidArgument`）の順に照らし、GL を呼ばずに断る。記録先は、断っても消費する | 同上 |
| 終えていない遮蔽の問合せが残る記録を含む投入は、順番を取る前に `InvalidArgument` | `device::query_sets` の `a_submission_with_an_open_query_is_refused_before_the_turn` |
| 命令はバッファ・テクスチャ・サンプラー・問合せの組の識別子を持ち、投入のときに device の表から引く。1 つでも解放されていれば、GL の関数を呼ばずに `InvalidArgument`。残っているほかの物は使用中にならない | `a_submission_that_uses_a_released_buffer_runs_nothing`・`a_released_object_leaves_the_others_unused` |
| 束縛の命令を含む投入と、`glQueryCounter` の無い context で時刻の書き込みを含む投入、`glMemoryBarrier` の無い context で barrier の命令を含む投入は `Unsupported`。GL の関数を呼ばず、番号を使わず、どの物も使用中にしない。解放された物を使っていれば、先にその `InvalidArgument` を返す | `device::bind_groups` の `a_submission_with_a_set_group_is_refused_without_calling_gl`・`device::query_sets` の `a_timestamp_without_its_function_is_refused_and_an_occlusion_query_is_not`・`a_submission_with_a_released_set_is_refused_without_calling_gl`・`device::transitions` の `a_barrier_without_its_function_is_refused_at_the_submission` |
| 順番が来なければ `Timeout`。ロストにしない | `a_submission_without_the_turn_times_out_and_is_not_counted` |
| 番号が尽きれば `BackendFailure` | `a_device_without_submission_numbers_left_runs_nothing` |
| sync を作れなければ、エラーの種類によらず `DeviceLost` で、device は以後使えない。同じ context の別の device も使えなくなるのは、`GL_OUT_OF_MEMORY` を読んだときだけ | `a_sync_that_is_not_created_loses_the_device_and_keeps_what_it_used` |
| 投入の後に読んだエラーが `GL_OUT_OF_MEMORY`・`GL_CONTEXT_LOST`・16 回読んでも無くならないものなら `DeviceLost` | `a_fatal_error_after_a_submission_loses_the_device` |
| ほかのエラーでは印を返し、その投入の状態は、完了の後に `RuntimeError` になる。前に context へ取っておいたエラーも、その投入の分にする。ほかの投入の状態は変わらない | `another_error_fails_only_the_token_of_its_submission` |

## バッファの 0 クリアとコピー

公開の `MemoryOps` の記録の操作と、投入の中の実行（TASK-2680。private spec 側の記録に従う。ポインタのみ）。所在は `crates/contract/src/backend_gl/device/transfers.rs`。試験は `backend_gl::device::transfers::tests`。

| 事実 | 試験 |
| ---- | ---- |
| `clear_buffer` は GL を呼ばずに記録する。照らす順は、ロスト、記録先、device、世代と表と大きさ、用途（`UPLOAD`）、範囲、4 の倍数。長さ 0 は、照らしを通れば何も記録しない | `a_clear_is_checked_when_it_is_recorded` |
| GL の buffer は、device の 0 で埋めた 256 KiB のバッファから分けて写す。束縛する target は、用途が `INDEX` なら `GL_ELEMENT_ARRAY_BUFFER`、ほかは `GL_ARRAY_BUFFER` で、終わりに解く | `a_clear_of_a_gl_buffer_copies_the_zero_buffer_in_chunks_to_its_target` |
| GL の buffer を持たないバッファは、GL を呼ばずに CPU 側のメモリを 0 にする。書くのは `submit` が命令を順に実行するときで、記録のときには書かない | `a_clear_of_a_cpu_buffer_happens_at_the_submission_without_gl` |
| 実行の時点に範囲が表の長さに収まらない命令は、何も書かず、残りの命令は続ける。その投入の待ちは `BackendFailure`（`op` はその操作の名前） | `a_range_that_does_not_fit_fails_only_its_submission_and_writes_nothing`・`a_copy_whose_range_does_not_fit_writes_nothing_and_fails_its_submission` |
| `copy_buffer_to_buffer` は GL を呼ばずに記録する。照らす順は、ロスト、記録先、device、世代と表と大きさ、用途（元は `DOWNLOAD`、先は `UPLOAD`）、範囲、4 の倍数、同じバッファ（区間が重ならなくても断る）。元だけが GL の buffer を持つ組は `Unsupported` | `a_copy_is_checked_when_it_is_recorded` |
| GL の buffer どうしは `glCopyBufferSubData` で写し、終わりに束縛を解く。target は、元と先の用途の target が同じなら写し専用の 2 つ、元が index なら元は写し専用で先は `GL_ELEMENT_ARRAY_BUFFER`、ほかはそれぞれの target | `a_copy_between_gl_buffers_picks_the_targets_from_the_usages` |
| GL の buffer を持たないバッファどうしは、GL を呼ばずに CPU 側のメモリを写す。`submit` が積んだ順に実行するので、後の命令は写した結果を見る | `a_copy_between_cpu_buffers_happens_in_the_recorded_order_without_gl` |
| 元だけが GL の buffer を持たないときは、その命令を実行するときの CPU 側のメモリを `glBufferSubData` で先へ書く。先の投入が書いた内容は、その投入が終わっていなくても含む。先の target は GL の buffer どうしと同じ選び方 | `contents_on_the_cpu_side_reach_a_gl_buffer_at_the_position_of_the_copy`・`a_later_submission_reads_what_an_unfinished_one_wrote_to_the_cpu_side` |
| 記録の後、投入の前に解放したバッファを使う投入は `InvalidArgument` | `a_submission_with_a_released_buffer_is_refused`・`a_submission_with_a_released_copy_operand_is_refused` |
| 投入の番号を付けた後に解放したバッファは、GL の名前も CPU 側のメモリも、完了を確かめるまで残り、確かめた後に消す | `a_buffer_released_while_its_submission_runs_keeps_its_contents`・`a_released_gl_buffer_is_kept_until_its_submission_is_confirmed` |

## 公開の操作

| 事実 | 試験 |
| ---- | ---- |
| `submit` は記録先 1 つの `submit_many`。GPU の完了を待たずに印を返す。空の列は `InvalidArgument` | `the_queue_submits_and_tells_the_state` |
| `poll` は、完了なら `Complete`、終わっていなければ `Pending`。失敗した投入と知らない番号は `Lost` で、`poll_ex` は `RuntimeError`・`Unknown` と分ける | 同上・`a_failed_submission_is_lost_to_poll_and_a_runtime_error_to_poll_ex` |
| `on_complete` の通知先には `Pending` を渡さない。終わっていない投入は預かり、`submit`・`submit_many`・`poll`・`poll_ex`・`on_complete`・`wait_blocking`・`poll_device`・`wait_device` のどれかが完了を確かめた呼び出しの中で、預かった順に呼ぶ。これらを呼ばなければ、呼ばれるのは device の破棄のとき | `a_callback_waits_until_an_operation_sees_the_completion`・`a_later_submission_that_sees_the_completion_calls_the_callback` |
| 別の device の印と知らない番号の通知先は、GL を呼ばずに、その場で `Lost` | `a_callback_for_another_token_is_lost_without_calling_gl` |
| 完了を確かめに行ってロストが分かれば、同じ呼び出しの中で `Lost` を渡す。順番が空いていないだけなら、預かったままにする | `a_loss_found_while_confirming_calls_the_callbacks_at_once` |
| device の破棄は、預かった通知先を全部 1 回ずつ呼ぶ。完了を確かめられないものは `Lost` | `dropping_the_device_calls_every_callback_that_is_left` |
| 通知先が panic しても残りを呼び、最初の panic を後で伝える | `a_panicking_callback_does_not_stop_the_others` |
| `wait_blocking` は、時間の指定が無ければ完了まで待ち、GPU が終わらなければ戻らない。指定があれば、呼んでからその時間が経つまで、残りの時間（長くても約 2.1 秒）の待ちを繰り返す。順番を待っている間に過ぎた分だけ、遅れて戻ることがある（feature `native-blocking-wait`） | `a_blocking_wait_repeats_after_the_longest_wait_of_gl`・`a_blocking_wait_counts_only_the_time_that_has_passed` |

通知先が device を強く参照すると、呼ばれるまで device は落ちない。

## device 全体の確かめと待ち

`Device::poll_device` と、feature `native-blocking-wait` のビルドの `Device::wait_device` の GL の側。集め方と待つ順は、共通の `fold_device_poll`・`wait_each`（`crates/core/src/execution/device_wide.rs`）。

対象は、`Submissions` の `confirmed` より後で `signaled`（sync を作り終えた番号）までの投入（`unconfirmed_tokens`）。確かめより先に番号を写すので、その呼び出しの確かめで失敗が分かった投入も対象に残り、写した後の投入は入らない。番号が `confirmed` 以下になった投入は対象から外れる（その失敗は、投入の印の `poll_ex`・`wait_blocking` が返す）。

| 事実 | 試験 |
| ---- | ---- |
| 対象が無ければ `poll_device` は `Complete`。GL を呼ばない | `a_device_without_submissions_is_complete_without_calling_gl` |
| 終わっていない投入が 1 つでもあれば `Pending`、全部が完了なら `Complete` | `the_device_is_pending_while_any_submission_is` |
| 失敗した投入だけが残り、この呼び出しで完了を確かめれば `RuntimeError`。次の呼び出しは `Complete` で、`wait_device` は `Ok` | `a_failure_of_a_finished_submission_is_told_by_the_first_device_call`・`a_failure_is_told_by_the_device_call_that_confirms_it_and_not_again` |
| 別のスレッドが送っている途中で sync の無い投入は、対象に入れない | `a_submission_without_its_sync_is_not_part_of_the_device_calls` |
| `poll_device` は順番を待たない。空いていなければ、GL を呼ばずに `Pending` | `the_device_state_does_not_wait_for_the_turn` |
| ロストの後は、`Lost`・`DeviceLost` で GL を呼ばず、預かった通知先に `Lost` を渡す | `a_lost_device_is_lost_to_the_device_calls_and_calls_the_callbacks` |
| 呼び出しの中でロストが分かれば、その呼び出しが `Lost` を返す | `a_loss_found_by_a_device_call_is_reported_by_it` |
| 対象が無いときも、預かった通知先を呼ぶ | `a_device_call_with_nothing_to_check_calls_the_callbacks_that_are_left`・`a_device_wait_with_nothing_to_wait_for_calls_the_callbacks_that_are_left` |
| `wait_device` は番号の小さい順に、`wait_blocking` と同じ待ちで待つ（解決先は確かめた状態にしない。[gl-query-set](gl-query-set.md)）。失敗は、残りを待った後に、番号の最も小さい投入のものを返す | `a_device_wait_names_the_first_failure_after_waiting_for_the_rest` |
| `wait_device` の時間切れは、その場で `Timeout` を返し、残りを待たない。期限は呼び出し全体で 1 つ（`wait_each`） | `a_device_wait_that_runs_out_of_time_does_not_wait_for_the_rest` |
| 呼び出しの後の投入は、待たない | `a_device_wait_leaves_out_what_is_submitted_after_the_call` |

- ほかに終わっていない投入があると、値は `Pending` になる（`fold_device_poll` の順）。同じ呼び出しで完了を確かめた失敗は、次の `poll_device` にも出ないので、投入の印の `poll_ex` で確かめる

## 記録先の名前

`CommandQueue::set_encoder_label` と鍵 `cap:LABEL_DELIVERY`（[debug-labels](debug-labels.md)）の GL の側。名前は記録先の表（`encoder.rs` の `OpenEncoders`）が持ち、投入で debug の組の名前にする。

| 事実 | 試験 |
| ---- | ---- |
| 最後に付けた名前が残る。名前のある記録先の命令を、`glPushDebugGroup` と `glPopDebugGroup` で囲む。空の名前も名前にする。名前の無い記録先は囲まない | `a_labelled_recording_runs_inside_a_debug_group_of_its_name` |
| 照らす順は、ロスト（`DeviceLost`）、記録先（識別子が 0 なら `InvalidArgument`、別の device のものは `DeviceMismatch`）、途中の NUL（`InvalidArgument`）。断った名前は前の名前を変えず、GL を呼ばない | `a_label_is_checked_after_the_loss_and_the_encoder` |
| debug の関数を使わない device と `DISCARD_HAL_LABELS` の device でも `Ok` を返し、組を作らない | `a_name_that_is_not_sent_is_accepted_and_makes_no_group` |
| `GL_MAX_DEBUG_MESSAGE_LENGTH` 以上のバイト数の名前と、いまの深さが `GL_MAX_DEBUG_GROUP_STACK_DEPTH` 以上の組は、始めも終えもせず、命名の失敗の数に 1 足す。投入は続ける | `a_group_over_a_limit_is_counted_and_neither_started_nor_ended` |
| GL が `glPushDebugGroup` を断れば、終えず、命名の失敗の数に 1 足す。このエラーは投入の失敗にしない。送る前に溜まっていたエラーは、この投入の失敗にする | `a_group_that_gl_refuses_is_counted_and_not_ended` |
| `glPushDebugGroup` の後に続けられないエラーを読めば `DeviceLost` で、残りの命令は送らない | `a_fatal_error_from_the_group_call_loses_the_device` |
| 記録先を投入せずに捨てると、名前も消える | `a_dropped_recording_leaves_no_name` |
| `cap:LABEL_DELIVERY` は、debug の関数を使うと選び、組の 2 つの関数があるときに対応。`DISCARD_HAL_LABELS` では変わらない | `label_delivery_needs_the_debug_functions_and_ignores_the_discard_flag` |

## 完了の確かめ

投入の完了は、sync の状態と `glGetError` を、context の順番を放さずに続けて読んで確かめる。失われた context は、sync の状態に完了と答えるため。

| 事実 | 試験 |
| ---- | ---- |
| 完了が進んだときに読んだエラーが、使い続けられないものなら、完了と扱わずに `DeviceLost` | `a_signaled_sync_is_not_trusted_when_the_context_is_lost` |
| ほかのエラーは context に取っておき、次の投入の分にする | `an_error_read_while_confirming_goes_to_the_next_submission` |
| 確かめるのは、投入・状態の問合せ・確保・作成・解放のとき。終わっていない投入が無ければ、GL を呼ばない | 投入は `a_submission_deletes_the_completed_syncs_before_its_signal`、状態の問合せと解放は `a_buffer_in_use_is_deleted_after_its_last_submission_completes`、確保と作成は `a_signaled_sync_is_not_trusted_when_the_context_is_lost`。後半の確保と解放は `backend_gl::device::tests::a_buffer_is_allocated_zeroed_counted_and_deleted_once`（呼び出し列に sync の関数が無い） |
| 状態の問合せは順番を待たない。順番が空いていなければ、GL を呼ばずに `Pending` | `a_state_query_answers_without_waiting_for_the_turn` |
| 確かめ終えた投入の状態は、GL を呼ばずに答える | `a_submission_deletes_the_completed_syncs_before_its_signal` |
| 返していない番号は `Unknown`、別の device の印と前の世代の印は `Lost` | `a_token_the_device_did_not_return_is_told_apart` |

## 待ち

| 事実 | 試験 |
| ---- | ---- |
| `wait_submission` は、10 ミリ秒ごとに順番を取り直して sync を待ち（[gl-fence](gl-fence.md)）、終わったら順番を取り直して、上の「完了の確かめ」をしてから返る | `a_wait_confirms_the_completion_with_the_state_and_the_errors` |
| 時間内に終わらなければ `Timeout`。投入は続いていて、また待てる。時間の指定が無くても、1 回の待ちで渡す時間の合計は約 2.1 秒まで | `a_wait_that_runs_out_of_time_leaves_the_submission_pending` |
| `Timeout` を返す前に、順番が空いていれば `glGetError` を読む。続けられないエラーなら `DeviceLost`、ほかのエラーは次の投入の分にする | `a_wait_on_a_lost_context_never_reports_completion`・`an_error_read_after_a_wait_ran_out_of_time_goes_to_the_next_submission` |
| 失敗を控えた投入は、読んだ順にエラーの名前を載せた `BackendFailure`。何度待っても同じ | `every_wait_for_a_failed_submission_names_its_errors` |
| context が失われていれば、sync が完了と答えても `DeviceLost` | `a_wait_on_a_lost_context_never_reports_completion` |
| GL が待てなかったと答えれば、結果とエラーの名前を載せた `BackendFailure`。device は使い続けられる | `a_wait_that_gl_refuses_names_the_result_and_the_errors` |
| 返していない番号は `InvalidArgument`、別の device の印は `DeviceMismatch`、前の世代の印は `DeviceLost`。GL を呼ばない | `a_wait_for_a_token_the_device_did_not_return_calls_nothing` |
| `wait_idle` は `glFinish` を呼び、`glGetError` を読み、完了を確かめて、使い終えた物を消す。投入の失敗は返さない。順番が来なければ `Timeout` | `waiting_for_idle_finishes_and_deletes_what_was_in_use` |
| `glFinish` の後に続けられないエラーを読めば、終わっていない投入の有無によらず、`wait_idle` は `DeviceLost` | `waiting_for_idle_on_a_lost_context_reports_the_loss` |
| `timestamp_period` は 1.0（1 刻みが 1 ナノ秒）。ロストの後は、待ちも周期も `DeviceLost` で、GL を呼ばない | `one_timestamp_tick_is_one_nanosecond` |

- `wait_idle` の時間に上限は無い

## 使用中の物の解放

| 事実 | 試験 |
| ---- | ---- |
| 記録しただけの命令が使うバッファは、待たずに消す。その命令の投入は断る | `a_submission_that_uses_a_released_buffer_runs_nothing` |
| 投入が順番を持っている間に解放されたバッファは、命令から引き続き使え、その投入の完了を確かめてから消す | `a_buffer_released_while_its_submission_runs_keeps_its_name` |
| 送った命令が使うバッファは、使った最後の投入の完了を確かめるまで残し、`pending_release_count` に数える。確かめた操作の中で消す | `a_buffer_in_use_is_deleted_after_its_last_submission_completes` |
| 送った命令が使うテクスチャとサンプラーも、使った最後の投入の完了を確かめるまで残す。その間も、新しい投入では使えない | `a_texture_and_a_sampler_in_use_are_deleted_after_their_submission_completes` |
| 送った命令が使う問合せの組も、同じ扱い | `device::query_sets` の `a_set_in_use_is_deleted_after_its_submission_completes` |
| ロストになった投入が使ったバッファは、完了を知れないので、device を落とすまで残す | `a_sync_that_is_not_created_loses_the_device_and_keeps_what_it_used`・`a_fatal_error_after_a_submission_loses_the_device` |
| device を落とすとき、完了を確かめていない投入があれば `glFinish` を呼んでから消す。無ければ呼ばない | `dropping_the_device_waits_only_when_a_submission_is_not_confirmed`・`dropping_the_device_waits_before_it_deletes_what_is_in_use` |

- `glFinish` は、命令が終わるまで戻らない。待つ時間に上限は無い
- 模擬は、ドライバーの動きを持たない。照らすのは呼び出しの列と引数。本物の GL の context での結果は、この頁に無い

コマンドは `cargo test -p fandhe-silicon-contract --no-default-features --features backend-gl --lib backend_gl::device::submission`。

## 完了の条件の確かめ（TASK-2694 の 6/6）

private spec 側の記録に従う（ポインタのみ）。
時点のコミット: `82938a5523363263b4104264e78a118d62a7548d`。手元の確かめは、このコミットの作業木で、Linux で流した。

| 段 | PR | squash |
| -- | -- | ------ |
| 1/6 | #23337 | `f0c724c9` |
| 2/6 | #23350 | `73f2d0a3` |
| 3/6 | #23352 | `d01fab49` |
| 4/6 | #23379 | `83d6ec8f` |
| 5/6 | #23389 | `ce741f19` |
| 追加 1/1 | #23407 | `5c3f1de8` |

| # | 確かめる項目 | 方法 | 結果 |
| - | ------------ | ---- | ---- |
| (1) | 段の squash が時点のコミットにある | 出力 (1) | 終了コードはどれも 0 |
| (2) | 試験 | 出力 (2) の 3 つの feature の組 | どれも 0 failed |
| (3) | この頁の表の試験 | この頁の表の試験の名前を、出力 (2) の 1 つ目と 2 つ目の出力と照らす | 74 個がすべて出力にあり、ok |
| (4) | 依存と CI の設定 | 6 つの squash の親との差と、時点のコミットの `make deps-check` | 差は無く、終了コード 0 |
| (5) | unsafe | 6 つの squash の親との差の `unsafe` を含む行と、個数の表の `gl.rs` の値 | 1/6 は 2 行、2/6 と 3/6 は 0 行、4/6 は足した行 5・消した行 1。5/6 は足した行 0・消した行 0、追加 1/1 は足した行 0・消した行 0。1/6 の前から 4/6 までで block は 45 から 50、fn は 41 から 46（間にはほかの段の分も入る） |
| (6) | 公開の投入と device 全体の確かめ・待ちがつながり、利用者のビルドから届かないこと | 出力 (5) と、出力 (2) の `build_backends::tests::gl_is_never_enabled` | 公開の投入と、device 全体の確かめと待ちは、内側の関数を呼ぶ。試験は ok |
| (7) | CI | 時点のコミットの main の push の run（出力 (6)） | success |

出力 (1):

```text
$ for c in f0c724c9 73f2d0a3 d01fab49 83d6ec8f ce741f19 5c3f1de8; do git merge-base --is-ancestor $c 82938a55; echo "$c exit=$?"; done
f0c724c9 exit=0
73f2d0a3 exit=0
d01fab49 exit=0
83d6ec8f exit=0
ce741f19 exit=0
5c3f1de8 exit=0
```

出力 (2)（`running` と `test result:` の行。`finished in` から後は省く）:

```text
$ cargo test -p fandhe-silicon-contract --no-default-features --features backend-gl --lib --test backend_gl_unsafe_count --test common_unsafe_count_samples
running 520 tests
test result: ok. 520 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out
running 1 test
test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out
running 16 tests
test result: ok. 16 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out
$ cargo test -p fandhe-silicon-contract --no-default-features --features backend-gl,graphics,native-blocking-wait,sync-request,test-support --lib
running 617 tests
test result: ok. 617 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out
$ cargo test -p fandhe-silicon-contract --no-default-features --features backend-gl,api-validation --lib
running 522 tests
test result: ok. 522 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out
```

出力 (3):

```text
$ for c in f0c724c9 73f2d0a3 d01fab49 83d6ec8f ce741f19 5c3f1de8; do echo "== $c"; git diff --stat $c^ $c -- Cargo.lock deps-approved.toml Cargo.toml '*/Cargo.toml' .github; done
== f0c724c9
== 73f2d0a3
== d01fab49
== 83d6ec8f
== ce741f19
== 5c3f1de8
$ make deps-check > /dev/null 2>&1; echo "exit=$?"
exit=0
```

出力 (4):

```text
$ for c in f0c724c9 73f2d0a3 d01fab49 83d6ec8f ce741f19 5c3f1de8; do echo "$c +$(git diff -U0 $c^ $c -- crates | grep '^+' | grep -v -e '^+++ ' -e 'forbid(unsafe_code)' | grep -c unsafe) -$(git diff -U0 $c^ $c -- crates | grep '^-' | grep -v -e '^--- ' -e 'forbid(unsafe_code)' | grep -c unsafe)"; done
f0c724c9 +2 -0
73f2d0a3 +0 -0
d01fab49 +0 -0
83d6ec8f +5 -1
ce741f19 +0 -0
5c3f1de8 +0 -0
```

```text
$ git show f0c724c9^:crates/contract/tests/backend_gl_unsafe_count.rs | grep -B1 -A3 'backend_gl/gl.rs'
    ExpectedFile {
        path: "src/backend_gl/gl.rs",
        source: include_str!("../src/backend_gl/gl.rs"),
        expected: UnsafeCounts {
            block: 45,
            func: 41,
$ git show 83d6ec8f:crates/contract/tests/backend_gl_unsafe_count.rs | grep -B1 -A3 'backend_gl/gl.rs'
    ExpectedFile {
        path: "src/backend_gl/gl.rs",
        source: include_str!("../src/backend_gl/gl.rs"),
        expected: UnsafeCounts {
            block: 50,
            func: 46,
```

出力 (5):

```text
$ git grep -c 'Err(self.refuse("submit"))' 82938a55 -- crates/contract/src/backend_gl/device.rs; echo "exit=$?"
exit=1
$ git grep -c 'self.submit_recorded(' 82938a55 -- crates/contract/src/backend_gl/device.rs
82938a55:crates/contract/src/backend_gl/device.rs:1
$ git grep -c -E 'self\.(device_state|wait_for_device)\(' 82938a55 -- crates/contract/src/backend_gl/device.rs
82938a55:crates/contract/src/backend_gl/device.rs:2
```

出力 (6):

```text
$ gh run view 52440353960 --json conclusion,headSha,jobs --jq '.conclusion, .headSha, (.jobs[]|select(.name|test("^make (verify|deny)"))|"\(.name): \(.conclusion)")'
success
82938a5523363263b4104264e78a118d62a7548d
make verify (fmt + clippy + test): success
make deny (cargo-deny): success
make verify + build-profiles (macos-latest): success
```

試験は模擬の関数だけを使う。本物の GL の context での結果は、この頁に無い。

## 関連

- [gl-fence](gl-fence.md)
- [gl-command-encoder](gl-command-encoder.md)
- [gl-buffer-create](gl-buffer-create.md)
- [gl-device](gl-device.md)
