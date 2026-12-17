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

## 解決と検査（3/6）

| 項目 | 内容 |
| ---- | ---- |
| 実装 | `crates/core/src/texture/view_check.rs` |
| 公開のパス | `fandhe_silicon_core::texture::resolve_texture_view`・`fandhe_silicon_core::texture::ResolvedTextureView` |
| 引数 | 元のテクスチャの記述子（作成の時に記録した値）・view の記述子・`Capabilities` |
| 返し | `Result<ResolvedTextureView, ContractError>`。欄は非公開で、読み出しは `format()`・`dimension()`・`usage()`・`aspect()`・`base_mip_level()`・`mip_level_count()`・`base_array_layer()`・`array_layer_count()` |

省略した欄は次のとおり埋める。

| 欄 | `None`（省略）のとき |
| -- | -------------------- |
| 形式 | 面に固有の形式。無ければ元の形式 |
| 次元 | 元が `D1` なら `D1`、`D2` で層が 1 なら `D2`、層が 2 以上なら `D2Array`、`D3` なら `D3` |
| 用途 | 元の用途（`Some` の空も同じ） |
| mip の数 | 始まりから末尾まで |
| 層の数 | `D1`・`D2`・`D3` は 1、`Cube` は 6、`D2Array`・`CubeArray` は始まりから末尾まで |

引数の誤りは `InvalidArgument`（文字列は `texture view [規則の名前]:` で始まる）、能力の不足は `CapabilityInsufficient`。
引数の誤りを全部照らしてから能力を照らし、引数の誤りで返すとき `Capabilities` は呼ばない。照らす順は `resolve_texture_view` の `# Errors` にある。
範囲を超える指定は縮めずに拒む。

例:

| 元のテクスチャ | view の指定 | 返し |
| -------------- | ----------- | ---- |
| `D2` 16×16・層 4・mip 5 | 全部省略 | `D2Array`・mip 5 段・層 4 |
| `D2` 16×16・層 1・mip 3 | 始まり 1・mip の数 3 | `InvalidArgument`（`mip_range`） |

確かめ方:

```text
cargo test -p fandhe-silicon-core --lib texture::view_check
cargo test -p fandhe-silicon-core --doc resolve_texture_view
cargo test -p fandhe-silicon-core --doc ResolvedTextureView
make doctest-error-code-check
```
