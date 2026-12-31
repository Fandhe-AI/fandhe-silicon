# Metal の描画パイプラインの色の形式の指定（TASK-849）の所在と本リポの現状

Metal の背後実装の `create_render_pipeline_with_descriptor` は、色の添え物の形式を記述子の値で指定する。その試験の入力と名前、流し方を置く。
spec の本文は転記しない（[spec-confidentiality](../.claude/rules/spec-confidentiality.md)）。
関連の頁は [metal-render-pipeline](./metal-render-pipeline.md)・[metal-render-submit](./metal-render-submit.md)・[metal-target-copy](./metal-target-copy.md)・[render-pipeline-descriptor](./render-pipeline-descriptor.md)。

## 記録の所在

private spec 側の記録に従う（TASK-849。ポインタのみ）。

## 所在

| 項目 | 場所 |
| ---- | ---- |
| 口 | `crates/contract/src/backend_metal.rs` の `MetalDevice` の `GraphicsOps::create_render_pipeline_with_descriptor` |
| 記述子の照らし（device に触らない） | `crates/contract/src/backend_metal/render_descriptor.rs` の `render_descriptor_plan`。受ける色の形式は `Rgba8Unorm`・`Bgra8Unorm`・`Rgba32Float` |
| 照らしの単体試験（device に触らない） | 同じファイルの `tests` |
| device の要る試験 | `backend_metal.rs` の `imp::render_submit_device_tests::color_formats`（12 本。全部 `#[ignore]`） |

## 描いて読み戻す試験の入力

大きさはどれも 64×64 と 1280×720。大きさごとに別の描画先で 2 回流し、2 回の読み戻しがバイトで一致することも照らす。読み戻しは `copy_target_to_buffer` で、バッファの位置 0 へ写す。

- 「三角形」の試験は、画面全体を覆う三角形（clip 座標の `(-1, -1)`・`(3, -1)`・`(-1, 3)`。`z` は 0、`w` は 1）を、記述子で作ったパイプラインで 3 頂点の `draw` で描く。色はフラグメント関数の定数
- 「消去」の試験は、何も描かずに `create_render_encoder_with_depth` の消去の色に同じ値を渡して投入する（深度は `Depth32Float`）

色の値は R・G・B・A の順。

| 試験 | 形式 | 描き方 | 色の値 | 比べ方 |
| ---- | ---- | ------ | ------ | ------ |
| `a_bgra8_pipeline_paints_the_given_color` | `Bgra8Unorm` | 三角形 | `51/255`・`102/255`・`204/255`・`255/255` | 期待は B・G・R・A の順の `204, 102, 51, 255` を全画素に並べた画像。`compare_pixels` と `T3` |
| `a_bgra8_target_takes_the_given_clear_color` | `Bgra8Unorm` | 消去 | 同上 | 同上 |
| `an_rgba32float_pipeline_paints_the_given_color` | `Rgba32Float` | 三角形 | `0.0`・`0.25`・`0.5`・`1.0` | 1 画素 16 バイトを `f32::from_le_bytes` で 4 値にし、`compare_f32` と `T1` |
| `an_rgba32float_target_takes_the_given_clear_color` | `Rgba32Float` | 消去 | 同上 | 同上 |
| `an_rgba32float_pipeline_keeps_values_below_zero_and_above_one` | `Rgba32Float` | 三角形 | `-2.0`・`1.5`・`4.0`・`1.0` | 同上 |
| `an_rgba32float_target_keeps_clear_values_below_zero_and_above_one` | `Rgba32Float` | 消去 | 同上 | 同上 |

名前が `_below_zero_and_above_one` で終わる 2 本は、0 未満と 1 を超える成分を持つ色を入力にして、読み戻した値が入力と一致することを確かめる。

## 拒否の試験の入力

記述子の作成を拒む試験は、拒否の前後でパイプラインの表の件数と次の番号が変わらないことも照らす。

| 試験 | 入力 | 照らす値 |
| ---- | ---- | -------- |
| `an_rgba8_pipeline_is_refused_on_other_color_formats` | `create_render_pipeline` で作った `Rgba8Unorm` のパイプラインを、64×64 の `Bgra8Unorm`・`Rgba32Float` の描画先の記録先で `draw`・`draw_ex` | `InvalidArgument`。文は `draw: ` か `draw_ex: ` で始まり、`pipeline Rgba8Unorm` と `recording <形式名>` を含む。描画は記録されない。同じ記録先で、形式の合うパイプラインの `draw` は 1 件記録できる |
| `unaccepted_descriptor_values_are_unsupported` | 色の出力が `R8Unorm`・`Rgba16Float`・0 個・2 個・`write_mask` が `RED`。ほかに、`vertex.buffers` が 1 個、深度あり、`multisample.count` が 4、`primitive.unclipped_depth` が `true` | `Unsupported`（`op` は `create_render_pipeline_with_descriptor`、`backend` は `Metal`）。変えていない記述子は作れる |
| `invalid_color_targets_are_invalid_arguments` | 色の出力が `Depth32Float`。`Rgba8Uint` に `blend` | `InvalidArgument` |
| `a_layout_of_another_device_is_a_device_mismatch` | 別の device の配置 | `DeviceMismatch` |
| `a_format_that_cannot_be_an_attachment_reports_its_key` | 色の出力が `R8Snorm` | `CapabilityInsufficient` で、`feature` は `texformat:R8Snorm` |
| `incomplete_or_blended_descriptors_are_errors` | `layout` が `None`、頂点の入口の名前が `None`、フラグメントの入口の名前が `None`、`Rgba8Unorm` に `blend` | 作成が誤りを返す |

## 確かめ方

device に触らない照らしの単体試験（macOS 以外でも流れる）:

```bash
cargo test -p fandhe-silicon-contract --features backend-metal,graphics --lib render_descriptor
```

device の要る 12 本（macOS と Metal の device が要る）:

```bash
cargo test -p fandhe-silicon-contract --features backend-metal,graphics,native-blocking-wait,test-support --lib -- --ignored --test-threads=1 render_submit_device_tests::color_formats
```

要る feature は 4 つ。`backend-metal` は `backend_metal` の module、`graphics` と `native-blocking-wait` は `render_submit_device_tests`、`test-support` は `color_formats` の `cfg` が求める。足りないと、試験は対象にならず 0 件になる。
Metal の device で流す手順は [metal-run-procedure](./metal-run-procedure.md)。
