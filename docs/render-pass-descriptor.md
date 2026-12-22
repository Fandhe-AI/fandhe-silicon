# 描画パスの記述子の型（TASK-2251）

## 記録の所在

private spec 側の記録に従う（ポインタのみ）。TASK-2251。

## 所在

- 実装: `crates/core/src/graphics/render_pass_desc.rs`
- 検査の実装: `crates/core/src/graphics/render_pass_check.rs`
- 公開のパス: `fandhe_silicon_core::graphics::{LoadOp, StoreOp, Operations, Color, AttachmentSource, ColorAttachment, DepthAttachment, StencilAttachment, RenderPassTimestampWrites, RenderPassDescriptor}`（feature `graphics` の裏。`graphics` モジュールは [graphics-types.md](graphics-types.md)）

## 型

値は検査せずに保持する。

| 型 | 中身 |
| -- | ---- |
| `LoadOp<V>` | `Clear(V)`・`Load`・`DontCare`。`#[non_exhaustive]`。既定は `Clear(V::default())` |
| `StoreOp` | `Store`・`Discard`。`#[non_exhaustive]`。既定は `Store` |
| `Operations<V>` | `load`・`store` の公開の欄。既定は両方の既定 |
| `Color` | `r`・`g`・`b`・`a` の `f64` の公開の欄。既定は全部 0 |
| `AttachmentSource<'a>` | `RenderTarget(&RenderTargetHandle)`・`TextureView(&TextureView)`。`#[non_exhaustive]` |
| `ColorAttachment<'a>` | `source`・`depth_slice`・`resolve_target`・`ops`。`new(source)` は `depth_slice` と `resolve_target` が `None`、`ops` が既定 |
| `DepthAttachment<'a>` | `source`・`depth_ops`。`new(source)` は `depth_ops` が `Some` の既定 |
| `StencilAttachment<'a>` | `source`・`stencil_ops`。`new(source)` は `stencil_ops` が `Some` の既定 |
| `RenderPassTimestampWrites<'a>` | `query_set`・`beginning_index`・`end_index`。`new(query_set)` は添字が両方 `None` |
| `RenderPassDescriptor<'a>` | `color_attachments`・`depth_attachment`・`stencil_attachment`・`occlusion_query_set`・`timestamp_writes`・`view_mask`。`new(color_attachments)` は残りが `None` |

- `ColorAttachment` から `RenderPassDescriptor` までの 5 型は `#[non_exhaustive]` で、外の crate は `new` で作る。
- `LoadOp`・`StoreOp`・`Operations`・`Color` は `Debug`・`Clone`・`Copy`・`PartialEq`。handle を借りる型は `Debug`・`Clone`・`Copy`。

## 検査

`check_render_pass_descriptor(desc, limits, facts)` は、記述子の値を照らし、通れば `CheckedRenderPass` を返す。GPU にも device にも触れない。

- 公開のパス: `fandhe_silicon_core::graphics::{check_render_pass_descriptor, AttachmentResource, AttachmentRole, AttachmentFacts, RenderPassLimits, DepthStencilPlacement, CheckedRenderPass}`
- `facts` は呼ぶ側が渡す関数で、添付の欄の役割と対象を受け、`AttachmentFacts`（画像の鍵・形式・次元・用途・大きさ・mip・層・サンプル数・解決の可否）を返す。
- 呼ぶ順は、色（枠の順）、深度、ステンシル、解決先（枠の順）で、置いた添付ごとに 1 回。`None` の枠は呼ばない。`Err` はそのまま返し、以後は呼ばない。
- 上限は `RenderPassLimits`（色の添付の並びの長さと、色の添付の 1 サンプルあたりのバイト数の合計）。
- ロスト・別の device・表に無い handle と、`view_mask` の能力と上限は、呼ぶ側が先に照らす。

### 拒む場合

拒否は `InvalidArgument` で、当たる場合が複数あるときは下の表の上の行の 1 件だけを返す。文言は次の字句で始まる。

| 条件 | メッセージの先頭 |
| -------- | -------- |
| 色の添付の並び（空きの枠を含む）が上限より長い。`facts` は呼ばない | `too many color attachments` |
| 色と解決先の形式に色の面が無い。深度の欄の形式に深度の面が無い。ステンシルの欄の形式にステンシルの面が無い | `attachment format does not have the required aspect` |
| 描画先の用途を申告していない | `attachment does not declare the render attachment usage` |
| mip の数が 1 でない | `attachment view must have exactly one mip level` |
| `view_mask` が 0（`check_view_mask` の拒否） | `view mask must not be zero` |
| `view_mask` が無いのに層の数が 1 でない。`view_mask` があるのに 2 次元でない、層の数が最上位の view の位置 + 1 より小さい、最初の層と層の数の和が `u32` を超える | `attachment layer count does not match the render pass` |
| 3 次元の色の添付に `depth_slice` が無いか奥行き以上。3 次元でない添付に `depth_slice` がある。深度・ステンシル・解決先が 3 次元 | `depth_slice does not match the attachment` |
| 色も深度もステンシルも置いていない | `render pass has no attachment` |
| 色・深度・ステンシルの幅・高さ・サンプル数がそろわないか、0 がある | `attachments must have the same size and sample count` |
| 同じ画像の同じ mip で層（3 次元は `depth_slice`）が重なる。解決先も比べる。深度の欄とステンシルの欄の組は比べない | `attachments overlap` |
| 色の添付の形式の 1 画素のバイト数の合計が上限を超える | `color attachment bytes per sample exceed the limit` |
| 解決元が 1 サンプルか解決できない形式。解決先が 1 サンプルでない、形式か大きさが違う、解決元と同じ画像 | `resolve target does not match the color attachment` |
| 深度の `Clear` の値が 0 以上 1 以下でない（NaN を含む） | `depth clear value must be within 0..=1` |
| 遮蔽の問合せの組の種類が `Occlusion` でない | `occlusion query set must have the occlusion type` |
| タイムスタンプの組の種類が `Timestamp` でない、添字が両方無い、2 つの添字が同じ、添字が個数以上 | `timestamp writes are not valid` |

### 結果の値

| 読む口 | 値 |
| ------ | -- |
| `width()`・`height()`・`sample_count()` | 置いた色・深度・ステンシルに共通する、`AttachmentFacts` の同名の欄の値 |
| `stores_and_resolves()` | 解決先があり `store` が `Store` の色の添付があれば `true` |
| `depth_stencil_placement()` | 深度の欄とステンシルの欄の関係を 4 値で返す（次の箇条書き） |

`DepthStencilPlacement` の値は次のとおり。

- `NotPaired`: `depth_attachment` と `stencil_attachment` がそろって置かれてはいない。
- `Shared`: 2 つの `resource`・`base_mip_level`・`base_array_layer`・`array_layer_count` が一致し、`depth_ops` と `stencil_ops` がどちらも `Some` か、どちらも `None`。
- `SharedMixed`: 同じ 4 つの欄が一致し、`depth_ops` と `stencil_ops` の片方だけが `Some`。
- `Separate`: 4 つの欄のどれかが一致しない。

`stores_and_resolves` と `depth_stencil_placement` に能力が要るかは、この関数は照らさない。

## 外の crate からの試験

`crates/core/tests/graphics_render_pass_desc.rs`（feature `graphics`）が、公開のパスだけを使い、期待をリテラルで書いて、既定値・`new` が埋める値・欄を書き換えた記述子の読み戻し・`DontCare` を照らす。

`crates/core/tests/graphics_render_pass_check.rs`（feature `graphics`）が、拒む場合と通る境・複数に当たるときの順・`facts` の呼ばれ方・`u32::MAX` の値・結果の値を照らす。

## 確かめ方

```text
cargo test -p fandhe-silicon-core --features graphics --test graphics_render_pass_desc
cargo test -p fandhe-silicon-core --features graphics --doc render_pass_desc
cargo test -p fandhe-silicon-core --features graphics --test graphics_render_pass_check
cargo test -p fandhe-silicon-core --features graphics --doc render_pass_check
```
