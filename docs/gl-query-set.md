# GL の背後実装の問合せの組（TASK-2695）

GL の背後実装が、問合せの種類から GL の target を選ぶ関数と、device の内側で組を作って破棄する関数と、問合せの命令を記録先へ足す関数と GL へ送る関数の所在と、模擬で確かめた動きを置く。
対応は TASK-2695（private spec 側の記録に従う。ポインタのみ）。

## 所在

| 項目 | 事実 | 確かめ方 |
| ---- | ---- | -------- |
| 選ぶ関数 | `crates/contract/src/backend_gl/query.rs` の `target`。`#![forbid(unsafe_code)]` で、GL を呼ばない | 同ファイル |
| GL の呼び出し | `crates/contract/src/backend_gl/gl.rs` の `Current::create_query`・`delete_query`・`begin_query`・`end_query`・`write_timestamp`（[gl-backend-skeleton](gl-backend-skeleton.md)）。1 回に 1 つ | 同ファイル |
| 作成と破棄 | `crates/contract/src/backend_gl/device/query_sets.rs` の `GlDevice::create_query_set`・`destroy_query_set` | 同ファイル |
| 命令の記録 | 同じファイルの `GlDevice::begin_query`・`end_query`・`write_timestamp`。命令は `crates/contract/src/backend_gl/encoder.rs` の `Command`（[gl-command-encoder](gl-command-encoder.md)） | 同ファイル |
| 命令の実行 | 同じファイルの `QuerySets::begin`・`end`・`write_timestamp`。投入（[gl-submit](gl-submit.md)）が順番の間に呼ぶ | 同ファイル |
| 呼ぶ所 | 作成・破棄・記録を呼ぶのは試験だけなので、公開の投入がこの命令を実行することは無い。右のコマンドが出す試験でない行は、上の「命令の実行」のもの。`Device::query_sets()` は `None` | `grep -rnE '\.((create\|destroy)_query_set\|(begin\|end)_query\|write_timestamp)\(' crates/contract/src/backend_gl` |

## target の選び方

試験は `backend_gl::query::tests`。

| 種類 | 返す値 | 試験 |
| ---- | ------ | ---- |
| `Occlusion`（デスクトップの GL 4.3 未満） | `GL_ANY_SAMPLES_PASSED` | `occlusion_is_exact_only_before_desktop_4_3` |
| `Occlusion`（デスクトップの GL 4.3 以上と GLES） | `GL_ANY_SAMPLES_PASSED_CONSERVATIVE`。隠れていても、通ったと答えることがある | 同上 |
| `Timestamp` | `GL_TIMESTAMP` | `timestamps_have_one_target` |
| `PipelineStatistics` | `Unsupported` | `pipeline_statistics_are_refused` |

コマンドは `cargo test -p fandhe-silicon-contract --no-default-features --features backend-gl --lib backend_gl::query`。

## 作成と破棄

試験は `backend_gl::device::query_sets::tests`。

| 事実 | 試験 |
| ---- | ---- |
| 溜まっていたエラーを読み切り、query を個数の分だけ作り、エラーを読み切る。target は組が持つ | `a_set_is_created_with_its_target_counted_and_deleted_once` |
| 個数は 1〜4096。外れると `InvalidArgument`、`PipelineStatistics` は `Unsupported` で、どちらも GL を呼ばない | `a_refused_set_calls_no_gl_function`・`the_largest_set_has_4096_queries` |
| 途中で名前を作れなければ、そこで止めて、作った分を消す | `a_missing_name_stops_the_creation_and_deletes_the_queries_made_before_it` |
| 作った後のエラーは、組の全部を消して、GL の名前を載せた `BackendFailure`。device は使い続けられる | `a_later_error_deletes_the_whole_set_and_is_named` |
| メモリ不足と、名前もエラーも得られないときは `DeviceLost`。同じ context の別の device も、次の作成で `DeviceLost` | `running_out_of_memory_loses_every_device_of_the_context` |
| 作成の前から溜まっていたほかのエラーは、context に取っておき、作成は失敗しない | `an_earlier_error_is_kept_and_does_not_fail_the_creation` |
| 破棄は組の query を 1 回ずつ消す。知らないハンドルでは何もしない | `a_set_is_created_with_its_target_counted_and_deleted_once`・`the_largest_set_has_4096_queries`・`a_handle_the_device_does_not_hold_destroys_nothing` |
| 送った命令が使っている組は、使った投入の完了を確かめるまで消さない（[gl-submit](gl-submit.md)）。破棄した組は、その間も新しい記録では使えない | `a_set_in_use_is_deleted_after_its_submission_completes` |
| 順番が取れない破棄は、次に順番を取ったときに消す | `without_the_turn_a_set_waits_for_the_next_creation` |
| device を落とすと、残っている組を全部消す | `dropping_the_device_deletes_every_set_that_is_left` |
| ロストの後の作成は、GL を呼ばずに `DeviceLost`。破棄はできる | `a_lost_device_creates_nothing_and_still_deletes` |
| 数は `query_set_counts` が、query ではなく組で答える。公開の計数器（`internal_counters`）には載せない | `a_set_is_created_with_its_target_counted_and_deleted_once` |

- `Timestamp` を使える context かは、作成では見ない
- 名前（ラベル）は GL へ送らない。query は使うまで GL の物でないため。途中の NUL は `InvalidArgument`
- 模擬は、ドライバーの動きを持たない。照らすのは呼び出しの列と引数

コマンドは `cargo test -p fandhe-silicon-contract --no-default-features --features backend-gl --lib backend_gl::device::query_sets`。

## 命令の記録

記録の間は GL を呼ばず、context の順番も取らない。試験は `backend_gl::device::query_sets::tests`。

| 事実 | 試験 |
| ---- | ---- |
| `begin_query` は遮蔽の問合せの開始、`end_query` は終了、`write_timestamp` は時刻の書き込みを、列の末尾に 1 つずつ足す。query を初期化する命令は足さない | `queries_are_recorded_by_their_set_and_index_without_calling_gl` |
| 命令は、組の識別子と添字を持つ。終了の命令の組は、始めた命令の組 | 同上 |
| 始められる遮蔽の問合せは、1 つの記録に同時に 1 つ。始まっている間の開始と、始まっていないときの終了は `InvalidArgument`。別の記録の問合せは終えられない | `one_occlusion_query_is_open_at_a_time_in_a_recording` |
| 照らす順は、記録中か（`InvalidArgument`）、ロスト（`DeviceLost`）、組の device（`DeviceMismatch`）、表に在る組か・種類・添字（`InvalidArgument`）。個数は、ハンドルではなく表のもの | `a_query_the_set_does_not_hold_is_not_recorded`・`a_destroyed_set_or_a_lost_device_records_nothing` |
| 断ると、列は変わらない | 上の行と同じ・`one_occlusion_query_is_open_at_a_time_in_a_recording` |
| 終えていない問合せが残る記録を含む投入は、順番を取る前に `InvalidArgument` | `a_submission_with_an_open_query_is_refused_before_the_turn` |

- 時刻を書ける context かは、記録でも見ない

コマンドは、上の節のものと同じ。

## 命令の実行

投入が、記録した順に GL へ送る。試験は `backend_gl::device::query_sets::tests` と `backend_gl::gl::tests`。

| 事実 | 試験 |
| ---- | ---- |
| 開始は `glBeginQuery`、終了は `glEndQuery` で、target は組を作ったときのもの。時刻は `glQueryCounter` に `GL_TIMESTAMP` を渡す | `a_submission_begins_ends_and_times_its_queries_in_order`・`driver_queries_are_begun_ended_and_timed` |
| 渡す名前は、命令の添字の query のもの | `a_submission_begins_ends_and_times_its_queries_in_order` |
| `glQueryCounter` の無い context（GLES）では、時刻の書き込みを含む投入は `Unsupported`。命令を 1 つも送らず、番号も組も使わない。遮蔽の問合せだけの投入は通る | `a_timestamp_without_its_function_is_refused_and_an_occlusion_query_is_not` |
| 破棄した組を使う投入は `InvalidArgument` で、命令を 1 つも送らない | `a_submission_with_a_released_set_is_refused_without_calling_gl` |
| 照らした後に別のスレッドが組を破棄しても、その投入は同じ query を使う | `a_set_destroyed_while_its_submission_runs_keeps_its_queries` |

- 結果は読み出さない。模擬は、問合せの値を持たない

コマンドは、上の節のものと同じ。

## 関連

- [gl-backend-skeleton](gl-backend-skeleton.md)
- [gl-device](gl-device.md)
- [gl-buffer-create](gl-buffer-create.md)
- [gl-command-encoder](gl-command-encoder.md)
- [gl-submit](gl-submit.md)
