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
| 4 | そのバッファを使う投入が無い、または全部終わっていて、最後に使った投入の失敗が残っていない | `read_range` の結果 | その場で 1 回 |
| 5 | 結果の領域を確保できない | `Err(AllocationFailed { requested_bytes })`（値は `byte_len`） | その場で 1 回 |
| 6 | 終わっていない投入がある、または最後に使った投入が失敗して終わっている | 登録して戻る | 登録の時点で判定が付けば `deliver_read`、付かなければ後の駆動の点 |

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

バッファを最後に使った投入が失敗して終わっていれば、呼ぶ前に終わっていても内容を渡さず、待った投入の失敗と同じ `Failed` の値になる（`download_blocking`・対応付けも同じ。待つ番号は `Submissions::read_waits` が決める）。後の投入がそのバッファを使っていれば前の失敗は見ない。確保の全体を 1 回で書いて成功した `upload` の後も見ない。一部だけの `upload` と `unmap` の書き戻しは打ち消さないので、用途 `UPLOAD` の無いバッファは、そのバッファを使う後の投入が成功した後に読める。長さ 0 の読み出しは見ない。試験は `precheck_tests::read_waits_include_a_failed_last_use_until_a_later_use`・`only_a_whole_upload_forgets_the_uses` と、device の要る `buffer_map_device_tests::reads_after_a_failed_last_use_fail_until_the_bytes_are_replaced`。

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
- 使用中のバッファの `download_blocking` は、使った投入が終わるまで待って読む。待つ間は上の表と同じ操作を拒む（[memory-placement](memory-placement.md)）。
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
| `device_tests::dispatch::reads_and_writes_of_an_in_use_buffer_are_rejected_until_completion` | 条件なし | 使用中のバッファで `upload` と、待たない読み出し（`read_range`）は `InvalidArgument`、`download_async` は戻った時点で 0 回。完了の後に書かれた内容で 1 回。その後の `upload` は通る |
| `device_tests::dispatch::submit_of_a_buffer_with_a_waiting_read_is_rejected` | 条件なし | 待ちの間、`dispatch`・コピーの元と先・クリア・待ちの前に記録した記録先の `submit`・`upload` が `InvalidArgument` で、拒んだ記録先の記録の数は 0。別の `download_async` は登録できる。完了の後に 2 件とも内容を 1 回ずつ受ける |
| `device_tests::dispatch::free_of_a_buffer_with_a_waiting_read_cancels_it_once` | 条件なし | `free` の戻りの時点で callback が 1 回、`InvalidArgument`。投入が終わった後も 1 回のまま。遅延解放の数は 0 |
| `device_tests::dispatch::a_failed_submission_gives_backend_failure_to_a_waiting_read_once` | 条件なし | 待つ投入が失敗で終わると `poll_ex` は `RuntimeError`、callback は `BackendFailure`（`op` は `download_async`、`detail` は差し込んだ文言）を 1 回だけ受け、`Ok` は来ない。device はロストへ移らず世代も変わらず、その後の投入は通る |
| `device_tests::dispatch::a_waiting_read_is_not_delivered_on_a_wait_timeout` | feature `native-blocking-wait` | `wait_blocking` は `Timeout`。その後も `poll` は `Pending` で callback は 0 回。確定して完了した後に、書かれた内容を 1 回だけ受ける |
| `device_tests::dispatch::a_waiting_read_is_delivered_once_inside_submit` | 条件なし | 投入が終わっても駆動するまで 0 回。`submit` の中で、書かれた内容を 1 回。続く `poll` でも 1 回のまま |
| `device_tests::dispatch::a_waiting_read_is_delivered_once_inside_poll_ex` | 条件なし | 同じ形で、`poll_ex` の中で 1 回 |
| `device_tests::dispatch::a_waiting_read_is_delivered_once_inside_allocate` | 条件なし | 同じ形で、`allocate` の中で 1 回 |
| `device_tests::dispatch::registering_a_read_does_not_deliver_other_waiting_reads` | 条件なし | 投入が終わった後の `download_async` の登録は自分の内容をその場で 1 回受けるが、待っているほかの読み戻しは 0 回のまま。`poll` で初めてその内容を 1 回受ける |
| `copy_clear_device_tests::reads_and_writes_of_copy_and_clear_buffers_are_rejected_until_completion` | feature `native-blocking-wait` | 確定していない投入が使うコピーの元・先とクリアの対象で `upload` が `InvalidArgument`、`download_blocking` が `BackendFailure`。`download_async` は 0 回で、`wait_blocking` の後に各バッファが 1 回ずつ期待の内容を受ける |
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

## 完了の条件の確かめ（7/7）

記録の正は private spec 側にある（TASK-318。ポインタのみ）。

時点のコミット: `d366c98f`（段 1/7〜6/7 がそろった main）。(2) は `98762ee0` を base にした作業木で流した。

| # | 確かめる項目 | 方法 | 結果 |
| - | ------------ | ---- | ---- |
| 1 | 試験の名前 | 「試験の対応」の 26 本を名前ごとに `git grep -n "fn <名前>(" d366c98f -- crates` で引く | 26 本とも 1 件ずつ当たる（下の出力） |
| 2 | 流した件数 | `cargo test -p fandhe-silicon-contract` と、「確かめ方」の 3 本、`backend_metal_unsafe_count` | 下の出力 |
| 3 | 依存の差 | 段 1/7〜6/7 の各 squash の `<squash>^ <squash>` で `git diff --stat -- Cargo.toml Cargo.lock deps-approved.toml 'crates/*/Cargo.toml'`。`make deps-check` | 5/7 だけ `crates/contract/Cargo.toml` に 4 行（`[[test]]` の 1 節）。ほかは出力なし。`make deps-check` は終了コード 0 |
| 4 | unsafe の差 | 各 squash で `git diff <squash>^ <squash> -- crates` の `+`・`-` の行（`---`・`+++` を除く）のうち `unsafe` を含む行の数と、`crates/contract/tests/backend_metal_unsafe_count.rs` の差 | 6 本とも 0 行。個数の試験のファイルは 6 本とも差なし（期待は `block: 28`・`func: 3`） |
| 5 | CI | `gh run view 49135150888 --json event,headBranch,headSha,conclusion,jobs`、`verify-macos` と Linux の `make verify` のジョブのログの試験の行 | event `push`、branch `main`、conclusion `success`、headSha `d366c98f6c2dddd94f957785bdb9319f424797da`。`make verify (fmt + clippy + test)`・`make verify + build-profiles (macos-latest)`・`make deny (cargo-deny)` が `success`。ログの行は下の出力 |

段ごとの squash は 1/7 `8075c4d5`、2/7 `19e3a446`、3/7 `9de25737`、4/7 `84cb8318`、5/7 `4a6e449c`、6/7 `d366c98f`。

(1) の出力。名前は `for n in <26 本の名前>; do git grep -n "fn $n(" d366c98f -- crates; done` で引き、先頭の `d366c98f:` を除いた。

```text
crates/contract/src/backend_metal.rs:40642: fn judge_follows_the_priority_table() {
crates/contract/src/backend_metal.rs:40710: fn register_keeps_a_running_read_and_take_settled_returns_it_once() {
crates/contract/src/backend_metal.rs:40735: fn take_settled_reports_failure_and_lost_and_keeps_the_rest() {
crates/contract/src/backend_metal.rs:40766: fn register_returns_a_decided_read_without_keeping_it() {
crates/contract/src/backend_metal.rs:40786: fn cancel_buffer_takes_only_that_buffer() {
crates/contract/src/backend_metal.rs:40801: fn delivering_buffer_stays_waiting_until_released() {
crates/contract/src/backend_metal.rs:40812: fn take_all_returns_everything_once() {
crates/contract/src/backend_metal.rs:40825: fn taken_callbacks_run_outside_the_lock() {
crates/contract/src/backend_metal.rs:40866: fn a_panicking_judgement_does_not_lose_reads() {
crates/contract/src/backend_metal.rs:41758: fn waited_state_maps_each_sequence_state() {
crates/contract/src/backend_metal.rs:41786: fn unfinished_keeps_order_and_only_waits_for_what_is_still_running() {
crates/contract/src/backend_metal.rs:28490: fn reads_and_writes_of_an_in_use_buffer_are_rejected_until_completion() {
crates/contract/src/backend_metal.rs:28574: fn submit_of_a_buffer_with_a_waiting_read_is_rejected() {
crates/contract/src/backend_metal.rs:28623: fn free_of_a_buffer_with_a_waiting_read_cancels_it_once() {
crates/contract/src/backend_metal.rs:35832: fn reads_and_writes_of_copy_and_clear_buffers_are_rejected_until_completion() {
crates/contract/src/backend_metal.rs:34256: fn destroying_the_device_gives_device_lost_to_a_waiting_read_once() {
crates/contract/src/backend_metal.rs:34274: fn dropping_the_device_delivers_a_waiting_read_once_after_completion() {
crates/contract/src/backend_metal.rs:34287: fn a_panicking_read_callback_does_not_stop_the_others_on_destroy() {
crates/contract/src/backend_metal.rs:34306: fn a_panicking_read_callback_does_not_stop_the_others_on_drop() {
crates/contract/src/backend_metal.rs:34369: fn a_loss_after_registration_gives_device_lost_once() {
crates/contract/tests/backend_metal_download_async.rs:140:fn download_async_delivers_the_written_bytes_once() {
crates/contract/tests/backend_metal_download_async.rs:166:fn download_async_out_of_range_calls_back_synchronously_once() {
crates/contract/tests/backend_metal_download_async.rs:202:fn download_async_of_zero_bytes_calls_back_once_with_an_empty_vec() {
crates/contract/tests/backend_metal_download_async.rs:219:fn download_async_after_the_loss_calls_back_synchronously_with_device_lost() {
crates/contract/tests/backend_metal_download_async.rs:245:fn download_async_caller_handles_sync_and_async_delivery() {
crates/contract/tests/backend_metal_download_async.rs:265:fn download_async_behaves_the_same_without_native_blocking_wait() {
```

(2) の出力。`cargo test -p fandhe-silicon-contract` は終了コード 0 で、`test result:` の行の合計は `188 passed; 0 failed; 0 ignored`（`awk '/^test result:/{p+=$4;f+=$6;i+=$8} END{print p" passed; "f" failed; "i" ignored"}'`）。

```text
$ cargo test -p fandhe-silicon-contract --features backend-metal --lib pending_read_tests
running 9 tests
test result: ok. 9 passed; 0 failed; 0 ignored; 0 measured; 434 filtered out
$ cargo test -p fandhe-silicon-contract --features backend-metal --lib precheck_tests::waited_state_maps_each_sequence_state
running 1 test
test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 442 filtered out
$ cargo test -p fandhe-silicon-contract --features backend-metal --lib precheck_tests::unfinished_keeps_order_and_only_waits_for_what_is_still_running
running 1 test
test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 442 filtered out
$ cargo test -p fandhe-silicon-contract --test backend_metal_unsafe_count
running 1 test
test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out
```

4 本とも終了コードは 0。

(3) の出力。5/7 の差は次の 4 行だけ。

```text
+[[test]]
+name = "backend_metal_download_async"
+required-features = ["backend-metal", "fault-injection"]
+
```

(5) の出力。26 本の名前を `|` でつないだ正規表現 `RE` で絞る。

```bash
gh run view 49135150888 --job <ジョブの番号> --log \
  | grep -E "test ([a-z_0-9:]*::)?($RE) \.\.\. " \
  | sed -E 's/^.*Z //; s/(ignored), .*/\1/; s/^test (backend_metal::(imp::)?)?//' | sort | uniq -c
```

同じ名前が複数回出るのは、feature の組ごとに流れるため。件数の行頭の空白は除いた。`make verify + build-profiles (macos-latest)`（ジョブ `151149214431`）は 26 行で、触らない 11 本が `ok`、device の要る 15 本が `ignored`。

```text
2 copy_clear_device_tests::reads_and_writes_of_copy_and_clear_buffers_are_rejected_until_completion ... ignored
10 device_tests::dispatch::free_of_a_buffer_with_a_waiting_read_cancels_it_once ... ignored
10 device_tests::dispatch::reads_and_writes_of_an_in_use_buffer_are_rejected_until_completion ... ignored
10 device_tests::dispatch::submit_of_a_buffer_with_a_waiting_read_is_rejected ... ignored
3 download_async_after_the_loss_calls_back_synchronously_with_device_lost ... ignored
3 download_async_behaves_the_same_without_native_blocking_wait ... ignored
3 download_async_caller_handles_sync_and_async_delivery ... ignored
3 download_async_delivers_the_written_bytes_once ... ignored
3 download_async_of_zero_bytes_calls_back_once_with_an_empty_vec ... ignored
3 download_async_out_of_range_calls_back_synchronously_once ... ignored
10 pending_read_tests::a_panicking_judgement_does_not_lose_reads ... ok
10 pending_read_tests::cancel_buffer_takes_only_that_buffer ... ok
10 pending_read_tests::delivering_buffer_stays_waiting_until_released ... ok
10 pending_read_tests::judge_follows_the_priority_table ... ok
10 pending_read_tests::register_keeps_a_running_read_and_take_settled_returns_it_once ... ok
10 pending_read_tests::register_returns_a_decided_read_without_keeping_it ... ok
10 pending_read_tests::take_all_returns_everything_once ... ok
10 pending_read_tests::take_settled_reports_failure_and_lost_and_keeps_the_rest ... ok
10 pending_read_tests::taken_callbacks_run_outside_the_lock ... ok
10 precheck_tests::unfinished_keeps_order_and_only_waits_for_what_is_still_running ... ok
10 precheck_tests::waited_state_maps_each_sequence_state ... ok
10 teardown_device_tests::a_panicking_read_callback_does_not_stop_the_others_on_destroy ... ignored
10 teardown_device_tests::a_panicking_read_callback_does_not_stop_the_others_on_drop ... ignored
10 teardown_device_tests::destroying_the_device_gives_device_lost_to_a_waiting_read_once ... ignored
10 teardown_device_tests::dropping_the_device_delivers_a_waiting_read_once_after_completion ... ignored
3 teardown_device_tests::lost_notify::a_loss_after_registration_gives_device_lost_once ... ignored
```

`make verify (fmt + clippy + test)`（ジョブ `151149055827`）は 11 行で、触らない 11 本が `ok`。

```text
10 pending_read_tests::a_panicking_judgement_does_not_lose_reads ... ok
10 pending_read_tests::cancel_buffer_takes_only_that_buffer ... ok
10 pending_read_tests::delivering_buffer_stays_waiting_until_released ... ok
10 pending_read_tests::judge_follows_the_priority_table ... ok
10 pending_read_tests::register_keeps_a_running_read_and_take_settled_returns_it_once ... ok
10 pending_read_tests::register_returns_a_decided_read_without_keeping_it ... ok
10 pending_read_tests::take_all_returns_everything_once ... ok
10 pending_read_tests::take_settled_reports_failure_and_lost_and_keeps_the_rest ... ok
10 pending_read_tests::taken_callbacks_run_outside_the_lock ... ok
10 precheck_tests::unfinished_keeps_order_and_only_waits_for_what_is_still_running ... ok
10 precheck_tests::waited_state_maps_each_sequence_state ... ok
```

## 段

| 段 | 内容 | Issue |
| -- | ---- | ----- |
| 1/7 | 読み戻しの待ちの一覧と配達の判定の部品を足す | #13841 |
| 2/7 | `download_async` が登録して戻り、駆動の点で配達する | #13842 |
| 3/7 | 待ちの間の同じバッファの使用の拒否と `free` の取り消しを足す | #13843 |
| 4/7 | device の破棄と `Drop` で配達前の読み戻しを呼び切る | #13844 |
| 5/7 | `download_async` の device の要る試験を足す | #13845 |
| 6/7 | `download_async` の頁を足す | #13846 |
| 7/7 | 完了の条件の確かめ | #13847 |
