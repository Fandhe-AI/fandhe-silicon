# Vulkan の背後実装の描画の投入（TASK-874）の所在と本リポの現状

Vulkan の背後実装の描画の投入に関わる動きの、所在と本リポで観測できる事実を置く。
spec の本文は転記しない（[spec-confidentiality](../.claude/rules/spec-confidentiality.md)）。

## 記録の所在

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-874。ポインタのみ）。

## 投入

`submit_render` は、記録先の描画を 1 つの command buffer に記録し、fence 付きで積み、完了を待たずに印を返す。描画の無い記録先は、描画先を消去するだけの投入になる。

所在は `crates/contract/src/backend_vulkan/render_submit.rs`。受け付けは `submit_render_encoder`、錠の中の段は `issue_render`、命令の列は `render_commands`。

照らす順と返す値。上の行から順に照らし、当たった行の値を返す。どの行も何も積まず、通し番号を使わず、渡した記録先は破棄する。

| 順 | 照らすもの | 返す値 |
| -- | ---------- | ------ |
| 1 | device のロストの後 | `DeviceLost { generation }` |
| 2 | 契約の crate の単体試験のほかのビルド | `Unsupported { op: "submit_render", backend: Vulkan }` |
| 3 | 記録先の device の識別子 | `DeviceMismatch` |
| 4 | 記録先が持つ拒否の値 | その値 |
| 5 | 記録先が表に無い | `InvalidArgument` |
| 6 | `wait` が空でない | `InvalidArgument` |
| 7 | 記録した頂点バッファのどれかが解放済み | `InvalidArgument` |
| 8 | 記録した色・深度の描画先のどちらかが破棄済み | `InvalidArgument` |
| 9 | 頂点バッファが、終わったと確かめていない問合せの解決先 | `InvalidArgument` |
| 10 | 記述子セットの不足 | `CapacityExceeded { op: "submit_render", backend: Vulkan, capacity: 32 }` |

- 7 行目から、使ったバッファ・描画先・記述子セットに使った投入の番号を足すまでは、バッファの表と投入済みの表の錠を続けて握る
- 命令の順は、前のバリア、動的な描画の開始、viewport、scissor、深度の 3 つの状態、記録した順の描画、動的な描画の終了、後のバリア
- `vkQueueSubmit` がメモリ不足のほかの失敗を返したときは、使ったものに番号を付けてから失敗を返す。色の描画先の前の中身は残らない（[vulkan-target-copy.md](vulkan-target-copy.md)）
- 色は消去して残し、深度は消去して捨てる。viewport は高さを負にして、clip 空間の y の上向きを画像の上に合わせる
- 前のバリアは、先の投入のコピーと compute の書き込みを頂点の段の読みに見せ、同じ描画先への先の投入の書き込みと写しを待つ。後のバリアは、色の描画先を写しの元の layout へ移し、後の投入のコピーと compute を頂点の段の読みの後に置く

device に触らない試験:

| 試験 | 確かめること |
| ---- | ------------ |
| `backend_vulkan::render_submit::tests` の `commands_run_in_order_and_an_empty_pass_only_clears` | 命令の順。深度の有無での深度の状態。描画の無い記録先の列 |
| 同じ所の `the_viewport_is_flipped_and_covers_the_target` | viewport と scissor の値 |
| 同じ所の `attachments_start_with_a_clear_and_only_the_color_is_stored` | 色も深度も消去で始め、色だけを残す |
| 同じ所の `every_compare_function_maps_to_its_own_value` | 比較の 8 つの値の写し |
| 同じ所の `barriers_order_the_pass_between_earlier_and_later_submissions` | 前後のバリアの段・access・layout |
| `backend_vulkan::render_submit::tests` の `a_missing_free_set_maps_to_the_capacity_of_submit_render` | セットが取れないときの値の写し（上の表の 10 行目の値。値の写しだけを見る） |
| `crates/contract/tests/backend_vulkan_render_pipeline_gate.rs` の `render_submission_gate_precedes_every_lookup` | 門が、記録先の照らし・表の引き・投入より前にあること。投入へ進む所が 1 か所だけであること |

device の要る試験（`backend_vulkan::render_submit::device_tests`。画素は読まない。画素は [vulkan-target-copy.md](vulkan-target-copy.md) の試験が写しで読む）:

| 試験 | 確かめること |
| ---- | ------------ |
| `recorded_draws_complete_and_mark_what_they_use` | 深度の有無の 2 つの投入が完了し、頂点バッファと色・深度の描画先に投入の番号が付く。書いた投入の番号は色の描画先だけに付く |
| `an_encoder_without_draws_is_submitted` | 描画の無い記録先の投入が完了する |
| `resources_released_before_the_submission_are_rejected` | 投入の前に手放した頂点バッファ・色・深度の描画先の拒否。番号は飛ばず、後の投入は通る |
| `foreign_and_rejected_encoders_and_semaphores_are_rejected_in_order` | 別の device の記録先、拒否の値を持つ記録先、空でない `wait` の順の拒否 |
| `an_unconfirmed_resolve_destination_is_rejected` | 終わったと確かめていない問合せの解決先を頂点バッファに使う投入の拒否。番号は付かず飛ばず、確かめた後の投入は通る。タイムスタンプを使えない device では確かめない |
| `resources_in_use_are_released_after_the_submission` | 門で止めた投入が使う頂点バッファと描画先の手放しを、投入が終わるまで遅らせる（feature `fault-injection`） |
| `a_render_token_works_with_on_complete_and_wait_blocking` | 印を `on_complete`・`wait_blocking` に渡して完了を待てる（feature `native-blocking-wait`） |
| `submissions_to_one_target_complete_in_order` | 同じ描画先への続けての投入と、間に挟んだ頂点バッファの塗りつぶしが、全部完了する |
| `finished_submissions_free_their_descriptor_sets` | 終わった投入のセットを使い回し、上限より多い頂点バッファを順に描ける |
| `unfinished_submissions_count_toward_the_set_capacity` | 門で止めた投入の頂点バッファも上限に数え、終わった後の `draw` が回収して通る（feature `fault-injection`） |
| `a_failed_queue_submit_marks_nothing` | 下位の投入のメモリ不足の失敗は使用の番号も書いた番号も付けず、通し番号を飛ばさない（ほかの失敗は [vulkan-command-submit](vulkan-command-submit.md) の「今の値の補い（base eae6f9e4b）」）。`VK_ERROR_DEVICE_LOST` は `DeviceLost` |
| `after_a_simulated_loss_submission_returns_device_lost` | 模擬のロストの後は `DeviceLost`（feature `fault-injection`） |

製品のビルドの値は、`crates/contract/tests/backend_vulkan_render_pipeline.rs` の `submission_is_unsupported_outside_unit_tests` が見る。

## 描画先の手放し

| 項目 | 所在 |
| ---- | ---- |
| 使った投入 | `crates/contract/src/backend_vulkan/graphics.rs` の `TargetEntry` の `uses`（`InFlightUses`） |
| 解放を遅らせている描画先 | 同じファイルの `TargetTable` の `pending`。手放しの判定は `crates/contract/src/backend_vulkan.rs` の `plan_release` |
| 遅らせた解放を行う点 | 同じファイルの `retire_finished` と `release_finished` |

- `destroy_offscreen_target` は、描画先を表から外す。使った投入が無いか全部終わっていれば、その場で view・image・メモリの順に解放する。終わっていなければ待たずに戻る
- 遅らせた解放は、投入が終わった後の `submit`・`submit_many`・`submit_render`・`poll`・`wait_blocking`（feature `native-blocking-wait` の下）・`allocate`・描画先の作成・`create_texture` の中で行う。待ちに失敗した投入が使った描画先は、device の破棄まで残す。同じ描画先を後の投入が使っても、device の破棄まで残す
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

## TASK-874 の完了の条件の確かめ（4/4）

時点のコミット: `8ae3d646`。(2)〜(4) は、この節と同じ変更で足した試験を含む木で流した。

| # | 確かめる項目 | 方法 | 結果 |
| - | ------------ | ---- | ---- |
| (1) | 1/4・2/4・3/4 の squash と PR が、時点のコミットの祖先にある | `git merge-base --is-ancestor` と `gh pr view` | どれも終了コード 0。PR #23196・#23205・#23218 は `MERGED` で、squash は `7833a3aa`・`245f1692`・`ee6fcf98`（出力 (1)） |
| (2) | 投入の device に触らない試験が通り、device の要る試験は `ignored` になる | `--lib backend_vulkan::render_submit`（この節と同じ変更で足した試験を含む木） | 6 passed・0 failed・12 ignored。終了コード 0（出力 (2)） |
| (3) | 描画先・記録先・描画のパイプラインの試験が通る | `--lib` の `backend_vulkan::graphics`・`render_encoder`・`render_pipeline`（同じ木） | 23 passed・0 failed・15 ignored、15 passed・0 failed・12 ignored、30 passed・0 failed・5 ignored。終了コード 0（出力 (3)） |
| (4) | 門の位置の試験と `unsafe` の個数の試験が通る | `--test` の門の試験 2 つと個数の試験 2 つ（同じ木） | 4 passed と 4 passed、1 passed と 16 passed。0 failed・終了コード 0（出力 (4)） |
| (5) | 3 つの squash の `.rs` の `unsafe` の行と、依存・CI の変更 | `git show` | `unsafe` の行は足す 0・0・12、消す 0・0・0。依存・CI のファイルは 0 件（出力 (5)） |
| (6) | 3/4 の squash を含む main の push の CI が通り、ubuntu のログに投入の試験の行がある | `gh run view` と `gh api` | run `51977398193`（headSha `ee6fcf98`）は `success`。6 本はどれも `ok`（出力 (6)） |

出力 (1):

```text
$ git merge-base --is-ancestor 7833a3aa 8ae3d646; echo $?
0
$ git merge-base --is-ancestor 245f1692 8ae3d646; echo $?
0
$ git merge-base --is-ancestor ee6fcf98 8ae3d646; echo $?
0
$ gh pr view 23196 -R Fandhe-AI/fandhe-silicon --json state,mergeCommit
{"mergeCommit":{"oid":"7833a3aa29d5fe684ffdae28186d66a258f59a38"},"state":"MERGED"}
$ gh pr view 23205 -R Fandhe-AI/fandhe-silicon --json state,mergeCommit
{"mergeCommit":{"oid":"245f1692a1572ed49918ac68e0bc16385c8e7fd6"},"state":"MERGED"}
$ gh pr view 23218 -R Fandhe-AI/fandhe-silicon --json state,mergeCommit
{"mergeCommit":{"oid":"ee6fcf985e5032e6b9ad5365e01747302d85d875"},"state":"MERGED"}
```

出力 (2)。試験の実行は結果の行だけを引く。

```text
$ cargo test -p fandhe-silicon-contract --features backend-vulkan,graphics,fault-injection,native-blocking-wait --lib backend_vulkan::render_submit
running 18 tests
test result: ok. 6 passed; 0 failed; 12 ignored; 0 measured; 646 filtered out
```

出力 (3):

```text
$ cargo test -p fandhe-silicon-contract --features backend-vulkan,graphics,fault-injection,native-blocking-wait --lib backend_vulkan::graphics
running 38 tests
test result: ok. 23 passed; 0 failed; 15 ignored; 0 measured; 626 filtered out
$ cargo test -p fandhe-silicon-contract --features backend-vulkan,graphics,fault-injection,native-blocking-wait --lib backend_vulkan::render_encoder
running 27 tests
test result: ok. 15 passed; 0 failed; 12 ignored; 0 measured; 637 filtered out
$ cargo test -p fandhe-silicon-contract --features backend-vulkan,graphics,fault-injection,native-blocking-wait --lib backend_vulkan::render_pipeline
running 35 tests
test result: ok. 30 passed; 0 failed; 5 ignored; 0 measured; 629 filtered out
```

出力 (4):

```text
$ cargo test -p fandhe-silicon-contract --features backend-vulkan,graphics,fault-injection,native-blocking-wait --test backend_vulkan_render_pipeline_gate --test backend_vulkan_pipeline_gate
running 4 tests
test result: ok. 4 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out
running 4 tests
test result: ok. 4 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out
$ cargo test -p fandhe-silicon-contract --test backend_vulkan_unsafe_count --test common_unsafe_count_samples
running 1 test
test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out
running 16 tests
test result: ok. 16 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out
```

出力 (5)。`grep -c` は 0 件のとき終了コード 1 を返す。`7833a3aa`・`245f1692`・`ee6fcf98` の順に、足す行の数、消す行の数、依存・CI のファイルの数を出す。

```text
$ for s in 7833a3aa 245f1692 ee6fcf98; do
>   git show -U0 --format= $s -- '*.rs' | grep '^+' | grep -v '^+++' | grep -cw unsafe
>   git show -U0 --format= $s -- '*.rs' | grep '^-' | grep -v '^---' | grep -cw unsafe
>   git show --name-only --format= $s -- '*Cargo.toml' '*Cargo.lock' deps-approved.toml .github | grep -c .
> done
0
0
0
0
0
0
12
0
0
```

出力 (6)。ログは `make verify` のジョブのもので、同じ名が 5 回ずつ出る。

```text
$ gh run view 51977398193 -R Fandhe-AI/fandhe-silicon --json status,conclusion,headSha
{"conclusion":"success","headSha":"ee6fcf985e5032e6b9ad5365e01747302d85d875","status":"completed"}
$ gh api --allow-escape-sequences repos/Fandhe-AI/fandhe-silicon/actions/jobs/160708801026/logs | grep -oE 'test backend_vulkan::render_submit::tests::[a-z_]+ \.\.\. [a-z]+' | sort | uniq -c
      5 test backend_vulkan::render_submit::tests::a_missing_free_set_maps_to_the_capacity_of_submit_render ... ok
      5 test backend_vulkan::render_submit::tests::attachments_start_with_a_clear_and_only_the_color_is_stored ... ok
      5 test backend_vulkan::render_submit::tests::barriers_order_the_pass_between_earlier_and_later_submissions ... ok
      5 test backend_vulkan::render_submit::tests::commands_run_in_order_and_an_empty_pass_only_clears ... ok
      5 test backend_vulkan::render_submit::tests::every_compare_function_maps_to_its_own_value ... ok
      5 test backend_vulkan::render_submit::tests::the_viewport_is_flipped_and_covers_the_target ... ok
```
