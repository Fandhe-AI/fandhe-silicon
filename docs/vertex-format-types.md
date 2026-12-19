# 頂点形式の型と表（TASK-2210）

## 記録の所在

private spec 側の記録に従う（ポインタのみ）。`docs/spec/05-tasks.md` の TASK-2210。

## 所在

- 実装: `crates/core/src/graphics/vertex_format.rs`
- 公開のパス: `fandhe_silicon_core::graphics::{VertexFormat, VertexShaderInput, VertexShaderScalar}`（feature `graphics` の裏。`graphics` モジュールは [graphics-types.md](graphics-types.md)）

## 型

| 型 | 中身 |
| -- | ---- |
| `VertexFormat` | 45 値の列挙。`#[non_exhaustive]`。`VertexFormat::ALL` が宣言の順に全値を並べる |
| `VertexShaderScalar` | `U32`・`I32`・`F32` の列挙。`#[non_exhaustive]` |
| `VertexShaderInput` | 成分の型と数の組。欄は非公開で、外の crate からは構造体式で作れない。読み出しは `scalar()`・`components()` |

どれも derive は `Debug`・`Clone`・`Copy`・`PartialEq`・`Eq`・`Hash` で、`Default` は無い。

## 関数の返す値

`VertexFormat` の 3 つの関数はどれも `const fn` で、失敗しない。

| 系 | 値 | バイト長 | 成分 |
| -- | -- | -------- | ---- |
| 8 ビット | `Uint8` 系・`Sint8` 系・`Unorm8` 系・`Snorm8` 系（各 x1・x2・x4） | 1・2・4 | `Uint8` 系は `U32`、`Sint8` 系は `I32`、`Unorm8`・`Snorm8` 系は `F32`。数は 1・2・4 |
| 16 ビット | `Uint16` 系・`Sint16` 系・`Unorm16` 系・`Snorm16` 系・`Float16` 系（各 x1・x2・x4） | 2・4・8 | 整数の系は `U32`・`I32`、そのほかは `F32`。数は 1・2・4 |
| 32 ビット | `Float32` 系・`Uint32` 系・`Sint32` 系（各 x1・x2・x3・x4） | 4・8・12・16 | `F32`・`U32`・`I32`。数は 1・2・3・4 |
| 詰め形式 | `Unorm10_10_10_2`・`Unorm8x4Bgra` | 4 | `F32` × 4 |
| 64 ビット | `Float64` 系（x1・x2・x3・x4） | 8・16・24・32 | `shader_input` は `None`。`is_64bit` は `true` |

- `byte_size`: 上の表のバイト長。
- `shader_input`: 上の表の成分。`Float64` 系の 4 値だけ `None`。
- `is_64bit`: `Float64` 系の 4 値だけ `true`。

## 確かめ方

```text
cargo test -p fandhe-silicon-core --features graphics --lib graphics::vertex_format
cargo test -p fandhe-silicon-core --features graphics --doc graphics::vertex_format
```

## 外の crate からの試験（4/6）

`crates/core/tests/graphics_vertex_format.rs`（feature `graphics`）。公開のパスだけを使い、期待は試験の中の 45 行の表と照らす。

| 試験 | 確かめること |
| ---- | ------------ |
| `variant_names_match_the_literal_list` | `ALL` の `Debug` の名前と表の名前に、足りないもの・余ったもの・重なりが無い |
| `integer_formats_match_the_table` | `Uint*`・`Sint*` の 20 値で、3 つの関数の返す値が表と等しい |
| `normalized_formats_match_the_table` | `Unorm8`・`Snorm8`・`Unorm16`・`Snorm16` の系の 12 値で、同じ |
| `float_formats_match_the_table` | `Float16`・`Float32` の系の 7 値で、同じ |
| `float64_formats_have_no_shader_input` | `Float64` の系の 4 値は `shader_input` が `None`・`is_64bit` が `true`、残りの 41 値は `Some` と `false` |
| `packed_formats_match_the_table` | `Unorm10_10_10_2`・`Unorm8x4Bgra` で、3 つの関数の返す値が表と等しい |
| `values_are_distinct_and_bounded` | 45 値に重なりが無く、バイト長は 1〜32、成分の数は 1〜4。バイト長が最大の値は `Float64x4` だけ |
| `functions_are_usable_in_const` | `VertexFormat` の 3 つの関数と、`scalar()`・`components()` を `const` の中で呼べる |

```text
cargo test -p fandhe-silicon-core --features graphics --test graphics_vertex_format
```
