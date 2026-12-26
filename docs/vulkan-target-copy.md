# Vulkan の背後実装の描画先からバッファへの写し（TASK-603）の所在と本リポの現状

`GraphicsOps::copy_target_to_buffer` に関わる動きの、所在と本リポで観測できる事実を置く。
spec の本文は転記しない（[spec-confidentiality](../.claude/rules/spec-confidentiality.md)）。

## 記録の所在

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-603。ポインタのみ）。

## 所在

`copy_target_to_buffer` は `Unsupported { op: "copy_target_to_buffer", backend: Vulkan }` を返す。device に触らない部品と、描画先に中身があるかの記録だけがある。

置き場は `crates/contract/src/backend_vulkan/target_copy.rs`。

| 項目 | 事実 |
| ---- | ---- |
| 記録の時点の照らし | `check_target_copy_record` |
| 記録した 1 件 | `TargetCopyRecord` |
| 中間のバッファを経るか | `TargetCopyRecord::staged` |
| 描画先に中身があるか | `TargetContents`（`AttachmentContents` に面 1 つを登録し、最後に書いた投入の通し番号を持つ）。描画先の表の 1 件が持つ |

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

device の要る試験は、[vulkan-render-submit.md](vulkan-render-submit.md) の `recorded_draws_complete_and_mark_what_they_use` と `a_failed_queue_submit_marks_nothing` が、書いた投入の番号も見る。
