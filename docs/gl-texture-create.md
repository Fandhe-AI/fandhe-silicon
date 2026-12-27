# GL の背後実装のテクスチャの target と確保の方式・形式の対応表（TASK-2649・TASK-2650）

GL の背後実装が、テクスチャの記述子から GL の target と確保の方式を選ぶ関数の所在と返す値、GL の形式の対応表を置く。
対応は TASK-2649・TASK-2650（private spec 側の記録に従う。ポインタのみ）。

## 所在

| 項目 | 事実 | 確かめ方 |
| ---- | ---- | -------- |
| 選ぶ関数 | `crates/contract/src/backend_gl/texture.rs` の `choose_storage`。子モジュールは非公開で、`#![forbid(unsafe_code)]` | 同ファイル |
| GL の呼び出し | 無い。`Current`（[gl-backend-skeleton](gl-backend-skeleton.md)）を受け取らない | 同ファイルの `use` と署名 |
| 呼ぶ所 | 試験だけ。`Device::textures()` を持つ GL の device は無い | `grep -rn 'choose_storage' crates` |
| 前提 | `validate_texture_descriptor` が `Ok` を返した記述子に使う（[texture-descriptor-check](texture-descriptor-check.md)） | 同ファイル |
| 試験 | `backend_gl::texture::tests` | 下のコマンド |

## 返す値

上から順に照らし、最初に当たった行の値を返す。

| 記述子 | 返す値 | 試験 |
| ------ | ------ | ---- |
| 形式が `NV12` | `FEATURE_TEXTURE_FORMAT_NV12` を載せた `CapabilityInsufficient` | `two_plane_formats_are_refused_for_every_storage` |
| 形式が `P010` | `FEATURE_TEXTURE_FORMAT_P010` を載せた `CapabilityInsufficient` | 同上 |
| 1 次元 | `GL_TEXTURE_2D` のテクスチャ | `one_dimension_becomes_a_two_dimensional_target` |
| 3 次元 | `GL_TEXTURE_3D` のテクスチャ | `three_dimensions_keep_their_target_for_any_depth` |
| 2 次元で、標本数も層数も 2 以上 | `FEATURE_MULTISAMPLE_ARRAY` を載せた `CapabilityInsufficient` | `multisampled_layers_are_refused` |
| 2 次元で、用途が `RENDER_ATTACHMENT`・`TRANSIENT_ATTACHMENT` だけ、層数と mip の段数が 1 | renderbuffer。標本数が 2 以上なら、標本数を持つ別の値 | `only_a_single_image_used_as_an_attachment_is_a_renderbuffer` |
| 2 次元で、標本数が 2 以上 | `GL_TEXTURE_2D_MULTISAMPLE` のテクスチャ | 同上 |
| 2 次元で、層数が 1 | `GL_TEXTURE_2D` のテクスチャ | `two_dimensions_are_told_apart_by_layers_and_shape` |
| 2 次元の正方形で、層数が 6 | `GL_TEXTURE_CUBE_MAP` のテクスチャ | 同上 |
| 2 次元の正方形で、層数が 12 以上の 6 の倍数 | 引数 `cube_arrays` が真なら `GL_TEXTURE_CUBE_MAP_ARRAY`、偽なら `GL_TEXTURE_2D_ARRAY` のテクスチャ | 同上 |
| 2 次元のほかの層数と形 | `GL_TEXTURE_2D_ARRAY` のテクスチャ | 同上 |

- 3 つの `CapabilityInsufficient` は、要る段階が `S2`、実際の段階が `Unsupported` で、その機能を持たない device に `validate_texture_capabilities` が返す値と同じ
- target の番号は `targets_have_the_gl_numbers` が照らす

コマンドは `cargo test -p fandhe-silicon-contract --no-default-features --features backend-gl --lib backend_gl::texture`。

## GL の形式

`crates/contract/src/backend_gl/format.rs`（TASK-2650 のポインタ）にある。GL は呼ばない。試験は `backend_gl::format::tests`。

| 関数 | 事実 | 試験 |
| ---- | ---- | ---- |
| `describe` | 契約の形式から、内部の形式と、画素の並び（成分の並びと型）を返す。`NV12`・`P010` は `None` | `only_the_multi_planar_formats_are_absent`・`some_formats_have_these_numbers` |
| `describe` | 圧縮した形式は、画素の並びを持たない。ほかの形式の画素の大きさは、契約の形式の `block_copy_size` が値を返す形式では同じ | `only_compressed_formats_have_no_pixels`・`a_pixel_has_the_size_of_the_contract_format` |
| `describe` | 内部の形式が同じになるのは、`Bgra8*` と `Rgba8*`、`R64Uint` と `Rg32Uint`、ASTC の同じブロックの `Hdr` と `Unorm` だけ | `formats_share_an_internal_format_only_where_gl_has_no_other` |
| `needs_nearest` | 整数・`Stencil8`・32 ビットの float の色の形式で真 | `integers_stencil_and_wide_floats_need_the_nearest_filter` |

- 表に在ることは、その形式を context が作れることを意味しない

コマンドは `cargo test -p fandhe-silicon-contract --no-default-features --features backend-gl --lib backend_gl::format`。

## 完了の条件の確かめ（TASK-2649 の 2/2）

private spec 側の記録に従う（ポインタのみ）。
時点のコミット: `c062521f426245a965ef3ea489cb21f4e6351c9a`。手元の確かめは、このコミットにこの頁の変更を当てた作業木で流した。

| # | 確かめる項目 | 方法 | 結果 |
| - | ------------ | ---- | ---- |
| 1 | 1/2 の squash と PR | `git merge-base --is-ancestor c062521f <時点のコミット>` | `c062521f`（#22992）。終了コード 0 |
| 2 | `backend-gl` だけの組の単体試験と `unsafe` の個数の試験（手元） | `cargo test -p fandhe-silicon-contract --no-default-features --features backend-gl --lib --test backend_gl_unsafe_count --test common_unsafe_count_samples` | 終了コード 0。`--lib` は 110 passed、`backend_gl_unsafe_count` は 1 passed、`common_unsafe_count_samples` は 16 passed。どれも 0 failed |
| 3 | 3 つの feature の組の単体試験（手元） | `cargo test -p fandhe-silicon-contract --no-default-features --features backend-gl,test-support,api-validation --lib backend_gl` | 終了コード 0。68 passed、0 failed |
| 4 | 「返す値」の節の試験（手元） | 2 と 3 の出力にある試験の名前との照らし | 節の 7 個（`targets_have_the_gl_numbers` を含む）がすべてどちらの出力にもあり、ok |
| 5 | main の push の CI | `gh run view 51540090548` と `git merge-base --is-ancestor c062521f c062521f426245a965ef3ea489cb21f4e6351c9a` | run `51540090548`（headSha `c062521f426245a965ef3ea489cb21f4e6351c9a`）は completed / success。祖先の確かめは終了コード 0 |

## 関連

- [gl-backend-skeleton](gl-backend-skeleton.md)
- [texture-types](texture-types.md)
- [texture-descriptor-check](texture-descriptor-check.md)
