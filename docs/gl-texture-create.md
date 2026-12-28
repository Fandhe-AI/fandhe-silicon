# GL の背後実装のテクスチャの target と確保の方式・確保の呼び方・形式の対応表・確保の関数・device での作成と破棄（TASK-2649・TASK-2650）

GL の背後実装が、テクスチャの記述子から GL の target と確保の方式を選ぶ関数の所在と返す値、確保の呼び方、GL の形式の対応表、確保の関数と作った物の名前の型、device での作成と破棄を置く。
対応は TASK-2649・TASK-2650（private spec 側の記録に従う。ポインタのみ）。

## 所在

| 項目 | 事実 | 確かめ方 |
| ---- | ---- | -------- |
| 選ぶ関数 | `crates/contract/src/backend_gl/texture.rs` の `choose_storage`。子モジュールは非公開で、`#![forbid(unsafe_code)]` | 同ファイル |
| GL の呼び出し | 無い。`Current`（[gl-backend-skeleton](gl-backend-skeleton.md)）を受け取らない | 同ファイルの `use` と署名 |
| 呼ぶ所 | `choose_storage` は同じファイルの `plan` と試験から呼ぶ。`plan` は device の作成（`device/textures.rs`）と試験から呼び、device の作成へ届くのは試験だけ。`Device::textures()` を持つ GL の device は無い | `grep -rn -e 'choose_storage(' -e 'plan(' crates/contract/src/backend_gl` |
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

## 確保の呼び方

`texture.rs` の `plan`（TASK-2650 のポインタ）が、記述子と、context が持つもの（`Support`）から選ぶ。GL は呼ばない。

| 版 | cube の配列 | `glTexStorage2D`・`glTexStorage3D` | 標本数が 2 以上のテクスチャ |
| -- | ----------- | ---------------------------------- | --------------------------- |
| GL 3.3 | 無い | 無い | `glTexImage2DMultisample` |
| GL 4.0・4.1 | 在る | 無い | 同上 |
| GL 4.2 | 在る | 在る | 同上 |
| GL 4.3 以上 | 在る | 在る | `glTexStorage2DMultisample` |
| GLES 3.0 | 無い | 在る | 無い |
| GLES 3.1 | 拡張 `GL_EXT_texture_cube_map_array` があれば在る | 在る | `glTexStorage2DMultisample` |
| GLES 3.2 以上 | 在る | 在る | 同上 |

表は `the_version_decides_what_can_be_allocated` が照らす。

| 場合 | 選ぶもの・返す値 | 試験 |
| ---- | ---------------- | ---- |
| renderbuffer | 標本数が 1 なら `glRenderbufferStorage`、2 以上なら `glRenderbufferStorageMultisample`。どの版でも同じ | `a_renderbuffer_is_planned_with_its_samples` |
| 標本数が 1 で、`glTexStorage*` が在る | 全部の段を 1 回で確保する | `a_texture_is_planned_in_one_call_when_the_context_can` |
| 標本数が 1 で、`glTexStorage*` が無い | 段ごと、cube は面ごとに確保する。大きさは段ごとに半分（最小 1）で、層数は変わらない | 同上・`images_are_halved_for_each_level` |
| 上の行で、圧縮した形式 | その形式の `required_feature` を載せた `CapabilityInsufficient` | `a_compressed_format_is_refused_when_it_would_need_an_image_per_level` |
| 標本数が 2 以上のテクスチャを context が持たない | `TEXTURE_MULTISAMPLE` を載せた `CapabilityInsufficient` | `a_multisampled_texture_needs_a_function_of_the_context` |
| `needs_nearest` が真の形式 | 確保の前に filter を `GL_NEAREST` にする。標本数が 2 以上の target は filter を受けないので、しない | `a_format_that_is_not_linear_is_planned_with_the_nearest_filter`・`a_multisampled_texture_needs_a_function_of_the_context` |
| 大きさ・層数が `i32` に入らない | `InvalidArgument` | `a_size_that_gl_cannot_hold_is_an_invalid_argument` |

## 確保の関数

`crates/contract/src/backend_gl/gl.rs` の `Current`（TASK-2650 のポインタ）にある。試験は `backend_gl::gl::tests`。

| 事実 | 試験 |
| ---- | ---- |
| テクスチャと renderbuffer を作る・束縛する・消す・確保する。渡した値がそのまま GL の関数に届き、中身は null を渡す | `driver_textures_pass_their_sizes_and_no_pixels` |
| `glTexStorage2D`・`glTexStorage3D`・`glTexStorage2DMultisample`・`glTexImage2DMultisample` は、無い context では持たない。有無は `has_texture_storage`・`has_multisample` が答える | `missing_texture_functions_are_told` |
| 無い関数の確保は、GL を呼ばずに `MissingFunction` の `Err` を返す | `a_missing_texture_function_is_not_called` |
| GL の失敗はエラーにだけ出る。確保の関数の `Err` は、関数が無いことだけを表す | - |

コマンドは `cargo test -p fandhe-silicon-contract --no-default-features --features backend-gl --lib backend_gl::gl`。

## device での作成と破棄

`crates/contract/src/backend_gl/device/textures.rs`（TASK-2650 のポインタ）にある。`Device::textures()` は `None` で、呼ぶのは試験だけ（`the_device_offers_no_texture_operations`）。
試験は `backend_gl::device::textures::tests`。

| 事実 | 試験 |
| ---- | ---- |
| context が持つものは、device を開くときに 1 回だけ照らす。拡張の一覧を読むのは GLES 3.1 だけ | `the_extensions_are_read_while_opening_and_not_again`・`the_extensions_are_read_only_where_the_version_does_not_decide` |
| `plan` が断る記述子では、GL を呼ばない | `a_texture_that_cannot_be_planned_calls_no_gl_function` |
| 溜まっていたエラーを読み切り、名前を作り、確保し、束縛を外して、エラーを読み切る | `a_texture_is_allocated_counted_and_deleted_once`・`a_renderbuffer_is_allocated_and_deleted_once` |
| 確保の後のエラーは、物を消して、GL の名前を載せた `BackendFailure`。device は使い続けられる | `a_later_error_deletes_the_texture_and_is_named` |
| メモリ不足と、名前もエラーも得られないときは `DeviceLost`。同じ context の別の device も、次の確保で `DeviceLost` | `running_out_of_memory_loses_every_device_of_the_context` |
| 確保の前から溜まっていたほかのエラーは、context に取っておき、確保は失敗しない | `an_earlier_error_is_kept_and_does_not_fail_the_creation` |
| 破棄は GL の物を 1 回だけ消す。知らないハンドルでは何もしない | `a_texture_is_allocated_counted_and_deleted_once`・`a_handle_the_device_does_not_hold_destroys_nothing` |
| 順番が取れない破棄は、次に順番を取ったときに消す | `without_the_turn_a_texture_waits_for_the_next_allocation` |
| 送った命令が使っているテクスチャは、使った投入の完了を確かめるまで消さない（[gl-submit](gl-submit.md)） | `backend_gl::device::submission::tests` の `a_texture_and_a_sampler_in_use_are_deleted_after_their_submission_completes` |
| device を落とすと、残っている物を全部消す | `dropping_the_device_deletes_every_texture_that_is_left` |
| 数は `texture_counts` が答える。公開の計数器（`internal_counters`）には載せない | `a_texture_is_allocated_counted_and_deleted_once` |
| 既定の framebuffer を表すテクスチャは、mip と層が 1、幅と高さが 0。作るときも破棄するときも、その GL の物を作らず消さない | `the_default_framebuffer_is_an_empty_texture_that_gl_never_deletes` |

- 名前（`desc.label`）の扱いは [gl-device](gl-device.md) の「物に名前を付ける」
- 確保した中身は決まっていない

コマンドは `cargo test -p fandhe-silicon-contract --no-default-features --features backend-gl --lib backend_gl::device::textures`。

## 作った物の名前の型

`crates/contract/src/backend_gl/gl.rs` にある。[gl-backend-skeleton](gl-backend-skeleton.md) の「GL の関数の表と印」の表の行。

| 型 | 事実 | 試験（`backend_gl::gl::tests`） |
| -- | ---- | ---- |
| `VertexArray`・`Buffer`・`Framebuffer` | 作った物の名前。0 は持てない。複製できず、消す関数が値で受ける。落としても物は消えない | `driver_objects_pass_their_names_and_data`・`a_zero_name_is_no_object` |
| `Shader`・`Program` | 作ったシェーダーとプログラムの名前。扱いは上の行と同じ。コンパイルとリンクの成否は問い合わせて返し、値が書かれなければ失敗とする | `driver_shaders_pass_their_names_and_sources`・`a_status_that_is_zero_or_not_written_is_a_failure` |
| `SyncObject` | 作った sync の名前。null は持てず、扱いは `Buffer` と同じ。作った印と違う `Functions` の印では、GL を呼ばない | `driver_syncs_pass_their_names`・`a_null_sync_is_no_object`・`a_sync_of_another_function_table_reaches_no_gl_function` |
| `Texture`・`Renderbuffer` | 作ったテクスチャと renderbuffer の名前。扱いは `VertexArray` と同じ | `driver_textures_pass_their_sizes_and_no_pixels`・`simulated_textures_are_logged_with_their_arguments` |
| `Sampler` | 作った sampler の名前。扱いは `VertexArray` と同じ。項目を 1 つずつ設定し、渡した番号と値がそのまま GL の関数に届く（小数は 4 つの並び） | `driver_samplers_pass_their_names_and_all_values`・`simulated_samplers_are_logged_with_their_arguments` |
| `Query` | 作った query の名前。扱いは `VertexArray` と同じ | `driver_queries_pass_their_names` |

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

## 完了の条件の確かめ（TASK-2650 の 6/6）

private spec 側の記録に従う（ポインタのみ）。
時点のコミット: `273606fa7c007459481da2ed513678ff93d09885`。手元の確かめは、このコミットにこの頁の変更を当てた作業木で流した。

| # | 確かめる項目 | 方法 | 結果 |
| - | ------------ | ---- | ---- |
| 1 | 1/6〜5/6 の squash と PR | `git merge-base --is-ancestor <squash> <時点のコミット>` | `b7d688e8`（#23299）・`8a41b661`（#23304）・`562a459a`（#23309）・`c1d3c6fd`（#23314）・`66b1aa18`（#23317）。どれも終了コード 0 |
| 2 | `backend-gl` だけの組の単体試験と `unsafe` の個数の試験（手元） | `cargo test -p fandhe-silicon-contract --no-default-features --features backend-gl --lib --test backend_gl_unsafe_count --test common_unsafe_count_samples` | 終了コード 0。`--lib` は 353 passed、`backend_gl_unsafe_count` は 1 passed、`common_unsafe_count_samples` は 16 passed。どれも 0 failed |
| 3 | この頁の表と箇条書きの試験（手元） | 2 の出力にある module 付きの試験の名前との照らし | 45 個（`texture` 15・`format` 6・`gl` 11・`device::textures` 13）がすべて出力にあり、ok |
| 4 | main の push の CI | `gh run view 52143241727` と `git merge-base --is-ancestor 66b1aa18 66b1aa188dc8c4f52f156542008cc772e3822640` | run `52143241727`（headSha `66b1aa188dc8c4f52f156542008cc772e3822640`）は completed / success。祖先の確かめは終了コード 0 |

試験は模擬の関数だけを使う。本物の GL の context での結果は、この頁に無い。

## 関連

- [gl-backend-skeleton](gl-backend-skeleton.md)
- [texture-types](texture-types.md)
- [texture-descriptor-check](texture-descriptor-check.md)
