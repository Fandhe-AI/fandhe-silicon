# Vulkan の背後実装のコピーの指定の写し（TASK-403）の所在と本リポの現状

テクスチャをコピーの転送元・転送先として指す値（ハンドル・mip の段・原点）を、Vulkan のコピーの指定の値（mip の段・`base_array_layer`・`Offset3D`）へ写す純粋な関数の所在と、本リポで観測できる事実を置く。
spec の本文は転記しない（[spec-confidentiality](../.claude/rules/spec-confidentiality.md)）。

## 記録の所在

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-403。ポインタのみ）。

## 所在

| 項目 | 事実 | 確かめ方 |
| ---- | ---- | -------- |
| 写しの値 | `crates/contract/src/backend_vulkan/texture.rs` の `VulkanCopyLocation`（`mip_level`・`base_array_layer`・`offset: vk::Offset3D`）。crate 内の可視性 | `grep -n 'struct VulkanCopyLocation' crates/contract/src/backend_vulkan/texture.rs` |
| 写しの関数 | 同じファイルの `texture_copy_location(texture, mip_level, origin)`。`TextureHandle` の記述子の問い合わせだけで決まり、device・錠・表・Vulkan の関数に触れない | 同ファイル |
| cfg | feature `backend-vulkan`、かつ `not(target_arch = "wasm32")` | `crates/contract/src/lib.rs` |
| 試験 | `backend_vulkan::texture::texture_copy_location_tests`。device に触らない | 下の「確かめ方」 |
| unsafe の個数 | `crates/contract/tests/backend_vulkan_unsafe_count.rs` の期待の個数は変わらない | `cargo test -p fandhe-silicon-contract --features backend-vulkan --test backend_vulkan_unsafe_count` |

## 写しの関数と試験（1/4）

### 写しの表

| 次元 | `mip_level` | `base_array_layer` | `offset.x` | `offset.y` | `offset.z` |
| ---- | ----------- | ------------------ | ---------- | ---------- | ---------- |
| 1 次元・2 次元（配列を含む） | 引数のまま | 原点の z | 原点の x | 原点の y | 0 |
| 3 次元 | 引数のまま | 0 | 原点の x | 原点の y | 原点の z |

`whole`（`TextureCopySpec::whole`）の値は mip 0・層 0・offset (0, 0, 0) に写る。

### 照らす順と返す値

外れたら Vulkan の値を作らず `ContractError::InvalidArgument` を返す。文面は英語で、操作の名前 `texture_copy_location` と外れた欄の名前・値・上限を載せる。

| 順 | 照らし | 欄の名前 |
| -- | ------ | -------- |
| 1 | `mip_level` が `mip_level_count()` 以上 | `mip_level` |
| 2 | 原点の z が、1 次元・2 次元は `depth_or_array_layers()` 以上、3 次元は mip の段の奥行き以上 | `origin.z` |
| 3 | 原点の x が mip の段の幅以上 | `origin.x` |
| 4 | 原点の y が mip の段の高さ以上（1 次元の高さは 1） | `origin.y` |
| 5 | x・y（3 次元は z も）が `i32` に収まらない | 該当の欄 |

mip の段の 1 辺は `max(1, 大きさ >> mip_level)`。シフトは `checked_shr` で行い、段が 32 以上でも panic しない。どの欄が `u32::MAX` でも panic しない。

### 試験

`texture_copy_location_tests` の 9 本。期待の値は写しの表から手で書く。

| 試験 | 内容 |
| ---- | ---- |
| `whole_maps_to_zero` | `whole` の値が mip 0・層 0・原点 0 に写る |
| `d2_mip_and_origin_map` | 2 次元（mip 4 段）の mip 1・原点 (3, 2, 0) |
| `d2_array_z_maps_to_layer` | 2 次元の配列（4 層）の原点 z = 3 が `base_array_layer` |
| `d3_z_maps_to_offset` | 3 次元（8×8×8）の mip 1・原点 z = 3 が `offset.z` |
| `d1_maps_x_and_layer_and_rejects_y` | 1 次元の x と層、y が 1 以上は拒む |
| `out_of_range_is_rejected_at_the_boundary` | 段数・層数・mip の段の奥行き・幅・高さのちょうどで拒み、1 つ手前は通る |
| `extreme_values_do_not_panic` | `u32::MAX` の欄と、段数を偽った記述子の 32 以上の段 |
| `i32_overflow_is_rejected` | `i32::MAX` は通り、1 つ上は拒む |
| `result_depends_only_on_the_descriptor` | 同じ入力で同じ値。世代・識別子・device の識別子が違っても同じ値 |

### 確かめ方

```sh
cargo test -p fandhe-silicon-contract --features backend-vulkan --lib texture_copy_location_tests
cargo test -p fandhe-silicon-contract --all-features --lib texture_copy_location_tests
cargo test -p fandhe-silicon-contract --features backend-vulkan --test backend_vulkan_unsafe_count
```

## device の表を引く照らし（2/4）

### 所在

`crates/contract/src/backend_vulkan/texture.rs` の `resolve_texture_copy`・`TextureTable::contains_issued`・`VulkanDevice::texture_copy_location`。どれも crate 内の可視性で、公開の面には出ない。

### 照らす順と返す値

| 順 | 条件 | 返す値 |
| -- | ---- | ------ |
| 1 | device がロストしている | `DeviceLost` |
| 2 | ハンドルの device の識別子が違う（表は引かない） | `DeviceMismatch` |
| 3 | 表に無い識別子、または払い出しの世代が違う | `InvalidArgument`（文面に `texture_copy_location`） |
| 4 | 上を通った | 1/4 の写しの関数の結果 |

表は変えない。ロスト確認（未回収の投入があれば `vkGetFenceStatus`）のほかに Vulkan の関数は呼ばない。

### 試験

`texture_copy_resolve_tests` の 5 本。

| 試験 | 内容 |
| ---- | ---- |
| `foreign_device_is_mismatch_without_lookup` | 識別子が違うと `DeviceMismatch` で、表を引かない |
| `missing_texture_is_invalid_argument` | 表に無いと `InvalidArgument` |
| `stale_generation_is_invalid_argument` | 世代違い・別の識別子は `InvalidArgument`、表の件数は変わらない |
| `issued_texture_resolves` | 払い出した識別子・世代・同じ device は通り、表は変わらない |
| `mismatch_comes_before_lookup` | 別の device で表にも無いときは `DeviceMismatch` |

### 確かめ方

```sh
cargo test -p fandhe-silicon-contract --features backend-vulkan --lib texture_copy_resolve_tests
cargo test -p fandhe-silicon-contract --all-features --lib texture_copy_resolve_tests
```

## device の要る試験（3/4）

module `backend_vulkan::texture::texture_copy_device_tests`。すべて `#[ignore = "requires a Vulkan device"]` 付き。device は `Profile::ComputeOnly` で開き、テクスチャは形式 `Rgba8Unorm`・用途 `COPY_SRC | COPY_DST | TEXTURE_BINDING` で作る。`create_texture` が `Unsupported` を返す device では、試験はそこで抜ける。作った handle は、`dimension`・`width`・`height`・`depth_or_array_layers`・`mip_level_count` が記述子と等しいことを確かめてから使う。期待の値は device の結果から作らず、1/4 の写しの表から組む。

| 試験 | 内容 |
| ---- | ---- |
| `d2_mip_levels_map_to_level` | 2 次元（8×8・mip 4 段）。mip 0〜3 が `mip_level` に写り、mip 4 と、mip 3 の幅（1）を超える x は `InvalidArgument` |
| `d2_array_layers_map_to_base_array_layer` | 2 次元の配列（4 層）。原点 z 0〜3 が `base_array_layer` に写り `offset.z` は 0。z 4 は `InvalidArgument` |
| `d3_origin_z_maps_to_offset_z` | 3 次元（4×4×4・mip 3 段）。原点 z が `offset.z` に写り `base_array_layer` は 0。mip 1 は z 2、mip 2 は z 1 から `InvalidArgument` |
| `d1_origin_x_maps_to_offset_x` | 1 次元（8×1×1）。原点 x 0〜7 が `offset.x` に写り、x 8 と y 1 は `InvalidArgument` |
| `destroyed_or_foreign_texture_is_rejected` | 別の device の handle は `DeviceMismatch`。`destroy_texture` の後の同じ値の handle は `InvalidArgument` |
| `lost_device_is_device_lost` | feature `fault-injection` の下。ロストにした後は、範囲の中でも外でも `DeviceLost` |

### 確かめ方

流すのは device のある環境で、通常の実行（`--ignored` なし）では数えられるだけ。

```sh
cargo test -p fandhe-silicon-contract --features backend-vulkan --lib texture_copy_device_tests -- --list
cargo test -p fandhe-silicon-contract --all-features --lib texture_copy_device_tests -- --list
```
