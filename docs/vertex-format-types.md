# 頂点形式の型と表（TASK-2210）

## 記録の所在

private spec 側の記録に従う（ポインタのみ）。`docs/spec/05-tasks.md` の TASK-2210。

## 所在

- 実装: `crates/core/src/graphics/vertex_format.rs`
- 公開のパス: `fandhe_silicon_core::graphics::{VertexFormat, VertexShaderInput, VertexShaderScalar}`（feature `graphics` の裏。`graphics` モジュールは [graphics-types.md](graphics-types.md)）
- 値の CPU の参照: [parity-vertex-reference.md](parity-vertex-reference.md)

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

## 完了の条件の確かめ（6/6）

引く対象は、2/6 の squash `77246b932e05b9fd7e9da79ec6eb9d81db27f119` と 4/6 の squash `587b4a4397129f8bb131c0c626b4fbfd8ad6e661`。件数は `git grep` の出力の行数と `cargo test` の出力の件数。

### 型・関数・試験の所在

`git grep -nE '^ *(pub )?(const )?(fn|struct|enum) <名前>\b' <コミット> -- <ファイル>` を名前ごとに引いた。どれも 1 件。`ALL` だけは `git grep -nE '^ *pub const ALL\b'` で引いた。1 件。

| 種別 | コミット | ファイル | 名前 | 件数 |
| ---- | -------- | -------- | ---- | ---- |
| 型 3 | 2/6 | `crates/core/src/graphics/vertex_format.rs` | `VertexFormat`・`VertexShaderScalar`・`VertexShaderInput` | 各 1 |
| 関数 5 | 2/6 | 同上 | `byte_size`・`shader_input`・`is_64bit`・`scalar`・`components` | 各 1 |
| 定数 1 | 2/6 | 同上 | `ALL` | 1 |
| module の中の試験 3 | 2/6 | 同上 | `vertex_format_all_is_complete_and_in_order`・`vertex_format_values_match_expected_table_for_all_formats`・`vertex_shader_scalar_values_are_complete_and_in_order` | 各 1 |
| 外の crate の試験 8 | 4/6 | `crates/core/tests/graphics_vertex_format.rs` | `variant_names_match_the_literal_list`・`integer_formats_match_the_table`・`normalized_formats_match_the_table`・`float_formats_match_the_table`・`float64_formats_have_no_shader_input`・`packed_formats_match_the_table`・`values_are_distinct_and_bounded`・`functions_are_usable_in_const` | 各 1 |

### `ALL` の要素の数

4/6 の squash の `vertex_format.rs` で、`pub const ALL` の行から次の `];` までの `^ *Self::` の行を `awk` で数えた。件数は 45。

### 試験の件数

| コマンド | passed | failed | ignored |
| -------- | ------ | ------ | ------- |
| `cargo test -p fandhe-silicon-core --features graphics --test graphics_vertex_format` | 8 | 0 | 0 |
| `cargo test -p fandhe-silicon-core --features graphics --lib graphics::vertex_format` | 3 | 0 | 0 |
| `cargo test -p fandhe-silicon-core --features graphics --doc graphics::vertex_format` | 8（通常 5 + `compile_fail` 3） | 0 | 0 |

### feature なしの実行

`cargo test -p fandhe-silicon-core`（feature なし）は成功し、出力で `graphics_vertex_format` を検索した件数は 0。この試験のファイルは流れない（`[[test]]` に `required-features = ["graphics"]` がある）。

### `make public-api-check`

終了コードは 0。最後の行は `ok: 10 public API document(s) checked` で始まる。

### `#[ignore]` の数

行頭の `#[ignore` の属性は、`vertex_format.rs` と `graphics_vertex_format.rs` のどちらも 0。

### 依存と unsafe の差

各段の squash そのものの差（`c^..c`）で測った。4/6 が `crates/core/Cargo.toml` に足したのは `[[test]]` の 1 項目（`name = "graphics_vertex_format"`・`required-features = ["graphics"]`）だけで、依存の行ではない。

| 段 | squash | 依存の差（ルートの `Cargo.toml`・`Cargo.lock`・`deps-approved.toml`） | `crates` の変更行のうち `unsafe` を含む行 | 同じく `#[ignore` を含む行 |
| -- | ------ | ------------------------------------------------------------------ | ------------------------------------------ | -------------------------- |
| 2/6 | `77246b93` | 0 行 | 0 | 0 |
| 4/6 | `587b4a43` | 0 行 | 0 | 0 |

### CI の run

| 項目 | 値 |
| ---- | -- |
| 4/6 を祖先に持つ main の push の run | `50493816186` |
| run の head | `97a4136f3771a10cb9928379a3be48e004433c14` |
| 結論 | success |

2/6 の squash 自身の push の run（`50489339950`）と 4/6 の squash 自身の push の run（`50493289570`）の結論は、どちらも cancelled。
