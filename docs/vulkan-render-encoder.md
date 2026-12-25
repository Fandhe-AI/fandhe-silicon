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
- 記録先は描画先の寿命を延ばさない。`destroy_offscreen_target` は、記録先が指す描画先もその場で解放する

## 記録先の破棄

- 記録先を捨てると、その記録先の項目が表から外れる（`RenderEncoder` の `Drop` が `OpenRenderEncoders::close` を呼ぶ）。`submit_render` に渡した記録先も、`Unsupported` を返すときに破棄され、項目が外れる
- 項目を外した後の識別子は使い回さない
- 記録先の表の錠は、項目の挿入と削除の間だけ取る。取る間は、ほかの錠を取らず、記録先を破棄しない。作成は、描画先の表の錠を放してから記録先の表の錠を取る
- 項目は Vulkan の handle を持たない。device を先に破棄した後の記録先の破棄は、表の項目を外すだけ

## 使う操作

`draw`・`draw_ex` は引数を照らして、記録先に描画を覚える。描画の下位の API は呼ばない（ロストの確認は fence の状態を取得することがある）。`submit_render` などの、記録先を受けるほかの操作は、引数を見ずに `Unsupported { op: <メソッド名>, backend: Vulkan }` を返す。描画パスを始める Vulkan の命令と描画の命令は、どこからも呼ばれない。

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

描画先の表が大きさと深度の設定を返すことは、`backend_vulkan::graphics` の `created_targets_enter_the_table_with_consecutive_ids` が見る。

## device の要る試験

```bash
cargo test -p fandhe-silicon-contract --features backend-vulkan,graphics,fault-injection --lib backend_vulkan::render_encoder::device_tests -- --ignored --test-threads=1
```

`#[ignore]` の付いた 8 本。どれも公開の口から記録先を作り、画素は見ない。

| 試験 | 確かめること |
| ---- | ------------ |
| `both_entry_points_record_their_targets_and_clear_values` | 2 つの口の記録先が識別子 1・2 と device の識別子・世代を持ち、表の内容が渡した描画先・消去の値・深度の設定と同じ。捨てるごとに表の項目が 1 つずつ減る |
| `rejected_encoders_hold_the_value_and_take_no_id` | 別の device・破棄した描画先・種類の違い・大きさの違い・0〜1 を外れた深度の消去の値で、記録先が識別子 0 と拒否の値を持ち、表が空のまま。その後に作る記録先の識別子は 1。識別子が尽きたら `BackendFailure` で、表に足さない |
| `an_open_encoder_does_not_keep_its_target` | 記録先を残したまま描画先を破棄できる。`submit_render` は `Unsupported` で、渡した記録先は表に残らない。device を先に破棄した後に記録先を捨てられる |
| `after_a_simulated_loss_both_entry_points_hold_device_lost` | 模擬のロストの後は、2 つの口とも `DeviceLost` を持つ記録先を返し、表に足さない（feature `fault-injection`） |
| `draw_and_draw_ex_record_in_call_order` | `draw`・`draw_ex` が、呼んだ順に、パイプライン・頂点バッファ・頂点の数・定数を記録先に覚える |
| `rejected_draws_record_nothing_and_leave_the_encoder_usable` | 別の device の値・拒否の値を持つ記録先・表に無い値・世代の違うバッファ・用途・定数・頂点の数・深度の有無の違いで失敗し、何も覚えず、記録先は使える。前の照らしの失敗が先に返る |
| `draw_stops_at_the_vertex_buffer_capacity_of_a_pipeline` | 1 つのパイプラインが使う別々の頂点バッファが上限を超えると `CapacityExceeded`。使っている組は足せる |
| `after_a_simulated_loss_draw_and_draw_ex_return_device_lost` | 模擬のロストの後は、`draw`・`draw_ex` が `DeviceLost` を返し、何も覚えない（feature `fault-injection`） |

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
