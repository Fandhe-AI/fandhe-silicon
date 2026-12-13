# Metal の背後実装の `download_async`（TASK-318）の所在と本リポの現状

TASK-318 の作業のうち、所在と本リポで観測できる事実を置く。
spec の本文は転記しない（[spec-confidentiality](../.claude/rules/spec-confidentiality.md)）。

## 記録の所在

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-318。ポインタのみ）。内容・理由・経緯は本書に置かない。

## 所在

| 項目 | 事実 | 確かめ方 |
| ---- | ---- | -------- |
| 実装 | `crates/contract/src/backend_metal.rs` の `impl MemoryOps for MetalDevice` の `download_async` | 同ファイル |
| 待ちの一覧の部品 | 同ファイルの最上位の `PendingReads`・`PendingRead`・`judge_read`・`ReadOutcome`・`WaitedState`。device の型を持たない | 同ファイル |
| 登録の中身 | `ReadRequest`（欄は払い出しの世代・大きさ・用途・範囲・callback）。`MetalDevice` の欄 `reads` が `PendingReads<ReadRequest>` を持ち、`lock_reads` で錠を取る | 同ファイル |
| 配達 | `deliver_read`・`resolve_read`・`drive_reads`・`deliver_all`・`then_drive_reads` | 同ファイル |
| 取り消し | `free` が呼ぶ `cancel_reads`（`PendingReads::cancel_buffer` で外す） | 同ファイル |
| 破棄・`Drop` | `lose_all_reads`（`Device::destroy` の `flush` が呼ぶ）、`finish_reads`（`Drop for MetalDevice` が `finish_all` の後に呼ぶ） | 同ファイル |
| 拒否の文言 | 定数 `PENDING_READ`（待ちの間の拒否）、`CANCELLED_READ`（`free` の取り消し） | 同ファイル |
| 単体試験 | 同ファイルの `pending_read_tests`・`precheck_tests`、`imp` の中の `device_tests`・`copy_clear_device_tests`・`teardown_device_tests` | 下の「試験の対応」 |
| 結合試験 | `crates/contract/tests/backend_metal_download_async.rs` | 下の「試験の対応」 |

## 登録して戻る値とその場で呼ぶ値

`download_async` は、呼び出しの中で次の順に照らす。callback は表の錠・待ちの一覧の錠・投入の表の錠のどれも持たずに呼ぶ。

| 順 | 条件 | callback の値 | 呼ぶ時点 |
| -- | ---- | ------------- | -------- |
| 1 | ロストしている（`check_not_lost`） | `Err(DeviceLost { generation })` | その場で 1 回 |
| 2 | 別の device のハンドル・表に無いハンドル（`with_host_buffer`）、用途・範囲の照らし（`usage_access_range`）に当たる | その照らしの `Err` | その場で 1 回 |
| 3 | 長さ 0 で範囲内 | `Ok` で空の列 | その場で 1 回 |
| 4 | そのバッファを使う投入が無い、または全部終わっている | `read_range` の結果 | その場で 1 回 |
| 5 | 結果の領域を確保できない | `Err(AllocationFailed { requested_bytes })`（値は `byte_len`） | その場で 1 回 |
| 6 | 終わっていない投入がある | 登録して戻る | 登録の時点で判定が付けば `deliver_read`、付かなければ後の駆動の点 |

登録のときの判定は `judge_read` が行い、順は次のとおり。

| 順 | 条件 | `ReadOutcome` |
| -- | ---- | ------------- |
| 1 | 登録の世代が今の世代より古い | `Lost` |
| 2 | 登録の世代が今の世代より新しい | 待ち続ける（`None`） |
| 3 | 待つ投入に実行中が 1 つでもある | 待ち続ける（`None`） |
| 4 | 失敗で終わった投入がある | `Failed`（待つ番号の並びで最初の失敗） |
| 5 | それ以外（待つ番号が空を含む） | `Read` |

`resolve_read` は結果を次のように決める。

| 条件 | 渡す値 |
| ---- | ------ |
| バッファの払い出しの世代が今の世代より古い、または `Lost` | `Err(DeviceLost { generation })`（今の世代） |
| `Failed` | `Err(BackendFailure { op: "download_async", backend: Metal, detail })`。失敗の説明が無いときの `detail` は `the submission ended with an error` |
| `Read` | `read_range` の結果。用途・範囲・使用中の照らしも通る |

内容は配達の時点にホストの `Vec<u8>` へ写して渡し、callback はメモリへの参照を受けない。

## 配達の点

駆動の本体は `drive_reads` で、`then_drive_reads` が前段の処理の後に必ず続けて呼ぶ。

| 呼び出し元 | 経路 |
| ---------- | ---- |
| `submit`・`submit_many` | `drive_and_generation` から `drive_callbacks` |
| `poll`・`poll_ex` | `poll_state`・`poll_ex_state` から `drive_callbacks` |
| `wait_blocking`（feature `native-blocking-wait` の下） | `wait_outcome` から `poll_state` |
| `allocate` | `drive_and_generation` |
| 描画の記録先・描画先の作成の入口 | `drive_and_generation` |
| ロストへの移り（`enter_lost`） | `then_drive_reads` で掃き出しの後に続ける |

`drive_reads` は待ちの一覧が空なら何もしない。空でなければ完了の確かめとロストの印の確かめの後に、決まった項目を外して配達する。

- 呼んだスレッドで、戻る前に 1 回呼ぶ。完了ハンドラと待ちのスレッドは使わない。
- 決まった項目は錠の中で外し、`deliver_all` が錠の外で呼ぶ。callback の中から同じ device の操作を呼んでも詰まらない。
- 内容の取り出しは、配達する全件について先に行う。取り出すまでは、そのバッファを待ちとして数える（`hold_delivering`・`release_delivering`）。
- callback が panic しても残りを呼び切り、最初の panic の中身を最後に伝える。2 つ目以降は捨てる（`deliver_all`・`then_drive_reads`）。
- 前段の処理と配達の両方が panic したときは、前段の最初の panic を伝える。

## 待ちの間の拒否と取り消し

待ちの間（登録から配達または取り消しまで）、そのバッファを使う次の操作は `InvalidArgument`（文言は `PENDING_READ`）で拒まれ、記録も状態も変わらない。

| 操作 | 拒否する関数 |
| ---- | ------------ |
| 記録の積み | `dispatch_ex` の束縛、`copy_buffer_to_buffer` の元と先、`clear_buffer` の対象 |
| 投入 | `commit_records_inner`（`submit`・`submit_many` が通る。記録したバッファに待ちがあれば拒む） |
| 書き込み | `upload` |

- 別の `download_async` の登録は拒まれず、待ちとして並ぶ。
- 使用中のバッファの `download_blocking` は、使った投入が終わるまで `InvalidArgument` で拒まれる。
- `free` は、そのバッファの待ちを全部取り消し、待ちごとに callback を `free` の中で 1 回だけ `InvalidArgument`（文言は `CANCELLED_READ`）で呼ぶ。内容は渡さない。バッファの実体は、使った投入が終わっていなければ遅延解放の一覧に回り、終われば既存の回収で手放される。

## 破棄と `Drop` の値

| 操作 | 待ちの読み戻しの扱い |
| ---- | -------------------- |
| `Device::destroy` | `flush` の中の `lose_all_reads` が、判定せずに全件を外し、`DeviceLost` で 1 回ずつ呼ぶ。投入の完了の待ちより前に呼ぶ。callback の panic は、解放の後に最初の 1 つを伝える |
| `Drop for MetalDevice` | `finish_all` で投入の完了を待った後に `finish_reads` が呼ぶ。決まった項目は配達と同じ判定の値（通常は書かれた内容）、決まらない項目は `DeviceLost` で 1 回ずつ呼ぶ。ロストの通知は呼ばない。callback の panic は捨てる |
| ロストへの移り | `enter_lost` の中で、待ちの読み戻しに `DeviceLost` を 1 回渡す |

## 試験の対応

### device に触らない単体試験

Linux でも流れる。

| 試験 | 照らす値 |
| ---- | -------- |
| `pending_read_tests::judge_follows_the_priority_table` | 9 通りの入力で `judge_read` の結果が上の判定の順どおり（全部終わり・待つ番号が空・一部実行中・失敗と終わり・失敗と実行中・最初の失敗・ロストが実行中に優先・待つ番号が空でもロスト・登録の世代が新しい） |
| `pending_read_tests::register_keeps_a_running_read_and_take_settled_returns_it_once` | 実行中の項目は積まれて `is_waiting` が真。一部が終わっても残り、全部終わると 1 回だけ返り、その後は空 |
| `pending_read_tests::take_settled_reports_failure_and_lost_and_keeps_the_rest` | 失敗の項目は `Failed` で外れ、実行中は残る。世代が進むと残りが `Lost` で登録の順に外れる |
| `pending_read_tests::register_returns_a_decided_read_without_keeping_it` | 終わり・待つ番号が空・ロスト・失敗は、積まずに項目と結果を返す |
| `pending_read_tests::cancel_buffer_takes_only_that_buffer` | そのバッファの項目だけが登録の順に外れ、ほかは残る。無いバッファでは空 |
| `pending_read_tests::delivering_buffer_stays_waiting_until_released` | `hold_delivering` で数えた分は、同じ数の `release_delivering` まで `is_waiting` が真 |
| `pending_read_tests::take_all_returns_everything_once` | 判定せずに全件が登録の順に 1 回だけ返る |
| `pending_read_tests::taken_callbacks_run_outside_the_lock` | 外した callback を錠の外で呼び、その中から同じ一覧へ登録できる |
| `pending_read_tests::a_panicking_judgement_does_not_lose_reads` | 判定の閉包が panic しても項目は 2 件とも残り、次の判定で返る |
| `precheck_tests::waited_state_maps_each_sequence_state` | 通し番号ごとに実行中・終わり・失敗（説明なし・説明つき）に写り、表に無い番号は実行中。回収の後も同じ |
| `precheck_tests::unfinished_keeps_order_and_only_waits_for_what_is_still_running` | `InFlightUses::unfinished` が終わった投入を除いた番号を並びのまま返す。前に失敗で終わった投入は待つ番号に載らず、残りが終われば `Read` |

### device の要る単体試験

`#[ignore = "touches the Metal device; run only in a dedicated device session"]` を付けている。有効になる条件は macOS の単体試験のビルド。

| 試験 | 有効になる条件 | 照らす値 |
| ---- | -------------- | -------- |
| `device_tests::dispatch::reads_and_writes_of_an_in_use_buffer_are_rejected_until_completion` | 条件なし | 使用中のバッファで `upload` と `download_blocking` は `InvalidArgument`、`download_async` は戻った時点で 0 回。完了の後に書かれた内容で 1 回。その後の `upload` は通る |
| `device_tests::dispatch::submit_of_a_buffer_with_a_waiting_read_is_rejected` | 条件なし | 待ちの間、`dispatch`・コピーの元と先・クリア・待ちの前に記録した記録先の `submit`・`upload` が `InvalidArgument` で、拒んだ記録先の記録の数は 0。別の `download_async` は登録できる。完了の後に 2 件とも内容を 1 回ずつ受ける |
| `device_tests::dispatch::free_of_a_buffer_with_a_waiting_read_cancels_it_once` | 条件なし | `free` の戻りの時点で callback が 1 回、`InvalidArgument`。投入が終わった後も 1 回のまま。遅延解放の数は 0 |
| `copy_clear_device_tests::reads_and_writes_of_copy_and_clear_buffers_are_rejected_until_completion` | feature `native-blocking-wait` | コピーの元・先とクリアの対象で `upload` と `download_blocking` が `InvalidArgument`。`download_async` は 0 回で、`wait_blocking` の後に各バッファが 1 回ずつ期待の内容を受ける |
| `teardown_device_tests::destroying_the_device_gives_device_lost_to_a_waiting_read_once` | 条件なし | 待ちの間に `poll` は `Pending`。`destroy` の後に `DeviceLost` が 1 回 |
| `teardown_device_tests::dropping_the_device_delivers_a_waiting_read_once_after_completion` | 条件なし | `drop` の後に、書かれた内容が 1 回 |
| `teardown_device_tests::a_panicking_read_callback_does_not_stop_the_others_on_destroy` | 条件なし | 1 件目が panic しても `destroy` は 2 件目へ `DeviceLost` を 1 回渡し、panic を伝える |
| `teardown_device_tests::a_panicking_read_callback_does_not_stop_the_others_on_drop` | 条件なし | 1 件目が panic しても `drop` は 2 件目へ書かれた内容を 1 回渡し、panic を伝えない |
| `teardown_device_tests::lost_notify::a_loss_after_registration_gives_device_lost_once` | feature `fault-injection` | ロストの注入の呼び出しの中で `DeviceLost` が 1 回。その後の `destroy` で増えない |

### 結合試験

公開の口（`MetalDeviceProvider::request`・`memory()`・`queue()`・`fault_hooks()`）だけから流す。

| 項目 | 事実 |
| ---- | ---- |
| ファイル | `crates/contract/tests/backend_metal_download_async.rs` |
| 有効になる条件 | `#![cfg(target_os = "macos")]`。`[[test]]` の `required-features` は `backend-metal`・`fault-injection` |
| `#[ignore]` | `touches the Metal device; run only in a dedicated device session` |
| 本体の流し方 | 別のスレッドで流し、30 秒を過ぎたら失敗 |

| 試験 | 照らす値 |
| ---- | -------- |
| `download_async_delivers_the_written_bytes_once` | 全体と途中の範囲が、書いた値と一致する内容で、呼んだスレッドの中から 1 回ずつ戻る前に届く。後の `poll` でも増えない |
| `download_async_out_of_range_calls_back_synchronously_once` | 範囲を超える 4 通りの引数が、その場で 1 回だけ `InvalidArgument`。投入の通し番号の増え方は変わらない。その後の `upload` と読み戻しは通る |
| `download_async_of_zero_bytes_calls_back_once_with_an_empty_vec` | 長さ 0 の 2 通りが、その場で 1 回だけ空の列 |
| `download_async_after_the_loss_calls_back_synchronously_with_device_lost` | ロストの後は、その場で 1 回だけ、今の世代の `DeviceLost` |
| `download_async_caller_handles_sync_and_async_delivery` | 内容・範囲超え・長さ 0 を、`poll` で駆動しながら待つ同じ受け方で、1 回だけ・呼んだスレッドで受ける |
| `download_async_behaves_the_same_without_native_blocking_wait` | `native-blocking-wait` を付けない組で、内容・範囲超え・長さ 0・ロストの 4 通りが同じ値になる |

結合試験からは、使用中のバッファを作れない（単体試験のビルドだけが投入の実行を開く）。使用中のバッファの登録・配達・拒否・取り消し・破棄は、上の device の要る単体試験が受け持つ。

## 確かめ方

device に触らない単体試験は Linux でも流れる。

```bash
cargo test -p fandhe-silicon-contract --features backend-metal --lib pending_read_tests
cargo test -p fandhe-silicon-contract --features backend-metal --lib precheck_tests::waited_state_maps_each_sequence_state
cargo test -p fandhe-silicon-contract --features backend-metal --lib precheck_tests::unfinished_keeps_order_and_only_waits_for_what_is_still_running
```

device の要る試験は macOS で流す。単体試験は、表の「有効になる条件」の feature を全部付けた組で流せる。`<名前>` に試験の名前を渡す。

```bash
cargo test -p fandhe-silicon-contract --features backend-metal,native-blocking-wait,fault-injection --lib <名前> -- --ignored
cargo test -p fandhe-silicon-contract --features backend-metal,fault-injection --test backend_metal_download_async -- --ignored
```

`--ignored` を付けない流しでは、device の要る試験は `ignored` と数えられる。

## 段

| 段 | 内容 | Issue |
| -- | ---- | ----- |
| 1/7 | 読み戻しの待ちの一覧と配達の判定の部品を足す | #13841 |
| 2/7 | `download_async` が登録して戻り、駆動の点で配達する | #13842 |
| 3/7 | 待ちの間の同じバッファの使用の拒否と `free` の取り消しを足す | #13843 |
| 4/7 | device の破棄と `Drop` で配達前の読み戻しを呼び切る | #13844 |
| 5/7 | `download_async` の device の要る試験を足す | #13845 |
| 6/7 | `download_async` の頁を足す | #13846 |
