# view の記述子・次元・aspect の型の所在（TASK-1943）

## 記録の所在

private spec 側の記録に従う（ポインタのみ）。`docs/spec/05-tasks.md` の TASK-1943。

## 所在

| 項目 | 内容 |
| ---- | ---- |
| 実装 | `crates/core/src/texture/view_desc.rs` |
| 公開のパス | `fandhe_silicon_core::texture::TextureViewDescriptor`・`fandhe_silicon_core::texture::TextureViewDimension`・`fandhe_silicon_core::texture::TextureAspect` |
| feature の条件 | なし |

## 型（2/6）

3 つとも `#[non_exhaustive]`。値だけを扱い、検査・解決の関数は持たない。

| 型 | derive | 値・欄 |
| -- | ------ | ------ |
| `TextureViewDimension` | `Debug`・`Clone`・`Copy`・`PartialEq`・`Eq`・`Hash` | `D1`・`D2`・`D2Array`・`Cube`・`CubeArray`・`D3` |
| `TextureAspect` | 上に `Default` を足したもの | `All`（既定）・`StencilOnly`・`DepthOnly`・`Plane0`・`Plane1`・`Plane2` |
| `TextureViewDescriptor` | `Debug`・`Clone`・`PartialEq`・`Eq`・`Default`（`Copy`・`Hash` は無し） | 下の表 |

`TextureViewDescriptor` の欄と、`new()`（`Default::default()` と同じ値）の値。

| 欄 | 型 | `new()` の値 |
| -- | -- | ------------ |
| `format` | `Option<TextureFormat>` | `None` |
| `dimension` | `Option<TextureViewDimension>` | `None` |
| `usage` | `Option<TextureUsage>` | `None` |
| `aspect` | `TextureAspect` | `All` |
| `base_mip_level` | `u32` | 0 |
| `mip_level_count` | `Option<u32>` | `None` |
| `base_array_layer` | `u32` | 0 |
| `array_layer_count` | `Option<u32>` | `None` |

`new()` と欄への代入は検査しない。

確かめ方:

```text
cargo test -p fandhe-silicon-core --lib texture::view_desc
cargo test -p fandhe-silicon-core --doc TextureViewDescriptor
make doctest-error-code-check
```
