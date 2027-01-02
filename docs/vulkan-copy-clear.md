# Vulkan の背後実装のバッファのコピーとクリアの記録（TASK-618）の所在と本リポの現状

TASK-618 の作業のうち、Vulkan の背後実装の `MemoryOps::copy_buffer_to_buffer`・`clear_buffer` の記録と、その投入・解放の保留の所在と、本リポで観測できる事実を置く。
spec の本文は転記しない（[spec-confidentiality](../.claude/rules/spec-confidentiality.md)）。

## 記録の所在

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-618。ポインタのみ）。内容・理由・経緯は本書に置かない。

## 所在

| 項目 | 事実 | 確かめ方 |
| ---- | ---- | -------- |
| 記録の操作 | `crates/contract/src/backend_vulkan.rs` の `impl MemoryOps for VulkanDevice` の `copy_buffer_to_buffer`・`clear_buffer` | `git grep -n "fn copy_buffer_to_buffer\|fn clear_buffer" -- crates/contract/src/backend_vulkan.rs` |
| 記録の時点の照らし | 同じファイルの `check_copy_record`・`check_clear_record`・`check_transfer_operand`・`check_transfer_usage`・`check_transfer_alignment`・`BUFFER_TRANSFER_ALIGN` | `git grep -n "fn check_copy_record\|fn check_clear_record\|const BUFFER_TRANSFER_ALIGN" -- crates/contract/src/backend_vulkan.rs` |
| 記録の列 | 同じファイルの `OpenEncoders`（記録先の識別子から記録の列への表）・`enum TransferRecord` | `git grep -n "struct OpenEncoders\|enum TransferRecord" -- crates/contract/src/backend_vulkan.rs` |
| 投入の組み立て | 同じファイルの `plan_transfers`・`command_plan`・`barrier_masks`・`record_transfer_command`・`VulkanDevice::issue_recorded`・`VulkanDevice::submit_recorded` | `git grep -n "fn plan_transfers\|fn command_plan\|fn issue_recorded\|fn submit_recorded" -- crates/contract/src/backend_vulkan.rs` |
| 解放の保留 | 同じファイルの `PendingReleases`・`Submissions::is_unfinished`・`VulkanDevice::submission_unfinished`・`retire`・`retire_finished`・`release_finished` | `git grep -n "struct PendingReleases\|fn is_unfinished\|fn release_finished" -- crates/contract/src/backend_vulkan.rs` |
| 使用中の照らし | 同じファイルの `host_access_range` | `git grep -n "fn host_access_range" -- crates/contract/src/backend_vulkan.rs` |
| 投入と回収 | [vulkan-command-submit](vulkan-command-submit.md) | 同左 |
| 確保・ゼロ化・再利用の一覧 | [vulkan-buffer-pool](vulkan-buffer-pool.md) | 同左 |
| 単体試験 | 同じファイルの `mod copy_clear_tests` | 下の「記録と投入と解放の保留（1/3）」 |

## 記録と投入と解放の保留（1/3）

### 記録の時点の照らし

`copy_buffer_to_buffer` は次の順に照らす。2 は元・先の両方を先に当て、3〜5 は元の全部を当ててから先へ進み、6・7 は行ごとに元・先の順に当てる。どれも GPU に何も積まず、記録先の記録の列を変えない。

| 順 | 照らすこと | 返す値 |
| -- | ---------- | ------ |
| 1 | 記録先がこの device の開いている表に無い（別の device の記録先を含む） | `InvalidArgument("encoder is not open on this device")` |
| 2 | 別の device のバッファ | `DeviceMismatch` |
| 3 | ハンドルの世代が device の今の世代と違う | `InvalidArgument("buffer handle generation does not match the device")` |
| 4 | 表に無い識別子・表の項目の世代がハンドルの世代と違う | `InvalidArgument("unknown buffer handle")` |
| 5 | ハンドルの `size()` が表の長さと違う | `InvalidArgument("buffer handle size does not match the buffer length")` |
| 6 | 元の用途に `DOWNLOAD` が無い・先の用途に `UPLOAD` が無い | `InvalidArgument("copy_buffer_to_buffer: buffer usage lacks DOWNLOAD required for copy-buffer-source")`・`InvalidArgument("copy_buffer_to_buffer: buffer usage lacks UPLOAD required for copy-buffer-destination")` |
| 7 | 範囲の終端のあふれ・確保長の超え | `InvalidArgument("buffer range end overflows u64 (offset <offset>, len <長さ>)")`・`InvalidArgument("buffer range end (<終端>) exceeds allocation length (<確保長>)")` |
| 8 | offset・長さが 4 の倍数でない | `InvalidArgument("copy_buffer_to_buffer: offset and size must be multiples of 4")` |
| 9 | 元と先が同じバッファ（範囲の重なりによらない） | `InvalidArgument("copy_buffer_to_buffer: source and destination must be different buffers")` |
| 10 | 長さ 0 | 何も記録せず `Ok(())` |
| - | どれにも当たらない | 記録先の記録の列の末尾に 1 件足し、`Ok(())` |

`clear_buffer` は 1〜5 を対象のバッファに当て、続けて用途に `UPLOAD` が無ければ `InvalidArgument("clear_buffer: buffer usage lacks UPLOAD")`、範囲（コピーの 7 と同じ値）、整列（`InvalidArgument("clear_buffer: offset and size must be multiples of 4")`）、長さ 0 の順に照らす。積む命令は範囲を 0 で埋める。

記録の呼び出しは GPU に何も積まない。投入まで、バッファの内容は変わらない。

### 投入

`submit`・`submit_many` は、バッファの表の錠、次に投入済みの表の錠を取ってから、次の順に進む。

| 順 | すること | 外れたときの返す値 |
| -- | -------- | ------------------ |
| 1 | 投入済みの表と解放の保留の回収 | 返す値なし |
| 2 | 既存の照らし（`submit` は空でない `wait`、`submit_many` は `after`・空の列・空でない `wait`）と開いていない記録先 | [vulkan-command-submit](vulkan-command-submit.md) の値 |
| 3 | 全部の記録先の全部の記録のバッファが、表にあり、表の項目の世代が記録の世代と同じで、記録の世代が今の世代と同じか | `InvalidArgument("a copied or cleared buffer was freed before submit")` |
| 4 | 各記録の範囲を表の長さで照らし直す | `InvalidArgument("recorded transfer range exceeds the buffer")` |
| 5 | 記録先ごとに command buffer を 1 つ確保して命令を記録し、1 回の fence 付きの `vkQueueSubmit` に渡した順で積む | [vulkan-command-submit](vulkan-command-submit.md) の失敗の値 |
| 6 | 記録が触ったバッファの「使った投入」にこの通し番号を足す | - |

順 2〜5 で外れた呼び出しは、GPU に何も積まず、通し番号を消費しない。ただし、順 5 の `vkQueueSubmit` がメモリ不足のほかの失敗を返したときは、積まれた可能性があるものとして番号を使い切り、順 6 も行ってから失敗を返す（[vulkan-command-submit](vulkan-command-submit.md) の「今の値の補い（base eae6f9e4b）」）。記録の無い記録先の command buffer は空のまま終える。

command buffer の中の命令の並び（`command_plan`）:

| 位置 | 命令 | 段と access |
| ---- | ---- | ----------- |
| 各記録の前 | 全体のメモリバリア | `TRANSFER` の `TRANSFER_WRITE` → `TRANSFER` の `TRANSFER_READ`・`TRANSFER_WRITE` |
| 各記録 | コピーは `vkCmdCopyBuffer`（領域 1 つ）、クリアは `vkCmdFillBuffer`（値 0） | - |
| 列の最後 | 全体のメモリバリア | `TRANSFER` の `TRANSFER_WRITE` → `HOST` の `HOST_READ`・`HOST_WRITE` |

### 解放の保留と使用中の拒否

使った投入の通し番号は、終わったと分かっていないものを全部覚える（`InFlightUses`。`TASK-326`）。そのうち 1 つでも、投入済みの表に残る通し番号（回収が先頭で止まった後ろの番号を含む）か、`wait_blocking` の待ちか下位の投入が失敗して資源を待避したままの番号なら、バッファは使用中。失敗として回収した番号と回収済みの番号は終わった扱い。終わった番号は次に使う投入を足すときに外す。待ちの失敗の印の番号は外さないので、持つ番号は、終わっていない番号と印の番号の数を超えない。待ちの失敗の印の付いた番号を使ったバッファは、その投入自身の fence の完了を確かめるまで使用中のまま（[vulkan-wait-blocking](vulkan-wait-blocking.md)）。device のロストを知る間は、完了した投入も破棄まで持ち、使用中のまま。

描画先・問合せの組・描画の記述子セットも同じ組で覚える。compute の記述子セットは、使った投入が終わったものだけを取り直すので、終わっていない投入を 1 つしか持たず、番号 1 つのまま。ほかの頁の「最後に使った投入」は、ここに挙げた資源では「使った投入の全部」と読む。

| 操作 | 終わっていない投入が使ったバッファ | ほかのバッファ |
| ---- | ---------------------------------------- | -------------- |
| `free` | 表から外し、ゼロ化も再利用の一覧への回しもせずに保留の列に積む | 今までどおり全バイトを 0 にして再利用の一覧へ回す |
| `upload` | 用途の後・範囲の前に `InvalidArgument("buffer is in use by an unfinished submission")`。内容を変えない | 今までどおり |
| `download_blocking` | 同じ値で、待たない | 今までどおり |

保留の列は、`submit`・`submit_many`・`poll`・`wait_blocking`（feature `native-blocking-wait`。投入済みの表の錠を放した後）・`allocate` の中で回収し、使った投入が全部終わったものを全バイト 0 にして再利用の一覧へ回す（一覧の上限を超えるなら解放する）。保留の列が空なら、回収は投入済みの表の錠を取らない。

`Drop` は queue の仕事を待ってから、表と保留の列のバッファを解放する。queue の仕事の完了を確かめられずに投入の資源を手放す経路では、表と保留の列のバッファも破棄せずに手放し、再利用の一覧のバッファだけを破棄する。

### 試験

| 試験 | 確かめること |
| ---- | ------------ |
| `copy_record_checks_each_row_in_order` | コピーの照らしの各行の値と順。別の device を世代より先に、世代を表より先に、用途を範囲より先に、整列を同じバッファより先に、同じバッファを長さ 0 より先に照らす。長さ 0 は `Ok(None)`、通れば `TransferRecord::Copy` |
| `clear_record_checks_each_row_in_order` | クリアの照らしの各行の値と順。用途の拒否は範囲・整列より先。長さ 0 は `Ok(None)`、通れば `TransferRecord::Clear` |
| `plan_keeps_the_groups_and_the_recorded_order` | 記録先の分け方（空の記録先を含む）と記録の順を保って件にする |
| `plan_rejects_a_freed_buffer_in_any_group_before_the_ranges` | 後の記録先の解放済みのバッファは、前の記録先の範囲外の記録より先に当たる。表の世代違い・今の世代違いも同じ値。範囲の超えと `u64` のあふれは範囲の値 |
| `command_plan_puts_a_transfer_barrier_before_each_job_and_a_host_barrier_last` | コピー・クリアの 2 件は「バリア・コピー・バリア・塗りつぶし・host へのバリア」。件が無ければ何も無い。表に無いバッファは `InvalidArgument("unknown buffer handle")` |
| `barrier_masks_order_transfer_writes_before_transfers_and_host_reads` | 2 つのバリアの段と access の値 |
| `pending_releases_take_only_finished_items_in_order` | 終わった項目だけを積んだ順に外し、残りの順を保つ |
| `unfinished_covers_the_table_and_the_marked_numbers_only` | 回収済み・失敗として回収した番号は偽、表に残る番号（完了していても回収が止まった後ろの番号）と資源を待避した番号は真、払い出していない番号は偽 |
| `in_flight_uses_tests`（`backend_vulkan.rs`） | 番号を全部覚え、途中や新しい番号だけが終わった間は使用中で、全部が終わると空く。終わった番号は足すときに外れる。待ちの失敗の印の番号は待避の間は使用中で、完了の後は使用中でなくなり、次の投入を足しても番号を覚える |
| `host_access_checks_the_usage_then_in_use_then_the_range` | 用途で拒むときは使用中の判定を呼ばない。使用中は範囲より先 |
| `records_go_to_an_open_encoder_and_come_back_with_the_claim` | 開いていない記録先への記録は拒む。`claim` は渡した識別子の順に記録の列を返し、拒むときは表を変えない。破棄で閉じた記録先には記録できない |

## 確かめ方

```bash
cargo test -p fandhe-silicon-contract --features backend-vulkan --lib backend_vulkan::copy_clear_tests
```

10 件が通る。

## device の要る試験（2/3）

公開の口（`Device::memory`・`Device::queue`・`Device::fault_hooks`）だけを呼ぶ統合の試験。どの試験も本体を別のスレッドで流し、30 秒で打ち切る。バッファは 64 バイトで、読み戻しは host で作った期待とバイトで比べる。

| 試験 | 呼ぶ口 | 照らす値 |
| ---- | ------ | -------- |
| `a_recorded_copy_takes_effect_only_after_submit` | 0, 1, 2, ... の元の `[8, 40)` を 0xEE の先の `[16, 48)` へコピーを記録し、投入の前に読み戻し、`submit`・`wait_blocking(None)` の後に読み戻す | 投入の前は先が 0xEE のまま。待った後は先の `[16, 48)` だけが元の `[8, 40)` と一致し、元は変わらない |
| `a_recorded_clear_zeroes_only_the_range` | 0xEE のバッファの `[12, 32)` のクリアを記録して投入する | 投入の前は 0xEE のまま。待った後は `[12, 32)` だけが 0 |
| `records_take_effect_in_recorded_order` | 同じ記録先に A → B のコピー、B の `[0, 16)` のクリア、B → C のコピーを記録して投入する | B と C がどちらも「A の `[0, 16)` を 0 にした列」 |
| `submit_many_takes_effect_in_encoder_order` | 1 つ目の記録先に A → B のコピー、2 つ目に B の `[0, 8)` のクリアと B → C のコピーを記録し、`submit_many` で 1 回に積む | C が「A の `[0, 8)` を 0 にした列」 |
| `record_time_rejections_keep_the_encoder_usable` | 別の device の記録先、別の device のバッファ、用途の足りない元・先、範囲の超え・あふれ、整列、同じバッファ、`DOWNLOAD` だけのバッファのクリア、整列の外れたクリアを記録し、続けて正しいコピーを記録して投入する | 各行の値。拒否の後の正しいコピーは効き、別の device のバッファは変わらない |
| `zero_length_records_nothing` | 長さ 0 のコピーと、確保長の位置の長さ 0 のクリアを記録して投入する | どちらも `Ok(())`。先は変わらない |
| `freeing_a_recorded_buffer_before_submit_rejects_the_submission` | コピーを記録した後に元を `free` して投入し、続けて空の投入をする | `InvalidArgument("a copied or cleared buffer was freed before submit")`。次の空の投入の通し番号は拒否の前の投入の次で、先は変わらない |
| `freeing_the_source_while_gated_keeps_the_result` | 門を仕込んでコピーを投入し、元を `free` してから門を開けて待つ | 先が元の内容と一致する |
| `in_use_buffers_reject_upload_and_download_until_completion` | 門を仕込んでコピーを投入し、元・先に `upload`・`download_blocking` を呼び、門を開けて待ってからもう一度呼ぶ | 門を開ける前は 4 つとも `InvalidArgument("buffer is in use by an unfinished submission")`。待った後は先が元と一致し、元への `upload` と読み戻しが通る |
| `a_freed_in_flight_buffer_is_not_reused_before_completion` | 門を仕込んでコピーを投入し、元を `free` してから同じ長さ・用途のバッファを確保して 0x5A を書き、門を開けて待つ | 先が元の内容（0, 1, 2, ...）と一致し、新しいバッファは 0x5A のまま |

| 項目 | 値 |
| ---- | -- |
| ファイル | `crates/contract/tests/backend_vulkan_copy_clear.rs` |
| `required-features` | `backend-vulkan`・`fault-injection`・`native-blocking-wait`（`crates/contract/Cargo.toml` の `[[test]]`） |
| `#[ignore]` | `requires a Vulkan device` |

```bash
cargo test -p fandhe-silicon-contract --features backend-vulkan,fault-injection,native-blocking-wait --test backend_vulkan_copy_clear
```

10 件が `ignored` と数えられる。

## 完了の条件の確かめ（3/3）

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-618。ポインタのみ）。

時点のコミット: `0d3054e04bd0f7182df6492166a18dba9e97844d`。`docs/spec` の gitlink は `65e105d83a3d045f75ef0249555130d4ac13f27d`。

| # | 確かめる項目 | 方法 | 結果 |
| - | ------------ | ---- | ---- |
| (1) | 試験の宣言 | `crates/contract/tests/backend_vulkan_copy_clear.rs` の行頭の `#[test]`・`#[ignore` を `grep -c` で数える | `#[test] 10`・`#[ignore 10` |
| (2) | 本体と部品の所在 | `git grep -n` で `fn copy_buffer_to_buffer`・`fn clear_buffer`・`fn check_copy_record`・`fn plan_transfers`・`fn command_plan<`・`fn release_finished`・`mod copy_clear_tests` を `crates/contract/src/backend_vulkan.rs` に当てる | 下の出力 (2) |
| (3) | device に触らない試験 | `--lib backend_vulkan::copy_clear_tests`（`backend-vulkan`）・`--test backend_vulkan_copy_clear`（`backend-vulkan,fault-injection,native-blocking-wait`）・`--test backend_vulkan_unsafe_count`（`backend-vulkan`）を流す | 下の出力 (3) |
| (4) | 依存 0 と `[[test]]` の 1 節 | `a16b8406` から HEAD までの `Cargo.lock`・`deps-approved.toml`・`Cargo.toml` の差分、`crates/contract/Cargo.toml` の差分の行、`make deps-check` | 下の出力 (4) |
| (5) | unsafe の数 | `a16b8406` と HEAD の `backend_vulkan.rs` の `unsafe` の行数と `backend_vulkan_unsafe_count.rs` の `block` | 下の出力 (5) |
| (6) | CI | 時点のコミットの main の push の run のジョブの conclusion と headSha、`verify` のログの 10 本の `ignored` の行 | 下の出力 (6) |

(4)・(5) の `a16b8406` は、1/3 の 1 つ前のコミット。

出力 (2):

```text
$ git grep -n "fn copy_buffer_to_buffer" -- crates/contract/src/backend_vulkan.rs
crates/contract/src/backend_vulkan.rs:2728:    fn copy_buffer_to_buffer(
$ git grep -n "fn clear_buffer" -- crates/contract/src/backend_vulkan.rs
crates/contract/src/backend_vulkan.rs:2754:    fn clear_buffer(
$ git grep -n "fn check_copy_record" -- crates/contract/src/backend_vulkan.rs
crates/contract/src/backend_vulkan.rs:1177:fn check_copy_record(
$ git grep -n "fn plan_transfers" -- crates/contract/src/backend_vulkan.rs
crates/contract/src/backend_vulkan.rs:1297:fn plan_transfers(
$ git grep -n "fn command_plan<" -- crates/contract/src/backend_vulkan.rs
crates/contract/src/backend_vulkan.rs:1384:fn command_plan<B: Copy>(
$ git grep -n "fn release_finished" -- crates/contract/src/backend_vulkan.rs
crates/contract/src/backend_vulkan.rs:3029:    fn release_finished(&self) {
$ git grep -n "mod copy_clear_tests" -- crates/contract/src/backend_vulkan.rs
crates/contract/src/backend_vulkan.rs:5041:mod copy_clear_tests {
```

出力 (3):

```text
$ cargo test -p fandhe-silicon-contract --features backend-vulkan --lib backend_vulkan::copy_clear_tests
test result: ok. 10 passed; 0 failed; 0 ignored; 0 measured; 91 filtered out; finished
$ cargo test -p fandhe-silicon-contract --features backend-vulkan,fault-injection,native-blocking-wait --test backend_vulkan_copy_clear
test result: ok. 0 passed; 0 failed; 10 ignored; 0 measured; 0 filtered out; finished
$ cargo test -p fandhe-silicon-contract --features backend-vulkan --test backend_vulkan_unsafe_count
test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished
```

出力 (4):

```text
$ git diff --stat a16b8406..HEAD -- Cargo.lock deps-approved.toml Cargo.toml
$ git diff -U0 a16b8406..HEAD -- crates/contract/Cargo.toml | grep '^[-+]' | grep -v -e '^+++ ' -e '^--- '
+[[test]]
+name = "backend_vulkan_copy_clear"
+required-features = ["backend-vulkan", "fault-injection", "native-blocking-wait"]
+
$ make deps-check
終了コード 0
```

出力 (5):

```text
$ git show a16b8406:crates/contract/src/backend_vulkan.rs | grep -c unsafe
42
$ git show HEAD:crates/contract/src/backend_vulkan.rs | grep -c unsafe
45
$ git show HEAD:crates/contract/tests/backend_vulkan_unsafe_count.rs | grep 'block:'
            block: 44,
```

出力 (6):

```text
$ gh run view 46556522790 --json conclusion,headSha,jobs --jq '"\(.conclusion) \(.headSha)", (.jobs[]|select(.name=="make verify (fmt + clippy + test)" or .name=="make verify + build-profiles (macos-latest)" or .name=="make deny (cargo-deny)")|"\(.name) \(.conclusion)")'
success 0d3054e04bd0f7182df6492166a18dba9e97844d
make deny (cargo-deny) success
make verify (fmt + clippy + test) success
make verify + build-profiles (macos-latest) success
$ gh run view 46556522790 --job 142332871502 --log | grep -oE 'test (a_recorded_copy_takes_effect_only_after_submit|a_recorded_clear_zeroes_only_the_range|records_take_effect_in_recorded_order|submit_many_takes_effect_in_encoder_order|record_time_rejections_keep_the_encoder_usable|zero_length_records_nothing|freeing_a_recorded_buffer_before_submit_rejects_the_submission|freeing_the_source_while_gated_keeps_the_result|in_use_buffers_reject_upload_and_download_until_completion|a_freed_in_flight_buffer_is_not_reused_before_completion) \.\.\. ignored, requires a Vulkan device' | sort | uniq -c
      2 test a_freed_in_flight_buffer_is_not_reused_before_completion ... ignored, requires a Vulkan device
      2 test a_recorded_clear_zeroes_only_the_range ... ignored, requires a Vulkan device
      2 test a_recorded_copy_takes_effect_only_after_submit ... ignored, requires a Vulkan device
      2 test freeing_a_recorded_buffer_before_submit_rejects_the_submission ... ignored, requires a Vulkan device
      2 test freeing_the_source_while_gated_keeps_the_result ... ignored, requires a Vulkan device
      2 test in_use_buffers_reject_upload_and_download_until_completion ... ignored, requires a Vulkan device
      2 test record_time_rejections_keep_the_encoder_usable ... ignored, requires a Vulkan device
      2 test records_take_effect_in_recorded_order ... ignored, requires a Vulkan device
      2 test submit_many_takes_effect_in_encoder_order ... ignored, requires a Vulkan device
      2 test zero_length_records_nothing ... ignored, requires a Vulkan device
```

## 段

| 段 | 内容 | Issue |
| -- | ---- | ----- |
| 1/3 | バッファのコピーとクリアの記録と投入と解放の保留を実装する | #11819 |
| 2/3 | バッファのコピーとクリアの device の要る試験を ignore 付きで足す | #11821 |
| 3/3 | 完了の条件の確かめ | #11822 |

## 今の値の補い（base d5eee79a）

上の節の値のうち、TASK-791 の 3/6 と TASK-329 で変わったもの。上の節の表の行は作成時の記録のまま書き換えず、現行の値はこの節だけに書く。所在の詳細は [vulkan-dispatch-record](vulkan-dispatch-record.md)。

| 節と値 | 今の値 | 確かめ方 |
| ------ | ------ | -------- |
| バリアの表の「各記録の前」 | `TRANSFER`・`COMPUTE_SHADER` の `TRANSFER_WRITE`・`SHADER_WRITE` → `TRANSFER`・`COMPUTE_SHADER` の `TRANSFER_READ`・`TRANSFER_WRITE`・`SHADER_READ`・`SHADER_WRITE` | `grep -n -A30 'fn barrier_masks' crates/contract/src/backend_vulkan.rs` |
| 同じ表の「列の最後」 | `TRANSFER`・`COMPUTE_SHADER` の `TRANSFER_WRITE`・`SHADER_WRITE` → `HOST` の `HOST_READ`・`HOST_WRITE` | 同上 |
| 操作の表の `download_blocking` の行 | 終わっていない投入が使ったバッファは、投入の完了を待ってから読む（[vulkan-upload-download](vulkan-upload-download.md) の「`download_blocking` の待ち」）。ほかのバッファは待たずに読む | `grep -n 'fn read_after_wait' crates/contract/src/backend_vulkan/readback.rs` |
| 試験の表の `in_use_buffers_reject_upload_and_download_until_completion` の行 | 名前は `in_use_buffers_reject_upload_and_blocking_reads_wait_for_completion`。元・先への `upload` は `InvalidArgument("buffer is in use by an unfinished submission")`。門を開けずに（期限で開く）呼んだ先と元の `download_blocking` は、コピーの後の内容を返す | `grep -n 'fn in_use_buffers_reject_upload_and_blocking_reads_wait_for_completion' crates/contract/tests/backend_vulkan_copy_clear.rs` |
