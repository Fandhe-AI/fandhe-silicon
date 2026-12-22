# 表示装置の HDR 情報・提示の時刻・表示先の能力と設定の型（TASK-2321）

## 記録の所在

private spec 側の記録に従う（ポインタのみ。TASK-2321）。

## 所在

- 実装: `crates/core/src/graphics/display_info.rs`
- 公開のパス: `fandhe_silicon_core::graphics::{DisplayHdrInfo, DisplayLuminance, DisplayHeadroom, DisplayChromaticity, DisplayCoarseRange, DisplayGamut, PresentationTimestamp}`（feature `graphics` の裏。`graphics` モジュールは [graphics-types.md](graphics-types.md)）
- 実装: `crates/core/src/graphics/surface_config.rs`
- 公開のパス: `fandhe_silicon_core::graphics::{SurfaceFormatCapabilities, SurfaceCapabilities, SurfaceConfiguration, default_surface_configuration, validate_surface_usage, validate_surface_view_formats, clamp_frame_latency, frame_latency_image_count}`（feature `graphics` の裏）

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

## 表示先の能力と設定の型（2/5）

どの型も `#[non_exhaustive]` で、欄は公開。derive は `Debug`・`Clone`・`PartialEq`・`Eq`、`SurfaceFormatCapabilities` は加えて `Copy`。能力の 2 型は、受けた値を検査せずに持つ。

| 型 | 欄 | 欄の型 |
| -- | -- | ------ |
| `SurfaceFormatCapabilities` | `format` | `TextureFormat` |
| `SurfaceFormatCapabilities` | `color_spaces` | `SurfaceColorSpaces` |
| `SurfaceCapabilities` | `formats` | `Vec<TextureFormat>` |
| `SurfaceCapabilities` | `format_capabilities` | `Vec<SurfaceFormatCapabilities>` |
| `SurfaceCapabilities` | `present_modes` | `Vec<PresentMode>` |
| `SurfaceCapabilities` | `alpha_modes` | `Vec<CompositeAlphaMode>` |
| `SurfaceCapabilities` | `usages` | `TextureUsage` |

`SurfaceConfiguration` の欄と、`default_surface_configuration` が入れる値。

| 欄 | 欄の型 | 既定の設定の値 |
| -- | ------ | -------------- |
| `usage` | `TextureUsage` | `RENDER_ATTACHMENT` |
| `format` | `TextureFormat` | 能力の `formats` の先頭 |
| `color_space` | `SurfaceColorSpace` | `Auto` |
| `width` | `u32` | 引数の値 |
| `height` | `u32` | 引数の値 |
| `present_mode` | `PresentMode` | `Fifo` |
| `desired_maximum_frame_latency` | `u32` | 2 |
| `alpha_mode` | `CompositeAlphaMode` | `Auto` |
| `view_formats` | `Vec<TextureFormat>` | 空 |

## 照らしの関数（2/5）

`InvalidArgument` の文言の先頭は `surface configuration: `。

| 関数 | 入力 | 返し |
| ---- | ---- | ---- |
| `default_surface_configuration` | `formats` が空 | `InvalidArgument` |
| `default_surface_configuration` | `formats` に要素がある | 既定の設定（幅・高さは引数の値のまま） |
| `validate_surface_usage` | `usage` が空、または `supported` に無い用途を含む | `InvalidArgument` |
| `validate_surface_usage` | 上のほか | `Ok(())` |
| `validate_surface_view_formats` | `format` と等しくなく、`remove_srgb_suffix` どうしも等しくない要素がある | `InvalidArgument`（最初の要素を文言に載せる） |
| `validate_surface_view_formats` | 上のほか（空の一覧を含む） | `Ok(())` |
| `clamp_frame_latency` | `min` が `max` より大きい | `None` |
| `clamp_frame_latency` | 上のほか | `requested` を `min` 以上 `max` 以下に丸めた値の `Some` |
| `frame_latency_image_count` | `latency` | `latency` に 1 を足した値（`u32` に収まらなければ `None`） |

## 対応するテスト

- doctest: `checked_duration_since`（`Some` と `None`）、`DisplayHdrInfo`（構造体式は `E0639`）、`DisplayGamut`（ワイルドカードの無い `match` は `E0004`）
- `display_info.rs` の `mod tests`: `non_finite_luminance_is_none`・`non_finite_headroom_is_none`・`non_finite_chromaticity_component_makes_field_none`・`finite_values_are_kept_bit_for_bit`・`absent_values_stay_absent`・`constructors_keep_field_order`・`timestamp_difference`・`timestamp_order_and_round_trip`
- doctest: `default_surface_configuration`、`validate_surface_view_formats`、`clamp_frame_latency`、`SurfaceConfiguration`（構造体式は `E0639`）
- `surface_config.rs` の `mod tests`: `default_configuration_has_default_values`・`default_configuration_without_formats_is_rejected`・`default_configuration_keeps_size_as_given`・`capability_constructors_keep_field_order_and_values`・`usage_must_be_non_empty_and_supported`・`view_formats_accept_only_srgb_difference`・`frame_latency_is_clamped_to_range`・`image_count_adds_one_or_is_none`

## 確かめ方

```sh
cargo test -p fandhe-silicon-core --features graphics --lib graphics::display_info
cargo test -p fandhe-silicon-core --features graphics --doc graphics::display_info
cargo test -p fandhe-silicon-core --features graphics --lib graphics::surface_config
cargo test -p fandhe-silicon-core --features graphics --doc graphics::surface_config
```
