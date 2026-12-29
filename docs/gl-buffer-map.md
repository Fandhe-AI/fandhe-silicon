# GL の背後実装のバッファの対応付け（TASK-2648）

対応は TASK-2648（private spec 側の記録に従う。ポインタのみ）。

## 所在

| ファイル | 中身 |
| -------- | ---- |
| `crates/contract/src/map_ledger.rs` | 対応付けの状態と、ビューの貸し出しの数え（背後実装で共通。[buffer-map-ports](buffer-map-ports.md)） |
| `crates/contract/src/backend_gl/mapping.rs` | 範囲の始まりと長さを GL の値にする変換。GL を呼ばない |
| `crates/contract/src/backend_gl/map_views.rs` | CPU 側のメモリの持ち方と、ビューのスライスを作る所（`unsafe` はここだけに置く） |
| `crates/contract/src/backend_gl/device/map_ops.rs` | 対応付けの待ちと通知、解除 |
| `crates/contract/src/backend_gl/device/map_copy.rs` | GL の buffer だけを持つバッファの、範囲の写しの読みと書き戻し |
| `crates/contract/src/backend_gl/device/views.rs` | バッファの表から CPU 側のメモリを引いて貸す |

`MemoryOps` の `map_async`・`unmap`・`mapped_range`・`mapped_range_mut` は、順に `map_buffer_async`・`unmap_buffer`・
`lend_mapped_range`・`lend_mapped_range_mut` を呼ぶ。`FEATURE_MAPPABLE_PRIMARY_BUFFERS` の問合せは `Unsupported` のままで、
下の節のバッファはそれでも対応付ける（`backend_gl::device::views::tests` の `the_public_operations_map_lend_and_unmap`・
`a_buffer_with_another_usage_is_refused_when_mapped`）。この device は利用者のビルドでは作られない（[gl-device](gl-device.md)）。

## 対応付けられるバッファ

| バッファ（[gl-buffer-create](gl-buffer-create.md)） | 対応付け |
| ------------------------------------------------ | -------- |
| CPU 側のメモリだけを持つ（`glBufferStorage` が無く `MAP_WRITE` を含む） | その場の中身を貸す。GL を呼ばない |
| GL の buffer と CPU 側のメモリを持つ（`glBufferStorage` が無く `MAP_READ` を含み `MAP_WRITE` を含まない） | GL の中身の全体を読み戻してから成功にする |
| GL の buffer だけを持つ（`glBufferStorage` がある） | 対応付けた範囲の写しを作って貸す（下の節） |

上の表のうち対応付けるのは、用途が `MAP_READ`・`MAP_WRITE`・`UPLOAD`・`DOWNLOAD` だけでできたバッファ。ほかの用途を
1 つでも含むバッファの対応付けは、context の種類に依らず `Unsupported`（`op` は `map_async`）。確保は拒まない。

貸すのは CPU 側のメモリか写しだけで、ドライバーが返す番地は貸さない。

## 動き

| 項目 | 事実 | 試験（`backend_gl::device::map_ops::tests`・`views::tests`） |
| ---- | ---- | ---- |
| 照らす順 | ロスト、別の device のハンドル、持っていないハンドル、向きに要る用途、確かめていない問合せの解決先、対応付けと転送のほかの用途、範囲、整列、`i32` に収まるか、待ちの間と対応付け中。拒んだときは GL を呼ばず、状態を変えない | `refused_mappings_call_no_gl_function_and_keep_the_state`・`a_buffer_with_a_usage_beyond_mapping_and_transfer_is_not_mapped`・`a_handle_of_another_device_is_a_mismatch`・`an_unconfirmed_resolve_destination_is_not_mapped`（`query_sets::tests`） |
| GL の大きさの型を超える始まりと長さ | 確保は `i32` に収まる長さだけを受けるので、バッファの外として範囲の照らしで `InvalidArgument` になる。GL を呼ばない | `a_mapping_range_beyond_the_gl_size_type_calls_no_gl_function` |
| 検証の層 | map の用途の無いバッファは `ValidationFailed` で、GL の関数を呼ばない | `the_validation_layer_refuses_a_buffer_without_a_map_usage` |
| 待つ投入が無いとき | 呼び出しの中で callback を呼ぶ。読み戻しの順番が来なければ `Timeout` で、対応付けは残らない | `a_buffer_without_a_gl_name_is_mapped_and_unmapped_without_calling_gl`・`a_read_mapping_of_a_gl_buffer_reads_the_whole_buffer_back`・`a_busy_turn_leaves_the_mapping_undecided` |
| 待つ投入があるとき | 預かり、`CommandQueue` の操作（[gl-submit](gl-submit.md)）で終わりを確かめたときに呼ぶ。順番が空いていなければ次の操作に回す | `a_mapping_waits_for_the_submission_and_is_delivered_by_a_queue_operation`・`a_panic_of_a_callback_still_delivers_the_next_one` |
| 使った投入が失敗したとき | 呼んだ時点で完了を確かめていなかった投入と、最後に使った投入のどれかが失敗していれば、`BackendFailure` を渡し、対応付けを残さない | `a_failed_submission_fails_the_mapping_and_leaves_the_buffer_unmapped`・`a_failure_of_an_earlier_unfinished_submission_fails_the_mapping` |
| 失敗の後にもう一度呼ぶ | 最後に使った投入でない投入の失敗で失敗した後は、その投入の完了を確かめているので見ず、成功しうる。最後に使った投入の失敗は、もう一度呼んでも失敗する | `a_mapping_after_one_failed_by_an_earlier_submission_succeeds`・`a_failed_last_submission_confirmed_before_the_call_fails_the_mapping` |
| 待ちの間と対応付け中の投入 | そのバッファを使う投入は `InvalidArgument`。記録した 0 クリアは実行せず、貸している CPU 側のメモリは書かない | `a_waiting_or_mapped_buffer_is_not_submitted`・`a_clear_does_not_reach_a_mapped_or_lent_buffer` |
| 待ちの間の解除と解放 | 取り消し、callback に `InvalidArgument` を 1 回だけ渡す。待ちの一覧にある対応付けには、渡してから戻る（ほかの callback の中から呼んでも同じ）。ほかのスレッドが結果を決めている最中のものは、そのスレッドが渡す | `a_waiting_or_mapped_buffer_is_not_submitted`・`freeing_a_waiting_buffer_cancels_the_mapping`・`a_callback_cancels_the_next_mapping_before_its_own_call_returns` |
| ロスト | 通知していない callback に、次の `CommandQueue` の操作で `DeviceLost` を 1 回だけ渡す | `a_lost_device_delivers_the_waiting_mapping_as_lost` |
| device の破棄 | 通知していない callback を 1 回だけ呼ぶ。待つ投入の完了を確かめられれば結果（成功か失敗）を渡し、確かめられなければ `DeviceLost` | `dropping_the_device_delivers_a_finished_mapping_as_its_result`・`dropping_the_device_delivers_the_waiting_mapping_once` |
| callback の panic | 呼び手へ渡す。巻き戻しの最中の呼び出しでは渡さない | `a_panic_of_a_callback_still_delivers_the_next_one`・`a_callback_panic_during_an_unwind_does_not_abort` |
| ビュー | 読み取り用は同時に複数、書き込み用は 1 つだけ。対応付けた向きと範囲の外は `InvalidArgument` | `what_is_written_through_a_view_is_read_through_the_next_mapping`・`views_follow_the_direction_the_range_and_the_loans` |
| 貸している間 | 解除は `InvalidArgument`。読み戻しは CPU 側のメモリを書き換えず `InvalidArgument` | `views_follow_the_direction_the_range_and_the_loans`・`a_view_of_a_read_back_buffer_holds_the_gl_contents` |
| 貸している間の解放 | 受けて、GL の buffer と CPU 側のメモリはビューが戻るまで残し、解放を待つ件数に数える。戻った後は、次に順番を取ったときに消す | `a_buffer_freed_with_a_lent_view_keeps_its_memory_until_the_view_returns`（CPU 側のメモリだけ）・`a_gl_buffer_freed_with_a_lent_view_is_deleted_after_the_view_returns`（GL の buffer もある） |
| 戻らないビュー | device を落としても、貸した CPU 側のメモリは解放しない | `dropping_a_device_with_a_forgotten_view_does_not_panic`（落とせることまで。メモリが残ることは試験で見ていない） |

## 範囲の写し（`glBufferStorage` がある context）

persistent の対応付けは保たない。GL の対応付けは、順番を取っている 1 回の呼び出しの中で外すまでを終える。写すのは対応付けた
範囲だけで、範囲の外は対応付けないので変わらない。書き戻しは範囲の全部を書いて全部を flush する。

| 項目 | 事実 | 試験（`backend_gl::device::map_copy::tests`） |
| ---- | ---- | ---- |
| 読み | 対応付けの完了の前に、範囲を読む。書き込みの向きでも読むので、ビューで書かなかったバイトは元の値のまま戻る。デスクトップの GL は `glGetBufferSubData`、GLES は読みの対応付け。読みの旗の無いバッファ（GLES）は、一時のバッファへ写してから読み、消す | `a_write_mapping_reads_the_range_and_writes_it_back_on_unmap`・`a_read_mapping_lends_a_copy_of_the_range_and_unmaps_without_gl` |
| 待つ投入があるとき | 投入の完了を確かめた後に読む | `a_waiting_mapping_makes_the_copy_after_the_submission` |
| 書き戻し（`unmap`） | write と flush-explicit で範囲を対応付け、写し、`glFlushMappedBufferRange` で flush して外す。読みの向きの解除は GL を呼ばない | `a_write_mapping_reads_the_range_and_writes_it_back_on_unmap` |
| 読めないとき | callback にエラーを渡し、対応付けは残さない。一時のバッファは消し、もう一度対応付けられる | `a_failed_read_leaves_the_buffer_unmapped_and_it_can_be_mapped_again` |
| callback の中の書き戻し | 投入の完了で配る callback は、順番を持たずに呼ぶので、その中の `unmap` は書き戻せる | `a_callback_delivered_by_a_queue_operation_can_write_a_copy_back` |
| 長さ 0 | 対応付けも解除も GL を呼ばない | `an_empty_range_is_mapped_and_unmapped_without_calling_gl` |
| 書き戻せないとき | 順番を先に取り、来なければ `Timeout`。次にビューが戻っていなければ `InvalidArgument`。続けられる GL のエラーは `BackendFailure` で、どれも対応付けと写しを残し、もう一度呼べる（書き込みの失敗の後は、同じバイトを書き戻す）。続けられないエラーは `DeviceLost` | `an_unmap_that_cannot_run_keeps_the_mapping_and_the_copy`・`a_write_back_with_a_gl_error_fails_and_can_be_tried_again` |
| 対応付けが null、中身が壊れた（`glUnmapBuffer` が偽） | `DeviceLost`。device は以後使えない | `a_null_map_in_the_write_back_loses_the_device_and_keeps_the_mapping`・`a_corrupted_write_back_loses_the_device_and_keeps_the_mapping` |
| 対応付け中の解放 | 書き戻さない | `freeing_a_write_mapped_buffer_writes_nothing_back` |

- `invalidate` に当たる GL の呼び出しは無い。CPU 側のメモリを貸すバッファの解除は GL を呼ばない
- CPU 側のメモリを持つバッファの対応付けと解除は、そのメモリの内容を GL へ書かない（投入のコピーは [gl-submit](gl-submit.md)）
- 待つ投入がある対応付けの結果は、`CommandQueue` の操作の中で配る。解除と解放（待ちの一覧にある対応付けの取り消し）と device の破棄では、その呼び出しの中で通知する
- 模擬は、ドライバーの動きとバッファの中身を持たない。本物の GL の context での結果は、この頁に無い

コマンドは `cargo test -p fandhe-silicon-contract --no-default-features --features backend-gl,api-validation --lib backend_gl`。台帳の試験は、同じ指定で `--lib map_ledger`。

`map_views` の試験 `a_memory_dropped_while_lent_is_not_freed` は、貸したまま落としたときに解放しない扱いが外れても、
通常の `cargo test` では落ちるとは限らない。Miri で流すと、解放した後の読みとして落ちる。CI は Miri を流さない。
流すコマンドは次のとおり（nightly の toolchain と `miri` の component が要る。`-Zmiri-tree-borrows` を足すと Tree Borrows で照らす）。

```sh
MIRIFLAGS=-Zmiri-ignore-leaks cargo +nightly miri test -p fandhe-silicon-contract \
  --no-default-features --features backend-gl --lib backend_gl::map_views
```

## 関連

- [gl-buffer-create](gl-buffer-create.md)
- [gl-submit](gl-submit.md)
- [buffer-map-ports](buffer-map-ports.md)
