# マルチサンプルの状態の型と検査の関数（TASK-2231）

## 記録の所在

private spec 側の記録に従う（ポインタのみ）。`docs/spec/05-tasks.md` の TASK-2231。

## 所在

- 実装: `crates/core/src/graphics/multisample.rs`
- 公開のパス: `fandhe_silicon_core::graphics::{MultisampleState, check_multisample_state, check_multisample_count_match}`（feature `graphics` の裏。`graphics` モジュールは [graphics-types.md](graphics-types.md)）

## 型

`MultisampleState` は公開の 3 欄を持つ。derive は `Debug`・`Clone`・`Copy`・`PartialEq`・`Eq`・`Hash`、`#[non_exhaustive]` で、外の crate からは構造体式で作れない。

| 欄 | 型 | 既定 |
| -- | -- | ---- |
| `count` | `u32` | 1 |
| `mask` | `u64` | `u64::MAX` |
| `alpha_to_coverage_enabled` | `bool` | `false` |

`new()`（`const fn`）と `default()` は同じ値を返す。

## 検査の関数

どちらも状態を持たない純粋関数。

| 関数 | 通る条件 | 拒む条件（文言の頭。どれも `InvalidArgument`） |
| ---- | -------- | ---------------------------------------------- |
| `check_multisample_state(state)` | 下の 3 つの規則に当たらない | 上から照らし、最初に当たった 1 件を返す。1. `count` が 1・2・4・8・16・32 のどれでもない（`multisample count must be a power of two in 1..=32`）。2. `count` が 1 で alpha to coverage が有効（`multisample alpha_to_coverage requires count greater than 1`）。3. `count` が 1 で `mask` のビット 0 が 0（`multisample mask bit 0 must be set when count is 1`） |
| `check_multisample_count_match(pipeline_count, pass_count)` | 2 つが等しい | 違うとき（`multisample count of the pipeline does not match the render pass`） |

`check_multisample_state` が拒まないもの: `count` 以上の位置の `mask` のビット、`count` が 1 より大きいときの `mask` 0。形式ごとの能力との照らしはしない。

### 確かめ方

```text
cargo test -p fandhe-silicon-core --features graphics --lib graphics::multisample
cargo test -p fandhe-silicon-core --features graphics --doc graphics::multisample
```

## 外の crate からの試験（3/4）

`crates/core/tests/graphics_multisample.rs`（feature `graphics`）。公開のパスだけを使い、`InvalidArgument` は文言の頭も照らす。

| 試験 | 確かめること |
| ---- | ------------ |
| `default_state_values` | `new()` と `default()` の 3 欄が `1`・`u64::MAX`・無効で、2 つが等しい |
| `fields_hold_written_values` | 3 欄を書き換えると書いた値と等しく、既定とは等しくない |
| `count_domain` | `count` 0〜64 のうち `Ok` は 1・2・4・8・16・32 だけで、ほかは `count` の規則の `InvalidArgument` |
| `alpha_to_coverage_needs_multisample` | `count` 1 で有効だと拒み、2 以上の 5 つでは通る |
| `count_one_needs_mask_bit_zero` | `count` 1 で `mask` のビット 0 が 0 だと拒み、立っていれば通る |
| `mask_bits_are_not_checked_for_multisample` | `count` 4 では `mask` が 0 でも上位ビットだけでも通る |
| `first_broken_rule_is_returned` | 複数の規則に当たるとき、文言が照らす順の最初の 1 件になる |
| `pipeline_and_pass_counts_must_match` | 2 つの `count` が等しければ `Ok`、違えば `InvalidArgument` |

```text
cargo test -p fandhe-silicon-core --features graphics --test graphics_multisample
```
