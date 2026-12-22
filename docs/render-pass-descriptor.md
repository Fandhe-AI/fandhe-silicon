# 描画パスの記述子の型（TASK-2251）

## 記録の所在

private spec 側の記録に従う（ポインタのみ）。TASK-2251。

## 所在

- 実装: `crates/core/src/graphics/render_pass_desc.rs`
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

## 外の crate からの試験

`crates/core/tests/graphics_render_pass_desc.rs`（feature `graphics`）が、公開のパスだけを使い、期待をリテラルで書いて、既定値・`new` が埋める値・欄を書き換えた記述子の読み戻し・`DontCare` を照らす。

## 確かめ方

```text
cargo test -p fandhe-silicon-core --features graphics --test graphics_render_pass_desc
cargo test -p fandhe-silicon-core --features graphics --doc render_pass_desc
```
