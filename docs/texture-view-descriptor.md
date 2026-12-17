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

## 既定の解決と引数の拒否の試験（4/6）

置き場は `crates/core/tests/texture_view_check.rs`（feature なし。公開のパスだけを使う外の crate の試験）。能力は試験の中の実装で、問合せを `S2` で返し、描画先と storage の用途の要素も `S2` にする。元のテクスチャ T は `D2` 16×16・層 4・mip 5・`Rgba8Unorm`・`TEXTURE_BINDING | COPY_SRC`。拒否は `ContractError::InvalidArgument` の種類まで照らし、文言は照らさない。

| 試験の名前 | 入力 | 期待 |
| ---------- | ---- | ---- |
| `defaults_are_resolved` | T に全部省略、層 1 の `D2`、`D1`、`D3` 16×16×16 | `D2Array`・mip 0 から 5 段・層 0 から 4 層 / `D2` / `D1` / `D3`（層は 1） |
| `mip_range` | 始まり 2・省略、始まり 4・数 1 / 始まり 5・省略、数 0、(0, 6)、(`u32::MAX`, 1)、(1, `u32::MAX`) | 3 段、1 段 / `InvalidArgument` |
| `d2_array_layer_range` | 始まり 1・省略、始まり 3・数 1、層 1 の元に `D2Array` / 始まり 4・省略、数 0、(1, 4)、(`u32::MAX`, 1)、(1, `u32::MAX`) | 3 層、1 層、1 層 / `InvalidArgument` |
| `d2_single_layer` | T に `D2`・始まり 3 / 始まり 4、数 2 | 層 3 の 1 層 / `InvalidArgument` |
| `cube_layers` | 層 6 / 層 12 の始まり 6 / 層 6 の始まり 1、層 4、数 5、16×8 の層 6 | 6 層 / 層 6 から 6 層 / `InvalidArgument` |
| `cube_array_layers` | 層 12 / 始まり 6 / 始まり 3、始まり 12、数 0、数 7、16×8 の層 12 | 12 層 / 6 層 / `InvalidArgument` |
| `d3_layers` | 始まり 0・数 1 / 始まり 1、数 2 | 1 層 / `InvalidArgument` |
| `dimension_pairs` | 元の 3 次元 × view の 6 次元の 18 組 | 通るのは 6 組、残り 12 組は `InvalidArgument` |
| `multisample_dimensions` | サンプル 4 の `D2` / サンプル 4・層 6 の `Cube`・`CubeArray` | 通る / `InvalidArgument` |
| `usage_subset` | 部分集合、`Some(empty())` / 元に無い用途を含む | その値、元の用途 / `InvalidArgument` |
| `transient_usage` | `TRANSIENT_ATTACHMENT \| RENDER_ATTACHMENT` の元に省略・同じ値 / `RENDER_ATTACHMENT` だけ | 元の用途 / `InvalidArgument` |
| `aspect_formats` | `StencilOnly`・`DepthOnly`・`Plane0`・`Plane1` を面に固有の形式を持つ形式へ省略で / 面を持たない形式、`NV12`・`P010` の `All`・`Plane2`、固有の形式と違う形式の指定 | 固有の形式に解決 / `InvalidArgument` |
| `all_aspect_view_formats` | `view_formats` にある `Rgba8UnormSrgb` / 列が空、列に無い形式 | 通る / `InvalidArgument` |

確かめ方:

```text
cargo test -p fandhe-silicon-core --test texture_view_check
```
