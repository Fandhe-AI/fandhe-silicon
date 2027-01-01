# Vulkan の背後実装の描画の記録先の作成（TASK-872）の所在と本リポの現状

Vulkan の背後実装の `GraphicsOps::create_render_encoder`・`create_render_encoder_with_depth` は、描画先を照らし、記録先の内容を device の表に入れて `RenderEncoder` を返す。その所在と、コードと試験が示す動きを置く。
spec の本文は転記しない（[spec-confidentiality](../.claude/rules/spec-confidentiality.md)）。

## 記録の所在

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-872。ポインタのみ）。

## 所在

| 項目 | 事実 |
| ---- | ---- |
| 口 | `crates/contract/src/backend_vulkan/graphics.rs` の `impl GraphicsOps for VulkanDevice` |
| 本体 | `crates/contract/src/backend_vulkan/render_encoder.rs` の `make_render_encoder`。照らしは `plan_record`。`unsafe` は無い |
| 記録先の表 | 同じファイルの `OpenRenderEncoders`。`VulkanDevice` の欄 `renders` に `Arc` で置き、専用の錠を持つ。記録先も `Arc` の複製を、破棄の hook として持つ |
| 描画先の大きさと深度の設定 | `graphics.rs` の `TargetTable::facts`。描画先を作ったときに表へ入れた値 |

## 照らす順と返す値

2 つの口は同じ順で照らし、最初に当たった値を返す記録先に持たせる。呼び出しは panic しない。

| 順 | 照らすこと | 記録先が持つ値 |
| -- | ---------- | -------------- |
| 1 | device のロスト | `DeviceLost`（呼んだ時点の世代） |
| 2 | 渡した描画先のどれかの device の識別子が違う | `DeviceMismatch` |
| 3 | 色、深度の順に、世代と識別子の組が描画先の表に無い | `InvalidArgument` |
| 4 | 色の側が深度の描画先 | `InvalidArgument` |
| 5 | 深度の側が深度の描画先でない | `InvalidArgument` |
| 6 | 色と深度の幅か高さが違う | `InvalidArgument` |
| 7 | 深度の描画先の `DepthConfig::clear_value` が 0 以上 1 以下でない（NaN を含む） | `InvalidArgument` |
| 8 | 記録先の識別子が尽きた | `BackendFailure` |

- 3〜6 は、同じ描画先を色と深度の両方に渡す形も拒む（4 か 5 に当たる）
- 拒んだときは表を変えず、識別子も払い出さない。返す記録先の識別子は 0
- 消去の色は照らさない

## 作る記録先

| 項目 | `create_render_encoder` | `create_render_encoder_with_depth` |
| ---- | ----------------------- | ---------------------------------- |
| 消去の色 | `[0.02, 0.02, 0.03, 1.0]` | 引数 `clear_color` |
| 深度の設定 | 無し | 深度の描画先を作ったときの `DepthConfig` |
| 描画先 | 色の世代と識別子 | 色と深度の世代と識別子 |

- 識別子は device ごとに 1 から増え、再利用しない
- Vulkan の command buffer は作らず、描画の下位の API を呼ばない（ロストの確認は fence の状態を取得することがある）
- 記録先は描画先の寿命を延ばさない。`destroy_offscreen_target` は、記録先が指すだけの描画先は待たずに解放する（投入が使っている描画先の扱いは [vulkan-render-submit.md](vulkan-render-submit.md)）

## 記録先の破棄

- 記録先を捨てると、その記録先の項目が表から外れる（`RenderEncoder` の `Drop` が `OpenRenderEncoders::close` を呼ぶ）。`submit_render` に渡した記録先も、成否によらず破棄され、項目が外れる
- 項目を外した後の識別子は使い回さない
- 記録先の表の錠は、項目の挿入と削除の間だけ取る。取る間は、ほかの錠を取らず、記録先を破棄しない。作成は、描画先の表の錠を放してから記録先の表の錠を取る
- 項目は Vulkan の handle を持たない。device を先に破棄した後の記録先の破棄は、表の項目を外すだけ

## 使う操作

`draw`・`draw_ex` は引数を照らして、記録先に描画を覚える（次の節）。描画の下位の API は呼ばない（ロストの確認と、上限に当たったときの回収は、fence の状態を取得することがある）。`submit_render` は記録を投入する（[vulkan-render-submit.md](vulkan-render-submit.md)）。記録先を受けるほかの操作は、引数を見ずに `Unsupported { op: <メソッド名>, backend: Vulkan }` を返す。

## 描画の記録（TASK-873）

`draw_ex` は、インデックスなしの描画 1 回分（パイプライン・頂点バッファ・頂点の数・頂点の段の定数）を記録先の項目に足して `Ok(())` を返す。描画の下位の API は呼ばない（1 行目のロストの確認と、16 行目の上限に当たったときの回収は、fence の状態を取得することがある）。`draw` は定数なしの `draw_ex` と同じ。1 つの記録先に何回でも足せる。記録先が表から外れると、描画の内容も消える。

照らす順と返す値。上の行から順に照らし、当たった行の値を返す。`op` は `draw` か `draw_ex`。失敗したときは何も覚えず、記録先は使える。

| 順 | 照らすもの | 返す値 |
| -- | ---------- | ------ |
| 1 | device のロストの後 | `DeviceLost { generation }` |
| 2 | 契約の crate の単体試験のほかのビルド | `Unsupported { op, backend: Vulkan }` |
| 3 | 記録先・パイプライン・頂点バッファの device の識別子 | `DeviceMismatch` |
| 4 | 記録先が持つ拒否の値 | その値 |
| 5 | 記録先が表に無い | `InvalidArgument` |
| 6 | パイプラインが描画の表に無い | `InvalidArgument` |
| 7 | 頂点バッファの世代・表・大きさ（解放済みを含む） | `InvalidArgument` |
| 8 | 頂点バッファの用途に `STORAGE` が無い | `InvalidArgument` |
| 9 | 定数を渡した順に 1 件ずつ。`slot` が 30 を超える・0・前の件と同じ・長さ 0・長さが 4 の倍数でない | `InvalidArgument` |
| 10 | 定数の長さの合計が 64 バイトを超える | `InvalidArgument` |
| 11 | 頂点バッファの slot 0 と渡した定数の `slot` が、`BindingLayout` の `slots` と合わない | `InvalidArgument` |
| 12 | 定数の合計が、シェーダーの使うバイト数より少ない | `InvalidArgument` |
| 13 | 頂点の数 × 1 頂点について読むバイト数が、頂点バッファの長さを超える | `InvalidArgument` |
| 14 | 色の描画先の形式が `Rgba8Unorm` でない | `InvalidArgument` |
| 15 | 深度の描画先の有無が、パイプラインの深度の有無と違う | `InvalidArgument` |
| 16 | 開いている全部の記録先と終わっていない投入で、そのパイプラインが使う別々の頂点バッファが 32 を超える | `CapacityExceeded { op, backend: Vulkan, capacity: 32 }` |

- 定数は `slot` の昇順に並べて連結し、push constant の offset 0 からの値として持つ。`slots` との照らしは [vulkan-render-draw-slots](vulkan-render-draw-slots.md) を参照。
- 固定のシェーダーは頂点の番号の範囲を自分で照らさないので、13 行目が、頂点バッファを超える読みを止める。1 頂点について読むバイト数は、門の表の行が持つ（[vulkan-render-pipeline.md](vulkan-render-pipeline.md)）。
- 16 行目は、使っている組をもう一度描くときは当たらない。当たるときは、終わった投入を回収して 1 回だけ数え直す（[vulkan-render-submit.md](vulkan-render-submit.md)）。この回収は fence の状態を取得し、ロストを観測したら、`CapacityExceeded` ではなく `DeviceLost { generation }` を返す。
- 描画の後に頂点バッファを解放しても、記録は残る。

## device に触らない試験

```bash
cargo test -p fandhe-silicon-contract --features backend-vulkan,graphics --lib backend_vulkan::render_encoder
```

| 試験 | 確かめること |
| ---- | ------------ |
| `a_plan_holds_the_targets_the_clear_color_and_the_depth_config` | 色だけと、深度つきの記録先の内容 |
| `a_target_of_another_device_is_rejected_before_any_lookup` | 別の device の描画先は、どちらの側でも、表を引かずに `DeviceMismatch` |
| `an_unknown_target_names_its_side_color_first` | 識別子か世代が違う描画先は、色、深度の順に当たり、文がその側を名指す |
| `a_target_of_the_wrong_kind_is_rejected_on_either_side` | 種類の違う描画先と、同じ描画先を両方に渡す形 |
| `targets_that_differ_in_width_or_height_are_rejected` | 幅だけ・高さだけが違う組 |
| `a_depth_clear_value_outside_zero_to_one_is_rejected` | 0・1・-0.0 は通り、範囲のすぐ外・無限大・NaN は `InvalidArgument` |
| `the_table_issues_ids_from_one_and_never_wraps` | 識別子が 1 から続き、尽きたら表を変えずに `None` |
| `a_dropped_encoder_leaves_the_table` | 捨てた記録先の項目だけが外れ、識別子を使い回さない。hook を外した記録先の項目は残る。表の持ち主を先に手放した後の記録先の破棄も通る |
| `constants_are_joined_in_slot_order` | 定数を `slot` の昇順に連結した値と長さ |
| `malformed_constants_are_rejected_in_argument_order` | 定数の形の 8 通りの拒否の文と、当たる順 |
| `vertex_count_and_constant_bytes_are_bounded_by_the_shader` | 定数の不足と、頂点の数の上端（長さちょうどは通り、1 バイト足りなければ断る） |
| `the_target_formats_must_match_the_pipeline` | 色の形式と深度の有無の違いの拒否 |
| `the_vertex_buffer_needs_the_storage_usage` | `STORAGE` の無い用途の拒否 |
| `a_pipeline_holds_at_most_the_capacity_of_vertex_buffers` | 上限を記録先をまたいで数えること・使っている組は足せること・記録先が外れると数が消えること |
| `the_capacity_counts_the_buffers_of_unfinished_submissions` | 終わっていない投入の頂点バッファも上限に数えること・記録先と投入の両方にある頂点バッファは 1 つと数えること |

描画先の表が大きさと深度の設定を返すことは、`backend_vulkan::graphics` の `created_targets_enter_the_table_with_consecutive_ids` が見る。

## device の要る試験

```bash
cargo test -p fandhe-silicon-contract --features backend-vulkan,graphics,fault-injection --lib backend_vulkan::render_encoder::device_tests -- --ignored --test-threads=1
```

`#[ignore]` の付いた 15 本。どれも公開の口から記録先を作り、画素は見ない。下の表に無い 3 本は [vulkan-render-draw-slots](vulkan-render-draw-slots.md) にある。

| 試験 | 確かめること |
| ---- | ------------ |
| `both_entry_points_record_their_targets_and_clear_values` | 2 つの口の記録先が識別子 1・2 と device の識別子・世代を持ち、表の内容が渡した描画先・消去の値・深度の設定と同じ。捨てるごとに表の項目が 1 つずつ減る |
| `rejected_encoders_hold_the_value_and_take_no_id` | 別の device・破棄した描画先・種類の違い・大きさの違い・0〜1 を外れた深度の消去の値で、記録先が識別子 0 と拒否の値を持ち、表が空のまま。その後に作る記録先の識別子は 1。識別子が尽きたら `BackendFailure` で、表に足さない |
| `an_open_encoder_does_not_keep_its_target` | 記録先を残したまま描画先を破棄できる。破棄した描画先の記録先の `submit_render` は `InvalidArgument` で、渡した記録先は表に残らない。device を先に破棄した後に記録先を捨てられる |
| `after_a_simulated_loss_both_entry_points_hold_device_lost` | 模擬のロストの後は、2 つの口とも `DeviceLost` を持つ記録先を返し、表に足さない（feature `fault-injection`） |
| `draw_and_draw_ex_record_in_call_order` | `draw`・`draw_ex` が、呼んだ順に、パイプライン・頂点バッファ・頂点の数・定数を記録先に覚える |
| `rejected_draws_record_nothing_and_leave_the_encoder_usable` | 別の device の値・拒否の値を持つ記録先・表に無い値・世代の違うバッファ・用途・定数・`slots` との違い・頂点の数・深度の有無の違いで失敗し、何も覚えず、記録先は使える。前の照らしの失敗が先に返る |
| `draw_stops_at_the_vertex_buffer_capacity_of_a_pipeline` | 1 つのパイプラインが使う別々の頂点バッファが上限を超えると `CapacityExceeded`。使っている組は足せる |
| `after_a_simulated_loss_draw_and_draw_ex_return_device_lost` | 模擬のロストの後は、`draw`・`draw_ex` が `DeviceLost` を返し、何も覚えない（feature `fault-injection`） |
| `a_recorded_draw_survives_freeing_its_vertex_buffer` | 描画の後に頂点バッファを解放しても、覚えた内容は残る |
| `draw_checks_the_constants_and_the_color_format_in_order` | 解放済みのバッファ、定数の形と長さの超過、色の描画先の形式の違い、深度を持たないパイプラインを深度つきの記録先に渡す形と、それらが当たる順。何も覚えない |
| `a_pipeline_capacity_is_shared_by_open_encoders` | 上限を開いた記録先をまたいで数え、記録先を捨てると数が減る。深度の違いは上限より先に返る |
| `a_loss_seen_by_the_capacity_reclaim_returns_device_lost` | 上限に当たったときの回収が fence の状態の取得でロストを観測したら、`draw` は `DeviceLost` を返し、何も足さない（ロストは、試験のビルドだけの結果コードの差し込みで作る） |

公開の口の製品のビルドでの値は、`crates/contract/tests/backend_vulkan_render_pipeline.rs` の `draws_are_unsupported_outside_unit_tests`（`draw`・`draw_ex` が `Unsupported`）と `a_draw_after_the_loss_returns_device_lost`（模擬のロストの後は `DeviceLost`。feature `fault-injection`）が見る。門の分岐の位置は `tests/backend_vulkan_render_pipeline_gate.rs` の `draw_recording_gate_precedes_every_lookup` が見る。

## 完了の条件の確かめ（6/6）

時点のコミット: `861412c0`。

| # | 確かめる項目 | 方法 | 結果 |
| - | ------------ | ---- | ---- |
| (1) | 2/6 の squash と PR が、時点のコミットの祖先にある | `git merge-base --is-ancestor` と `gh pr view` | 終了コード 0。PR #23063 は `MERGED` で、squash は `f85ee11f`（出力 (1)） |
| (2) | 記録先の device に触らない試験が通り、device の要る試験は `ignored` になる | `--lib backend_vulkan::render_encoder`（feature `fault-injection` の有無の 2 通り） | どちらも 8 passed・0 failed。ignored は、有りが 4、無しが 3。終了コード 0（出力 (2)） |
| (3) | `unsafe` の個数の試験が通る | `--test backend_vulkan_unsafe_count --test common_unsafe_count_samples` | 1 passed と 16 passed。0 failed・終了コード 0（出力 (3)） |
| (4) | 2/6 の差に、`.rs` の `unsafe` の行の増減と、依存・CI の変更が無い | `git show` | `unsafe` の行は 0。対象のファイルは 0 件（出力 (4)） |
| (5) | 2/6 を含む main の push の CI が通り、ubuntu のログに 8 本の行がある | `gh run view` と `gh api` | run `51736565602`（headSha `f85ee11f`）は `success`。8 本はどれも `ok`（出力 (5)） |

出力 (1):

```text
$ git merge-base --is-ancestor f85ee11f 861412c0; echo $?
0
$ gh pr view 23063 -R Fandhe-AI/fandhe-silicon --json state,mergeCommit
{"mergeCommit":{"oid":"f85ee11f26a846b6b6bf40d263af6e54af3fcaee"},"state":"MERGED"}
```

出力 (2)。試験の実行は結果の行だけを引く。

```text
$ cargo test -p fandhe-silicon-contract --features backend-vulkan,graphics,fault-injection --lib backend_vulkan::render_encoder
running 12 tests
test result: ok. 8 passed; 0 failed; 4 ignored; 0 measured; 538 filtered out
$ cargo test -p fandhe-silicon-contract --features backend-vulkan,graphics --lib backend_vulkan::render_encoder
running 11 tests
test result: ok. 8 passed; 0 failed; 3 ignored; 0 measured; 501 filtered out
```

出力 (3):

```text
$ cargo test -p fandhe-silicon-contract --test backend_vulkan_unsafe_count --test common_unsafe_count_samples
running 1 test
test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out
running 16 tests
test result: ok. 16 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out
```

出力 (4)。`grep -c` は 0 件のとき終了コード 1 を返す。2 つ目のコマンドは何も出力しない。

```text
$ git show -U0 --format= f85ee11f -- '*.rs' | grep '^[+-]' | grep -v -e '^+++' -e '^---' | grep -c '\bunsafe\b'
0
$ git show --name-only --format= f85ee11f -- '*Cargo.toml' '*Cargo.lock' deps-approved.toml .github
```

出力 (5)。ログは試験の行だけを引いて数える（件数の前の空白は詰めて載せる）。`159940218173` は `make verify (fmt + clippy + test)`。

```text
$ gh run view 51736565602 -R Fandhe-AI/fandhe-silicon --json headSha,conclusion,event,headBranch
{"conclusion":"success","event":"push","headBranch":"main","headSha":"f85ee11f26a846b6b6bf40d263af6e54af3fcaee"}
$ git merge-base --is-ancestor f85ee11f f85ee11f26a846b6b6bf40d263af6e54af3fcaee; echo $?
0
$ gh api --allow-escape-sequences repos/Fandhe-AI/fandhe-silicon/actions/jobs/159940218173/logs | grep -oE 'test backend_vulkan::render_encoder::tests::.*' | sort | uniq -c
5 test backend_vulkan::render_encoder::tests::a_depth_clear_value_outside_zero_to_one_is_rejected ... ok
5 test backend_vulkan::render_encoder::tests::a_dropped_encoder_leaves_the_table ... ok
5 test backend_vulkan::render_encoder::tests::a_plan_holds_the_targets_the_clear_color_and_the_depth_config ... ok
5 test backend_vulkan::render_encoder::tests::a_target_of_another_device_is_rejected_before_any_lookup ... ok
5 test backend_vulkan::render_encoder::tests::a_target_of_the_wrong_kind_is_rejected_on_either_side ... ok
5 test backend_vulkan::render_encoder::tests::an_unknown_target_names_its_side_color_first ... ok
5 test backend_vulkan::render_encoder::tests::targets_that_differ_in_width_or_height_are_rejected ... ok
5 test backend_vulkan::render_encoder::tests::the_table_issues_ids_from_one_and_never_wraps ... ok
```

## TASK-873 の完了の条件の確かめ（6/6）

時点のコミット: `d44b15de`。

| # | 確かめる項目 | 方法 | 結果 |
| - | ------------ | ---- | ---- |
| (1) | 2/6・3/6・4/6 の squash と PR が、時点のコミットの祖先にある | `git merge-base --is-ancestor` と `gh pr view` | どれも終了コード 0。PR #23106・#23113・#23154 は `MERGED` で、squash は `a91c463c`・`80f9d0c3`・`8034cc49`（出力 (1)） |
| (2) | 記録先の device に触らない試験が通り、device の要る試験は `ignored` になる | `--lib backend_vulkan::render_encoder`（feature `fault-injection` あり） | 14 passed・0 failed・11 ignored。終了コード 0（出力 (2)） |
| (3) | 描画のパイプラインの試験と、門の位置の試験が通る | `--lib backend_vulkan::render_pipeline` と `--test backend_vulkan_render_pipeline_gate` | 28 passed・0 failed・5 ignored と、3 passed。終了コード 0（出力 (3)） |
| (4) | `unsafe` の個数の試験が通る | `--test backend_vulkan_unsafe_count --test common_unsafe_count_samples` | 1 passed と 16 passed。0 failed・終了コード 0（出力 (4)） |
| (5) | 3 つの squash の差に、`.rs` の `unsafe` の行の増減と、依存・CI の変更が無い | `git show` | `unsafe` の行はどれも 0。対象のファイルは 0 件（出力 (5)） |
| (6) | 4/6 の squash を含む main の push の CI が通り、ubuntu のログに 14 本の行がある | `gh run view` と `gh api` | run `51893767141`（headSha `80eab7eb`）は `success`。14 本はどれも `ok`（出力 (6)） |

出力 (1):

```text
$ git merge-base --is-ancestor a91c463c d44b15de; echo $?
0
$ git merge-base --is-ancestor 80f9d0c3 d44b15de; echo $?
0
$ git merge-base --is-ancestor 8034cc49 d44b15de; echo $?
0
$ gh pr view 23106 -R Fandhe-AI/fandhe-silicon --json state,mergeCommit
{"mergeCommit":{"oid":"a91c463c86f6906f2d39766a6eaea080910a548a"},"state":"MERGED"}
$ gh pr view 23113 -R Fandhe-AI/fandhe-silicon --json state,mergeCommit
{"mergeCommit":{"oid":"80f9d0c3c487eca3c6d6fe87f1975d7861f61e8d"},"state":"MERGED"}
$ gh pr view 23154 -R Fandhe-AI/fandhe-silicon --json state,mergeCommit
{"mergeCommit":{"oid":"8034cc492ccd2675904ffd5b5ffee9e60788809c"},"state":"MERGED"}
```

出力 (2)。試験の実行は結果の行だけを引く。

```text
$ cargo test -p fandhe-silicon-contract --features backend-vulkan,graphics,fault-injection --lib backend_vulkan::render_encoder
running 25 tests
test result: ok. 14 passed; 0 failed; 11 ignored; 0 measured; 554 filtered out
```

出力 (3):

```text
$ cargo test -p fandhe-silicon-contract --features backend-vulkan,graphics,fault-injection --lib backend_vulkan::render_pipeline
running 33 tests
test result: ok. 28 passed; 0 failed; 5 ignored; 0 measured; 546 filtered out
$ cargo test -p fandhe-silicon-contract --features backend-vulkan,graphics,fault-injection --test backend_vulkan_render_pipeline_gate
running 3 tests
test result: ok. 3 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out
```

出力 (4):

```text
$ cargo test -p fandhe-silicon-contract --test backend_vulkan_unsafe_count --test common_unsafe_count_samples
running 1 test
test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out
running 16 tests
test result: ok. 16 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out
```

出力 (5)。`grep -c` は 0 件のとき終了コード 1 を返す。`git show --name-only` のコマンドは何も出力しない。

```text
$ git show -U0 --format= a91c463c -- '*.rs' | grep '^[+-]' | grep -v -e '^+++' -e '^---' | grep -c '\bunsafe\b'
0
$ git show --name-only --format= a91c463c -- '*Cargo.toml' '*Cargo.lock' deps-approved.toml .github
$ git show -U0 --format= 80f9d0c3 -- '*.rs' | grep '^[+-]' | grep -v -e '^+++' -e '^---' | grep -c '\bunsafe\b'
0
$ git show --name-only --format= 80f9d0c3 -- '*Cargo.toml' '*Cargo.lock' deps-approved.toml .github
$ git show -U0 --format= 8034cc49 -- '*.rs' | grep '^[+-]' | grep -v -e '^+++' -e '^---' | grep -c '\bunsafe\b'
0
$ git show --name-only --format= 8034cc49 -- '*Cargo.toml' '*Cargo.lock' deps-approved.toml .github
```

出力 (6)。ログは試験の行だけを引いて数える（件数の前の空白は詰めて載せる）。`160444065305` は `make verify (fmt + clippy + test)`。

```text
$ gh run view 51893767141 -R Fandhe-AI/fandhe-silicon --json headSha,conclusion,event,headBranch
{"conclusion":"success","event":"push","headBranch":"main","headSha":"80eab7ebadaccb8a3719b87812d4805bb4e6ce01"}
$ git merge-base --is-ancestor 8034cc49 80eab7ebadaccb8a3719b87812d4805bb4e6ce01; echo $?
0
$ gh api --allow-escape-sequences repos/Fandhe-AI/fandhe-silicon/actions/jobs/160444065305/logs | grep -oE 'test backend_vulkan::render_encoder::tests::.*' | sort | uniq -c
5 test backend_vulkan::render_encoder::tests::a_depth_clear_value_outside_zero_to_one_is_rejected ... ok
5 test backend_vulkan::render_encoder::tests::a_dropped_encoder_leaves_the_table ... ok
5 test backend_vulkan::render_encoder::tests::a_pipeline_holds_at_most_the_capacity_of_vertex_buffers ... ok
5 test backend_vulkan::render_encoder::tests::a_plan_holds_the_targets_the_clear_color_and_the_depth_config ... ok
5 test backend_vulkan::render_encoder::tests::a_target_of_another_device_is_rejected_before_any_lookup ... ok
5 test backend_vulkan::render_encoder::tests::a_target_of_the_wrong_kind_is_rejected_on_either_side ... ok
5 test backend_vulkan::render_encoder::tests::an_unknown_target_names_its_side_color_first ... ok
5 test backend_vulkan::render_encoder::tests::constants_are_joined_in_slot_order ... ok
5 test backend_vulkan::render_encoder::tests::malformed_constants_are_rejected_in_argument_order ... ok
5 test backend_vulkan::render_encoder::tests::targets_that_differ_in_width_or_height_are_rejected ... ok
5 test backend_vulkan::render_encoder::tests::the_table_issues_ids_from_one_and_never_wraps ... ok
5 test backend_vulkan::render_encoder::tests::the_target_formats_must_match_the_pipeline ... ok
5 test backend_vulkan::render_encoder::tests::the_vertex_buffer_needs_the_storage_usage ... ok
5 test backend_vulkan::render_encoder::tests::vertex_count_and_constant_bytes_are_bounded_by_the_shader ... ok
```
