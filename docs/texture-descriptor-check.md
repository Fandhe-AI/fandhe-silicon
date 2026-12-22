# テクスチャの作成の記述子と操作の時点の検査（TASK-1942）

## 記録の所在

private spec 側の記録に従う（ポインタのみ）。`docs/spec/05-tasks.md` の TASK-1942。

## 所在

| 項目 | 内容 |
| ---- | ---- |
| 実装 | `crates/core/src/texture/descriptor_check.rs` |
| 実装（操作の時点） | `crates/core/src/texture/usage_check.rs` |
| 実装（作成の能力） | `crates/core/src/texture/capability_check.rs` |
| 公開のパス | `fandhe_silicon_core::texture::validate_texture_descriptor`、`fandhe_silicon_core::texture::max_mip_level_count`、`fandhe_silicon_core::texture::TextureUsageRole`、`fandhe_silicon_core::texture::validate_texture_usage_for_role`、`fandhe_silicon_core::texture::validate_texture_view_format`、`fandhe_silicon_core::texture::validate_texture_capabilities`、`fandhe_silicon_core::texture::TEXTURE_RENDER_ATTACHMENT`、`fandhe_silicon_core::texture::TEXTURE_TRANSIENT_ATTACHMENT`、`fandhe_silicon_core::texture::TEXTURE_MULTISAMPLE` |
| feature | 条件なし |

| 関数 | 入力 | 返し |
| ---- | ---- | ---- |
| `validate_texture_descriptor` | `&TextureDescriptor`、1 次元・2 次元・3 次元の大きさの上限、配列の層数の上限（すべて `u32`） | `Result<(), ContractError>` |
| `max_mip_level_count` | `TextureDimension`、`TextureExtent` | `u32` |
| `validate_texture_usage_for_role` | 作成の時に記録した `TextureUsage`、`TextureUsageRole` | `Result<(), ContractError>` |
| `validate_texture_view_format` | 元の `TextureFormat`、`&[TextureFormat]`（`view_formats`）、求める `TextureFormat` | `Result<(), ContractError>` |
| `validate_texture_capabilities` | `&TextureDescriptor`、`caps: &C`（`C: Capabilities + ?Sized`） | `Result<(), ContractError>` |

型の所在は [texture-types.md](texture-types.md)（TASK-371）を参照。

## 現状の振る舞い（1/6）

- 記述子を次の順に照らし、最初に当たった 1 件を `ContractError::InvalidArgument` で返す。当たらなければ `Ok(())`。
    1. 用途が空
    2. 幅・高さ・`depth_or_array_layers` のどれかが 0
    3. 次元ごとの上限の超過
    4. サンプル数が 0、2 の冪でない、または次元ごとの上限（`D1`・`D3` は 1、`D2` は 32）の超過
- 上限ちょうどは通す。上限は呼び出し側が 4 つの `u32` で渡す。`label` は読まない。
- 2 つ以上に当たる入力でも返しは `InvalidArgument` で、文言は固定しない。

上限を 1 次元 4096・2 次元 8192・3 次元 1024・層数 256 としたときの返し。

| 入力 | 返し |
| ---- | ---- |
| `D2` 1280×720×1、用途 `TEXTURE_BINDING` | `Ok(())` |
| 用途が空（3 つの次元とも） | `InvalidArgument` |
| 幅・高さ・層のどれかが 0（3 つの次元とも） | `InvalidArgument` |
| `D1` 幅 4096 / 4097 | `Ok(())` / `InvalidArgument` |
| `D1` 高さ 2 または層 2 | `InvalidArgument` |
| `D2` 幅・高さ 8192 / 8193 | `Ok(())` / `InvalidArgument` |
| `D2` 層 256 / 257 | `Ok(())` / `InvalidArgument` |
| `D3` 3 辺 1024 / どれかが 1025 | `Ok(())` / `InvalidArgument` |
| `D2` サンプル数 1・2・4・8・16・32（用途 `RENDER_ATTACHMENT`、mip 1） | `Ok(())` |
| `D2` サンプル数 0・3・64（同上） | `InvalidArgument` |
| `D1`・`D3` サンプル数 2 | `InvalidArgument` |

## 形式と次元の組・mip の段数（2/6）

サンプル数の検査に続けて、次の 4 つをこの順に照らす。どれも `ContractError::InvalidArgument` を返し、文言は固定しない。

5. 次元が `D2` でなく、形式が深度かステンシルを持つか、用途が `TRANSIENT_ATTACHMENT` を含む
6. 次元が `D1` で、形式が圧縮形式か用途が `RENDER_ATTACHMENT` を含む。または次元が `D3` で、形式が BC・ASTC 以外の圧縮形式（ETC2・EAC）
7. 形式が圧縮形式で、幅か高さがブロックの大きさの倍数でない
8. `mip_level_count` が 0 か `max_mip_level_count` の超過

`max_mip_level_count` は、`D1` が 1、`D2` が幅と高さの大きい方、`D3` が 3 辺の最大を `m` として `32 - m.leading_zeros()`、その値と 16 の小さい方を返す。

| 入力 | 返し |
| ---- | ---- |
| `D2` 1280×720×1 | 11 |
| `D2` 16384×16384×1 | 15 |
| `D2` 幅 32768 / 65536 / `u32::MAX` | 16 |
| `D2` 4×4×32 | 3 |
| `D3` 4×4×32 | 6 |
| `D1` 4096×1×1 | 1 |

`validate_texture_descriptor` の返し（上限は 1/6 と同じ）。

| 入力 | 返し |
| ---- | ---- |
| `D1`・`D3` の `Depth32Float`・`Stencil8` | `InvalidArgument` |
| `D1`・`D3` の用途 `TRANSIENT_ATTACHMENT` | `InvalidArgument` |
| `D2` の `Depth32Float` | `Ok(())` |
| `D1` の `Bc1RgbaUnorm`、`D1` の用途 `RENDER_ATTACHMENT` | `InvalidArgument` |
| `D3` の `Bc1RgbaUnorm` 8×8×2、ASTC 6x6 の 12×12×2 | `Ok(())` |
| `D3` の `Etc2Rgb8Unorm` 8×8×2 | `InvalidArgument` |
| `D3` の `Rgba8Unorm`、用途 `RENDER_ATTACHMENT` | `Ok(())` |
| `D2` の `Bc1RgbaUnorm` 8×8 / 6×8 / 8×6 | `Ok(())` / `InvalidArgument` / `InvalidArgument` |
| `D2` の ASTC 6x6 12×12 / 8×8 | `Ok(())` / `InvalidArgument` |
| `D2` の `Rgba8Unorm` 7×5 | `Ok(())` |
| `D2` 1280×720 の mip 11 / 12 / 0 | `Ok(())` / `InvalidArgument` / `InvalidArgument` |
| `D3` 4×4×32 の mip 6 / 7 / 0 | `Ok(())` / `InvalidArgument` / `InvalidArgument` |
| `D1` の mip 1 / 2 | `Ok(())` / `InvalidArgument` |

## 一時的な描画先・マルチサンプル・view_formats（3/6）

mip の段数の検査に続けて、次の 3 つをこの順に照らす（番号は上の続き）。どれも `ContractError::InvalidArgument` を返し、文言は固定しない。

9. 用途が `TRANSIENT_ATTACHMENT` を含み、用途が `TRANSIENT_ATTACHMENT | RENDER_ATTACHMENT` とちょうど同じでないか、`mip_level_count` が 1 でないか、`depth_or_array_layers` が 1 でないか、`view_formats` が空でない
10. サンプル数が 1 より大きく、`mip_level_count` が 1 でないか、用途が `STORAGE_BINDING` を含むか、`RENDER_ATTACHMENT` を含まない
11. `view_formats` のどれかの要素が、元の形式と同じでなく、`remove_srgb_suffix()` が元の形式の `remove_srgb_suffix()` と同じでもない

照らす順の全体は 1〜11 の番号の順（用途の空、大きさの 0、次元ごとの上限、サンプル数、次元との組、D1・D3 の圧縮と描画先、ブロックの倍数、mip の段数、9、10、11）。

`D2` 16×16 の `Rgba8Unorm`、上限は 1/6 と同じ。

| 入力 | 返し |
| ---- | ---- |
| 用途 `TRANSIENT_ATTACHMENT \| RENDER_ATTACHMENT`、mip 1、層 1、`view_formats` 空（サンプル数 1 / 4） | `Ok(())` |
| 上に `COPY_SRC` を足す、または `TRANSIENT_ATTACHMENT` だけ | `InvalidArgument` |
| 上の用途で mip 2、層 2、`view_formats` に `Rgba8UnormSrgb` | `InvalidArgument` |
| サンプル数 4、用途 `RENDER_ATTACHMENT`、mip 1 | `Ok(())` |
| サンプル数 4 で mip 2、`STORAGE_BINDING` を足す、`RENDER_ATTACHMENT` なし | `InvalidArgument` |
| サンプル数 1 で mip 2・`STORAGE_BINDING`・`RENDER_ATTACHMENT` なし | `Ok(())` |
| `Rgba8Unorm` の `view_formats` が `[Rgba8UnormSrgb]` / `[Rgba8Unorm]` | `Ok(())` |
| `Rgba8Unorm` の `view_formats` が `[Bgra8Unorm]` / `[Rgba8UnormSrgb, Bgra8Unorm]` | `InvalidArgument` |
| `Bgra8UnormSrgb` の `view_formats` が `[Bgra8Unorm]` | `Ok(())` |
| ASTC 6x6 `Unorm` の `view_formats` が `[UnormSrgb]` / `[Unorm]` / `[Hdr]` | `Ok(())` / `Ok(())` / `InvalidArgument` |

## 操作の時点の用途と view の形式（4/6）

作成の記述子の検査とは別の関数で、作成の時に記録した値を引数で受けて、操作の時点の用途と view の形式を照らす。どちらも `ContractError::InvalidArgument` を返し、文言は固定しない。

役割と要る用途（どれも 1 ビット）。

| `TextureUsageRole` | 要る用途 |
| ------------------ | -------- |
| `CopySource` | `COPY_SRC` |
| `CopyDestination` | `COPY_DST` |
| `TextureBinding` | `TEXTURE_BINDING` |
| `StorageBinding` | `STORAGE_BINDING` |
| `StorageAtomic` | `STORAGE_ATOMIC` |
| `RenderAttachment` | `RENDER_ATTACHMENT` |

`validate_texture_usage_for_role` の返し。

| 入力 | 返し |
| ---- | ---- |
| 要る用途だけ（6 役割とも） | `Ok(())` |
| 要る用途だけを除いた残り（6 役割とも） | `InvalidArgument` |
| 空の用途（6 役割とも） | `InvalidArgument` |
| 7 つの用途すべての和（6 役割とも） | `Ok(())` |
| `STORAGE_ATOMIC` だけで `StorageBinding` / `StorageAtomic` | `InvalidArgument` / `Ok(())` |
| `COPY_SRC` と `TEXTURE_BINDING` の和で `CopySource` / `CopyDestination` | `Ok(())` / `InvalidArgument` |

`validate_texture_view_format` の返し。

| 入力 | 返し |
| ---- | ---- |
| 求める形式が元の形式と同じ | `Ok(())` |
| 求める形式が `view_formats` にある | `Ok(())` |
| 元の形式とも `view_formats` のどれとも違う | `InvalidArgument` |
| `view_formats` が空で、求める形式が元の形式の sRGB の対 | `InvalidArgument` |

## 作成の能力の検査（7/10）

`validate_texture_capabilities(desc, caps)` は、`validate_texture_descriptor` が `Ok` を返した記述子を `caps` に上から照らし、最初に当たった 1 件を返す。当たらなければ `Ok(())`。`label` と上限は読まない。要る段階はどれも `CapabilityLevel::S2`。

| 順 | 条件 | 返し |
| -- | ---- | ---- |
| 1 | 形式が `required_feature()` を持ち、その鍵が足りない | `CapabilityInsufficient`（その鍵） |
| 2 | `D3` で、BC なら BC の 3 次元の鍵、ASTC なら ASTC の 3 次元の鍵が足りない | `CapabilityInsufficient`（その鍵） |
| 3 | サンプル数 > 1 かつ層 > 1 で、`FEATURE_MULTISAMPLE_ARRAY` が足りない | `CapabilityInsufficient` |
| 4 | サンプル数 > 1 で、`TEXTURE_MULTISAMPLE` が足りない | `CapabilityInsufficient` |
| 5 | サンプル数 > 1 で、`Multisample<N>`（N は 2・4・8・16）の要素が足りない。ほかの数は `Unsupported` | `CapabilityInsufficient`（形式の鍵）。形式の鍵が無ければ `InvalidArgument` |
| 6 | 用途が `STORAGE_ATOMIC` を含み、`FEATURE_TEXTURE_ATOMIC` が足りない | `CapabilityInsufficient` |

| 定数 | 文字列 |
| ---- | ------ |
| `TEXTURE_RENDER_ATTACHMENT` | `cap:TEXTURE_RENDER_ATTACHMENT` |
| `TEXTURE_TRANSIENT_ATTACHMENT` | `cap:TEXTURE_TRANSIENT_ATTACHMENT` |
| `TEXTURE_MULTISAMPLE` | `cap:TEXTURE_MULTISAMPLE` |

確かめ方は `cargo test -p fandhe-silicon-core --lib capability_check` と `--doc validate_texture_capabilities`。

## 描画先の鍵・形式の用途・view_formats（8/10）

同じ関数が、7/10 の 6 番の後に次を順に照らす。要る段階はどれも `S2`。

| 順 | 条件 | 返し |
| -- | ---- | ---- |
| 7 | 用途が `RENDER_ATTACHMENT` を含み、`TEXTURE_RENDER_ATTACHMENT` が足りない | `CapabilityInsufficient` |
| 8 | 用途が `TRANSIENT_ATTACHMENT` を含み、`TEXTURE_TRANSIENT_ATTACHMENT` が足りない | `CapabilityInsufficient` |
| 9 | 用途に含まれるビットの形式の用途の要素（`UsageCopySrc`・`UsageCopyDst`・`UsageTextureBinding`・`UsageStorageBinding`・`UsageRenderAttachment`・`UsageTransientAttachment`・`UsageStorageAtomic` の順）が足りない | `CapabilityInsufficient`（形式の鍵、`actual` は要素の段階）。形式の鍵が無ければ `InvalidArgument` |
| 10 | `view_formats` に元の形式と違う形式があり、`DOWNLEVEL_VIEW_FORMATS` が足りない | `CapabilityInsufficient` |

`view_formats` が元の形式だけなら 10 は照らさない。確かめ方は `cargo test -p fandhe-silicon-core --lib capability_check`。

## 対応するテスト

`crates/core/src/texture/descriptor_check.rs` の `mod tests`:
`descriptor_check_empty_usage_is_rejected`・`descriptor_check_zero_extent_is_rejected`・`descriptor_check_d1_limits`・`descriptor_check_d2_limits`・`descriptor_check_d3_limits`・`descriptor_check_limits_are_not_swapped`・`descriptor_check_sample_count`・`descriptor_check_max_mip_level_count_values`・`descriptor_check_depth_stencil_and_transient_need_d2`・`descriptor_check_d1_rejects_compressed_and_render_attachment`・`descriptor_check_d3_compressed_formats`・`descriptor_check_compressed_block_multiple`・`descriptor_check_mip_level_count`・`descriptor_check_transient_attachment`・`descriptor_check_multisample`・`descriptor_check_view_formats_compatibility`。
doctest は `validate_texture_descriptor` の `///` に 1 本（`Ok`・用途が空・幅 8193）、`max_mip_level_count` の `///` に 1 本。

`crates/core/src/texture/usage_check.rs` の `mod tests`:
`texture_usage_check_roles_accept_required_usage`・`texture_usage_check_roles_reject_missing_usage`・`texture_usage_check_empty_usage_is_rejected`・`texture_usage_check_all_usages_pass`・`texture_usage_check_storage_atomic_alone_is_not_storage_binding`・`texture_usage_check_roles_require_distinct_single_bits`・`texture_usage_check_error_names_role_and_usage`・`texture_usage_check_view_format`。
doctest は `validate_texture_usage_for_role` と `validate_texture_view_format` の `///` に 1 本ずつ。

`crates/core/src/texture/capability_check.rs` の `mod tests`:
`capability_check_plain_texture_is_ok`・`capability_check_format_feature_missing`・`capability_check_sliced_3d_bc`・`capability_check_sliced_3d_astc`・`capability_check_format_feature_before_sliced_3d`・`capability_check_uncompressed_3d_skips_sliced_keys`・`capability_check_multisample_array`・`capability_check_multisample_single_layer_skips_array_key`・`capability_check_multisample_key`・`capability_check_multisample_element`・`capability_check_multisample_count_without_element`・`capability_check_texture_atomic`・`capability_check_array_key_before_element`・`capability_check_multisample_key_before_element`・`capability_check_unrelated_rows_do_not_match`・`capability_check_render_attachment_key`・`capability_check_transient_attachment_key`・`capability_check_storage_atomic_usage_element`・`capability_check_atomic_key_before_usage_element`・`capability_check_usage_elements_follow_bit_order`・`capability_check_view_formats_key`・`capability_check_same_view_format_skips_key`・`capability_check_usage_element_before_view_formats_key`・`capability_check_multisample_key_before_render_attachment_key`・`capability_check_sample_element_before_render_attachment_key`・`capability_check_atomic_key_before_render_attachment_key`・`capability_check_render_key_before_transient_key`・`capability_check_transient_key_before_usage_element`・`capability_check_key_strings`。
doctest は `validate_texture_capabilities` の `///` に 1 本。

`crates/core/tests/texture_descriptor_check.rs`（外の crate の統合の試験）:
`empty_usage_is_rejected`・`d1_limits`・`d2_limits`・`d3_limits`・`mip_level_count_limits`・`sample_count_values`・`transient_attachment_constraints`・`view_formats_compatibility`・`compressed_block_multiple`・`usage_roles`・`render_attachment_dimension`・`rejection_is_repeatable`・`rejection_is_invalid_argument_only`。

`crates/core/tests/texture_capability_check.rs`（外の crate の統合の試験）:
`format_required_feature_is_checked`・`sliced_3d_compression_is_checked`・`multisample_array_is_checked`・`device_texture_keys_are_checked`・`format_sample_counts_are_checked`・`texture_atomic_is_checked`・`format_usages_are_checked`・`view_formats_capability_is_checked`・`capability_order_is_fixed`・`descriptor_errors_come_before_capabilities`・`capability_rejection_is_repeatable`。

## 項目ごとの受理と拒否の入力の試験（5/6）

置き場は `crates/core/tests/texture_descriptor_check.rs`（feature なし。公開のパスだけを使う外の crate の試験）。記述子は `TextureDescriptor::new` で作って欄を書き換え、上限は 1 次元 4096・2 次元 8192・3 次元 1024・層 256 の互いに違う値で渡す。拒否は `ContractError::InvalidArgument` の種類まで照らし、文言は照らさない。

| 試験の名前 | 入力 | 期待 |
| ---------- | ---- | ---- |
| `empty_usage_is_rejected` | 3 つの次元で用途が空 | `InvalidArgument` |
| `d1_limits` | 幅 4096 / 4097、高さ 2、層 2、サンプル 2、mip 2、`Depth32Float`、`Bc1RgbaUnorm`、`RENDER_ATTACHMENT`、`TRANSIENT_ATTACHMENT` | `Ok(())` / 残りは `InvalidArgument` |
| `d2_limits` | 幅・高さ 8192、層 256 / それぞれ + 1 と 0 | `Ok(())` / `InvalidArgument` |
| `d3_limits` | 3 辺 1024 / 各辺 1025、サンプル 2、`Depth32Float`、`TRANSIENT_ATTACHMENT`、`Etc2Rgb8Unorm` 8×8×2 / `Bc1RgbaUnorm` 8×8×2、ASTC 6x6 の 12×12×2、`RENDER_ATTACHMENT` | `Ok(())` / `InvalidArgument` / `Ok(())` |
| `mip_level_count_limits` | `D2` 1280×720 の mip 11 / 12 / 0、`D3` 4×4×32 の mip 6 / 7 / 0、2 次元の上限 65536 で幅 65536 の mip 16 / 17、`max_mip_level_count` の値（11・16・6・1） | `Ok(())` / `InvalidArgument` / `InvalidArgument` |
| `sample_count_values` | `D2` で 1・2・4・8・16・32 / 0・3・64、サンプル 4 で mip 2・`STORAGE_BINDING` を足す・`RENDER_ATTACHMENT` なし | `Ok(())` / `InvalidArgument` |
| `transient_attachment_constraints` | `TRANSIENT_ATTACHMENT \| RENDER_ATTACHMENT`（サンプル 1 / 4） / `COPY_SRC` を足す、`TRANSIENT_ATTACHMENT` だけ、mip 2、層 2、`view_formats` あり | `Ok(())` / `InvalidArgument` |
| `view_formats_compatibility` | 記述子の `view_formats`（`Rgba8Unorm` に `[Rgba8UnormSrgb]`・`[Rgba8Unorm]`、`Bgra8UnormSrgb` に `[Bgra8Unorm]`、ASTC 6x6 `Unorm` に `[UnormSrgb]`）/ （`Rgba8Unorm` に `[Bgra8Unorm]`・`[Rgba8UnormSrgb, Bgra8Unorm]`、ASTC 6x6 `Unorm` に `[Hdr]`）。`validate_texture_view_format` は元と同じ・列にある / どちらでもない / 列が空で元と同じだけ | `Ok(())` / `InvalidArgument` |
| `compressed_block_multiple` | `Bc1RgbaUnorm` 8×8 / 6×8 / 8×6、ASTC 6x6 の 12×12 / 8×8 | `Ok(())` / `InvalidArgument` |
| `usage_roles` | 6 役割の要る用途だけ・7 つの和 / 要る用途を除いた残り・空、`STORAGE_ATOMIC` だけで `StorageBinding`、`STORAGE_BINDING \| STORAGE_ATOMIC` で両方、`STORAGE_BINDING` だけで `StorageAtomic` | `Ok(())` / `InvalidArgument` |
| `render_attachment_dimension` | 用途 `RENDER_ATTACHMENT` の `D1` / `D2`・`D3` | `InvalidArgument` / `Ok(())` |
| `rejection_is_repeatable` | 拒否の入力と受理の入力を同じ引数で 2 回 | 同じ `Err`、同じ `Ok(())` |
| `rejection_is_invalid_argument_only` | 拒否の入力の一覧（記述子・役割・view の形式） | どれも `InvalidArgument` だけ |

## 作成の能力の検査の項目ごとの試験（9/10）

置き場は `crates/core/tests/texture_capability_check.rs`（feature なし。公開のパスだけを使う外の crate の試験）。`caps` は試験の中だけの `Capabilities` の実装で、既定はどの鍵も形式の要素も `S2`。試験ごとに鍵・`feature:` の鍵・形式の要素の段階を差し替え、問合せの呼ばれた数を数える。記述子は先に `validate_texture_descriptor`（上限 4096・8192・1024・256）が `Ok(())` を返すことを確かめてから渡す。能力の不足は返しの値の全体（`feature`・`required`・`actual`）を照らす。

| 試験の名前 | 入力と期待 |
| ---------- | ---------- |
| `format_required_feature_is_checked` | BC 形式で BC の鍵が `Unsupported` は不足 / 形式の機能が要らない形式は鍵が全部 `Unsupported` でも `Ok(())` |
| `sliced_3d_compression_is_checked` | 3 次元の BC・ASTC は各 3 次元の鍵、形式の鍵が先、圧縮でない 3 次元は `Ok(())` |
| `multisample_array_is_checked` | サンプル 4 で層 2 は配列の鍵が不足、層 1 は `Ok(())`、要素と同時でも配列の鍵が先 |
| `device_texture_keys_are_checked` | 3 つの鍵の文字列と、各鍵の段階が足りない作成の拒否 |
| `format_sample_counts_are_checked` | サンプル 4 で `Multisample4` が不足 / サンプル 32 は全部 `S2` でも不足 / マルチサンプルの鍵が先 |
| `texture_atomic_is_checked` | atomic の鍵、用途の要素、両方不足のとき鍵が先 |
| `format_usages_are_checked` | atomic の要素、`COPY_SRC` の要素の不足（宣言の順で先を返す）、`TEXTURE_BINDING` の要素 |
| `view_formats_capability_is_checked` | 元と違う `view_formats` は下位の鍵が不足 / 元と同じだけなら `Ok(())` / 用途の要素が先 |
| `capability_order_is_fixed` | 上の各組で、上から照らして最初の 1 件を返す |
| `descriptor_errors_come_before_capabilities` | 記述子の検査を先に呼ぶ組で、記述子の誤りは `InvalidArgument` を返し問合せは 0 回 / 通る記述子は 1 回以上 |
| `capability_rejection_is_repeatable` | 拒否の入力は同じ `Err`、受理の入力は同じ `Ok(())` |

## 確かめ方

```sh
cargo test -p fandhe-silicon-core --lib descriptor_check
cargo test -p fandhe-silicon-core --doc validate_texture_descriptor
cargo test -p fandhe-silicon-core --doc max_mip_level_count
cargo test -p fandhe-silicon-core --lib texture::usage_check
cargo test -p fandhe-silicon-core --doc validate_texture_usage_for_role
cargo test -p fandhe-silicon-core --doc validate_texture_view_format
cargo test -p fandhe-silicon-core --test texture_descriptor_check
cargo test -p fandhe-silicon-core --lib capability_check
cargo test -p fandhe-silicon-core --doc validate_texture_capabilities
cargo test -p fandhe-silicon-core --test texture_capability_check
make verify
```

## 完了の条件の確かめ（6/6）

6/6（#7661）で、本リポで観測できる事実だけを記録した（ポインタ: `docs/spec/05-tasks.md` の TASK-1942）。GPU の実機なしの Linux で実行し、件数は実測。コードと試験は変えていない。

| # | 確かめる項目 | 方法 | 結果 |
| - | ------------ | ---- | ---- |
| (1) | 検査が共通の crate の純粋関数として公開されている | `grep -n 'mod descriptor_check\|mod usage_check\|pub use' crates/core/src/texture.rs`、`cargo check -p fandhe-silicon-core`（feature なし） | `texture.rs` の 476・477・479・480 行目、終了コード 0 |
| (2) | 記述子の検査 | `cargo test -p fandhe-silicon-core --test texture_descriptor_check` の `empty_usage_is_rejected`・`d1_limits`・`d2_limits`・`d3_limits`・`mip_level_count_limits`・`sample_count_values`・`compressed_block_multiple`・`render_attachment_dimension` | 8 本とも `ok` |
| (3) | `view_formats` の互換と view の形式 | 同上の `view_formats_compatibility` | `ok` |
| (4) | 操作の時点の用途 | 同上の `usage_roles`・`render_attachment_dimension` | 2 本とも `ok` |
| (5) | 一時的な描画先の作成の制約 | 同上の `transient_attachment_constraints` | `ok` |
| (6) | 上限ちょうど・上限超過・用途が空・互換でない形式の入力が試験にある | `d1_limits`・`d2_limits`・`d3_limits`・`mip_level_count_limits`、`empty_usage_is_rejected`、`view_formats_compatibility`、`rejection_is_repeatable`・`rejection_is_invalid_argument_only` | 8 本とも `ok`（`--test texture_descriptor_check` 全体で 13 passed） |
| (7) | 背後実装を呼ばない | `grep -n '^use ' crates/core/src/texture/*.rs`、`git show --stat <sha> -- crates/core/src/stub_device.rs crates/contract`（`ec6e802`・`6a5a9ca`・`d69aa27`・`d538c17`・`f72b280` のそれぞれ） | `use` はファイルごとに 3 行で `super::`・`crate::` だけ、5 コミットとも差分 0 |
| (8) | 依存 0・unsafe 0 | 5 コミットそれぞれで `git show --stat <sha> -- Cargo.lock deps-approved.toml crates/core/Cargo.toml`、`grep -c unsafe crates/core/src/texture/*.rs`、`grep -n forbid crates/core/src/lib.rs`、`grep -c '^\[\[approval\]\]' deps-approved.toml`、`cargo tree -p fandhe-silicon-core -e normal --depth 1` | 5 コミットとも差分 0、`unsafe` は 2 ファイルとも 0 件、35 行目に `#![forbid(unsafe_code)]`、承認の記録 4 件、core の外部依存 0 件 |
| (9) | 試験の件数と CI | `--lib descriptor_check`・`--lib texture::usage_check`・`--doc validate_texture`・`--doc max_mip`、`make verify`、`make wasm-verify` | 16 passed・8 passed・3 passed・1 passed。`make verify`・`make wasm-verify` は終了コード 0 |

完了の条件の正は private spec 側の記録に従う（ポインタのみ。`docs/spec/05-tasks.md` の TASK-1942）。確かめた base は `f72b280ade1ad80a3c5c2ab4495a6c053addeb77`。

追加で流したコマンド。

```text
cargo check -p fandhe-silicon-core
make wasm-verify
```

### 再実行の契機

- `crates/core/src/texture/descriptor_check.rs`・`crates/core/src/texture/usage_check.rs`・`crates/core/tests/texture_descriptor_check.rs` を変えたとき
- `TextureFormat`・`TextureUsage` に値が増えたとき

## 完了の条件の確かめ（10/10）

10/10（#22598）で、本リポで観測できる事実だけを記録した（ポインタ: `docs/spec/05-tasks.md` の TASK-1942）。GPU の実機なしの Linux で実行し、件数は実測。引いたコミットは `1e841f6a32e333c6d86d7097548cecf8e8e53cfc`。

| # | 確かめる項目 | 方法 | 結果 |
| - | ------------ | ---- | ---- |
| (1) | 作成の能力の検査の名前の公開 | `git grep -nE '^ *pub (const\|fn) (TEXTURE_RENDER_ATTACHMENT\|TEXTURE_TRANSIENT_ATTACHMENT\|TEXTURE_MULTISAMPLE\|validate_texture_capabilities)\b' -- crates`、`texture.rs` の `pub use capability_check::`、`cargo check -p fandhe-silicon-core`（feature なし） | 定義は各 1 件（計 4）、再公開 1 か所（511 行目）、終了コード 0 |
| (2) | 項目ごとの試験 | `cargo test -p fandhe-silicon-core --test texture_capability_check` | 「対応するテスト」の並びの 11 本とも `ok` |
| (3) | 試験の件数 | `--lib capability_check`・`--doc validate_texture_capabilities`・`--test texture_capability_check` | 29 passed・1 passed・11 passed（failed 0・ignored 0） |
| (4) | 背後実装を呼ばない | `grep -n '^use ' crates/core/src/texture/capability_check.rs`、`git show --stat --format= <sha> -- crates/contract crates/core/src/stub_device.rs`（`546fd49d`・`d3d1234f`・`1e841f6a` のそれぞれ） | `use` は `super::`・`crate::` だけ、3 コミットとも差分 0 |
| (5) | 依存 0・unsafe 0 | 3 コミットそれぞれで `git show --stat --format= <sha> -- Cargo.toml Cargo.lock deps-approved.toml crates/core/Cargo.toml`、`grep -c unsafe`（`capability_check.rs`・`texture_capability_check.rs`）、`grep -n 'forbid(unsafe_code)' crates/core/src/lib.rs` | 3 コミットとも差分 0、`unsafe` は 2 ファイルとも 0 件、59 行目に `#![forbid(unsafe_code)]` |
| (6) | `#[ignore]` の数 | `grep -cE '^ *#\[ignore'`（上の 2 ファイル） | 2 ファイルとも 0 件 |
| (7) | main の push の CI | `gh run list --branch main --workflow ci.yml --event push` | `50472591867`（head `a1b7a742`。`1e841f6a` を祖先に持つ）が `success` |

完了の条件の正は private spec 側の記録に従う（ポインタのみ。`docs/spec/05-tasks.md` の TASK-1942）。

## 段の表

| 段 | Issue | 内容 |
| -- | ----- | ---- |
| 1/6 | #7656 | 記述子の検査（用途の空・大きさの 0・次元ごとの上限・サンプル数） |
| 2/6 | #7657 | 形式と次元の組・圧縮のブロック・mip の段数の検査と上限 |
| 3/6 | #7658 | 一時的な描画先・マルチサンプル・view_formats の互換の検査 |
| 4/6 | #7659 | 操作の時点の用途と view の形式の検査 |
| 5/6 | #7660 | 項目ごとの受理と拒否の入力の試験 |
| 6/6 | #7661 | 完了の条件の確かめ（本頁の 6/6 の節） |
| 7/10 | #22595 | 作成の能力の検査の関数と機能の鍵・サンプル数・atomic の照らし |
| 8/10 | #22596 | 作成の能力の検査の描画先の鍵・形式の用途・view_formats の照らし |
| 9/10 | #22597 | 作成の能力の検査の項目ごとの試験 |
| 10/10 | #22598 | 完了の条件の確かめ（本頁の 10/10 の節） |

- 関連: storage texture のアクセスの型と束縛の検査は [storage-texture-access.md](storage-texture-access.md)（TASK-1944）。
- 関連: 一時的な描画先を描画パスに置くときの検査は [transient-attachment-check.md](transient-attachment-check.md)。
