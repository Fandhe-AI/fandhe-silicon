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
`a_buffer_with_another_usage_is_refused_when_mapped`）。利用者のビルドでは、この device は束ねた instance の GL の adapter から作る（[gl-device](gl-device.md)）。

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

## 完了の条件の確かめ（TASK-2648 の 8/8）

private spec 側の記録に従う（ポインタのみ）。
時点のコミット: `849027b96882c6438df3f2abb9a48ee656b78c57`。手元の確かめは、このコミットの作業木で、Linux で流した。

| 段 | PR | squash |
| - | -- | ------ |
| 2/8 | #23412 | `f7c5d073` |
| 3/8 | #23448 | `886e74a4` |
| 4/8 | #23451 | `f03f2beb` |
| 5/8 | #23466 | `a9890ff1` |
| 6/8 | #23470 | `e6f761f6` |
| 追加 | #23473 | `32191875` |
| 追加 | #23480 | `849027b9` |

1/8 と 7/8 の PR は無い。追加の #23473 は、読み戻しが先の投入の失敗も見るようにする直し。#23480 は試験と事実の表だけを足した。

| # | 確かめる項目 | 方法 | 結果 |
| - | ------ | -- | -- |
| (1) | 段の squash が時点のコミットにある | 出力 (1) | 終了コードはどれも 0 |
| (2) | 試験 | 出力 (2) の 3 つの feature の組 | どれも 0 failed |
| (3) | この頁の表の試験（時点のコミットの版の頁に限って数え、この節は入らない） | 表の試験の名前を、出力 (2) の 3 つの組の出力と照らす | 40 個がすべて出力にあり、ok |
| (4) | 依存と CI の設定 | 7 つの squash の親との差と、時点のコミットの `make deps-check`（出力 (3)） | 差は無く、終了コード 0 |
| (5) | 呼ぶ所と、利用者のビルドから届かないこと | 出力 (4) と、出力 (2) の `build_backends::tests::gl_is_never_enabled` | GL の device を開く `GlDevice::open` を、GL の背後実装の外から呼ぶ所は無い。試験は ok |
| (6) | CI | 時点のコミットの main の push の run（出力 (5)） | success |

完了の条件に当たる動きと、それを照らす試験（出力 (2)）は次のとおり。

| 確かめる動き | 試験 | 結果 |
| ------ | -- | -- |
| 長さ 0 の対応付けは GL を呼ばず、空のビューを貸す | `an_empty_range_is_mapped_and_unmapped_without_calling_gl` | ok |
| `glBufferStorage` がある context では、対応付ける範囲を読んで写しを作り、写しを貸す（読みは、デスクトップの GL が `glGetBufferSubData`、GLES が読みの対応付け） | `a_write_mapping_reads_the_range_and_writes_it_back_on_unmap`・`a_read_mapping_lends_a_copy_of_the_range_and_unmaps_without_gl` | ok |
| 対応付けが null のときは `DeviceLost` | `a_null_map_in_the_write_back_loses_the_device_and_keeps_the_mapping`・`a_null_map_or_a_corrupted_unmap_loses_the_device` | ok |
| CPU 側のメモリだけを持つバッファは、範囲の中身を貸し、GL を呼ばない | `a_buffer_without_a_gl_name_is_mapped_and_unmapped_without_calling_gl`・`what_is_written_through_a_view_is_read_through_the_next_mapping` | ok |
| 拡張が無い context の読みの向きは、GL の buffer の全体を読み戻して返す | `a_read_mapping_of_a_gl_buffer_reads_the_whole_buffer_back`・`a_view_of_a_read_back_buffer_holds_the_gl_contents` | ok |
| 範囲の始まりか長さが `i32` に収まらないときは、停止せずに失敗を返す | `a_range_beyond_the_gl_size_type_is_refused`・`a_mapping_range_beyond_the_gl_size_type_calls_no_gl_function` | ok |
| 解除で GL を呼ぶのは、書き込みの向きの写しを書き戻すときだけ | `a_write_mapping_reads_the_range_and_writes_it_back_on_unmap`・`a_read_mapping_lends_a_copy_of_the_range_and_unmaps_without_gl`・`a_buffer_without_a_gl_name_is_mapped_and_unmapped_without_calling_gl` | ok |
| 書き戻しは範囲を flush する | `a_write_back_with_a_gl_error_fails_and_can_be_tried_again`・`a_write_mapping_reads_the_range_and_writes_it_back_on_unmap` | ok |
| 書いた内容は、`unmap` が `Ok` を返した後の GPU の操作に渡る。GL の buffer だけを持つバッファは、`unmap` が戻る前に書き戻し・flush・解除を呼び終える。CPU 側のメモリだけのバッファは、`unmap` で GL を呼ばず、書いた内容は次の対応付けで読める。そのバッファを元にした写しは、実行するときの CPU 側のメモリを GL の buffer へ書く | `a_write_mapping_reads_the_range_and_writes_it_back_on_unmap`・`what_is_written_through_a_view_is_read_through_the_next_mapping`・`contents_on_the_cpu_side_reach_a_gl_buffer_at_the_position_of_the_copy` | ok |
| 書き戻せない解除は失敗を返し、対応付けを残してもう一度呼べる。書き込みの失敗の後は、同じバイトを書き戻す | `an_unmap_that_cannot_run_keeps_the_mapping_and_the_copy`・`a_write_back_with_a_gl_error_fails_and_can_be_tried_again`・`a_corrupted_write_back_loses_the_device_and_keeps_the_mapping` | ok |
| map の用途の無いバッファは検証の層が拒み、GL の背後実装に届かない | `the_validation_layer_refuses_a_buffer_without_a_map_usage`・`refused_mappings_call_no_gl_function_and_keep_the_state` | ok |
| 対応付けと転送のほかの用途を含むバッファの対応付けは `Unsupported` | `a_buffer_with_a_usage_beyond_mapping_and_transfer_is_not_mapped`・`a_buffer_with_another_usage_is_refused_when_mapped` | ok |
| 完了を確かめていない問合せの解決先は対応付けない | `an_unconfirmed_resolve_destination_is_not_mapped` | ok |
| 先の投入の失敗があれば、中身を渡さない | `a_failure_of_an_earlier_unfinished_submission_fails_the_mapping`・`a_failure_of_an_earlier_unfinished_submission_stops_the_read` | ok |
| 公開の操作で、対応付けて貸して解除する | `the_public_operations_map_lend_and_unmap` | ok |

この節の範囲は次のとおり。

- 公開の操作に、flush・invalidate・coherent かを問う口は無い。書き込みの向きの解除で、対応付けた範囲の全部を 1 回で flush する
- 確かめたのは、GL の呼び出しと渡すバイトまで。本物の GPU から読めることは照らしていない
- CPU 側のメモリだけのバッファについて、ビューで書いて解除した後に GL の buffer へ写す流れを 1 本で通した試験は無い（解除の後に読めることと、CPU 側のメモリから写すことを別々に確かめた）
- 確保は `i32` に収まる長さだけを受けるので、対応付けの操作を通すと、超える範囲は先にバッファの範囲の検査が `InvalidArgument` にする。`i32` の照らしそのものは、変換の関数の試験で確かめた
- 時点のコミットでは、この device は利用者のビルドでは作られない

出力 (1):

```text
$ for c in f7c5d073 886e74a4 f03f2beb a9890ff1 e6f761f6 32191875 849027b9; do git merge-base --is-ancestor $c 849027b96882c6438df3f2abb9a48ee656b78c57; echo "$c exit=$?"; done
f7c5d073 exit=0
886e74a4 exit=0
f03f2beb exit=0
a9890ff1 exit=0
e6f761f6 exit=0
32191875 exit=0
849027b9 exit=0
```

出力 (2)（`running` と `test result:` の行。`finished in` から後は省く）:

```text
$ cargo test -p fandhe-silicon-contract --no-default-features --features backend-gl --lib --test backend_gl_unsafe_count --test common_unsafe_count_samples
running 745 tests
test result: ok. 745 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out
running 1 test
test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out
running 16 tests
test result: ok. 16 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out
$ cargo test -p fandhe-silicon-contract --no-default-features --features backend-gl,graphics,native-blocking-wait,sync-request,test-support --lib
running 843 tests
test result: ok. 843 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out
$ cargo test -p fandhe-silicon-contract --no-default-features --features backend-gl,api-validation --lib
running 748 tests
test result: ok. 748 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out
```

出力 (3):

```text
$ for c in f7c5d073 886e74a4 f03f2beb a9890ff1 e6f761f6 32191875 849027b9; do echo "== $c"; git diff --stat $c^ $c -- Cargo.lock deps-approved.toml Cargo.toml '*/Cargo.toml' .github; done
== f7c5d073
== 886e74a4
== f03f2beb
== a9890ff1
== e6f761f6
== 32191875
== 849027b9
$ make deps-check > /dev/null 2>&1; echo "exit=$?"
exit=0
```

出力 (4):

```text
$ git grep -nE 'GlDevice::open' 849027b9 -- crates/contract/src ':!crates/contract/src/backend_gl' ':!crates/contract/src/backend_gl.rs'; echo "exit=$?"
exit=1
```

出力 (5):

```text
$ gh run view 52511951088 --json conclusion,headSha,jobs --jq '.conclusion, .headSha, (.jobs[]|select(.name|test("^make (verify|deny)"))|"\(.name): \(.conclusion)")'
success
849027b96882c6438df3f2abb9a48ee656b78c57
make deny (cargo-deny): success
make verify (fmt + clippy + test): success
make verify + build-profiles (macos-latest): success
```

時点のコミットの試験は模擬の関数だけを使い、本物の GL の context では流していない。

## 関連

- [gl-buffer-create](gl-buffer-create.md)
- [gl-submit](gl-submit.md)
- [buffer-map-ports](buffer-map-ports.md)
