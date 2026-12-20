# 外部テクスチャの記述子の型と検査の所在（TASK-1946）

## 記録の所在

private spec 側の記録に従う（ポインタのみ）。`docs/spec/05-tasks.md` の TASK-1946。

## 所在

| 項目 | 内容 |
| ---- | ---- |
| 実装 | `crates/core/src/texture/external.rs`（型）・`crates/core/src/texture/external_check.rs`（検査） |
| 公開のパス | `fandhe_silicon_core::texture::{ExternalTextureFormat, ExternalTextureTransferFunction, ExternalTextureDescriptor, validate_external_texture_descriptor}` |
| feature の条件 | なし |

## 型と検査（2/4）

| 型 | 内容 |
| -- | ---- |
| `ExternalTextureFormat` | `Rgba`・`Nv12`・`Yu12`（`#[non_exhaustive]`）。`plane_count()` は 1・2・3 |
| `ExternalTextureTransferFunction` | 公開の `a`・`b`・`g`・`k`（`f32`）。`Default` は 4 つとも 1.0 |
| `ExternalTextureDescriptor<'a>` | `#[non_exhaustive]`。`new(format)` で作り欄を書き換える |

`ExternalTextureDescriptor` の欄: `label`（`Option<&str>`）・`width`・`height`・`format`・`yuv_conversion_matrix`（4x4）・`gamut_conversion_matrix`（3x3）・`src_transfer_function`・`dst_transfer_function`・`sample_transform`（3x2）・`load_transform`（3x2）。行列は列優先の `f32`。

`new(format)` の値は、ラベルなし・幅と高さ 0・行列は全部恒等・転送関数は 2 つとも既定。`new` と欄への代入は検査しない。

`validate_external_texture_descriptor(desc, plane_count)` は、上から照らして最初に当たった 1 件を `InvalidArgument` で返す。ラベルは読まない。

| 順 | 場合 | 文字列 |
| -- | ---- | ------ |
| 1 | `yuv_conversion_matrix` に非有限（`Rgba` では照らさない） | `external texture yuv_conversion_matrix must be finite` |
| 2 | `gamut_conversion_matrix` に非有限 | `external texture gamut_conversion_matrix must be finite` |
| 3 | `src_transfer_function` に非有限 | `external texture src_transfer_function must be finite` |
| 4 | `dst_transfer_function` に非有限 | `external texture dst_transfer_function must be finite` |
| 5 | `sample_transform` に非有限 | `external texture sample_transform must be finite` |
| 6 | `load_transform` に非有限 | `external texture load_transform must be finite` |
| 7 | 幅と高さの片方だけが 0 | `external texture width and height must be both zero or both non-zero` |
| 8 | 平面の数が `format.plane_count()` と違う | `external texture format needs {expected} planes, got {actual}` |

確かめ方:

```text
cargo test -p fandhe-silicon-core --lib texture::external
cargo test -p fandhe-silicon-core --doc texture::external
make doctest-error-code-check
```

## 外の crate からの試験（3/4）

置き場は `crates/core/tests/external_texture_descriptor.rs`（feature なし。公開のパスだけを使う外の crate の試験）。拒否は `ContractError::InvalidArgument` の種類と、文字列に当たった欄の名前が入ることを照らす。

| 試験の名前 | 入力 | 期待 |
| ---------- | ---- | ---- |
| `rgba_needs_one_plane` | `Rgba` に平面の数 1 / 0・2・3 | 通る / `InvalidArgument` |
| `nv12_needs_two_planes` | `Nv12` に 2 / 0・1・3 | 通る / `InvalidArgument` |
| `yu12_needs_three_planes` | `Yu12` に 3 / 0・1・2・4 | 通る / `InvalidArgument` |
| `transfer_function_default_is_identity` | `Default` と、3 つの形式の `new` | 母数が 4 つとも 1.0 |
| `transfer_function_rejects_non_finite` | 2 つの転送関数の 4 つの母数に NaN・正負の無限（24 組）/ 0.0・-1.0 | `InvalidArgument` / 通る |
| `transforms_and_matrices_reject_non_finite` | `Nv12` の 4 つの行列の全要素に NaN・正の無限を 1 つずつ（74 組）/ 回転と反転の有限の行列 | `InvalidArgument` / 通る |
| `rgba_ignores_the_yuv_matrix` | `yuv_conversion_matrix` だけが NaN の `Rgba` / `Nv12`・`Yu12` | 通る / `InvalidArgument` |
| `size_is_both_zero_or_both_non_zero` | (0, 0)・(1, 1)・(`u32::MAX`, `u32::MAX`) / (0, 1)・(1, 0) | 通る / `InvalidArgument` |
| `first_failure_is_returned_in_order` | 8 つの違反を入れた `Nv12` から、先の違反を 1 つずつ直す | 返る文字列が上の表の順に変わり、全部直すと通る。検査の前後で記述子の `Debug` の文字列が同じ |
| `label_is_not_read` | ラベルが空・内側に NUL・65,536 バイト | ラベルなしと同じ結果 |

確かめ方:

```text
cargo test -p fandhe-silicon-core --test external_texture_descriptor
```
