# Vulkan の背後実装の描画の投入（TASK-874）の所在と本リポの現状

Vulkan の背後実装の描画の投入に関わる動きの、所在と本リポで観測できる事実を置く。
spec の本文は転記しない（[spec-confidentiality](../.claude/rules/spec-confidentiality.md)）。

## 記録の所在

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-874。ポインタのみ）。

## 描画先の手放し

| 項目 | 所在 |
| ---- | ---- |
| 最後に使った投入 | `crates/contract/src/backend_vulkan/graphics.rs` の `TargetEntry` の `last_submission` |
| 解放を遅らせている描画先 | 同じファイルの `TargetTable` の `pending`。手放しの判定は `crates/contract/src/backend_vulkan.rs` の `plan_release` |
| 遅らせた解放を行う点 | 同じファイルの `retire_finished` と `release_finished` |

- `destroy_offscreen_target` は、描画先を表から外す。最後に使った投入が無いか終わっていれば、その場で view・image・メモリの順に解放する。終わっていなければ待たずに戻る
- 遅らせた解放は、投入が終わった後の `submit`・`submit_many`・`poll`・`wait_blocking`（feature `native-blocking-wait` の下）・`allocate`・描画先の作成・`create_texture` の中で行う。待ちに失敗した投入が使った描画先は、device の破棄まで残す
- 遅らせている間、その描画先は、使用中の `VkDeviceMemory` の数と `pending_release_count` に数える
- device の破棄は、queue の仕事を待ってから、表に残る描画先と遅らせている描画先を解放する。待ちが成り立たず投入の資源を手放すときは、どちらも破棄せずに手放す

device に触らない試験（`backend_vulkan::graphics::tests`）:

| 試験 | 確かめること |
| ---- | ------------ |
| `a_delayed_target_is_counted_until_its_submission_finishes` | 遅らせた描画先は使用中の確保に数え、終わった投入のものだけを解放する |

device の要る試験（`backend_vulkan::graphics::device_tests`。`fault-injection` も要る）:

| 試験 | 確かめること |
| ---- | ------------ |
| `a_target_in_use_is_released_after_its_submission_finishes` | 門で止めた投入が使う描画先は、破棄で表から外れ、`pending_release_count` が 1 になり、下位の解放は呼ばれない。投入が終わった後の `poll` の中で 1 回だけ解放する |
| `dropping_the_device_releases_a_delayed_target` | 解放を遅らせたまま device を破棄すると、1 回だけ解放する |

## 描画の記述子セット

| 項目 | 所在 |
| ---- | ---- |
| 1 つの描画パイプラインのセット | `crates/contract/src/backend_vulkan/render_pipeline.rs` の `RenderPipelineObjects` の `sets` |
| セットを取る口 | 同じファイルの `RenderPipelineObjects::take_target` |
| 終わっていない投入の数え | 同じファイルの `RenderPipelineObjects::unfinished_buffers` と、`crates/contract/src/backend_vulkan/render_encoder.rs` の `unfinished_draw_buffers` |

- 1 つのセットは、番号 0 に頂点バッファ 1 つの全体を持つ。同じ頂点バッファの描画は、投入が終わっていなくても、書き直さずに同じセットを使う
- 別の頂点バッファに書き直すのは、使った投入が終わっていて、同じ投入が使わないセットだけ。無ければ 32 個まで確保する
- `draw`・`draw_ex` の上限は、開いている記録先と終わっていない投入の頂点バッファを合わせて数える。超えるときは、終わった投入を回収して 1 回だけ数え直す

device に触らない試験（`backend_vulkan::render_pipeline::tests`）:

| 試験 | 確かめること |
| ---- | ------------ |
| `a_set_in_use_is_reused_only_for_its_own_buffer` | 使っているセットは書き直さず、同じ頂点バッファの描画だけが使い回す。終わったセットは書き直す |
| `draw_sets_are_allocated_up_to_the_capacity` | 32 個を超えて確保しない。確保の失敗はセットを変えない |
