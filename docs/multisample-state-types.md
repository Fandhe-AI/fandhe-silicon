# マルチサンプルの状態の型と検査の関数（TASK-2231）

## 記録の所在

private spec 側の記録に従う（ポインタのみ）。`docs/spec/05-tasks.md` の TASK-2231。

## 所在

- 実装: `crates/core/src/graphics/multisample.rs`
- 公開のパス: `fandhe_silicon_core::graphics::{MultisampleState, check_multisample_state, check_multisample_count_match}`（feature `graphics` の裏。`graphics` モジュールは [graphics-types.md](graphics-types.md)）
- CPU の参照: [parity-multisample-reference.md](parity-multisample-reference.md)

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

## 完了の条件の確かめ（4/4）

引く対象は、2/4 の squash `739677184e034b1cb7948ee9afd58ad7dcb271b7` と 3/4 の squash `2d75c498ed9b4e1b04a82a38f4f04410a39df94a`。件数は `git grep` の出力の行数と `cargo test` の出力の件数。

### 型・関数・試験の所在

`git grep -nE '^ *(pub )?(const )?(fn|struct) <名前>\b' <コミット> -- <ファイル>` を名前ごとに引いた。どれも 1 件。

| 種別 | コミット | ファイル | 名前 | 件数 |
| ---- | -------- | -------- | ---- | ---- |
| 型 1 | 2/4 | `crates/core/src/graphics/multisample.rs` | `MultisampleState` | 1 |
| 関数 3 | 2/4 | 同上 | `new`・`check_multisample_state`・`check_multisample_count_match` | 各 1 |
| module の中の試験 7 | 2/4 | 同上 | `new_equals_default_with_all_fields`・`count_domain_is_powers_of_two_up_to_32`・`alpha_to_coverage_with_count_one_is_rejected`・`mask_bit_zero_with_count_one_is_rejected`・`mask_is_not_checked_when_count_is_above_one`・`first_matching_rule_wins`・`count_match_accepts_equal_and_rejects_different` | 各 1 |
| 外の crate の試験 8 | 3/4 | `crates/core/tests/graphics_multisample.rs` | `default_state_values`・`fields_hold_written_values`・`count_domain`・`alpha_to_coverage_needs_multisample`・`count_one_needs_mask_bit_zero`・`mask_bits_are_not_checked_for_multisample`・`first_broken_rule_is_returned`・`pipeline_and_pass_counts_must_match` | 各 1 |

### 試験の件数

| コマンド | passed | failed | ignored |
| -------- | ------ | ------ | ------- |
| `cargo test -p fandhe-silicon-core --features graphics --test graphics_multisample` | 8 | 0 | 0 |
| `cargo test -p fandhe-silicon-core --features graphics --lib graphics::multisample` | 7 | 0 | 0 |
| `cargo test -p fandhe-silicon-core --features graphics --doc graphics::multisample` | 6（通常 5 + `compile_fail` 1） | 0 | 0 |

### feature なしの実行

`cargo test -p fandhe-silicon-core`（feature なし）の出力で `graphics_multisample` を検索した件数は 0。この試験のファイルは流れない（`[[test]]` に `required-features = ["graphics"]` がある）。

### `#[ignore]` の数

行頭の `#[ignore` の属性は、`multisample.rs` と `graphics_multisample.rs` のどちらも 0。

### 依存と unsafe の差

各段の squash そのものの差（`c^..c`）で測った。3/4 が `crates/core/Cargo.toml` に足したのは `[[test]]` の 1 項目だけで、依存の行ではない。

| 段 | squash | 依存の差（ルートの `Cargo.toml`・`Cargo.lock`・`deps-approved.toml`） | `crates` の変更行のうち `unsafe` を含む行 | 同じく `#[ignore` を含む行 |
| -- | ------ | ------------------------------------------------------------------ | ------------------------------------------ | -------------------------- |
| 2/4 | `73967718` | 0 行 | 0 | 0 |
| 3/4 | `2d75c498` | 0 行 | 0 | 0 |

### CI の run

| 項目 | 値 |
| ---- | -- |
| 3/4 を祖先に持つ main の push の run | `50231073066` |
| run の head | `b4e9d71a5f10cefed9c7223586a8b4255bfe365f` |
| 結論 | success |

2/4 の squash 自身の push の run（`50226366426`）と 3/4 の squash 自身の push の run（`50229162371`）の結論は、どちらも cancelled。
