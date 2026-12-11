# Vulkan の背後実装のテクスチャの形式の鍵の値（TASK-1322）の所在と本リポの現状

Vulkan の背後実装が、テクスチャの形式の鍵（`texformat:<形式>`）の問合せに返す値の所在と、本リポで観測できる事実を置く。
spec の本文は転記しない（[spec-confidentiality](../.claude/rules/spec-confidentiality.md)）。

## 記録の所在

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-1322。ポインタのみ）。内容・理由・経緯は本書に置かない。

## 所在

| 項目 | 事実 | 確かめ方 |
| ---- | ---- | -------- |
| 実装 | `crates/contract/src/backend_vulkan/format_query.rs`（表・捕捉・値の関数）と、`crates/contract/src/backend_vulkan.rs`（`request` での捕捉と `vulkan_capability_of` の引き分け） | `grep -n 'format_query' crates/contract/src/backend_vulkan.rs` |
| 部品 | `TEXTURE_FORMAT_TABLE`・`FormatRule`・`FormatSnapshot`・`capture_format_features`・`format_query_of` | `grep -n 'TEXTURE_FORMAT_TABLE\|capture_format_features\|format_query_of' crates/contract/src/backend_vulkan/format_query.rs` |
| cfg | feature `backend-vulkan` かつ `not(target_arch = "wasm32")` | `crates/contract/src/lib.rs` |
| 試験 | `format_query.rs` と `backend_vulkan.rs` の `tests` module。device に触れない | `cargo test -p fandhe-silicon-contract --features backend-vulkan,test-support --lib -- format_query capability_of_` |
| device の要る試験 | `crates/contract/tests/backend_vulkan_texture_format_query.rs`（`[[test]]` は feature `backend-vulkan` と `test-support`。cfg は `not(target_arch = "wasm32")`）。どの試験も `#[ignore = "requires a Vulkan device"]` | `cargo test -p fandhe-silicon-contract --features backend-vulkan,test-support --test backend_vulkan_texture_format_query` |

## 捕捉

`request` の中で、表が指す `vk::Format` ごとに、同じ `vk::Format` は 1 回だけ `vkGetPhysicalDeviceFormatProperties2` を呼び、
optimal tiling の形式特性を `FormatSnapshot` に入れる。実効の版（instance に指定した版と物理 device の `apiVersion` の小さいほう）が 1.1 以上のときだけ呼ぶ。
1.1 未満（variant が 0 以外を含む）では呼ばず、捕捉は成り立たない。保持する前に `SAMPLED_IMAGE` の bit だけに絞る。
`query`・`query_ex` は捕捉した値と表だけから答え、下位の API を呼ばない。`query` の level は `query_ex` と同じ。

## 値

表は 8 ビット系の 15 形式と、16 ビット系の 15 形式・32 ビット系の 9 形式・詰め形式の 4 形式（後ろの節）を持つ。

| 鍵 | `vk::Format` |
| -- | ------------ |
| `texformat:R8Unorm`・`R8Snorm`・`R8Uint`・`R8Sint` | `R8_UNORM`・`R8_SNORM`・`R8_UINT`・`R8_SINT` |
| `texformat:Rg8Unorm`・`Rg8Snorm`・`Rg8Uint`・`Rg8Sint` | `R8G8_UNORM`・`R8G8_SNORM`・`R8G8_UINT`・`R8G8_SINT` |
| `texformat:Rgba8Unorm`・`Rgba8UnormSrgb`・`Rgba8Snorm`・`Rgba8Uint`・`Rgba8Sint` | `R8G8B8A8_UNORM`・`R8G8B8A8_SRGB`・`R8G8B8A8_SNORM`・`R8G8B8A8_UINT`・`R8G8B8A8_SINT` |
| `texformat:Bgra8Unorm`・`Bgra8UnormSrgb` | `B8G8R8A8_UNORM`・`B8G8R8A8_SRGB` |

| 捕捉の状態 | level | 理由 | 根拠 |
| ---------- | ----- | ---- | ---- |
| 成り立たない | `S0` | なし | なし |
| 形式特性に `SAMPLED_IMAGE` がある | `S2` | なし | `RuntimeApi` |
| 形式特性に `SAMPLED_IMAGE` が無い | `Unsupported` | `NotSupported` | `RuntimeApi` |

表に行の無い鍵は、今までと同じ値を返す。

## device に触らない試験

| 試験 | 確かめること |
| ---- | ------------ |
| `table_keys_are_the_listed_formats` | 表の鍵が表に載る形式の鍵の集合と一致し、重複しない |
| `table_formats_match_the_creation_table` | 表の `vk::Format` が、テクスチャの作成の表 `FORMATS` の同じ形式の行と等しい。作成の表に行の無い形式は、試験の中の対応と等しく、その集合が 16 ビット正規化の 6 形式と一致する |
| `only_the_read_format_is_s2_when_a_single_format_has_the_bit` | 1 形式だけが `SAMPLED_IMAGE` を返すと、その鍵だけが `S2`、ほかの鍵は `Unsupported` |
| `bits_other_than_sampled_image_are_unsupported_for_every_key` | `SAMPLED_IMAGE` 以外の bit だけでは表の鍵はどれも `Unsupported` |
| `narrowing_does_not_change_the_answers` | 全 bit の捕捉と `SAMPLED_IMAGE` だけの捕捉が等しく、値も変わらない |
| `capture_gate_covers_versions_and_reads_each_format_once_in_table_order` | 1.1 未満は `read` を呼ばず、1.1 以上は各形式を表の順に 1 回だけ読む |
| `common_table_checks_pass_for_every_capture_state` | 共通の表の検査が、捕捉なし・あり・なしの 3 状態で通る（feature `test-support`） |
| `capability_of_returns_the_value_table_for_every_format_key` | `vulkan_capability_of` が表の鍵に、捕捉の 3 状態に応じた値を返す |
| `capability_of_leaves_keys_without_a_format_row_unchanged` | 表に行の無い鍵と機能の鍵の値が、形式の捕捉の有無で変わらない |

## 確かめ方

```text
cargo test -p fandhe-silicon-contract --features backend-vulkan,test-support --lib -- format_query capability_of_
cargo test -p fandhe-silicon-contract --test backend_vulkan_unsafe_count
```

## 8 ビット系 15 鍵の問合せと作成の device の要る試験（4/6）

`request` で得た device に対し、公開の口だけで次を確かめる。流すプロファイルは `ComputeOnly` と、feature `graphics` を足したときの `Graphics`。

| 試験 | 呼ぶ口 | 照らす値 |
| ---- | ------ | -------- |
| `eight_bit_format_keys_pass_the_common_frame` | `query`・`query_ex`・共通の枠 `check_texture_format_queries`・`check_texture_format_features`・`check_rowless_texture_format_keys`・`texture_format_keys_without_rows` | 15 鍵が共通の枠を通る。値が `S0`（理由・根拠なし）・`S2`（根拠 `RuntimeApi`）・`Unsupported`（理由 `NotSupported`・根拠 `RuntimeApi`）のどれかで、`query` の level が `query_ex` と等しい |
| `eight_bit_queries_match_2d_texture_creation` | `query_ex`・`create_texture`・`destroy_texture` | 4x4・mip 1・サンプル 1・用途 `TEXTURE_BINDING` と `COPY_DST` の 2D テクスチャが、`S2` なら作れて形式と次元が記述子と等しく、`Unsupported` なら `Unsupported` で拒まれる。`S0` は失敗にする。15 形式とも `Unsupported` でないことを照らす |

実効の版が 1.3 未満の device では `textures()` が `None` になり、2 本目は落ちる。各鍵の値は標準出力に 1 行ずつ出る。

### `Bgra8Unorm` の描画先

次の既存の試験が、描画先の `Bgra8Unorm` を対応する `vk::Format` で作ることを照らす。

| 試験 | 所在 | 照らす値 |
| ---- | ---- | -------- |
| `graphics_device_creates_bgra8unorm_and_rgba32float_targets` | `crates/contract/tests/backend_vulkan_offscreen_target.rs` | `Bgra8Unorm` と `Rgba32Float` の描画先が作れる（[vulkan-offscreen-target-formats.md](vulkan-offscreen-target-formats.md)） |
| `a_bgra8_color_target_is_a_b8g8r8a8_image_in_device_local_memory` | `crates/contract/src/backend_vulkan/graphics.rs` の `device_tests`（feature `graphics`） | 描画先の image が `B8G8R8A8_UNORM` で device local のメモリに作られる |

`Rgba8Unorm` は 15 鍵に含まれ、上の 2 本で同じ形で照らす。

### 確かめ方

```text
cargo test -p fandhe-silicon-contract --features backend-vulkan,test-support --test backend_vulkan_texture_format_query
cargo test -p fandhe-silicon-contract --features backend-vulkan,graphics,test-support --test backend_vulkan_texture_format_query
```

どちらも `0 passed; 0 failed; 2 ignored` で数えられる（この節の時点の値。今の本数は「32 ビット系・詰め形式 13 鍵の問合せと作成の device の要る試験」の節）。`--ignored` は付けない。

## 16 ビット系 15 形式の行（TASK-1323 の 1/4）

表の `vk::Format` は鍵の名前と同じ対応で、値の規則は上の「値」の捕捉の状態の表と同じ。`Unorm`・`Snorm` の 6 形式も、捕捉した形式特性に従う。
捕捉の門（実効の版 1.1 以上・形式ごとに 1 回）は「捕捉」と同じ。

注意: 作成の表 `FORMATS` に行の無い 16 ビット正規化の 6 形式（`R16Unorm`・`R16Snorm`・`Rg16Unorm`・`Rg16Snorm`・`Rgba16Unorm`・`Rgba16Snorm`）は、問合せが `SAMPLED_IMAGE` を持つ device で `S2` を返しても、`create_texture` は `Unsupported` を返す。この 6 形式では「`S2` なら作れる」とは読めない。

| 鍵 | `vk::Format` |
| -- | ------------ |
| `texformat:R16Uint`・`R16Sint`・`R16Unorm`・`R16Snorm`・`R16Float` | `R16_UINT`・`R16_SINT`・`R16_UNORM`・`R16_SNORM`・`R16_SFLOAT` |
| `texformat:Rg16Uint`・`Rg16Sint`・`Rg16Unorm`・`Rg16Snorm`・`Rg16Float` | `R16G16_UINT`・`R16G16_SINT`・`R16G16_UNORM`・`R16G16_SNORM`・`R16G16_SFLOAT` |
| `texformat:Rgba16Uint`・`Rgba16Sint`・`Rgba16Unorm`・`Rgba16Snorm`・`Rgba16Float` | `R16G16B16A16_UINT`・`R16G16B16A16_SINT`・`R16G16B16A16_UNORM`・`R16G16B16A16_SNORM`・`R16G16B16A16_SFLOAT` |

### device に触らない試験

| 試験 | 確かめること |
| ---- | ------------ |
| `table_keys_are_the_listed_formats` | 16 ビット系 15 鍵が集合として 15 個で、表に 1 回ずつ現れる |
| `table_formats_match_the_creation_table` | 作成の表に行のある 9 形式は `vk::Format` が等しく、行の無い 6 形式は試験の中の対応と等しい |
| `keys_without_a_row_return_none` | 表に行の無い形式の鍵は値を返さない |
| `capability_of_routes_format_keys` | 表に行の無い形式の鍵は、捕捉の有無によらず同じ値を返す |

### 確かめ方

```text
cargo test -p fandhe-silicon-contract --features backend-vulkan,test-support --lib -- format_query capability_of_
cargo test -p fandhe-silicon-contract --test backend_vulkan_unsafe_count
```

表の行数は `grep -c 'row!(TEXFORMAT_' crates/contract/src/backend_vulkan/format_query.rs` で数え、8 ビット系 15 と 16 ビット系 15 で `30` になる（TASK-1323 の 1/4 の時点の値。今の行数は「32 ビット系・詰め形式 13 形式の行」の節。下の「完了の条件の確かめ（6/6）」は TASK-1322 の時点の記録で、表の行は `15`）。

## 16 ビット系 15 鍵の値の試験（TASK-1323 の 2/4）

### device に触らない試験

`crates/contract/src/backend_vulkan/format_query.rs` の単体試験。

| 試験 | 確かめること |
| ---- | ------------ |
| `sixteen_bit_keys_are_the_fifteen_constants` | 15 鍵が `TEXFORMAT_R16_UINT` から `TEXFORMAT_RGBA16_FLOAT` までの 15 定数と一致し、鍵の一覧と表に 1 回ずつあり、表の `vk::Format` が同名の対応と等しい |
| `sixteen_bit_values_follow_the_capture_state` | 捕捉なしで `S0`、`SAMPLED_IMAGE` ありで `S2`、空の捕捉・`SAMPLED_IMAGE` 以外の bit だけ・`BLIT_SRC` だけで `Unsupported`。`S0` と `Unsupported` は level・理由・根拠のどれでも異なる |
| `sixteen_bit_values_are_s0_below_1_1` | 実効の版が 1.1 未満の組では形式特性を読まず、15 鍵とも `S0` |
| `each_sixteen_bit_format_follows_its_own_capture` | 1 形式だけが `SAMPLED_IMAGE` を返す捕捉で、その鍵だけが `S2`、ほかの 14 鍵は `Unsupported`（正規化の 6 形式も同じ） |
| `created_sixteen_bit_formats_are_the_nine_with_a_creation_row` | 作成の表に行のある 16 ビット系は 9 形式で、残りの 6 形式に行は無い |
| `sixteen_bit_keys_pass_the_common_table_checks` | 15 鍵の行が `check_table_keys` を通り、4 つの捕捉の状態で `check_table_queries` を通る（feature `test-support`） |

### device の要る試験

`crates/contract/tests/backend_vulkan_texture_format_query.rs`。どれも `#[ignore = "requires a Vulkan device"]`。

| 試験 | 呼ぶ口 | 照らす値 |
| ---- | ------ | -------- |
| `sixteen_bit_format_keys_pass_the_common_frame` | `query_ex`・`query`・枠の関数 | 15 鍵が枠の関数を通り、値が `S0`・`S2`・`Unsupported` のどれかで理由と根拠が値ごとに決まった形、`query` の level が `query_ex` と等しい |
| `sixteen_bit_created_formats_match_2d_texture_creation` | `query_ex`・`create_texture`・`destroy_texture` | 作成の表に行のある 9 形式で、`S2` なら 2D テクスチャが作れて `Unsupported` なら `Unsupported` が返る。`Unsupported` が返った形式は値と形式を出して落とす |
| `sixteen_bit_normalized_values_follow_the_rule` | `query_ex`・`query` | 正規化の 6 形式の値を 1 形式 1 行で出し、値ごとの理由と根拠を照らす。`create_texture` は呼ばない |

### 確かめ方

```text
cargo test -p fandhe-silicon-contract --features backend-vulkan,test-support --lib -- format_query capability_of_
cargo test -p fandhe-silicon-contract --features backend-vulkan,test-support --test backend_vulkan_texture_format_query
cargo test -p fandhe-silicon-contract --features backend-vulkan,graphics,test-support --test backend_vulkan_texture_format_query
```

device の試験のファイルは、どちらの feature の組でも `0 passed; 0 failed; 5 ignored` と数えられる（この節の時点の値。今の本数は「32 ビット系・詰め形式 13 鍵の問合せと作成の device の要る試験」の節）。`--ignored` は付けない。

## 32 ビット系・詰め形式 13 形式の行（TASK-1324 の 2/6）

表に 13 行を足した。値の規則と捕捉の門は上の「値」「捕捉」の節と同じで、13 形式とも作成の表 `FORMATS` に行がある。

| 鍵の形式 | `vk::Format` |
| -------- | ------------ |
| `R32Uint`・`R32Sint`・`R32Float` | `R32_UINT`・`R32_SINT`・`R32_SFLOAT` |
| `Rg32Uint`・`Rg32Sint`・`Rg32Float`・`Rgba32Uint`・`Rgba32Sint`・`Rgba32Float` | `R32G32_UINT`・`R32G32_SINT`・`R32G32_SFLOAT`・`R32G32B32A32_UINT`・`R32G32B32A32_SINT`・`R32G32B32A32_SFLOAT` |
| `Rgb9e5Ufloat`・`Rgb10a2Uint`・`Rgb10a2Unorm`・`Rg11b10Ufloat` | `E5B9G9R9_UFLOAT_PACK32`・`A2B10G10R10_UINT_PACK32`・`A2B10G10R10_UNORM_PACK32`・`B10G11R11_UFLOAT_PACK32` |

device に触らない試験:

| 試験 | 確かめること |
| ---- | ------------ |
| `table_keys_are_the_listed_formats` | 表の長さが 43 で、13 鍵が集合として 13 個、表に 1 回ずつ現れる |
| `table_formats_match_the_creation_table` | 13 形式の `vk::Format` が `FORMATS` の行と等しい |
| `only_the_read_format_is_s2_when_a_single_format_has_the_bit`・`bits_other_than_sampled_image_are_unsupported_for_every_key`・`narrowing_does_not_change_the_answers`・`capture_gate_covers_versions_and_reads_each_format_once_in_table_order`・`common_table_checks_pass_for_every_capture_state`・`capability_of_returns_the_value_table_for_every_format_key` | 表の全行を回すので 13 鍵も含めて通る |

確かめ方:

- `cargo test -p fandhe-silicon-contract --features backend-vulkan,test-support --lib -- format_query capability_of_`
- `cargo test -p fandhe-silicon-contract --test backend_vulkan_unsafe_count`
- `grep -cE '^    row!\(' crates/contract/src/backend_vulkan/format_query.rs` が `43`

## 32 ビット系・詰め形式 13 鍵の値の device に触らない試験（TASK-1324 の 3/6）

`crates/contract/src/backend_vulkan/format_query.rs` の単体試験。

捕捉の状態ごとの値:

| 捕捉の状態 | level | 理由 | 根拠 |
| ---------- | ----- | ---- | ---- |
| なし・実効の版が 1.1 未満 | `S0` | なし | なし |
| `SAMPLED_IMAGE` あり | `S2` | なし | `RuntimeApi` |
| 空・`SAMPLED_IMAGE` 以外の bit だけ・`BLIT_SRC` だけ | `Unsupported` | `NotSupported` | `RuntimeApi` |

| 試験 | 確かめること |
| ---- | ------------ |
| `thirty_two_bit_and_packed_keys_are_the_thirteen_constants` | 13 鍵が `TEXFORMAT_R32_UINT` から `TEXFORMAT_RG11B10_UFLOAT` までの 13 定数と一致し、鍵の一覧と表に 1 回ずつあり、表の `vk::Format` が同名の対応と等しい |
| `thirty_two_bit_and_packed_values_follow_the_capture_state` | 上の表の値を 13 鍵で返す。`S0` と `Unsupported` は level・理由・根拠のどれでも異なる |
| `thirty_two_bit_and_packed_values_are_s0_below_1_1` | 実効の版が 1.1 未満の組では形式特性を読まず、13 鍵とも `S0` |
| `each_thirty_two_bit_and_packed_format_follows_its_own_capture` | 1 形式だけが `SAMPLED_IMAGE` を返す捕捉で、その鍵だけが `S2`、ほかの 12 鍵は `Unsupported` |
| `thirty_two_bit_and_packed_formats_match_the_creation_table` | 13 形式すべてに `FORMATS` の行があり、表の `vk::Format` が等しい（13 件） |
| `thirty_two_bit_and_packed_keys_pass_the_common_table_checks` | 13 鍵の行が `check_table_keys` を通り、4 つの捕捉の状態で `check_table_queries` を通る（feature `test-support`） |

確かめ方:

- `cargo test -p fandhe-silicon-contract --features backend-vulkan,test-support --lib -- format_query capability_of_`
- `cargo test -p fandhe-silicon-contract --test backend_vulkan_unsafe_count`

## 32 ビット系・詰め形式 13 鍵の問合せと作成の device の要る試験（TASK-1324 の 4/6）

`crates/contract/tests/backend_vulkan_texture_format_query.rs`。どれも `#[ignore = "requires a Vulkan device"]`。流すプロファイルは `ComputeOnly` と、feature `graphics` を足したときの `Graphics`。

| 試験 | 呼ぶ口 | 照らす値 |
| ---- | ------ | -------- |
| `thirty_two_bit_and_packed_format_keys_pass_the_common_frame` | `query`・`query_ex`・共通の枠 `check_texture_format_queries`・`check_texture_format_features`・`check_rowless_texture_format_keys`・`texture_format_keys_without_rows` | 13 鍵が共通の枠を通る。値が `S0`（理由・根拠なし）・`S2`（根拠 `RuntimeApi`）・`Unsupported`（理由 `NotSupported`・根拠 `RuntimeApi`）のどれかで、`query` の level が `query_ex` と等しい |
| `thirty_two_bit_and_packed_queries_match_2d_texture_creation` | `query_ex`・`create_texture`・`destroy_texture` | 4x4・mip 1・層 1・サンプル 1・用途 `TEXTURE_BINDING` と `COPY_DST` の 2D テクスチャが、`S2` なら作れて形式と次元が記述子と等しく、`Unsupported` なら `Unsupported` で拒まれる。`S0` は失敗にする。13 形式とも `Unsupported` でないことを照らし、返ったときは値と形式を出して落とす |

実効の版が 1.3 未満の device では `textures()` が `None` になり、2 本目は落ちる。各鍵の値は標準出力に 1 行ずつ出る。

### `Rgba32Float` の描画先

次の既存の試験が、描画先の `Rgba32Float` を `R32G32B32A32_SFLOAT` で作ることを照らす。

| 試験 | 所在 | 照らす値 |
| ---- | ---- | -------- |
| `a_color_target_in_rgba32float_is_an_r32g32b32a32_sfloat_image` | `crates/contract/src/backend_vulkan/graphics.rs` の `device_tests`（feature `graphics`） | 描画先の image が `R32G32B32A32_SFLOAT` で作られる |
| `graphics_device_creates_bgra8unorm_and_rgba32float_targets` | `crates/contract/tests/backend_vulkan_offscreen_target.rs` | `Rgba32Float` の描画先が公開の口で作れる（[vulkan-offscreen-target-formats.md](vulkan-offscreen-target-formats.md)） |

### 確かめ方

```text
cargo test -p fandhe-silicon-contract --features backend-vulkan,test-support --test backend_vulkan_texture_format_query
cargo test -p fandhe-silicon-contract --features backend-vulkan,graphics,test-support --test backend_vulkan_texture_format_query
```

どちらも `0 passed; 0 failed; 7 ignored` で数えられる。`--ignored` は付けない。

## 完了の条件の確かめ（6/6）

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-1322。ポインタのみ）。

時点のコミット: `d5b4faf0`

| # | 確かめる項目 | 方法 | 結果 |
| - | ------------ | ---- | ---- |
| 1 | 表の 15 鍵の行 | `grep -c 'row!(TEXFORMAT_' crates/contract/src/backend_vulkan/format_query.rs` | `15`（試験 `table_keys_are_the_fifteen_eight_bit_formats` は下の 2 に含まれ通る） |
| 2 | device に触らない単体試験 | `cargo test -p fandhe-silicon-contract --features backend-vulkan,test-support --lib -- format_query capability_of_` | `16 passed; 0 failed; 0 ignored` |
| 3 | 8 ビット系 15 鍵の device の要る試験 | `cargo test -p fandhe-silicon-contract --features backend-vulkan,test-support --test backend_vulkan_texture_format_query`・`--features backend-vulkan,graphics,test-support` の同じ試験 | どちらも `0 passed; 0 failed; 2 ignored` |
| 4 | 既存の描画先の試験 | `cargo test -p fandhe-silicon-contract --features backend-vulkan,graphics --test backend_vulkan_offscreen_target`・`--features backend-vulkan,graphics,test-support --lib a_bgra8_color_target_is_a_b8g8r8a8_image_in_device_local_memory` | `0 passed; 0 failed; 4 ignored`・`0 passed; 0 failed; 1 ignored` |
| 5 | unsafe の個数の試験 | `cargo test -p fandhe-silicon-contract --test backend_vulkan_unsafe_count` | `1 passed; 0 failed` |
| 6 | 依存の差と `deps-approved.toml` | `git diff --stat f5c17609^ d5b4faf0 -- Cargo.lock deps-approved.toml Cargo.toml`・`make deps-check` | 差は空・終了コード 0 |
| 7 | 8 ビット系の device の要る試験を含む main の push の CI | `gh run view 47977151879 --json conclusion,headSha,event,headBranch`・`git merge-base --is-ancestor 54101e58 <headSha>` | `success`・headSha `d5b4faf0f357be70d358642e91eca5766ff85596`・event `push`・headBranch `main`・祖先の確かめは終了コード 0 |

device の要る試験は `--ignored` を付けずに流したので、`ignored` と数えられるだけで走っていない。`test result:` の `passed` は走って通った本数、`ignored` は走っていない本数を表す。

```text
$ cargo test -p fandhe-silicon-contract --features backend-vulkan,test-support --test backend_vulkan_texture_format_query 2>&1 | grep -oE '^test [a-z0-9_:]+ \.\.\. ignored' | wc -l
2
$ cargo test -p fandhe-silicon-contract --features backend-vulkan,graphics --test backend_vulkan_offscreen_target 2>&1 | grep -oE '^test [a-z0-9_:]+ \.\.\. ignored' | wc -l
4
$ cargo test -p fandhe-silicon-contract --features backend-vulkan,graphics,test-support --lib a_bgra8_color_target_is_a_b8g8r8a8_image_in_device_local_memory 2>&1 | grep -oE '^test [a-z0-9_:]+ \.\.\. ignored' | wc -l
1
$ gh run view 47977151879 --json conclusion,headSha,event,headBranch
{"conclusion":"success","event":"push","headBranch":"main","headSha":"d5b4faf0f357be70d358642e91eca5766ff85596"}
```

## 完了の条件の確かめ（4/4）

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-1323。ポインタのみ）。

時点のコミット: `f2bbdc29`

| # | 確かめる項目 | 方法 | 結果 |
| - | ------------ | ---- | ---- |
| 1 | 表の 16 ビット系 15 鍵の行 | `grep -cE 'row!\(TEXFORMAT_(R\|RG\|RGBA)16_' crates/contract/src/backend_vulkan/format_query.rs`（表の全体は `grep -c 'row!(TEXFORMAT_' …`） | `15`（表の全体は `30`） |
| 2 | device に触らない単体試験 | `cargo test -p fandhe-silicon-contract --features backend-vulkan,test-support --lib -- format_query capability_of_` | `22 passed; 0 failed; 0 ignored` |
| 3 | 16 ビット系 15 鍵の device の要る試験 | `cargo test -p fandhe-silicon-contract --features backend-vulkan,test-support --test backend_vulkan_texture_format_query`・`--features backend-vulkan,graphics,test-support` の同じ試験 | どちらも `0 passed; 0 failed; 5 ignored` |
| 4 | unsafe の個数の試験 | `cargo test -p fandhe-silicon-contract --test backend_vulkan_unsafe_count` | `1 passed; 0 failed` |
| 5 | 依存の差と `deps-approved.toml` | `git diff --stat a97c5a38^ f2bbdc29 -- Cargo.lock deps-approved.toml Cargo.toml`・`make deps-check` | 差は空・終了コード 0 |
| 6 | 16 ビット系の試験を含む main の push の CI | `gh run view 48624463317 --json conclusion,headSha,event,headBranch`・`git merge-base --is-ancestor 553c599d <headSha>` | `success`・headSha `553c599dad81ae784a70b106c534d83830fed426`・event `push`・headBranch `main`・祖先の確かめは終了コード 0 |

device の要る試験は `--ignored` を付けずに流したので、`ignored` と数えられるだけで走っていない。`test result:` の `passed` は走って通った本数、`ignored` は走っていない本数を表す。

```text
$ grep -cE 'row!\(TEXFORMAT_(R|RG|RGBA)16_' crates/contract/src/backend_vulkan/format_query.rs
15
$ grep -c 'row!(TEXFORMAT_' crates/contract/src/backend_vulkan/format_query.rs
30
$ cargo test -p fandhe-silicon-contract --features backend-vulkan,test-support --test backend_vulkan_texture_format_query 2>&1 | grep -oE '^test [a-z0-9_:]+ \.\.\. ignored' | wc -l
5
$ gh run view 48624463317 --json conclusion,headSha,event,headBranch
{"conclusion":"success","event":"push","headBranch":"main","headSha":"553c599dad81ae784a70b106c534d83830fed426"}
```

## 完了の条件の確かめ（TASK-1324 の 6/6）

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-1324。ポインタのみ）。

時点のコミット: `1c7a4751`

| # | 確かめる項目 | 方法 | 結果 |
| - | ------------ | ---- | ---- |
| 1 | 表の 32 ビット系・詰め形式 13 鍵の行 | 下の `grep -cE`（表の全体は `grep -cE '^    row!\(' …`。2 行は rustfmt で複数行に折れている） | `13`（表の全体は `43`） |
| 2 | device に触らない単体試験 | `cargo test -p fandhe-silicon-contract --features backend-vulkan,test-support --lib -- format_query capability_of_` | `28 passed; 0 failed; 0 ignored` |
| 3 | 13 鍵の device の要る試験 | `cargo test -p fandhe-silicon-contract --features backend-vulkan,test-support --test backend_vulkan_texture_format_query`・`--features backend-vulkan,graphics,test-support` の同じ試験 | どちらも `0 passed; 0 failed; 7 ignored` |
| 4 | `Rgba32Float` の描画先の既存の試験 | `--features backend-vulkan,graphics --test backend_vulkan_offscreen_target`・`--features backend-vulkan,graphics,test-support --lib a_color_target_in_rgba32float_is_an_r32g32b32a32_sfloat_image` | `ignored` と数えられた本数は `4`・`1` |
| 5 | unsafe の個数の試験 | `cargo test -p fandhe-silicon-contract --test backend_vulkan_unsafe_count` | `1 passed; 0 failed` |
| 6 | 依存の差と `deps-approved.toml` | `git diff --stat c74a9cab^ 1c7a4751 -- Cargo.lock deps-approved.toml Cargo.toml`・`make deps-check` | 差は空・終了コード 0 |
| 7 | 4/6 の試験を含む main の push の CI | `gh run view 48650703976 --json conclusion,headSha,event,headBranch`・`git merge-base --is-ancestor 87f00645 <headSha>` | `success`・headSha `87f00645878ad23bf9f79fddc2b62207a7363940`・event `push`・headBranch `main`・祖先の確かめは終了コード 0 |

device の要る試験は `--ignored` を付けずに流したので、`ignored` と数えられるだけで走っていない。`test result:` の `passed` は走って通った本数、`ignored` は走っていない本数を表す。

```text
$ grep -cE '^ +(row!\()?TEXFORMAT_(R32|RG32|RGBA32|RGB9E5|RGB10A2|RG11B10)_[A-Z]+,( vk::.*)?$' crates/contract/src/backend_vulkan/format_query.rs
13
$ grep -cE '^    row!\(' crates/contract/src/backend_vulkan/format_query.rs
43
$ cargo test -p fandhe-silicon-contract --features backend-vulkan,test-support --test backend_vulkan_texture_format_query 2>&1 | grep -oE '^test [a-z0-9_:]+ \.\.\. ignored' | wc -l
7
$ cargo test -p fandhe-silicon-contract --features backend-vulkan,graphics --test backend_vulkan_offscreen_target 2>&1 | grep -oE '^test [a-z0-9_:]+ \.\.\. ignored' | wc -l
4
$ cargo test -p fandhe-silicon-contract --features backend-vulkan,graphics,test-support --lib a_color_target_in_rgba32float_is_an_r32g32b32a32_sfloat_image 2>&1 | grep -oE '^test [a-z0-9_:]+ \.\.\. ignored' | wc -l
1
$ gh run view 48650703976 --json conclusion,headSha,event,headBranch
{"conclusion":"success","event":"push","headBranch":"main","headSha":"87f00645878ad23bf9f79fddc2b62207a7363940"}
```

## BC 系 14 形式の行と機能の有効化（TASK-1326 の 1/4）

BC 系 14 形式の鍵（`texformat:Bc1RgbaUnorm`・`Bc1RgbaUnormSrgb`・`Bc2RgbaUnorm`・`Bc2RgbaUnormSrgb`・`Bc3RgbaUnorm`・`Bc3RgbaUnormSrgb`・`Bc4RUnorm`・`Bc4RSnorm`・`Bc5RgUnorm`・`Bc5RgSnorm`・`Bc6hRgbUfloat`・`Bc6hRgbFloat`・`Bc7RgbaUnorm`・`Bc7RgbaUnormSrgb`）の行を、別の表 `TEXTURE_FORMAT_TABLE`（57 行）に足した。

### 値の決め方

値は物理 device の機能 `textureCompressionBC` の真偽だけで決める。形式特性は読まず、`FormatSnapshot` にも入らない。機能の値は `open_device` が既に呼ぶ `vkGetPhysicalDeviceFeatures` の結果から取るので、下位の呼び出しは増えない。`query` は下位の API を呼ばない。

| 状態 | 水準 | 理由 | 根拠 |
| ---- | ---- | ---- | ---- |
| 捕捉が無い | `S0` | なし | なし |
| 機能が真 | `S2` | なし | `RuntimeApi` |
| 機能が偽 | `Unsupported` | `NotSupported` | `RuntimeApi` |

14 鍵は同じ捕捉から同じ値を返す。

### 部品

| 部品 | 役割 |
| ---- | ---- |
| `CompressionFeatures`（欄 `bc`） | 物理 device の圧縮形式の機能の真偽。`CapabilitySnapshot` の欄 `compression` に入る |
| `CompressionKind`（`Bc`） | 圧縮形式の行が読む機能の種類 |
| `FormatRule::Compression` | 圧縮形式の行の規則 |
| `compression_features_of` | 物理 device の機能の組から `CompressionFeatures` を作る純粋な関数 |

### 機能の有効化

`EnabledFeatures`・`enabled_features`・`to_vk_features` は、物理 device が `textureCompressionBC` に対応するときだけこの機能を立てて `create_device` に渡す。対応しない物理 device では立てない。立てる欄は物理 device が対応すると答えた欄の部分集合で、`create_device` の `// SAFETY:` にその旨を書いた。unsafe の個数は変わらない。

### device に触らない試験

| 試験 | 確かめる内容 |
| ---- | ------------ |
| `bc_rows_are_the_fourteen_keys` | 圧縮形式の行の鍵が 14 形式の鍵と一致し、鍵ごとに行が 1 つ |
| `bc_values_follow_the_feature_only` | 14 鍵が捕捉なしで `S0`、機能が真で `S2`、偽で `Unsupported`。形式特性の捕捉に影響されない |
| `bc_rows_do_not_add_format_properties_reads` | 形式特性を読む形式は 43 のまま |
| `compression_features_follow_the_physical_feature` | `compression_features_of` が機能の真偽を `bc` に写す |
| `capability_of_returns_the_bc_values_from_the_compression_feature` | `vulkan_capability_of` 越しの 14 鍵の値 |
| `enabled_features_follow_the_physical_support` | `texture_compression_bc` の有効化 |

直した試験: 形式特性の行だけを回すように絞った試験（`table_keys_are_the_listed_formats` の行数 57 を含む）と `common_table_checks_pass_for_every_capture_state`（機能の 3 状態を加えた）。

確かめ方:

```text
cargo test -p fandhe-silicon-contract --features backend-vulkan,test-support --lib -- format_query capability_of_ enabled_features
cargo test -p fandhe-silicon-contract --test backend_vulkan_unsafe_count
```

## BC 系 14 鍵の値の試験（TASK-1326 の 2/4）

### device に触らない試験

| 試験 | 確かめる内容 |
| ---- | ------------ |
| `bc_keys_are_the_fourteen_constants` | 14 鍵が定数 14 個と一致し、鍵の一覧にあり、表に 1 行だけで規則が BC。形式との組も一致する |
| `bc_keys_answer_the_same_value_in_every_state` | 形式特性の捕捉 4 状態と機能の 3 状態の各組で 14 鍵が同じ値を返し、値は機能だけで決まる |
| `bc_keys_pass_the_common_table_checks` | 14 行が共通の表の検査（鍵・問合せ）を機能 3 状態と捕捉 3 状態で通る（feature `test-support`） |
| `compression_state_does_not_change_the_sampled_rows` | 機能の状態を変えても、形式特性の 43 行と表に行の無い鍵の値は変わらない |
| `capability_of_keeps_existing_values_for_every_compression_state` | `vulkan_capability_of` 越しに、BC 以外の鍵の値が機能の状態に影響されない |
| `enabled_features_cover_the_four_support_combinations` | 2 つの機能の対応の有無 4 通りで、有効にする欄が物理 device の値に従い、ほかの欄は立てない |

### device の要る試験

| 試験 | 呼ぶ口 | 照らす値 |
| ---- | ------ | -------- |
| `bc_format_keys_answer_one_runtime_value` | 公開の `query`・`query_ex` と共通の検査の関数 | 14 鍵が 1 つの値を返し、その値が `S2` か `Unsupported`（`RuntimeApi`）。テクスチャの作成は呼ばない |

この試験は `#[ignore]` 付きで、device の無い環境では数えるだけ。

### 確かめ方

```text
cargo test -p fandhe-silicon-contract --features backend-vulkan,test-support --lib -- format_query capability_of_ enabled_features
cargo test -p fandhe-silicon-contract --features backend-vulkan,test-support --test backend_vulkan_texture_format_query
cargo test -p fandhe-silicon-contract --features backend-vulkan,graphics,test-support --test backend_vulkan_texture_format_query
```

device の試験のファイルは、どちらの feature の組でも `0 passed; 0 failed; 8 ignored` と数えられる。

## 完了の条件の確かめ（BC 系）

記録の正は private spec 側にある（TASK-1326。ポインタのみ）。

時点のコミット: `50fba4d5`

| # | 確かめる項目 | 方法 | 結果 |
| - | ------------ | ---- | ---- |
| 1 | 表の BC 系 14 鍵の行 | 下の `grep -c`（表の全体は `grep -cE '^    (bc_)?row!\(' …`） | `14`（表の全体は `57`） |
| 2 | device に触らない単体試験 | `cargo test -p fandhe-silicon-contract --features backend-vulkan,test-support --lib -- format_query capability_of_ enabled_features` | `40 passed; 0 failed; 0 ignored` |
| 3 | 14 鍵の device の要る試験 | `cargo test -p fandhe-silicon-contract --features backend-vulkan,test-support --test backend_vulkan_texture_format_query`・`--features backend-vulkan,graphics,test-support` の同じ試験 | どちらも `0 passed; 0 failed; 8 ignored` |
| 4 | unsafe の個数の試験 | `cargo test -p fandhe-silicon-contract --test backend_vulkan_unsafe_count` | `1 passed; 0 failed` |
| 5 | 依存の差と `deps-approved.toml` | `git diff --stat 511bc022^ 50fba4d5 -- Cargo.lock deps-approved.toml Cargo.toml`・`make deps-check` | 差は空・終了コード 0 |
| 6 | 2/4 の試験を含む main の push の CI | `gh run view 48745941146 --json conclusion,headSha,event,headBranch`・`git merge-base --is-ancestor de398c2e <headSha>` | `success`・headSha `de398c2e7fc9f25cd99b9e1a8ff6b58c35558f7f`・event `push`・headBranch `main`・祖先の確かめは終了コード 0 |

device の要る試験は `--ignored` を付けずに流したので、`ignored` と数えられるだけで走っていない。`test result:` の `passed` は走って通った本数、`ignored` は走っていない本数を表す。

```text
$ grep -c 'bc_row!(TEXFORMAT_BC' crates/contract/src/backend_vulkan/format_query.rs
14
$ grep -cE '^    (bc_)?row!\(' crates/contract/src/backend_vulkan/format_query.rs
57
$ cargo test -p fandhe-silicon-contract --features backend-vulkan,test-support --test backend_vulkan_texture_format_query 2>&1 | grep -oE '^test [a-z0-9_:]+ \.\.\. ignored' | wc -l
8
$ gh run view 48745941146 --json conclusion,headSha,event,headBranch
{"conclusion":"success","event":"push","headBranch":"main","headSha":"de398c2e7fc9f25cd99b9e1a8ff6b58c35558f7f"}
```

## ETC2・EAC 10 形式と ASTC の LDR 28 鍵の行と機能の有効化（TASK-1327 の 2/6）

ETC2・EAC の 10 鍵（`texformat:Etc2Rgb8Unorm`・`Etc2Rgb8UnormSrgb`・`Etc2Rgb8A1Unorm`・`Etc2Rgb8A1UnormSrgb`・`Etc2Rgba8Unorm`・`Etc2Rgba8UnormSrgb`・`EacR11Unorm`・`EacR11Snorm`・`EacRg11Unorm`・`EacRg11Snorm`）と、ASTC の 14 ブロックそれぞれの `Unorm`・`UnormSrgb` の 28 鍵（`texformat:Astc.B4x4.Unorm` から `Astc.B12x12.UnormSrgb`）の行を、別の表 `TEXTURE_FORMAT_TABLE` に足した。

### 値の決め方

値は物理 device の機能だけで決め、形式特性は読まない。機能の値は `open_device` が既に呼ぶ `vkGetPhysicalDeviceFeatures` の結果から取るので、下位の呼び出しは増えない。

| 鍵 | 読む機能 |
| -- | -------- |
| ETC2 の 6 鍵・EAC の 4 鍵 | `textureCompressionETC2` |
| ASTC の `Unorm`・`UnormSrgb` の 28 鍵 | `textureCompressionASTC_LDR` |

| 状態 | 水準 | 理由 | 根拠 |
| ---- | ---- | ---- | ---- |
| 捕捉が無い | `S0` | なし | なし |
| 機能が真 | `S2` | なし | `RuntimeApi` |
| 機能が偽 | `Unsupported` | `NotSupported` | `RuntimeApi` |

同じ機能に結んだ鍵は、同じ捕捉から同じ値を返す。

### 部品

| 部品 | 役割 |
| ---- | ---- |
| `CompressionFeatures`（欄 `etc2`・`astc_ldr`） | `bc` に並ぶ機能の真偽 |
| `CompressionKind`（`Etc2`・`AstcLdr`） | 行が読む機能の種類 |
| `compression_features_of` | 3 つの機能の真偽を物理 device の機能の組から写す |

### 機能の有効化

`EnabledFeatures`・`enabled_features`・`to_vk_features` は、物理 device が `textureCompressionETC2`・`textureCompressionASTC_LDR` に対応するときだけ、それぞれの機能を立てて `create_device` に渡す。立てる欄は物理 device が対応すると答えた欄の部分集合で、`create_device` の `// SAFETY:` の列挙を 4 欄に直した。unsafe の個数は変わらない。

### device に触らない試験

| 試験 | 確かめる内容 |
| ---- | ------------ |
| `etc2_and_eac_rows_are_the_ten_keys` | 規則が `Etc2` の行の鍵が 10 鍵と一致し、鍵の一覧にある |
| `astc_ldr_rows_are_the_twenty_eight_keys` | 規則が `AstcLdr` の行の鍵が 28 鍵と一致し、`Hdr` の鍵の行は規則 `AstcHdr` で、`AstcLdr` の行に混ざらない |
| `etc2_and_astc_ldr_values_follow_their_own_feature` | 3 つの機能の 8 通りで、各鍵が自分の機能だけに従い、捕捉なしで `S0` |
| `compression_features_follow_the_physical_feature` | 3 つの機能が独立に写る |
| `capability_of_returns_etc2_and_astc_ldr_values_from_their_features` | `vulkan_capability_of` 越しの 38 鍵の値 |
| `enabled_features_follow_etc2_and_astc_ldr_support` | 2 機能の対応 4 通りでの有効化と、ほかの欄を立てないこと |

直した試験: `table_keys_are_the_listed_formats`（行数と鍵の集合に `Hdr` の 14 鍵を含む）・`bc_rows_do_not_add_format_properties_reads`（規則が `Bc` の行に絞った）・`capability_of_returns_the_bc_values_from_the_compression_feature`（同）・`enabled_features_cover_the_four_support_combinations`（ETC2・ASTC の LDR の欄が物理 device の値で立つ）。

確かめ方:

```text
cargo test -p fandhe-silicon-contract --features backend-vulkan,test-support --lib -- format_query capability_of_ enabled_features
cargo test -p fandhe-silicon-contract --features backend-vulkan --test backend_vulkan_unsafe_count
```

## ASTC の Hdr 14 鍵の行と機能の有効化（TASK-1327 の 3/6）

ASTC の 14 ブロックそれぞれの `Hdr` の 14 鍵（`texformat:Astc.B4x4.Hdr` から `Astc.B12x12.Hdr`）の行を、別の表 `TEXTURE_FORMAT_TABLE` に足した。

### 値の決め方

値は物理 device の機能 `textureCompressionASTC_HDR` だけで決め、14 鍵は同じ捕捉から同じ値を返す。

| 状態 | 水準 | 理由 | 根拠 |
| ---- | ---- | ---- | ---- |
| 捕捉が成り立たない（実効の版が 1.1 未満）・`compression` の捕捉が無い | `S0` | なし | なし |
| 機能が真 | `S2` | なし | `RuntimeApi` |
| 機能が偽 | `Unsupported` | `NotSupported` | `RuntimeApi` |

### 捕捉

`format_query::capture_astc_hdr` が、実効の版と 2 つの閉包から `AstcHdrCapture`（欄 `supported`・`needs_extension`）を作る。

| 実効の版 | 動き |
| -------- | ---- |
| 1.1 未満（variant が 0 以外を含む） | どちらの閉包も呼ばず `supported` は `None` |
| 1.3 以上 | 拡張の一覧を取らず、機能の読みの閉包を 1 回呼ぶ。`needs_extension` は偽 |
| 1.1 以上 1.3 未満 | 拡張 `VK_EXT_texture_compression_astc_hdr` が一覧にあるときだけ機能を読む。無ければ偽。機能が真なら `needs_extension` が真。一覧の取得の失敗は `vk_failure` で写した `Err` |

結果は `CompressionFeatures` の欄 `astc_hdr`（`Option<bool>`）に入り、`CompressionKind::AstcHdr` の行が読む。

### 下位の呼び出しの置き場

物理 device の拡張の一覧の取得と `vkGetPhysicalDeviceFeatures2` の鎖の読みは、`backend_vulkan/physical_features.rs` の関数 `device_extensions`・`read_features2` に 1 か所ずつまとめた。`open_device` の timeline semaphore の読み・`shader_arith` の読み・この捕捉の読みは、どれも読む範囲 `Features2Plan` を渡してこの関数を呼ぶ。拡張名の完全一致の判定は `has_extension`。

### 機能の有効化

`open_device` は、`textureCompressionASTC_HDR` が真と読めた device でだけ、`VkPhysicalDeviceTextureCompressionASTCHDRFeatures` を `create_device` の `pNext` につなぐ。版が 1.3 未満のときは、拡張名を有効にする拡張の列（`device_extension_names`）に入れる。拡張の列は float の atomic の加算の拡張と合わせて局所の 1 本にし、組み立ては `device_extension_names` の 1 か所だけで行う（`shader_arith` の作成の鎖は拡張名を設定しない）。ASTC の HDR の拡張は Vulkan 1.3 でコアに入ったので、門は 1.3 以上で、1.3 未満は拡張の一覧で確かめる。`create_device` の `// SAFETY:` の文はこの組に合わせて直した。

### device に触らない試験

| 試験 | 確かめる内容 |
| ---- | ------------ |
| `astc_hdr_rows_are_the_fourteen_keys` | 規則が `AstcHdr` の行の鍵が 14 鍵と一致し、鍵の一覧にある |
| `astc_hdr_values_follow_the_capture` | 真・偽・捕捉なしで 14 鍵が同じ値を返し、ほかの圧縮形式の鍵は影響を受けない |
| `astc_hdr_capture_follows_the_version_gates` | 版ごとの閉包の呼ばれ方と `supported`・`needs_extension` |
| `astc_hdr_capture_propagates_the_list_failure` | 一覧の取得の失敗が `Err` で伝わり、機能を読まない |
| `etc2_and_astc_ldr_values_follow_their_own_feature` | 4 つの機能の 16 通りで、各鍵が自分の機能だけに従う |
| `extension_lookup_is_exact` | 拡張名の完全一致と、NUL で終わらない名前を無いものとして扱うこと |

確かめ方:

```text
cargo test -p fandhe-silicon-contract --features backend-vulkan,test-support --lib -- format_query physical_features
cargo test -p fandhe-silicon-contract --features backend-vulkan,vulkan-shader-arith,fault-injection,test-support --lib -- shader_arith
cargo test -p fandhe-silicon-contract --features backend-vulkan --test backend_vulkan_unsafe_count
```

## ETC2・EAC・ASTC の値の試験（TASK-1327 の 4/6）

ETC2・EAC 10 鍵と ASTC 42 鍵（LDR 28・Hdr 14）の値を、device に触らない単体試験と、公開の口だけを呼ぶ device の要る試験で確かめる。

### device に触らない試験

| 試験 | 確かめる内容 |
| ---- | ------------ |
| `etc2_and_eac_keys_are_the_ten_constants` | 10 形式と core の鍵の組が一致し、表に 1 行ずつで規則が `Etc2` |
| `astc_keys_are_the_forty_two_core_constants_split_by_channel` | 42 鍵の集合が LDR 28 と Hdr 14 の和で重ならず、各組が 1 回ずつ現れ、channel と規則が対応する |
| `astc_hdr_values_match_the_astc_hdr_field_in_every_state` | Hdr の 14 鍵の値が欄 `astc_hdr` だけで決まる |
| `version_gates_reach_the_hdr_values` | 版の門と拡張の有無から取り出した捕捉を通しで当て、Hdr は門に、ETC2・LDR は物理 device の機能に従う |
| `etc2_eac_astc_keys_pass_the_common_table_checks` | 52 行が `check_table_keys`・`check_table_queries` を圧縮の状態の全組で通る |
| `existing_rows_keep_their_values_for_every_etc2_and_astc_state` | 形式特性の 43 行・BC・行の無い鍵の値が圧縮の状態で変わらない |
| `capability_of_returns_astc_hdr_values_from_the_capture` | `vulkan_capability_of` 越しの Hdr の行の値 |
| `hdr_extension_is_named_only_when_the_capture_needs_it` | 拡張名は捕捉が拡張を要るときだけ拡張の列に入る |
| `enabled_features_follow_each_compression_field_independently` | 有効にする機能の欄が物理 device の同じ欄だけに従う |

### device の要る試験

| 試験 | 呼ぶ口 | 照らす値 |
| ---- | ------ | -------- |
| `etc2_eac_astc_format_keys_answer_one_value_per_feature`（`tests/backend_vulkan_texture_format_query.rs`） | `query`・`query_ex`・共通の枠の検査 | 52 鍵を機能ごとの 3 組に分け、組ごとに 1 つの値。ETC2・LDR は `S2` か `Unsupported`、Hdr は `S0` も加えた 3 通り。値は標準出力に出す |

`#[ignore = "requires a Vulkan device"]` を付けてあり、device の無い環境では数えるだけで走らせない。テクスチャの作成は呼ばない。

確かめ方:

```text
cargo test -p fandhe-silicon-contract --features backend-vulkan,test-support --lib -- format_query capability_of_ enabled_features device_extension_names hdr_extension
cargo test -p fandhe-silicon-contract --features backend-vulkan --lib -- format_query
cargo test -p fandhe-silicon-contract --features backend-vulkan,test-support --test backend_vulkan_texture_format_query
cargo test -p fandhe-silicon-contract --features backend-vulkan,graphics,test-support --test backend_vulkan_texture_format_query
```

device の試験のファイルは、どちらの feature の組でも `0 passed; 0 failed; 9 ignored` と数えられる。

## 完了の条件の確かめ（ETC2・EAC・ASTC）

記録の正は private spec 側にある（TASK-1327。ポインタのみ）。

時点のコミット: `51e7684e`

| # | 確かめる項目 | 方法 | 結果 |
| - | ------------ | ---- | ---- |
| 1 | 表の ETC2・EAC 10 鍵・ASTC の LDR 28 鍵・Hdr 14 鍵の行（合わせて 52） | 下の `grep -c`（表の全体は `grep -cE '^    ([a-z0-9_]+_)?row!\(' …`） | `10`・`28`・`14`（表の全体は `109`） |
| 2 | device に触らない単体試験 | `cargo test -p fandhe-silicon-contract --features backend-vulkan,test-support --lib -- format_query capability_of_ enabled_features device_extension_names hdr_extension` | `59 passed; 0 failed; 0 ignored` |
| 3 | 同じ試験の `backend-vulkan` だけの組と、物理 device の機能の読み出しの試験 | `--features backend-vulkan --lib -- format_query`・`--features backend-vulkan,test-support --lib -- physical_features` | `41 passed; 0 failed`・`1 passed; 0 failed` |
| 4 | 52 鍵の device の要る試験 | `cargo test -p fandhe-silicon-contract --features backend-vulkan,test-support --test backend_vulkan_texture_format_query`・`--features backend-vulkan,graphics,test-support` の同じ試験 | どちらも `0 passed; 0 failed; 9 ignored` |
| 5 | unsafe の個数の試験 | `cargo test -p fandhe-silicon-contract --features backend-vulkan --test backend_vulkan_unsafe_count` | `1 passed; 0 failed` |
| 6 | 依存の差と `deps-approved.toml` | `git diff --stat d7df3207^ 51e7684e -- Cargo.lock deps-approved.toml Cargo.toml crates/contract/Cargo.toml`・`make deps-check` | 差は空・終了コード 0 |
| 7 | 4/6 の試験を含む main の push の CI | `gh run view 48772303586 --json conclusion,headSha,event,headBranch`・`git merge-base --is-ancestor 51e7684e <headSha>` | `success`・headSha `51e7684edff517b16c96d69298eda1d65caf2d67`・event `push`・headBranch `main`・祖先の確かめは終了コード 0 |

device の要る試験は `--ignored` を付けずに流したので、`ignored` と数えられるだけで走っていない。`test result:` の `passed` は走って通った本数、`ignored` は走っていない本数を表す。

```text
$ grep -c 'etc2_row!(TEXFORMAT_' crates/contract/src/backend_vulkan/format_query.rs
10
$ grep -c 'astc_ldr_row!(TEXFORMAT_ASTC' crates/contract/src/backend_vulkan/format_query.rs
28
$ grep -c 'astc_hdr_row!(TEXFORMAT_ASTC' crates/contract/src/backend_vulkan/format_query.rs
14
$ grep -cE '^    ([a-z0-9_]+_)?row!\(' crates/contract/src/backend_vulkan/format_query.rs
109
$ cargo test -p fandhe-silicon-contract --features backend-vulkan,test-support --test backend_vulkan_texture_format_query 2>&1 | grep -oE '^test [a-z0-9_:]+ \.\.\. ignored' | wc -l
9
$ gh run view 48772303586 --json conclusion,headSha,event,headBranch
{"conclusion":"success","event":"push","headBranch":"main","headSha":"51e7684edff517b16c96d69298eda1d65caf2d67"}
```

## `R64Uint` の行と機能の有効化（TASK-1325 の 2/6）

`R64Uint` の 1 鍵（`texformat:R64Uint`）の行を、別の表 `TEXTURE_FORMAT_TABLE` に足した（規則 `FormatRule::Int64ImageAtomic`。表は 110 行）。

### 値の決め方

値は 3 つの捕捉が全部そろうかで決める。拡張 `VK_EXT_shader_image_atomic_int64` を物理 device が持つこと、機能 `shaderImageInt64Atomics` が真であること、`VK_FORMAT_R64_UINT` の optimal tiling の形式特性が `STORAGE_IMAGE` と `STORAGE_IMAGE_ATOMIC` の両方を含むこと。

| 状態 | 水準 | 理由 | 根拠 |
| ---- | ---- | ---- | ---- |
| 形式特性の捕捉が無い・機能の捕捉が無い（実効の版が 1.1 未満を含む） | `S0` | なし | なし |
| 3 つがそろう | `S2` | なし | `RuntimeApi` |
| 捕捉が成り立ち、拡張が無い・機能が偽・どちらかの bit が無い | `Unsupported` | `NotSupported` | `RuntimeApi` |

### 捕捉

`format_query::capture_image_int64_atomic` が、実効の版と 2 つの閉包から `Option<bool>` を作り、`CompressionFeatures` の欄 `image_int64_atomic` に入れる。

| 実効の版 | 動き |
| -------- | ---- |
| 1.1 未満（variant が 0 以外を含む） | どちらの閉包も呼ばず `None` |
| 1.1 以上 | 拡張の一覧を 1 回取る。拡張があるときだけ機能を 1 回読み、無ければ `Some(false)`。一覧の取得の失敗は `vk_failure` で写した `Err` |

形式特性の捕捉は、既存の `capture_format_features` の形式の一覧に `R64_UINT` を足して行う。保持する bit は形式の行が読む bit だけに絞る（`SampledImage` の行は `SAMPLED_IMAGE`、`R64Uint` の行は `STORAGE_IMAGE | STORAGE_IMAGE_ATOMIC`）。

下位の呼び出しは `physical_features.rs` の `device_extensions` と `read_features2` の 1 か所ずつを通る。`Features2Plan` の欄 `image_int64_atomic` を立てると、`VkPhysicalDeviceShaderImageAtomicInt64FeaturesEXT` が鎖につながれ、読んだ値が `Features2Read` の `shader_image_int64_atomics` に入る。

### 機能の有効化

`open_device` は、拡張が一覧にあり機能が真と読めた device でだけ、`VkPhysicalDeviceShaderImageAtomicInt64FeaturesEXT` を `create_device` の `pNext` につなぎ、拡張名を `device_extension_names` の列に入れる。それ以外では構造体も拡張名も渡さない。`create_device` の `// SAFETY:` の文はこの組に合わせて直した。

### device に触らない試験

| 試験 | 確かめる内容 |
| ---- | ------------ |
| `r64_uint_row_follows_extension_feature_and_both_storage_bits` | 5 状態の値と、どちらかの捕捉が無いときの `S0` |
| `r64_uint_row_ignores_bits_it_does_not_read` | 読まない bit が立っても値が変わらず、`SampledImage` の行が storage の bit に影響されない |
| `table_formats_include_r64_uint_once` | 形式特性の捕捉の一覧に `R64_UINT` が 1 回だけ入る |
| `image_int64_atomic_capture_gates_on_version_and_extension` | 版ごとの閉包の呼ばれ方・拡張が無いときに機能を読まないこと・一覧の失敗の `Err` |
| `capability_of_returns_r64_uint_values_from_the_capture` | `vulkan_capability_of` 越しの `R64Uint` の値 |
| `int64_image_atomic_extension_is_named_only_when_the_feature_is_read_true` | 拡張名が機能の真と読めたときだけ列に入ること |
| `device_extension_names_covers_eight_combinations` | 拡張名の列の 8 通りの組 |
| `image_int64_atomic_only_sets_just_its_own_item` | 読む範囲が自分の欄だけを立てること |

確かめ方:

```text
cargo test -p fandhe-silicon-contract --features backend-vulkan,test-support --lib -- format_query capability_of_ device_extension_names int64 physical_features
cargo test -p fandhe-silicon-contract --features backend-vulkan --test backend_vulkan_unsafe_count
```

## `NV12`・`P010` の行と機能の有効化（TASK-1325 の 3/6）

`NV12`・`P010` の 2 鍵（`texformat:NV12`・`texformat:P010`）の行を、別の表 `TEXTURE_FORMAT_TABLE` に足した（規則 `FormatRule::YcbcrSampled`。表は 112 行）。形式は `NV12` が `G8_B8R8_2PLANE_420_UNORM`、`P010` が `G10X6_B10X6R10X6_2PLANE_420_UNORM_3PACK16`。

### 値の決め方

値は 2 つの捕捉がそろうかで決める。機能 `samplerYcbcrConversion` が真であること、形式の optimal tiling の形式特性が `SAMPLED_IMAGE`・`TRANSFER_SRC`・`TRANSFER_DST` の 3 つを含むこと。

| 状態 | 水準 | 理由 | 根拠 |
| ---- | ---- | ---- | ---- |
| 形式特性の捕捉が無い・機能の捕捉が無い（実効の版が 1.1 未満を含む） | `S0` | なし | なし |
| 機能が真で、3 つの bit がそろう | `S2` | なし | `RuntimeApi` |
| 捕捉が成り立ち、機能が偽・どれかの bit が無い | `Unsupported` | `NotSupported` | `RuntimeApi` |

chroma の位置の bit は判定に使わず、保持もしない。

### 捕捉

`format_query::capture_sampler_ycbcr_conversion` が、実効の版と閉包から `Option<bool>` を作り、`CompressionFeatures` の欄 `sampler_ycbcr_conversion` に入れる。

| 実効の版 | 動き |
| -------- | ---- |
| 1.1 未満（variant が 0 以外を含む） | 閉包を呼ばず `None` |
| 1.1 以上 | 1.1 core の機能なので拡張の一覧は取らず、機能を 1 回読んで `Some(値)` |

形式特性の捕捉は、既存の `capture_format_features` の形式の一覧に 2 つの形式を足して行う。保持する bit は形式の行が読む bit だけに絞る。

下位の呼び出しは `physical_features.rs` の `read_features2` の 1 か所を通る。`Features2Plan` の欄 `sampler_ycbcr_conversion` を立てると、`VkPhysicalDeviceSamplerYcbcrConversionFeatures` が鎖につながれ、読んだ値が `Features2Read` の同名の欄に入る。

### 機能の有効化

`open_device` は、機能が真と読めた device でだけ、`VkPhysicalDeviceSamplerYcbcrConversionFeatures` を `create_device` の `pNext` につなぐ。拡張名は足さない。真と読めない device では構造体を渡さない。`create_device` の `// SAFETY:` の文はこの組に合わせて直した。

### device に触らない試験

| 試験 | 確かめる内容 |
| ---- | ------------ |
| `ycbcr_rows_follow_the_feature_and_three_bits` | 2 鍵の `S2`・bit 欠け 3 通り・機能偽の `Unsupported`、捕捉が無いときの `S0` |
| `ycbcr_rows_ignore_bits_they_do_not_read` | 読まない bit が立っても捕捉と値が変わらず、ほかの行が transfer の bit に影響されない |
| `table_formats_include_ycbcr_formats_once` | 形式特性の捕捉の一覧に 2 つの形式が 1 回ずつ入る |
| `sampler_ycbcr_capture_gates_on_version` | 版ごとの閉包の呼ばれ方 |
| `capability_of_returns_nv12_p010_values_from_the_capture` | `vulkan_capability_of` 越しの 2 鍵の値 |
| `ycbcr_feature_is_captured_only_from_1_1` | 捕捉が 1.1 以上だけであることと、拡張名の列が変わらないこと |
| `sampler_ycbcr_conversion_only_sets_just_its_own_item` | 読む範囲が自分の欄だけを立てること |

確かめ方:

```text
cargo test -p fandhe-silicon-contract --features backend-vulkan,test-support --lib -- format_query capability_of_ device_extension_names ycbcr physical_features
cargo test -p fandhe-silicon-contract --features backend-vulkan --test backend_vulkan_unsafe_count
```

## 深度・ステンシル 5 形式の行と形式の選び（TASK-1328 の 2/6）

`TEXTURE_FORMAT_TABLE` に 5 行（`Stencil8`・`Depth16Unorm`・`Depth24Plus`・`Depth24PlusStencil8`・`Depth32FloatStencil8`）を足し、表は 117 行になる。規則は `FormatRule::DepthStencil { candidates }`。`Depth32Float` の行は無い。

### 値の決め方

行ごとに、候補の形式を順に見て、optimal tiling の形式特性が `DEPTH_STENCIL_ATTACHMENT` を含む最初の形式を選ぶ。値は選びの記録だけから決める。

| 鍵 | 候補（この順） |
| -- | -------------- |
| `Stencil8` | `S8_UINT`・`D24_UNORM_S8_UINT`・`D32_SFLOAT_S8_UINT` |
| `Depth16Unorm` | `D16_UNORM` |
| `Depth24Plus` | `X8_D24_UNORM_PACK32`・`D32_SFLOAT` |
| `Depth24PlusStencil8` | `D24_UNORM_S8_UINT`・`D32_SFLOAT_S8_UINT` |
| `Depth32FloatStencil8` | `D32_SFLOAT_S8_UINT` |

| 状態 | 水準 | 理由 | 根拠 |
| ---- | ---- | ---- | ---- |
| 捕捉が無い（実効の版が 1.1 未満を含む）・その行の候補が捕捉に無い | `S0` | なし | なし |
| 候補のどれかが bit を含み、選べた | `S2` | なし | `RuntimeApi` |
| 捕捉が成り立ち、どの候補も bit を含まない | `Unsupported` | `NotSupported` | `RuntimeApi` |

候補が 1 つの行（`Depth16Unorm`・`Depth32FloatStencil8`）は、ほかの形式が bit を持っていても選ばない。

### 選びと記録

`format_query::select_depth_stencil` が、捕捉した `FormatSnapshot` から 5 鍵の選び（`Selected(形式)`・`NoCandidate`・`NotCaptured`）を作る純粋な関数で、下位の API を呼ばない。`capture_format_features` が捕捉の最後に 1 回だけ呼び、結果を `FormatSnapshot` の欄に持つ。`query`・`query_ex` は `format_query_of` を通してこの記録だけを見て値を返し、選び直さない。形式は `pub(super)` の型で、公開の型には出ない。

候補の 1 テクセルのバイト数は静的な表 `DEPTH_STENCIL_CANDIDATES`（`S8_UINT` 1・`D16_UNORM` 2・`X8_D24_UNORM_PACK32` 4・`D32_SFLOAT` 4・`D24_UNORM_S8_UINT` 4・`D32_SFLOAT_S8_UINT` 8）にあり、`depth_stencil_texel_bytes` で引く。

### 捕捉

`open_device` が渡す形式の一覧は `captured_formats()`（形式特性を読む行の形式のあとに、6 つの候補が決まった順で続く）。下位の呼び出しは既存の閉包 1 か所のままで、`unsafe` は増えない。保持する bit は、候補の形式では `DEPTH_STENCIL_ATTACHMENT` だけに絞る。保持の枠 `FORMAT_SLOTS` は表の行数に候補の数を足した大きさ。

### device に触らない試験

| 試験 | 確かめる内容 |
| ---- | ------------ |
| `depth_stencil_rows_are_five_with_the_listed_candidates` | 5 行の規則と候補の順、`Depth32Float` の行が無いこと |
| `selection_follows_candidate_order` | 3 つの代替する行で、先頭が持つ・先頭が無く後ろが持つ・どれも持たない場合の選び |
| `single_candidate_rows_do_not_substitute` | 候補が 1 つの 2 行が、ほかの形式の bit に影響されないこと |
| `depth_stencil_values_are_s0_without_capture` | 捕捉が無い・候補を捕捉していない・版が 1.1 未満のときの `S0` |
| `values_follow_the_recorded_choice` | 保持した bit が食い違っても値が記録に従うこと、同じ入力で同じ記録になること |
| `depth_candidates_keep_only_their_bit_and_do_not_move_other_rows` | bit の絞りと、ほかの行の値が変わらないこと |
| `captured_formats_hold_each_candidate_once_within_the_slots` | 候補が 1 回ずつで、枠に収まり、重ねて渡しても形式ごとに 1 回しか読まないこと |
| `depth_stencil_texel_bytes_are_the_listed_values` | バイト数の表 |
| `depth_stencil_keys_pass_the_common_table_checks` | 共通の表の検査が通ること |
| `table_keys_are_the_listed_formats`・`common_table_checks_pass_for_every_capture_state` | 117 行の鍵の一致と、深度の記録の状態を足した共通の検査 |
| `capability_of_routes_depth_stencil_keys` | `vulkan_capability_of` 越しの 5 鍵の値と、繰り返しても同じこと |

確かめ方:

```text
cargo test -p fandhe-silicon-contract --features backend-vulkan,test-support --lib -- format_query capability_of_
cargo test -p fandhe-silicon-contract --features backend-vulkan --test backend_vulkan_unsafe_count
```

## 選んだ形式でのテクスチャの作成（TASK-1328 の 3/6）

`Stencil8`・`Depth24Plus`・`Depth24PlusStencil8` の `create_texture` は、`open_device` が捕捉した深度・ステンシルの選びの記録（`TextureContext::depth_stencil`）から image の形式を引く。作成は選び直さない。

### 形式の引き方

`texture_format_of` が次の順で `VkFormat` と 1 テクセルのバイト数を返す。

1. 表 `FORMATS` にある形式は、その行の値。記録は見ない（`Depth16Unorm` は `D16_UNORM`・2 バイト）
2. 3 形式のどれかなら、その鍵の選んだ形式を記録から引く
3. 選んだ形式のバイト数を候補の表から引く

どこかで引けないとき（記録が無い・どの候補も持たない・捕捉に候補が無い）と、`Depth32FloatStencil8` は `Unsupported` で、下位の API を呼ばない。バイト数の計算は従来どおり `checked_mul` で、あふれは `InvalidArgument`。

用途は `is_depth_stencil_format()` が真の形式（`Stencil8` を含む）の `RENDER_ATTACHMENT` を `DEPTH_STENCIL_ATTACHMENT` に写す。それ以外の形式は `COLOR_ATTACHMENT`。

記録から来る形式は `format_properties` の問合せと `create_image` に渡る。`unsafe` の個数は変わらず、`texture.rs` の 2 か所の `// SAFETY:` の文だけが形式の出どころに合わせて変わる。

### 試験

device に触らない `texture.rs` の単体試験。

| 試験 | 照らす値 |
| ---- | -------- |
| `substituted_formats_use_the_recorded_format` | 3 形式で、候補ごとに「その候補だけを持つ」記録から作った image の形式とバイト数が記録のとおり |
| `substituted_formats_without_a_record_are_unsupported_and_call_nothing` | 記録なし・`NoCandidate`・`NotCaptured` で 3 形式とも `Unsupported`、下位の呼び出しは 0 件 |
| `depth32_float_stencil8_stays_unsupported` | 候補を持つ記録でも `Unsupported`、呼び出し 0 件 |
| `table_formats_ignore_the_record` | `FORMATS` の 39 形式は記録によらず行の値 |
| `substituted_bytes_follow_the_selected_format_and_reject_overflow` | 選んだ形式ごとのバイト数と、あふれの `InvalidArgument` |
| `depth_stencil_render_attachment_maps_to_depth_stencil_usage` | 深度・ステンシルの形式は `DEPTH_STENCIL_ATTACHMENT`、色の形式は `COLOR_ATTACHMENT` |

確かめ方:

```text
cargo test -p fandhe-silicon-contract --features backend-vulkan,test-support --lib -- texture format_query capability_of_
cargo test -p fandhe-silicon-contract --features backend-vulkan --test backend_vulkan_unsafe_count
```

## `R64Uint`・`NV12`・`P010` の値の試験（TASK-1325 の 4/6）

`R64Uint`・`NV12`・`P010` の 3 鍵の値を、device に触らない単体試験と、公開の口だけを呼ぶ device の要る試験で確かめる。

### device に触らない試験

| 試験 | 確かめる内容 |
| ---- | ------------ |
| `r64_uint_nv12_p010_values_follow_the_capture_end_to_end` | 版・拡張の有無・機能の真偽・形式特性の bit の全部分集合から捕捉を組み、3 鍵の値が `S0`・`S2`・`Unsupported` のどれになるか。1.1 未満（variant が 0 以外を含む）は 3 鍵とも `S0` |
| `three_rows_are_s0_only_when_a_capture_is_missing` | 1.1 以上の捕捉では 3 形式がそろい、読み取った bit が何であっても、機能の欄が `Some` なら値は `S0` にならない。`S0` は形式特性の捕捉か機能の欄が無いときだけ |
| `int64_and_ycbcr_fields_do_not_reach_other_rows` | 2 つの機能の欄を `None`・`Some(false)`・`Some(true)` の 9 通りに振り、`R64Uint` は 64 ビット整数の欄だけ、`NV12`・`P010` は ycbcr の欄だけに従い、ほかの全行の値は変わらない |
| `each_unread_bit_leaves_the_three_values_unchanged` | 行が読まない bit を 1 つずつ足しても、保持する値と 3 鍵の値が変わらない |
| `common_table_checks_pass_when_the_three_rows_are_s2` | 3 行が `S2` に届く捕捉でも `check_table_queries` が通る（feature `test-support`） |
| `three_rows_reach_s2_only_when_creation_enables_their_feature` | 捕捉から求めた有効にする側の判定が真のときだけ、64 ビット整数の拡張名が拡張の列に入り、3 鍵が `vulkan_capability_of` で `S2` になる。ycbcr の拡張名は列に入らない |

### device の要る試験

| 試験 | 呼ぶ口 | 照らす値 |
| ---- | ------ | -------- |
| `r64_uint_nv12_p010_format_keys_pass_the_common_frame`（`tests/backend_vulkan_texture_format_query.rs`） | `query`・`query_ex`・共通の枠の検査 | 3 鍵とも `S0`・`S2`・`Unsupported` のどれかで、理由と根拠が値ごとに決まった形。値は標準出力に出す |

`#[ignore = "requires a Vulkan device"]` を付けてあり、device の無い環境では数えるだけで走らせない。テクスチャの作成は呼ばない。

確かめ方:

```text
cargo test -p fandhe-silicon-contract --features backend-vulkan,test-support --lib -- format_query capability_of_ device_extension_names three_rows ycbcr int64
cargo test -p fandhe-silicon-contract --features backend-vulkan --lib -- format_query
cargo test -p fandhe-silicon-contract --features backend-vulkan,test-support --test backend_vulkan_texture_format_query
cargo test -p fandhe-silicon-contract --features backend-vulkan,graphics,test-support --test backend_vulkan_texture_format_query
```

device の試験のファイルは、どちらの feature の組でも `0 passed; 0 failed; 10 ignored` と数えられる。

## 完了の条件の確かめ（TASK-1325 の 6/6）

記録の正は private spec 側にある（TASK-1325。ポインタのみ）。

時点のコミット: `b806d398`

| # | 確かめる項目 | 方法 | 結果 |
| - | ------------ | ---- | ---- |
| 1 | 表の `R64Uint`・`NV12`・`P010` の 3 鍵の行 | 下の `grep -cE`（表の全体は、マクロの行と `FeatureRow { … }` の直書きの行の和） | `3`（表の全体は `109` + `8` = `117`） |
| 2 | device に触らない単体試験 | `cargo test -p fandhe-silicon-contract --features backend-vulkan,test-support --lib -- format_query capability_of_ device_extension_names three_rows ycbcr int64 physical_features` | `85 passed; 0 failed; 0 ignored` |
| 3 | `backend-vulkan` だけの組の単体試験 | `cargo test -p fandhe-silicon-contract --features backend-vulkan --lib -- format_query` | `61 passed; 0 failed; 0 ignored` |
| 4 | 3 鍵の device の要る試験 | `cargo test -p fandhe-silicon-contract --features backend-vulkan,test-support --test backend_vulkan_texture_format_query`・`--features backend-vulkan,graphics,test-support` の同じ試験 | どちらも `0 passed; 0 failed; 10 ignored` |
| 5 | unsafe の個数の試験 | `cargo test -p fandhe-silicon-contract --features backend-vulkan --test backend_vulkan_unsafe_count` | `1 passed; 0 failed` |
| 6 | 依存の差と `deps-approved.toml` | `git diff --stat 530c6f8f^ 2e113228 -- Cargo.lock deps-approved.toml Cargo.toml crates/contract/Cargo.toml`・`make deps-check` | 差は空・終了コード 0 |
| 7 | 4/6 の試験を含む main の push の CI | `gh run view 48803201313 --json conclusion,headSha,event,headBranch`・`git merge-base --is-ancestor 2e113228 <headSha>` | `success`・headSha `2e113228c5ce82beba9bfd3a255e25ee4a3d43bf`・event `push`・headBranch `main`・祖先の確かめは終了コード 0 |

device の要る試験は `--ignored` を付けずに流したので、`ignored` と数えられるだけで走っていない。`test result:` の `passed` は走って通った本数、`ignored` は走っていない本数を表す。

```text
$ grep -cE 'feature: TEXFORMAT_(R64_UINT|NV12|P010),' crates/contract/src/backend_vulkan/format_query.rs
3
$ grep -cE '^    ([a-z0-9_]+_)?row!\(' crates/contract/src/backend_vulkan/format_query.rs
109
$ grep -cE '^    FeatureRow \{$' crates/contract/src/backend_vulkan/format_query.rs
8
$ cargo test -p fandhe-silicon-contract --features backend-vulkan,test-support --test backend_vulkan_texture_format_query 2>&1 | grep -oE '^test [a-z0-9_:]+ \.\.\. ignored' | wc -l
10
$ cargo test -p fandhe-silicon-contract --features backend-vulkan,graphics,test-support --test backend_vulkan_texture_format_query 2>&1 | grep -oE '^test [a-z0-9_:]+ \.\.\. ignored' | wc -l
10
$ gh run view 48803201313 --json conclusion,headSha,event,headBranch
{"conclusion":"success","event":"push","headBranch":"main","headSha":"2e113228c5ce82beba9bfd3a255e25ee4a3d43bf"}
```

## 深度・ステンシルの問合せと作成の試験（TASK-1328 の 4/6）

深度・ステンシル 5 鍵の値を、公開の口だけを呼ぶ device の要る試験で確かめる。試験は `tests/backend_vulkan_texture_format_query.rs` にあり、`ComputeOnly` と、feature `graphics` を足したときの `Graphics` の各プロファイルで流す。

| 試験 | 呼ぶ口 | 照らす値 |
| ---- | ------ | -------- |
| `depth_stencil_format_keys_pass_the_common_frame` | `query`・`query_ex`・共通の枠の検査 | 5 鍵（`Stencil8`・`Depth16Unorm`・`Depth24Plus`・`Depth24PlusStencil8`・`Depth32FloatStencil8`）とも `S0`・`S2`・`Unsupported` のどれかで、理由と根拠が値ごとに決まった形。`query` の値は `query_ex` の値と同じ。値は標準出力に出す |
| `depth_stencil_queries_match_2d_texture_creation` | `query_ex`・`create_texture`・`destroy_texture` | `Depth32FloatStencil8` を除く 4 形式で、用途 `RENDER_ATTACHMENT` の 4x4・1 mip・1 層・1 サンプルの 2D テクスチャを作る。値が `S2` なら作れて形式と次元が要求のとおりで、`Unsupported` なら `create_texture` の `Unsupported` を返す |
| `depth_stencil_values_do_not_change_across_queries_and_creation` | `query_ex`・`query`・`create_texture`・`destroy_texture` | 同じ device で問合せを繰り返しても、作成を挟んでも、5 鍵の値が変わらない。同じ記述子の作成の成否は 2 回で同じ |

`#[ignore = "requires a Vulkan device"]` を付けてあり、device の無い環境では数えるだけで走らせない。作ったテクスチャは `destroy_texture` で破棄する。

確かめ方:

```text
cargo test -p fandhe-silicon-contract --features backend-vulkan,test-support --test backend_vulkan_texture_format_query
cargo test -p fandhe-silicon-contract --features backend-vulkan,graphics,test-support --test backend_vulkan_texture_format_query
```

device の試験のファイルは、どちらの feature の組でも `0 passed; 0 failed; 13 ignored` と数えられる。

## 完了の条件の確かめ（TASK-1328 の 6/6）

記録の正は private spec 側にある（TASK-1328。ポインタのみ）。

時点のコミット: `ba7b6253`

| # | 確かめる項目 | 方法 | 結果 |
| - | ------------ | ---- | ---- |
| 1 | 表の深度・ステンシル 5 鍵の行 | 下の `grep -cE`（表の全体は、マクロの行と `FeatureRow { … }` の直書きの行の和） | `5`（表の全体は `109` + `8` = `117`） |
| 2 | 5 行の候補と形式の選びの単体試験 | `cargo test -p fandhe-silicon-contract --features backend-vulkan,test-support --lib -- depth_stencil selection_follows single_candidate` | `8 passed; 0 failed; 0 ignored` |
| 3 | device に触らない単体試験 | `cargo test -p fandhe-silicon-contract --features backend-vulkan,test-support --lib -- format_query capability_of_ texture` | `103 passed; 0 failed; 0 ignored` |
| 4 | `backend-vulkan` だけの組の単体試験 | `cargo test -p fandhe-silicon-contract --features backend-vulkan --lib -- format_query texture` | `86 passed; 0 failed; 0 ignored` |
| 5 | 5 鍵の device の要る試験 | `cargo test -p fandhe-silicon-contract --features backend-vulkan,test-support --test backend_vulkan_texture_format_query`・`--features backend-vulkan,graphics,test-support` の同じ試験 | どちらも `0 passed; 0 failed; 13 ignored` |
| 6 | unsafe の個数の試験 | `cargo test -p fandhe-silicon-contract --features backend-vulkan --test backend_vulkan_unsafe_count` | `1 passed; 0 failed` |
| 7 | 依存の差と `deps-approved.toml` | `git diff --stat b806d398^ ba7b6253 -- Cargo.lock deps-approved.toml Cargo.toml crates/contract/Cargo.toml`・`make deps-check` | 差は空・終了コード 0 |
| 8 | 4/6 の試験を含む main の push の CI | `gh run view 48821555201 --json conclusion,headSha,event,headBranch`・`git merge-base --is-ancestor ba7b6253 <headSha>` | `success`・headSha `ba7b6253a2fbedef4c7b73b09ef1b1e109b42115`・event `push`・headBranch `main`・祖先の確かめは終了コード 0 |

device の要る試験は `--ignored` を付けずに流したので、`ignored` と数えられるだけで走っていない。`test result:` の `passed` は走って通った本数、`ignored` は走っていない本数を表す。

```text
$ grep -cE 'feature: TEXFORMAT_(STENCIL8|DEPTH16_UNORM|DEPTH24_PLUS|DEPTH24_PLUS_STENCIL8|DEPTH32_FLOAT_STENCIL8),' crates/contract/src/backend_vulkan/format_query.rs
5
$ grep -cE '^    ([a-z0-9_]+_)?row!\(' crates/contract/src/backend_vulkan/format_query.rs
109
$ grep -cE '^    FeatureRow \{$' crates/contract/src/backend_vulkan/format_query.rs
8
$ cargo test -p fandhe-silicon-contract --features backend-vulkan,test-support --test backend_vulkan_texture_format_query 2>&1 | grep -oE '^test [a-z0-9_:]+ \.\.\. ignored' | wc -l
13
$ cargo test -p fandhe-silicon-contract --features backend-vulkan,graphics,test-support --test backend_vulkan_texture_format_query 2>&1 | grep -oE '^test [a-z0-9_:]+ \.\.\. ignored' | wc -l
13
$ gh run view 48821555201 --json conclusion,headSha,event,headBranch
{"conclusion":"success","event":"push","headBranch":"main","headSha":"ba7b6253a2fbedef4c7b73b09ef1b1e109b42115"}
```
