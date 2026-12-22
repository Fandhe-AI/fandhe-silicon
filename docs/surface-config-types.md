# 表示装置の HDR 情報と提示の時刻の型（TASK-2321）

## 記録の所在

private spec 側の記録に従う（ポインタのみ。TASK-2321）。

## 所在

- 実装: `crates/core/src/graphics/display_info.rs`
- 公開のパス: `fandhe_silicon_core::graphics::{DisplayHdrInfo, DisplayLuminance, DisplayHeadroom, DisplayChromaticity, DisplayCoarseRange, DisplayGamut, PresentationTimestamp}`（feature `graphics` の裏。`graphics` モジュールは [graphics-types.md](graphics-types.md)）

## HDR 情報の型（1/5）

どの型も `#[non_exhaustive]` で、欄は公開。構造体の derive は `Debug`・`Clone`・`Copy`・`PartialEq`、`DisplayGamut` は加えて `Eq`・`Hash`。

| 型 | 欄・値 | 欄の型 |
| -- | ------ | ------ |
| `DisplayHdrInfo` | `luminance` | `Option<DisplayLuminance>` |
| `DisplayHdrInfo` | `headroom` | `Option<DisplayHeadroom>` |
| `DisplayHdrInfo` | `chromaticity` | `Option<DisplayChromaticity>` |
| `DisplayHdrInfo` | `coarse` | `Option<DisplayCoarseRange>` |
| `DisplayHdrInfo` | `bits_per_color` | `Option<u8>` |
| `DisplayLuminance` | `max_nits`・`max_full_frame_nits`・`min_nits`・`sdr_white_nits` | `Option<f32>` |
| `DisplayHeadroom` | `current`・`potential`・`reference` | `Option<f32>` |
| `DisplayChromaticity` | `red`・`green`・`blue`・`white` | `Option<[f32; 2]>` |
| `DisplayCoarseRange` | `high_dynamic_range` | `Option<bool>` |
| `DisplayCoarseRange` | `gamut` | `Option<DisplayGamut>` |
| `DisplayGamut` | `Srgb`・`DisplayP3`・`Rec2020` | 列挙の値 |

値を作るときの入力と返し。

| 型 | 入力 | 返し |
| -- | ---- | ---- |
| `DisplayLuminance`・`DisplayHeadroom` | 有限でない数（`NaN`・`INFINITY`・`NEG_INFINITY`） | その欄が `None` |
| `DisplayChromaticity` | x・y のどちらかが有限でない | その欄が `None` |
| 上の 3 型 | 有限の値（`0.0`・`-0.0`・負の値を含む） | そのまま |

## 提示の時刻の型（1/5）

`PresentationTimestamp` はナノ秒の `u128` を持つ（欄は非公開）。derive は `Debug`・`Clone`・`Copy`・`PartialEq`・`Eq`・`PartialOrd`・`Ord`・`Hash`。

| 口 | 入力 | 返し |
| -- | ---- | ---- |
| `from_nanos` | ナノ秒 `u128` | その値の時刻 |
| `as_nanos` | 時刻 | ナノ秒 `u128` |
| `checked_duration_since` | `earlier` が前 | `Some`（差のナノ秒） |
| `checked_duration_since` | `earlier` が同じ | `Some(0)` |
| `checked_duration_since` | `earlier` が後 | `None` |

## 対応するテスト

- doctest: `DisplayLuminance`（有限でない値が `None`）、`checked_duration_since`（`Some` と `None`）、`DisplayHdrInfo`（構造体式は `E0639`）、`DisplayGamut`（ワイルドカードの無い `match` は `E0004`）
- `display_info.rs` の `mod tests`: `non_finite_luminance_is_none`・`non_finite_headroom_is_none`・`non_finite_chromaticity_component_makes_field_none`・`finite_values_are_kept_bit_for_bit`・`absent_values_stay_absent`・`constructors_keep_field_order`・`timestamp_difference`・`timestamp_order_and_round_trip`

## 確かめ方

```sh
cargo test -p fandhe-silicon-core --features graphics --lib graphics::display_info
cargo test -p fandhe-silicon-core --features graphics --doc graphics::display_info
```
