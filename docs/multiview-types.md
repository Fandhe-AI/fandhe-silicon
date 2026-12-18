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
