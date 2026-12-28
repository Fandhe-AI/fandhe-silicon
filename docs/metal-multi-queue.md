# Metal の追加の queue

`Device::create_queue` で作る queue の、Metal での振る舞い（TASK-326 のポインタ）。

## 振る舞い

| 対象 | 振る舞い | 試験（`crates/contract/tests/backend_metal_multi_queue.rs`。device が要る） |
|---|---|---|
| 記録先 | 作った queue にだけ投入できる。ほかの queue の dispatch の記録・投入・名前付けは `InvalidArgument` | `an_encoder_of_another_queue_is_refused` |
| queue をまたぐ使用 | 別の queue の終わっていない投入が使うバッファ・描画先は、その queue の、番号がそれ以上の印を `after` に渡したときだけ使える。渡さなければ何も積まず `InvalidArgument`。描画の投入は印を受けないので拒む | `a_use_on_another_queue_without_its_token_is_refused`。描画の投入は `backend_metal.rs` の `added_queue_signal_tests` の `a_render_submission_is_refused_while_another_queue_uses_its_target` |
| 順序 | 印の相手は GPU の上で待つ | `an_added_queue_waits_for_the_default_queue_and_the_reverse` |
| 失敗 | 待った投入の失敗は、待った側も自分の仕事が終わった後に失敗になる。1 本の queue の `after` も同じ | `a_failed_submission_fails_the_submission_that_waited_on_it` |
| 枠 | 別の queue を待つ投入のある queue は、使っている枠（終わっていない投入と開いている描画の記録先）が 48 以上なら、投入と描画の記録先の作成の中で、古い投入の終わりを期限なしで待つ。待つ間に device を失えば `DeviceLost` | `more_waiting_submissions_than_the_queue_holds_all_complete`・`creating_a_render_recording_waits_for_a_slot`。失う形は `backend_metal.rs` の `added_queue_signal_tests` の 2 件 |
| 破棄 | queue の値を落としても投入は待たない。device の破棄が全部の投入を待つ | `a_dropped_or_forgotten_queue_does_not_stop_destroy` |
| 失った device | `create_queue` は `DeviceLost`。記録先を作った queue が違っても、先に `DeviceLost` を返す | `a_lost_device_refuses_create_queue`・`a_lost_device_answers_before_the_queue_of_the_encoder_is_checked` |

## 合図

投入ごとに `MTLSharedEvent` を 1 つ作り、終わりに GPU が値を書く。失敗した投入は書かないことがあるので、基盤は、
投入が完了か失敗になったと確かめた後に、番号の小さい順で CPU からも書く。書くのは基盤の操作が呼ばれたときである。

CPU の合図で待つ側が進むことは、`backend_metal.rs` の試験 `a_cpu_signal_releases_a_waiting_submission`（device が要る）が見る。
`GpuOnly` の確保の中の待ちも合図を補う（同じ場所の `a_gpu_only_allocation_is_released_by_the_cpu_signal`）。
event の待ちの長さは、`backend_metal_multi_queue.rs` の `how_long_an_event_wait_lasts` が出力する。

判定の部分（`crates/contract/src/backend_metal/multi_queue.rs`）の試験は、device なしで流れる。
