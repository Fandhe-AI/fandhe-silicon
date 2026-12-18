# multiview の view のマスクの型（TASK-2203）

## 記録の所在

private spec 側の記録に従う（ポインタのみ）。`docs/spec/05-tasks.md` の TASK-2203。

## 所在

- 実装: `crates/core/src/graphics/multiview.rs`
- 公開のパス: `fandhe_silicon_core::graphics::ViewMask`（feature `graphics` の裏。`graphics` モジュールは [graphics-types.md](graphics-types.md)）

## 型

`ViewMask` は非公開の `u32` を 1 つ持つ。derive は `Debug`・`Clone`・`Copy`・`PartialEq`・`Eq`・`Hash`。`Default` は無く、構造体式でも作れない。

| 口 | 振る舞い |
| -- | -------- |
| `from_bits(bits)` | ビットをそのまま持つ。失敗しない。0 も作れる |
| `from_view_count(count)` | `count` が 1 から 32 のとき下位 `count` ビットが立つ値（32 は `u32::MAX`）。0 と 33 以上は `InvalidArgument`（文言の頭は `view count must be in 1..=32`） |
| `bits()` | ビットの値 |
| `view_count()` | 立っているビットの数 |
| `highest_view()` | 立っている最上位のビットの位置。0 は `None` |
| `is_full()` | 0 でなく、下位から途切れずにビットが立つとき `true` |

### 確かめ方

```text
cargo test -p fandhe-silicon-core --features graphics --lib graphics::multiview
cargo test -p fandhe-silicon-core --features graphics --doc graphics::multiview
```

## 検査の関数

公開のパス: `fandhe_silicon_core::graphics::{check_view_mask, view_mask_requirements, check_view_mask_limit, check_view_mask_match}`（feature `graphics` の裏）。どれも状態を持たない純粋関数。

| 関数 | 通る条件・返す値 | 拒む条件（文言の頭） |
| ---- | ---------------- | -------------------- |
| `check_view_mask(mask)` | マスクが 0 でない | 0 のとき `InvalidArgument`（`view mask must not be zero`） |
| `view_mask_requirements(mask, required_level)` | 先頭に `FEATURE_MULTIVIEW`。`is_full()` が偽なら続けて `FEATURE_SELECTIVE_MULTIVIEW`。`required` は `required_level` の値。0 は照らさず 2 件を返す | 拒まない |
| `check_view_mask_limit(mask, max_view_count)` | 最上位の位置に 1 を足した数が `max_view_count` 以下 | 0 のとき `InvalidArgument`（`view mask must not be zero`）。超えるとき `InvalidArgument`（`view mask exceeds the max view count`） |
| `check_view_mask_match(pipeline, pass)` | 両方 `None`、または両方 `Some` でビットが等しい | 片方だけ `Some`、またはビットが違うとき `InvalidArgument`（`view mask of the pipeline does not match the render pass`） |

1 回の検査で呼ぶ順は `check_view_mask` → `view_mask_requirements`（→ `check_requirements`）→ `check_view_mask_limit`。

### 確かめ方（検査の関数）

```text
cargo test -p fandhe-silicon-core --features graphics --lib graphics::multiview
cargo test -p fandhe-silicon-core --features graphics --doc graphics::multiview
```

## 外の crate からの試験（型）

`crates/core/tests/graphics_multiview.rs`（feature `graphics`）。公開のパスだけを使い、`InvalidArgument` は文言の頭も照らす。

| 試験 | 確かめること |
| ---- | ------------ |
| `view_count_builds_full_masks` | 1〜32 の各数で、`bits` が `(1 << n) - 1`、`view_count` が n、`highest_view` が `Some(n - 1)`、`is_full` が真 |
| `view_count_out_of_range_is_rejected` | 0・33・64・`u32::MAX` が `InvalidArgument`（`view count must be in 1..=32` で始まる） |
| `bits_are_kept_and_read` | 5 つのビット列で `bits` が入力のまま、`view_count`・`highest_view`・`is_full` が表のとおり |
| `masks_compare_by_bits` | `from_bits(3)` と `from_view_count(2)` が等しく `HashSet` で 1 つになり、`0b011` と `0b101` は等しくない |

### 確かめ方（型の外からの試験）

```text
cargo test -p fandhe-silicon-core --features graphics --test graphics_multiview
```

## 外の crate からの試験（検査の関数）

同じ `crates/core/tests/graphics_multiview.rs`（feature `graphics`）。期待はリテラルか試験の中の計算で書き、`InvalidArgument` は文言の頭も照らす。

| 試験 | 確かめること |
| ---- | ------------ |
| `zero_mask_is_rejected` | `check_view_mask` が 0 を `InvalidArgument`（`view mask must not be zero`）で拒み、`1`・`0b101`・`u32::MAX` は通す |
| `requirements_for_full_and_selective` | 全部のマスクは `FEATURE_MULTIVIEW` だけ、全部でないマスクは続けて `FEATURE_SELECTIVE_MULTIVIEW`。`required` は渡した関数の値 |
| `missing_features_are_reported_in_order` | `check_requirements` が足りない鍵を `FEATURE_MULTIVIEW`、`FEATURE_SELECTIVE_MULTIVIEW` の順に 1 つずつ返し、`actual` は device の値のまま。両方満たすと通る |
| `limit_uses_the_highest_bit` | `check_view_mask_limit` は立つビットの数でなく最上位の位置で比べる。上限 0 の `1` と上限 4 の `0b1_0001` は拒み、マスク 0 は `view mask must not be zero` の文言で拒む |
| `limit_rule_is_the_same_for_any_limit` | 上限 1〜32 で `from_view_count(上限)` が通り、上限 1〜31 で `1 << 上限` が拒まれる |
| `pipeline_and_pass_masks_must_match` | `check_view_mask_match` が `(None, None)` と同じビットの組を通し、片方だけ `Some`・ビットの違い（逆向きも）を拒む |

### 確かめ方（検査の関数の外からの試験）

```text
cargo test -p fandhe-silicon-core --features graphics --test graphics_multiview
```

## 完了の条件の確かめ（6/6）

引く対象は `f9f49d010443b5caa862e8c1835b2bec30c03977`（5/6 の squash）。下の件数は、このコミットに対する `git grep` の出力の行数と、`cargo test` の出力の件数。

### 型・関数・試験の所在

`git grep -nE '^ *(pub )?(const )?(fn|struct|enum) <名前>\b' <コミット> -- <ファイル>` を名前ごとに引いた。どれも 1 件。

| 種別 | ファイル | 名前 | 件数 |
| ---- | -------- | ---- | ---- |
| 型 1 | `crates/core/src/graphics/multiview.rs` | `ViewMask` | 1 |
| 型の口 6 | 同上 | `from_bits`・`from_view_count`・`bits`・`view_count`・`highest_view`・`is_full` | 各 1 |
| 関数 4 | 同上 | `check_view_mask`・`view_mask_requirements`・`check_view_mask_limit`・`check_view_mask_match` | 各 1 |
| module の中の試験 8 | 同上 | `view_count_32_is_all_bits`・`view_count_masks_are_full`・`sparse_masks_are_not_full`・`highest_view_covers_zero_and_bounds`・`check_view_mask_rejects_only_zero`・`requirements_follow_fullness_and_required_level`・`limit_check_boundaries`・`match_check_cases` | 各 1 |
| 外の crate の試験 10 | `crates/core/tests/graphics_multiview.rs` | `view_count_builds_full_masks`・`view_count_out_of_range_is_rejected`・`bits_are_kept_and_read`・`masks_compare_by_bits`・`zero_mask_is_rejected`・`requirements_for_full_and_selective`・`missing_features_are_reported_in_order`・`limit_uses_the_highest_bit`・`limit_rule_is_the_same_for_any_limit`・`pipeline_and_pass_masks_must_match` | 各 1 |

### 試験の件数

| コマンド | passed | failed | ignored |
| -------- | ------ | ------ | ------- |
| `cargo test -p fandhe-silicon-core --features graphics --test graphics_multiview` | 10 | 0 | 0 |
| `cargo test -p fandhe-silicon-core --features graphics --lib graphics::multiview` | 8 | 0 | 0 |
| `cargo test -p fandhe-silicon-core --features graphics --doc graphics::multiview` | 12（通常 11・`compile_fail` 1） | 0 | 0 |

feature を付けない `cargo test -p fandhe-silicon-core` は成功し、出力に `graphics_multiview` は 0 回。この試験のファイルは `required-features = ["graphics"]` で、流れない。

### `#[ignore]` の数

行頭の `#[ignore` の属性は、`multiview.rs` と `graphics_multiview.rs` のどちらも 0。

### 依存と unsafe の差

各段の squash そのものの差で測った。

| 段 | squash | 依存の差（ルートの `Cargo.toml`・`Cargo.lock`・`deps-approved.toml`） | `crates` の変更行のうち `unsafe` を含む行 | 同じく `#[ignore` を含む行 |
| -- | ------ | ------------------------------------------------------------------ | ------------------------------------------ | -------------------------- |
| 2/6 | `69a1aeee` | 0 行 | 0 | 0 |
| 3/6 | `08ef4cef` | 0 行 | 0 | 0 |
| 4/6 | `9b9a344a` | 0 行 | 0 | 0 |
| 5/6 | `f9f49d01` | 0 行 | 0 | 0 |

`crates/core/Cargo.toml` の差は 4/6 だけにあり、`[[test]]` の 1 項目（`name = "graphics_multiview"`・`required-features = ["graphics"]`）の 4 行。

### CI の run

| 項目 | 値 |
| ---- | -- |
| 5/6 の squash | `f9f49d010443b5caa862e8c1835b2bec30c03977` |
| 5/6 を祖先に持つ main の push の run | `50213645650` |
| run の head | `91f0489c253518c6b35c20ace5b442124e1f5793` |
| 結論 | success |

5/6 の squash 自身の push の run（`50211844444`）の結論は cancelled。
