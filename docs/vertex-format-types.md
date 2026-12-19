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
