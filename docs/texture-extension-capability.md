# テクスチャまわりの拡張の能力の鍵（TASK-1950）の所在と本リポの現状

TASK-1950 の作業の所在と、本リポの現状の事実を置く。spec の本文は転記しない（[spec-confidentiality](../.claude/rules/spec-confidentiality.md)）。

## 記録の所在

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-1950。ポインタのみ）。内容・理由・経緯は本書に置かない。

## サンプラーの鍵

- ファイル: `crates/core/src/texture_extension_key.rs`
- 公開のパス: `fandhe_silicon_core::texture_extension_key`（feature の条件なし）
- 鍵は `FeatureId` の `pub const`。一覧は `SAMPLER_EXTENSION_KEYS`（長さ 12・下の表の順）
- 文字列は `cap:` ＋ 英大文字・数字・`_`。定数名は接頭辞を除いた部分と同じ

| 定数 | 文字列 |
| ---- | ------ |
| `SAMPLER_EXTENDED_REDUCTION_MIN_MAX` | `cap:SAMPLER_EXTENDED_REDUCTION_MIN_MAX` |
| `SAMPLER_EXTENDED_LOD_BIAS` | `cap:SAMPLER_EXTENDED_LOD_BIAS` |
| `SAMPLER_EXTENDED_MIRROR_CLAMP_TO_EDGE` | `cap:SAMPLER_EXTENDED_MIRROR_CLAMP_TO_EDGE` |
| `SAMPLER_EXTENDED_CUSTOM_BORDER_COLOR` | `cap:SAMPLER_EXTENDED_CUSTOM_BORDER_COLOR` |
| `SAMPLER_EXTENDED_CUBIC_FILTER` | `cap:SAMPLER_EXTENDED_CUBIC_FILTER` |
| `SAMPLER_EXTENDED_VIEW_MIN_LOD` | `cap:SAMPLER_EXTENDED_VIEW_MIN_LOD` |
| `BORDER_COLOR_VIEW_SWIZZLE` | `cap:BORDER_COLOR_VIEW_SWIZZLE` |
| `SAMPLING_INSTRUCTIONS_QUERY_LOD` | `cap:SAMPLING_INSTRUCTIONS_QUERY_LOD` |
| `SAMPLING_INSTRUCTIONS_COMPARE_BIAS_GRADIENT` | `cap:SAMPLING_INSTRUCTIONS_COMPARE_BIAS_GRADIENT` |
| `SAMPLING_INSTRUCTIONS_READ_EXTENDED` | `cap:SAMPLING_INSTRUCTIONS_READ_EXTENDED` |
| `SAMPLING_INSTRUCTIONS_U16_COORDINATES` | `cap:SAMPLING_INSTRUCTIONS_U16_COORDINATES` |
| `SAMPLER_YCBCR_TO_RGB` | `cap:SAMPLER_YCBCR_TO_RGB` |

## view・画像・メモリの鍵

- 一覧は `TEXTURE_EXTENSION_KEYS`（長さ 14・下の表の順）
- 公開のパス・文字列の形はサンプラーの鍵と同じ

| 定数 | 文字列 |
| ---- | ------ |
| `MULTISAMPLE_SOURCE_BLIT` | `cap:MULTISAMPLE_SOURCE_BLIT` |
| `CUBE_NON_SEAMLESS_SAMPLING` | `cap:CUBE_NON_SEAMLESS_SAMPLING` |
| `TEXTURE_MEMORY_COMPRESSION_LOSSY` | `cap:TEXTURE_MEMORY_COMPRESSION_LOSSY` |
| `TEXTURE_MEMORY_COMPRESSION_UNIVERSAL` | `cap:TEXTURE_MEMORY_COMPRESSION_UNIVERSAL` |
| `TEXTURE_MEMORY_COMPRESSION_CONTROL` | `cap:TEXTURE_MEMORY_COMPRESSION_CONTROL` |
| `TEXTURE_MEMORY_COMPRESSION_TILING` | `cap:TEXTURE_MEMORY_COMPRESSION_TILING` |
| `LINEAR_TILING_COLOR_ATTACHMENT` | `cap:LINEAR_TILING_COLOR_ATTACHMENT` |
| `TEXTURE_3D_SLICE_VIEW_2D_SAMPLED` | `cap:TEXTURE_3D_SLICE_VIEW_2D_SAMPLED` |
| `TEXTURE_3D_SLICE_VIEW_2D_STORAGE` | `cap:TEXTURE_3D_SLICE_VIEW_2D_STORAGE` |
| `TEXTURE_3D_SLICED_VIEW` | `cap:TEXTURE_3D_SLICED_VIEW` |
| `DEPTH_STENCIL_HOST_VISIBLE_STORAGE` | `cap:DEPTH_STENCIL_HOST_VISIBLE_STORAGE` |
| `MIPMAP_GENERATION` | `cap:MIPMAP_GENERATION` |
| `DEPTH_RESOLVE` | `cap:DEPTH_RESOLVE` |
| `STENCIL_RESOLVE` | `cap:STENCIL_RESOLVE` |

## 確かめ方

```text
cargo test -p fandhe-silicon-core --lib texture_extension_key
cargo test -p fandhe-silicon-core --doc -- texture_extension_key::
```

## 鍵の一覧と文字列の試験

`crates/core/tests/texture_extension_keys.rs` が、別の crate の立場から 2 つの一覧と鍵の文字列を固定する。

| 試験 | 確かめること |
| ---- | ------------ |
| `keys_match_fixed_strings_in_order` | 長さ 12 と 14、宣言の順の文字列、定数との一致 |
| `keys_are_unique_across_both_lists` | 2 つの一覧を合わせた 26 個が重ならない |
| `keys_follow_string_rule` | `cap:` の後が英大文字で始まり、英大文字・数字・`_` だけ |
| `stem_only_strings_are_not_listed` | 語幹だけの 4 つの文字列がどちらの一覧にも無い |
| `keys_are_independent_of_other_lists` | 能力問合せ・compute 拡張・範囲外アクセスの一覧と重ならない |

```text
cargo test -p fandhe-silicon-core --test texture_extension_keys
```

## 能力問合せの返りの試験

`crates/core/tests/texture_extension_key_rows.rs` が、26 鍵を能力問合せの口に通した返りを公開のパスだけで固定する。行の値と期待はリテラルで、表は既定を一覧に無い鍵の値にした空の表から作る。

| 試験 | 確かめること |
| ---- | ------------ |
| `*_not_provided_rows` | 提供しない 3 種の理由の行で、`query_ex` がその値、`query` が `Unsupported`、`check_query_ex` が違反 0 |
| `every_key_is_not_provided_by_each_row` | 26 鍵すべてで上と同じ |
| `every_key_returns_the_provided_row` | `S2`・理由なし・根拠 `RuntimeApi` がそのまま返る |
| `every_key_returns_the_query_failure_row` | `S0`・理由なし・根拠なしが返り、行が無い値とも提供しない行とも違う |
| `every_key_without_a_row_returns_the_unlisted_value` | 空の表では `Unsupported`・`UnknownFeature`・根拠なし |
| `static_table_without_a_row_returns_the_unlisted_value` | 空の静的な表でも同じで、評価の関数は呼ばれない |
| `one_row_does_not_leak_to_other_keys` | 1 鍵だけに行を置くと、残りの 25 鍵は行が無い値 |
| `out_of_bounds_access_image_zero_returns_the_row` | 既存の画像の範囲外アクセスの鍵も置いた行を返す |
| `unsupported_without_a_reason_is_a_violation` | 理由の無い非対応は `check_query_ex` が違反を返す |

```text
cargo test -p fandhe-silicon-core --features test-support --test texture_extension_key_rows
```
