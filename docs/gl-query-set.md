# GL の背後実装の問合せの組（TASK-2695）

GL の背後実装が、問合せの種類から GL の target を選ぶ関数と、device の内側で組を作って破棄する関数の所在と、模擬で確かめた動きを置く。
対応は TASK-2695（private spec 側の記録に従う。ポインタのみ）。

## 所在

| 項目 | 事実 | 確かめ方 |
| ---- | ---- | -------- |
| 選ぶ関数 | `crates/contract/src/backend_gl/query.rs` の `target`。`#![forbid(unsafe_code)]` で、GL を呼ばない | 同ファイル |
| GL の呼び出し | `crates/contract/src/backend_gl/gl.rs` の `Current::create_query`・`delete_query`（[gl-backend-skeleton](gl-backend-skeleton.md)）。1 回に 1 つ | 同ファイル |
| 作成と破棄 | `crates/contract/src/backend_gl/device/query_sets.rs` の `GlDevice::create_query_set`・`destroy_query_set` | 同ファイル |
| 呼ぶ所 | 作成と破棄を呼ぶのは試験だけ。`Device::query_sets()` は `None` | `grep -rnE '\.(create\|destroy)_query_set\(' crates/contract/src/backend_gl` |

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
| 順番が取れない破棄は、次に順番を取ったときに消す | `without_the_turn_a_set_waits_for_the_next_creation` |
| device を落とすと、残っている組を全部消す | `dropping_the_device_deletes_every_set_that_is_left` |
| ロストの後の作成は、GL を呼ばずに `DeviceLost`。破棄はできる | `a_lost_device_creates_nothing_and_still_deletes` |
| 数は `query_set_counts` が、query ではなく組で答える。公開の計数器（`internal_counters`）には載せない | `a_set_is_created_with_its_target_counted_and_deleted_once` |

- `Timestamp` を使える context かは、作成では見ない
- 名前（ラベル）は GL へ送らない。query は使うまで GL の物でないため。途中の NUL は `InvalidArgument`
- 模擬は、ドライバーの動きを持たない。照らすのは呼び出しの列と引数

コマンドは `cargo test -p fandhe-silicon-contract --no-default-features --features backend-gl --lib backend_gl::device::query_sets`。

## 関連

- [gl-backend-skeleton](gl-backend-skeleton.md)
- [gl-device](gl-device.md)
- [gl-buffer-create](gl-buffer-create.md)
