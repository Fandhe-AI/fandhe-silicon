# Vulkan の背後実装の描画先からバッファへの写し（TASK-603）の所在と本リポの現状

`GraphicsOps::copy_target_to_buffer` に関わる動きの、所在と本リポで観測できる事実を置く。
spec の本文は転記しない（[spec-confidentiality](../.claude/rules/spec-confidentiality.md)）。

## 記録の所在

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-603。ポインタのみ）。

## 所在

置き場は `crates/contract/src/backend_vulkan/target_copy.rs`（命令の記録だけは `crates/contract/src/backend_vulkan.rs` の `record_transfer_command`）。

| 項目 | 事実 |
| ---- | ---- |
| 記録するビルド | `TARGET_COPY_ENABLED`（`cfg!(test)`）。この crate の単体試験のビルドだけが記録する |
| 記録の時点の照らし | `check_target_copy_record` |
| 記録した 1 件 | `TargetCopyRecord`（`TransferRecord::TargetCopy`） |
| 中間のバッファを経るか | `TargetCopyRecord::staged` |
| 投入の時の準備 | `prepare_target_copies`。描画先の照らし直し、0 で埋める描画先、中間のバッファをそろえる |
| 命令の列 | `target_copy_commands` と `copy_region`。0 で埋めるパスは `crates/contract/src/backend_vulkan/render_submit.rs` の `record_zero_fills` |
| 描画先に中身があるか | `TargetContents`（`AttachmentContents` に面 1 つを登録し、最後に書いた投入の通し番号を持つ）。描画先の表の 1 件が持つ |

## 製品のビルド

ロスト、描画先の device の順に照らし、当たらなければ `Unsupported { op: "copy_target_to_buffer", backend: Vulkan }` を返す。記録先・表・バッファには触れない。

`crates/contract/tests/backend_vulkan_render_pipeline.rs` の `target_copies_are_unsupported_outside_unit_tests`（device が要る）が値を、`crates/contract/tests/backend_vulkan_render_pipeline_gate.rs` の `target_copy_gate_precedes_every_lookup` が門の位置を見る。

## 記録の時点の照らす順

以下は、単体試験のビルドの動き。先に当たった 1 つだけを返し、拒否は記録先を変えない。

| 順 | 照らすもの | 返す値 |
| -- | ---------- | ------ |
| 1 | device のロストの後 | `DeviceLost { generation }` |
| 2 | 描画先の device、`dst` の device | `DeviceMismatch` |
| 3 | 記録先が開いている | `InvalidArgument` |
| 4 | 描画先が表にある | `InvalidArgument` |
| 5 | `dst` の世代と表と長さ | `InvalidArgument` |
| 6 | 描画先が色である（深度の描画先は拒む） | `InvalidArgument` |
| 7 | `dst` の用途に `UPLOAD` がある | `InvalidArgument` |
| 8 | 範囲（[copy-target-check](copy-target-check.md)） | `InvalidArgument` |

`dst_offset` の整列と幅は照らさず、どの値も受け付ける。

## 投入の時の動き

- 記録の後に描画先を破棄したか `dst` を解放していれば、`InvalidArgument` で何も投入しない。投入の後の手放しは、その投入が終わるまで遅らせる
- 中身の無い描画先は、最初の command buffer の先頭で、描画の無いパスで 0 に消去する。順は記録した順ではなく投入した順で見る
- 最後に書いた投入が走っている途中なら埋めない。その投入が後で失敗したときに写る値は定めない
- `dst_offset` が 1 画素のバイト数の倍数なら、描画先から `dst` へ `vkCmdCopyImageToBuffer` で直接写す。ほかは、中間のバッファの先頭へ写し、`vkCmdCopyBuffer` で `dst` へ写す
- どちらも、書くのは `dst_offset` から幅 × 高さ × 1 画素のバイト数だけで、行の間は空けない
- どの写しの前にも、先の転送と dispatch の書き込みを見せるバリアを置く。描画先の layout は、描画と 0 で埋めるパスのどちらも、最後のバリアが写しの元の layout へ移す（[vulkan-render-submit.md](vulkan-render-submit.md)）
- 中間のバッファは写しごとに 1 つで、使う投入が終わるまで持つ。使用中の `VkDeviceMemory` の数に数え、`pending_release_count` と確保の台帳には数えない。投入が失敗すれば、その場で破棄する。ただし、`vkQueueSubmit` がメモリ不足のほかの失敗を返したときは、使う投入が終わるまで持つ

## 描画先の中身

- 作ったばかりの色の描画先には中身が無い。`submit_render` の投入が通ると、同じ錠の中で、色の描画先を、その通し番号の投入が全体を書いたものとして覚える。失敗した投入は何も変えない。ただし、`vkQueueSubmit` がメモリ不足のほかの失敗を返した描画の投入は、最後に書いた投入として覚え、完了を確かめられないものとして扱う。前の中身は残らず、次の写しが 0 で埋め直す
- 読む前に 0 で埋めるのは、書いた投入が無い描画先と、最後に書いた投入が完了でも走っている途中でもない描画先
- 深度の描画先は、投入が結果を捨てるので、中身を覚えない

device に触らない試験（`backend_vulkan::target_copy::tests`）:

| 試験 | 確かめること |
| ---- | ------------ |
| `an_accepted_copy_records_the_facts_of_the_tables` | 通った照らしが返す 1 件の値と、表を引く順 |
| `the_first_failing_stage_wins` | 照らす順。先に当たった拒否の後の段は呼ばない |
| `the_range_and_the_detour_depend_on_the_offset_and_the_pixel_size` | ちょうどの長さと 1 バイト不足。`dst_offset` が 1 画素のバイト数の倍数のときだけ中間のバッファを経ない |
| `a_target_is_filled_unless_its_last_writer_completed_or_is_running` | 埋めるかどうかと、照らす投入が最後に書いた 1 つだけであること |
| `copies_become_direct_or_staged_commands_with_a_barrier_before_each_step` | 2 つの写し方の命令の列と、バリアの位置 |
| `a_freed_destination_is_rejected_at_the_submission` | 投入の時の `dst` の照らし直し |
| `the_region_covers_the_whole_target_without_row_padding` | 写す領域の値 |

0 で埋めるパスの列は `backend_vulkan::render_submit::tests` の `a_zero_fill_clears_to_zero_and_ends_ready_for_a_copy`、埋めるパスと番号付けの位置は `crates/contract/tests/backend_vulkan_render_pipeline_gate.rs` の `target_copy_fills_come_first_and_marks_come_after_the_submission`、中間のバッファを破棄する 3 か所は同じファイルの `staging_buffers_are_destroyed_on_every_path` が見る。

描画の投入が付ける番号は、device の要る試験の、[vulkan-render-submit.md](vulkan-render-submit.md) の `recorded_draws_complete_and_mark_what_they_use` と `a_failed_queue_submit_marks_nothing` が見る。

## device の要る試験

`backend_vulkan::target_copy::device_tests`。feature `native-blocking-wait` と `fault-injection` も要る。画素を読む試験は、写したバッファを `download_blocking` で読んで比べる（範囲を区切って比べる試験もある）。三角形を描いた画像と、深度なしの入口の既定の色だけは、期待との差を 1 まで許す（フラグメントシェーダーの緑の 0.5 は、8 bit では 127 と 128 の間になる）。

```bash
cargo test -p fandhe-silicon-contract --features backend-vulkan,graphics,native-blocking-wait,fault-injection --lib backend_vulkan::target_copy::device_tests -- --ignored --test-threads=1
```

写し:

| 試験 | 確かめること |
| ---- | ------------ |
| `a_copy_takes_effect_only_after_its_submission_completes` | 1280×720。記録だけでは投入の数もバッファも変わらず、投入の完了の後に描いた画素が入る |
| `every_offset_width_and_format_writes_exactly_the_pixels` | 色の 3 形式、幅 5・61・64、9 通りの `dst_offset`。範囲の前と後ろは変わらない。整列しない `dst_offset` だけが中間のバッファを作る |
| `direct_and_staged_copies_agree_for_a_drawn_image` | 描いた画像を 2 つの写し方で読んで、同じ並びになる |
| `an_unwritten_target_reads_zero_and_the_submission_order_decides` | 書いた投入の無い描画先は 0。記録した順ではなく投入した順。後の描画は先の写しを変えない |
| `a_target_whose_writer_failed_reads_zero` | 書いた投入の待ちが失敗した描画先は 0 で、描き直せば描いた画素になる |
| `a_target_whose_last_draw_was_refused_reads_zero` | 描いた描画先に、実際に積んだ描画の投入が `VK_ERROR_UNKNOWN` を返した後の写しは 0 で、描き直せば描いた画素になる |
| `copies_run_in_order_with_other_transfers_and_dispatches` | クリア・写し・dispatch・コピーが記録した順に効き、次の投入の dispatch も写しの結果を読む |
| `a_copied_buffer_can_feed_the_next_draw` | 写したバッファを次の投入の描画が頂点として読み、その後の写しの上書きは描画に効かない |
| `rejected_copies_leave_the_encoder_unchanged` | 拒否の値と順。拒否は記録先を変えず、通った写しだけが投入される |
| `resources_released_before_the_submission_are_rejected` | 投入の前に手放した描画先と写し先の拒否。中間のバッファを残さず、番号を使わない |
| `resources_in_use_are_released_after_the_submission` | 門で止めた写しの描画先・写し先・中間のバッファの解放を、投入が終わるまで遅らせる。数え方 |
| `dropping_the_device_releases_a_staging_buffer_in_use` | 中間のバッファを持ったままの device の破棄 |
| `staging_buffers_count_toward_the_allocation_limit` | 確保の数の上限に当たれば `AllocationFailed` で、何も投入せず、作り終えた分も残さない |
| `a_failed_queue_submit_marks_nothing` | 下位の投入のメモリ不足の失敗は、使った番号も書いた番号も付けず、中間のバッファを残さない |
| `a_lost_result_of_a_queued_copy_keeps_the_staging_buffer` | 実際に積んだ写しの投入が `VK_ERROR_DEVICE_LOST` を返したら、中間のバッファを持ち続け、描画先に使った番号を付ける |
| `after_a_simulated_loss_a_copy_returns_device_lost` | 模擬のロストの後は、引数を照らす前に `DeviceLost` |

描画の画素（[vulkan-render-submit.md](vulkan-render-submit.md) の投入の結果を、写しで読む）:

| 試験 | 確かめること |
| ---- | ------------ |
| `a_plain_draw_paints_the_covered_pixels_over_the_default_clear` | 深度なしの入口の既定の消去の色と、`draw` が覆った画素。clip 空間の y の上向きが画像の上になる |
| `the_depth_configuration_decides_which_draws_are_visible` | 深度つきの入口の消去の色と、深度の消去の値と比較の 6 組で描画が見えるか |
| `the_vertex_constants_transform_the_positions` | `draw_ex` の 64 バイトの定数が、列優先の行列として頂点の位置に掛かる |
| `constants_split_over_two_slots_draw_the_same_image` | 64 バイトの定数を 2 つの slot に分けて slot の降順の引数で渡した画像が、1 つで渡した画像と同じ |

- 固定のフラグメントシェーダーは 1 色だけを塗るので、深度の書き込みの有無が画素に出る形は無い。書き込みの有無の値は [vulkan-render-submit.md](vulkan-render-submit.md) の device に触らない試験が見る
- layout・バリア・整列の値は、device に触らない試験が見る。検証レイヤーは使っていない

## 完了の条件の確かめ（4/4）

時点のコミット: `07f7f2f9`。

| # | 確かめる項目 | 方法 | 結果 |
| - | ------------ | ---- | ---- |
| (1) | 1/4・2/4・3/4 の squash と PR が、時点のコミットの祖先にある | `git merge-base --is-ancestor` と `gh pr view` | どれも終了コード 0。PR #23239・#23245・#23256 は `MERGED` で、squash は `bcb9a389`・`94e5b6b0`・`46710f87`（出力 (1)） |
| (2) | 写しの device に触らない試験が通り、device の要る試験は `ignored` になる | `--lib backend_vulkan::target_copy` | 7 passed・0 failed・17 ignored。終了コード 0（出力 (2)） |
| (3) | 投入・描画の共通部品・記録先の device に触らない試験が通る | `--lib` の `backend_vulkan::render_submit`・`backend_vulkan::graphics`・`backend_vulkan::render_encoder` | 順に 7・23・15 passed と 12・15・12 ignored。どれも 0 failed・終了コード 0（出力 (3)） |
| (4) | 門の位置の試験と、`unsafe` の個数の試験が通る | `--test backend_vulkan_render_pipeline_gate` と `--test backend_vulkan_unsafe_count --test common_unsafe_count_samples` | 7 passed と、1 passed・16 passed。0 failed・終了コード 0（出力 (4)） |
| (5) | 3 つの squash の差の `.rs` の `unsafe` の行の増減と、依存・CI の変更 | `git show` | `unsafe` の行は、足すのが 0・1・0、消すのがどれも 0。依存と `.github` の対象のファイルは 0 件（出力 (5)） |
| (6) | 2/4 の squash を含む main の push の CI が通り、ubuntu のログに 7 本の行がある | `gh run view` と `gh api` | run `52060442653`（headSha `6b234eba`）は `success`。7 本はどれも `ok`（出力 (6)） |

出力 (1):

```text
$ git merge-base --is-ancestor bcb9a389 07f7f2f9; echo $?
0
$ git merge-base --is-ancestor 94e5b6b0 07f7f2f9; echo $?
0
$ git merge-base --is-ancestor 46710f87 07f7f2f9; echo $?
0
$ gh pr view 23239 -R Fandhe-AI/fandhe-silicon --json state,mergeCommit
{"mergeCommit":{"oid":"bcb9a3890948c58358185d650dd4028527e82116"},"state":"MERGED"}
$ gh pr view 23245 -R Fandhe-AI/fandhe-silicon --json state,mergeCommit
{"mergeCommit":{"oid":"94e5b6b06f14df63505ebb6ecd6ff13641ddcc17"},"state":"MERGED"}
$ gh pr view 23256 -R Fandhe-AI/fandhe-silicon --json state,mergeCommit
{"mergeCommit":{"oid":"46710f8786f2ead00665162a8f16778dd1534491"},"state":"MERGED"}
```

出力 (2)。試験の実行は結果の行だけを引く。

```text
$ cargo test -p fandhe-silicon-contract --features backend-vulkan,graphics,fault-injection,native-blocking-wait --lib backend_vulkan::target_copy
running 24 tests
test result: ok. 7 passed; 0 failed; 17 ignored; 0 measured; 680 filtered out
```

出力 (3):

```text
$ cargo test -p fandhe-silicon-contract --features backend-vulkan,graphics,fault-injection,native-blocking-wait --lib backend_vulkan::render_submit
running 19 tests
test result: ok. 7 passed; 0 failed; 12 ignored; 0 measured; 685 filtered out
$ cargo test -p fandhe-silicon-contract --features backend-vulkan,graphics,fault-injection,native-blocking-wait --lib backend_vulkan::graphics
running 38 tests
test result: ok. 23 passed; 0 failed; 15 ignored; 0 measured; 666 filtered out
$ cargo test -p fandhe-silicon-contract --features backend-vulkan,graphics,fault-injection,native-blocking-wait --lib backend_vulkan::render_encoder
running 27 tests
test result: ok. 15 passed; 0 failed; 12 ignored; 0 measured; 677 filtered out
```

出力 (4):

```text
$ cargo test -p fandhe-silicon-contract --features backend-vulkan,graphics,fault-injection,native-blocking-wait --test backend_vulkan_render_pipeline_gate
running 7 tests
test result: ok. 7 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out
$ cargo test -p fandhe-silicon-contract --test backend_vulkan_unsafe_count --test common_unsafe_count_samples
running 1 test
test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out
running 16 tests
test result: ok. 16 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out
```

出力 (5)。足す行と消す行を分けて数える。`grep -c` は 0 件のとき終了コード 1 を返す。`git show --name-only` のコマンドは何も出力しない。

```text
$ git show -U0 --format= bcb9a389 -- '*.rs' | grep '^+' | grep -v '^+++' | grep -cw unsafe
0
$ git show -U0 --format= bcb9a389 -- '*.rs' | grep '^-' | grep -v '^---' | grep -cw unsafe
0
$ git show --name-only --format= bcb9a389 -- '*Cargo.toml' '*Cargo.lock' deps-approved.toml .github
$ git show -U0 --format= 94e5b6b0 -- '*.rs' | grep '^+' | grep -v '^+++' | grep -cw unsafe
1
$ git show -U0 --format= 94e5b6b0 -- '*.rs' | grep '^-' | grep -v '^---' | grep -cw unsafe
0
$ git show --name-only --format= 94e5b6b0 -- '*Cargo.toml' '*Cargo.lock' deps-approved.toml .github
$ git show -U0 --format= 46710f87 -- '*.rs' | grep '^+' | grep -v '^+++' | grep -cw unsafe
0
$ git show -U0 --format= 46710f87 -- '*.rs' | grep '^-' | grep -v '^---' | grep -cw unsafe
0
$ git show --name-only --format= 46710f87 -- '*Cargo.toml' '*Cargo.lock' deps-approved.toml .github
```

出力 (6)。ログは試験の行だけを引いて数える（件数の前の空白は詰めて載せる）。`160974168115` は `make verify (fmt + clippy + test)`。

```text
$ gh run view 52060442653 -R Fandhe-AI/fandhe-silicon --json headSha,conclusion,event,headBranch
{"conclusion":"success","event":"push","headBranch":"main","headSha":"6b234eba710a39cc41644c7fb95e3b487c41fd06"}
$ git merge-base --is-ancestor 94e5b6b0 6b234eba710a39cc41644c7fb95e3b487c41fd06; echo $?
0
$ gh api --allow-escape-sequences repos/Fandhe-AI/fandhe-silicon/actions/jobs/160974168115/logs | grep -oE 'test backend_vulkan::target_copy::tests::.*' | sort | uniq -c
5 test backend_vulkan::target_copy::tests::a_freed_destination_is_rejected_at_the_submission ... ok
5 test backend_vulkan::target_copy::tests::a_target_is_filled_unless_its_last_writer_completed_or_is_running ... ok
5 test backend_vulkan::target_copy::tests::an_accepted_copy_records_the_facts_of_the_tables ... ok
5 test backend_vulkan::target_copy::tests::copies_become_direct_or_staged_commands_with_a_barrier_before_each_step ... ok
5 test backend_vulkan::target_copy::tests::the_first_failing_stage_wins ... ok
5 test backend_vulkan::target_copy::tests::the_range_and_the_detour_depend_on_the_offset_and_the_pixel_size ... ok
5 test backend_vulkan::target_copy::tests::the_region_covers_the_whole_target_without_row_padding ... ok
```
