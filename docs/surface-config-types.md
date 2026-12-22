# 表示装置の HDR 情報・提示の時刻・表示先の能力と設定の型（TASK-2321）

## 記録の所在

private spec 側の記録に従う（ポインタのみ。TASK-2321）。

## 所在

- 実装: `crates/core/src/graphics/display_info.rs`
- 公開のパス: `fandhe_silicon_core::graphics::{DisplayHdrInfo, DisplayLuminance, DisplayHeadroom, DisplayChromaticity, DisplayCoarseRange, DisplayGamut, PresentationTimestamp}`（feature `graphics` の裏。`graphics` モジュールは [graphics-types.md](graphics-types.md)）
- 実装: `crates/core/src/graphics/surface_config.rs`
- 公開のパス: `fandhe_silicon_core::graphics::{SurfaceFormatCapabilities, SurfaceCapabilities, SurfaceConfiguration, default_surface_configuration, validate_surface_usage, validate_surface_format, validate_surface_view_formats, clamp_frame_latency, frame_latency_image_count}`（feature `graphics` の裏）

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

どの型も `#[non_exhaustive]` で、欄は公開。derive は `Debug`・`Clone`・`PartialEq`・`Eq`、`SurfaceFormatCapabilities` は加えて `Copy`。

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
- doctest: `default_surface_configuration`、`validate_surface_format`、`validate_surface_view_formats`、`clamp_frame_latency`、`SurfaceConfiguration`（構造体式は `E0639`）
- `surface_config.rs` の `mod tests`: `default_configuration_has_default_values`・`default_configuration_without_formats_is_rejected`・`default_configuration_keeps_size_as_given`・`capability_constructors_keep_field_order_and_values`・`usage_must_be_non_empty_and_supported`・`view_formats_accept_only_srgb_difference`・`frame_latency_is_clamped_to_range`・`image_count_adds_one_or_is_none`・`format_rejection_names_format_and_color_space`・`format_is_rejected_by_empty_capabilities`

## 公開テスト（3/5）

外の crate の試験 `crates/core/tests/surface_config.rs`（feature `graphics`）が、公開のパス `fandhe_silicon_core::graphics::…` から次の入力を当てる。期待値は試験の側で組む。

| 対象 | 入力の組 | 期待 |
| ---- | -------- | ---- |
| `DisplayHdrInfo` | 全部 `None`、5 欄のうち 1 つだけ `Some` の 5 通り | 渡した欄だけ `Some` |
| `DisplayLuminance` | 4 欄 x 有限でない 3 値 | その欄だけ `None` |
| `DisplayHeadroom` | `1.0`、3 欄 x 有限でない 3 値 | `1.0` は `Some(1.0)`、有限でない欄だけ `None` |
| `DisplayChromaticity` | 4 欄 x（x だけ・y だけ）x 有限でない 3 値 | その欄だけ `None` |
| `DisplayCoarseRange` | `high_dynamic_range` の `Some(false)`・`Some(true)`・`None`、3 つの色域 | 渡した値のまま |
| `default_surface_configuration` | 先頭の形式が違う 2 つの能力 | 9 欄が既定の設定の値 |
| `default_surface_configuration` | 幅・高さが 0・1・`u32::MAX` の全組 | 値は引数のまま |
| `default_surface_configuration` | `formats` が空 | `InvalidArgument` |
| `validate_surface_usage` | 用途の 7 定数の部分集合の全組（128 x 128） | `usage` が空でなく `supported` に含まれるときだけ `Ok(())` |
| `clamp_frame_latency` | `requested` 0〜5 x `min` 0〜4 x `max` 0〜4、`u32::MAX` を含む組 | `min` が `max` より大きいと `None`、ほかは丸めた値 |
| `frame_latency_image_count` | 0・2・`u32::MAX - 1`・`u32::MAX` | 1 を足した値、`u32::MAX` は `None` |
| `validate_surface_view_formats` | `TextureFormat::all` の全組（118 x 118、1 要素の一覧） | 等しいか sRGB の接尾を外して等しいときだけ `Ok(())` |
| `PresentationTimestamp` | 0・1・2・`u128::MAX` の全組 | 順序と差が整数の演算と一致 |
| `SurfaceConfiguration` | 9 欄を既定と違う値に書き換える | 書いた値が読める |

試験の名前: `hdr_info_absent_items_are_none`・`luminance_non_finite_is_none`・`headroom_keeps_sdr_value`・`chromaticity_partial_non_finite_is_none`・`coarse_range_keeps_false_and_absent_apart`・`default_configuration_values`・`default_configuration_keeps_size_unchecked`・`default_configuration_without_formats_is_rejected`・`usage_outside_the_supported_set_is_rejected`・`frame_latency_is_clamped`・`view_formats_accept_only_srgb_difference`・`timestamps_compare_and_subtract`・`configuration_fields_can_be_replaced`

## 形式の照らし

`validate_surface_format(format, color_space, capabilities)` は、色空間の指定ごとに次の一覧に形式があるかを見る。項目の `color_spaces` は見ない。

| `color_space` | 見る一覧 | 形式がある | 形式が無い |
| ------------- | -------- | ---------- | ---------- |
| `Auto` | `formats` | `Ok(())` | `InvalidArgument` |
| ほかの 7 値 | `format_capabilities` の項目の `format` | `Ok(())` | `InvalidArgument` |

`InvalidArgument` の文言の先頭は `surface configuration: ` で、`format` と `color_space` の値を載せる。

公開テスト `crates/core/tests/surface_config.rs` が次の入力を当てる。

| 試験の名前 | 入力の組 | 期待 |
| ---------- | -------- | ---- |
| `format_for_auto_is_looked_up_in_formats` | `Auto` と、片方の一覧だけにある形式 | `formats` にある形式は `Ok(())`、`format_capabilities` だけにある形式は `InvalidArgument` |
| `format_for_a_named_color_space_is_looked_up_in_format_capabilities` | 7 値と、片方の一覧だけにある形式・両方に無い形式（両方に無い形式は `Auto` も） | `format_capabilities` にある形式だけ `Ok(())` |
| `format_check_does_not_read_the_color_space_set` | 7 値と、`color_spaces` が空の項目 | `Ok(())` |
| `format_check_accepts_what_resolve_color_space_accepts` | 2 形式それぞれの一覧の有無と `color_spaces`（空・1 つ・全部）の全組 x 8 値（1,024 組） | `resolve_color_space` が `Ok` の組は `Ok(())` |

## 確かめ方

```sh
cargo test -p fandhe-silicon-core --features graphics --lib graphics::display_info
cargo test -p fandhe-silicon-core --features graphics --doc graphics::display_info
cargo test -p fandhe-silicon-core --features graphics --lib graphics::surface_config
cargo test -p fandhe-silicon-core --features graphics --doc graphics::surface_config
cargo test -p fandhe-silicon-core --features graphics --test surface_config
```

## 公開 API の検査と確かめ（4/5）

4/5（#19327）で本リポで観測した事実を記録する。private spec 側の記録に従う（ポインタのみ。TASK-2321）。

| # | 確かめる項目 | 方法 | 結果 |
| - | ------------ | ---- | ---- |
| 1 | 型と関数が feature `graphics` の裏に公開されている | `grep -nE 'mod display_info\|pub use display_info\|mod surface_config\|pub use surface_config' crates/core/src/graphics.rs`・`cargo check -p fandhe-silicon-core --features graphics`・`cargo check -p fandhe-silicon-core` | `graphics.rs:1491`〜`:1502` に 2 つの `mod` と `pub use`（公開のパスは型 10・関数 5）。終了コードはどちらも 0 |
| 2 | 試験の宣言の数 | `grep -c '#\[test\]'` | `display_info.rs` 8・`surface_config.rs` 8・`tests/surface_config.rs` 13 |
| 3 | 公開テスト | `cargo test -p fandhe-silicon-core --features graphics --test surface_config` | `hdr_info_absent_items_are_none`・`luminance_non_finite_is_none`・`headroom_keeps_sdr_value`・`chromaticity_partial_non_finite_is_none`・`coarse_range_keeps_false_and_absent_apart`・`default_configuration_values`・`default_configuration_keeps_size_unchecked`・`default_configuration_without_formats_is_rejected`・`usage_outside_the_supported_set_is_rejected`・`frame_latency_is_clamped`・`view_formats_accept_only_srgb_difference`・`timestamps_compare_and_subtract`・`configuration_fields_can_be_replaced` の 13 本が passed |
| 4 | crate の中の試験と doctest | `--features graphics` で `--lib graphics::display_info`・`--lib graphics::surface_config`・`--doc graphics::display_info`・`--doc graphics::surface_config` | 順に 8 passed・8 passed・3 passed・4 passed（failed は全部 0） |
| 5 | 公開 API の検査 | `make public-api-check`・`make public-name-check`・`make public-api-webgpu-check`・`make public-api-sdk-check`・`make core-deps-check`・`make doctest-error-code-check` | 終了コードはいずれも 0。`record:` の行から引いた欄は、順に `public_items_total=32633`・`public_items_total=28761 name_hits_total=0 source_hits_total=0 field_hits_total=0`・`public_items_total=8318 blocking_wait_names_total=0 pipeline_input_violations_total=0`・`sdk_type_refs_total=0 sdk_other_refs_total=0`・`unexpected=0 missing=0 forward_violations=0`。`doctest-error-code-check` は `doctest error codes ok` |
| 6 | unsafe・依存・`#[ignore]` の増減 | 1/5〜3/5 の commit `03ae1ba9`・`2945a5d6`・`bcd997a7` の `git show <sha> -- Cargo.lock deps-approved.toml`・`git show -U0 <sha> -- crates` の変更行の `unsafe` と `#[ignore` の数、2 つの実装ファイルと `tests/surface_config.rs` の `grep -c`、`grep -n forbid crates/core/src/lib.rs` | `Cargo.lock`・`deps-approved.toml` の差は 3 つの commit とも 0 行。変更行の `unsafe` と `#[ignore` は 0。3 つのファイルの `unsafe` と `#[ignore` は 0。`lib.rs:61` に `#![forbid(unsafe_code)]`。`Cargo.toml` の差は `[[test]]` の `surface_config`（`required-features = ["graphics"]`）だけ |
| 7 | crate 全体の試験 | `cargo test -p fandhe-silicon-core --features graphics` | 合計 2396 passed・0 failed・0 ignored・終了コード 0 |
| 8 | main の push の CI（`ci.yml`） | `gh run list`・`gh run view` | `bcd997a7` を祖先に持つ run 50985233921（head `a6a39f2f78914607650188deea1bdf3e99b11b90`）の結論は `success` |

品質ゲートの終了コード: `make check`・`make verify`・`make deny`・`make deps-check`・`make build-profiles`・`make profile-test-count-check`・`make wasm-verify`・`cargo fmt --all -- --check` はいずれも 0。

確かめた base は `bcd997a723e26bfef5042a1ecbb4c1f70620645f`。

### 再実行の契機

- `crates/core/src/graphics/display_info.rs`・`crates/core/src/graphics/surface_config.rs`・`crates/core/tests/surface_config.rs` を変えたとき。
- 公開 API の検査のスクリプトを変えたとき。
