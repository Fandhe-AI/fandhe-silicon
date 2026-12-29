# Metal の追加の queue

`Device::create_queue` で作る queue の、Metal での振る舞い（TASK-326 のポインタ）。

試験の所在は、「結合」が `crates/contract/tests/backend_metal_multi_queue.rs`、「単体」が `crates/contract/src/backend_metal.rs` の `added_queue_wait_tests`。どちらも device が要る。「順」は同じファイルの `added_queue_order_tests` で、device は要らない。

## 振る舞い

| 対象 | 振る舞い | 試験 |
|---|---|---|
| 記録先 | 作った queue にだけ投入できる。ほかの queue の dispatch の記録・投入・名前付けは `InvalidArgument` | 結合 `an_encoder_of_another_queue_is_refused` |
| queue をまたぐ使用 | 別の queue の終わっていない投入が使うバッファ・描画先・問合せの組は、その queue の、番号がそれ以上の印を `after` に渡したときだけ使える。渡さなければ何も積まず `InvalidArgument`。描画の投入は印を受けないので、別の queue の終わっていない投入が使うバッファ・描画先を使うと拒む | 結合 `a_use_on_another_queue_without_its_token_is_refused`、単体 `a_query_set_in_use_on_another_queue_needs_its_token`・`a_render_submission_is_refused_while_another_queue_uses_its_target` |
| 待ち | 別の queue の印を渡した投入の呼び出しは、印の投入と、それに覆われた使用の投入が全部終わる（完了か失敗）まで戻らず、終わった後に積む。期限は無く、途中でやめる口も無い。待つ間は、どの表の錠も持たない | 結合 `an_added_queue_waits_for_the_default_queue_and_the_reverse`、単体 `a_submission_behind_a_long_one_waits_without_locks_and_keeps_the_device` |
| 待った後の照らし | 照らしを最初からやり直す。待つ間に解放されたバッファや、印より後の投入が使い始めたバッファを使う投入は、何も積まず `InvalidArgument`。待つ間に device を失えば `DeviceLost` | 単体 `a_buffer_freed_during_the_wait_is_refused_after_it`・`a_newer_use_made_during_the_wait_is_refused_after_it`・`a_device_lost_during_the_wait_is_reported_after_it` |
| 同じ queue の印 | 呼び出しは待たない。先の投入が終わるまで、後の投入は未完了と答える | 単体 `a_token_of_the_same_queue_does_not_block_and_its_failure_is_inherited` |
| 失敗 | 印の投入か、覆われて待った投入が失敗すると、後の投入も、自分の仕事が終わった後に失敗と答える。渡した時点で失敗している印も、同じ queue の印も同じ。問合せの結果を解決先へ置く処理の失敗も、連なる先の投入まで引き継ぐ | 結合 `a_failed_submission_fails_the_submission_that_waited_on_it`、単体 `the_failure_of_a_use_covered_by_a_later_token_is_inherited`、順 `a_failed_cpu_resolve_fails_the_submission_behind_it_on_every_path`・`a_failed_cpu_resolve_passes_through_two_links`・`a_failed_cpu_resolve_is_inherited_after_it_is_reclaimed_and_pruned` |
| 破棄 | queue の値を落としても投入は待たない。device の破棄が全部の投入を待つ | 単体 `destroy_waits_for_the_work_of_a_dropped_or_forgotten_queue` |
| 失った device | `create_queue` は `DeviceLost`。記録先を作った queue が違っても、先に `DeviceLost` を返す | 結合 `a_lost_device_refuses_create_queue`・`a_lost_device_answers_before_the_queue_of_the_encoder_is_checked` |

先の投入が終わらなければ、待つ呼び出しも戻らない。

## device なしの試験

判定の部分（`crates/contract/src/backend_metal/multi_queue.rs`）の試験と、投入の本体が錠を持たずに待ち、照らしを最初からやり直すことを
ソースの字句で見る試験と、問合せの結果を置く処理の失敗を引き継ぐ試験（どちらも `backend_metal.rs` の `added_queue_order_tests`）は、device なしで流れる。
