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
- 中間のバッファは写しごとに 1 つで、使う投入が終わるまで持つ。使用中の `VkDeviceMemory` の数に数え、`pending_release_count` と確保の台帳には数えない。投入が失敗すれば、その場で破棄する

## 描画先の中身

- 作ったばかりの色の描画先には中身が無い。`submit_render` の投入が通ると、同じ錠の中で、色の描画先を、その通し番号の投入が全体を書いたものとして覚える。失敗した投入は何も変えない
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

device の要る試験は、[vulkan-render-submit.md](vulkan-render-submit.md) の `recorded_draws_complete_and_mark_what_they_use` と `a_failed_queue_submit_marks_nothing` が、書いた投入の番号も見る。
