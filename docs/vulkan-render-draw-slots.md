# Vulkan の背後実装の描画の slots の照らし（TASK-450）

描画の記録が、使う slot とパイプラインの `BindingLayout` の `slots` を照らす形を置く。
記録の本体と全体の照らす順は [vulkan-render-encoder](./vulkan-render-encoder.md) にある。
記録の所在は `docs/spec/05-tasks.md` の TASK-450（ポインタのみ）。spec の本文は転記しない（[spec-confidentiality](../.claude/rules/spec-confidentiality.md)）。

## 照らしの関数

所在は `crates/contract/src/backend_vulkan/render_encoder.rs` の `check_draw_layout(op, layout_slots, constant_slots)`。device にも Vulkan の API にも触れず、副作用が無い。

使う slot の列は、頂点バッファの slot（0）の後に、渡した定数の slot を引数の順に並べたもの。次の順に当て、最初に当たった原因だけを `InvalidArgument` で返す。

| 順 | 原因 | 文 |
| -- | ---- | -- |
| 1 | 使う列に同じ番号が 2 回ある（2 回目に出た番号） | `{op}: duplicate slot in draw: {slot}` |
| 2 | 使う slot が `layout_slots` に無い（使う列の順で最初） | `{op}: slot {slot} is not in the binding layout` |
| 3 | `layout_slots` にあって使わない slot（`layout_slots` の順で最初） | `{op}: slot {slot} of the binding layout is not used by the draw` |

定数の slot の重なりは、先に定数の形の照らし（`join_constants`）が断るので、描画の記録からは 1 行目に届かない。

## 呼ぶ場所

`record_draw` は、描画のパイプラインの表の項目から作成時の `slots` を複製し（錠は値を取り出す間だけ）、定数の形の照らしの直後、定数の合計と頂点の数の照らしの前に `check_draw_layout` を呼ぶ。拒んだときは何も覚えず、記録先は使える。

## 単体試験

```bash
cargo test -p fandhe-silicon-contract --features backend-vulkan,graphics --lib backend_vulkan::render_encoder::tests::layout_
```

| 試験 | 確かめること |
| ---- | ------------ |
| `layout_accepts_matching_slots` | 一致する形が通る |
| `layout_rejects_a_used_slot_missing_from_the_layout` | 配置に無い slot（使う列の順で最初）と、配置に slot 0 が無い形 |
| `layout_rejects_a_layout_slot_the_draw_does_not_use` | 使わない slot（`slots` の順で最初） |
| `layout_rejects_a_duplicate_used_slot` | 定数どうしと、頂点バッファの slot と定数の slot 0 の重なり |
| `layout_reports_the_first_cause` | 複数に当たるとき、上の順で最初の原因 |
| `layout_messages_start_with_the_operation_name` | `draw`・`draw_ex` で文が操作の名前で始まる |

## device の要る試験

どれも `#[ignore = "requires a Vulkan device"]` を持つ。

```bash
cargo test -p fandhe-silicon-contract --features backend-vulkan,graphics,fault-injection --lib backend_vulkan::render_encoder::device_tests -- --ignored --test-threads=1
cargo test -p fandhe-silicon-contract --features backend-vulkan,graphics,native-blocking-wait,fault-injection --lib backend_vulkan::target_copy::device_tests -- --ignored --test-threads=1
```

| 試験 | 確かめること |
| ---- | ------------ |
| `draws_that_do_not_match_the_layout_record_nothing` | 深度なしと深度つきで、配置に無い slot と、配置にあって使わない slot を断る。何も覚えず、同じ記録先へ続けて描ける |
| `the_layout_check_comes_after_the_constants_and_before_the_sizes` | 用途・定数の形・定数の合計の照らしは `slots` より先に当たり、`slots` は定数の不足・頂点の数・深度の有無の照らしより先に当たる |
| `constants_fill_the_push_constant_range_but_do_not_exceed_it` | 2 つの slot の定数の合計が 64 バイトちょうどなら記録し、68 バイトなら断って覚えない |
| `constants_split_over_two_slots_draw_the_same_image` | 64 バイトの定数を 2 つの slot に分けて slot の降順の引数で渡した画像が、1 つで渡した画像と同じ |
