# Vulkan の背後実装のテクスチャの view（TASK-401）

Vulkan の背後実装の `create_view` が引数を照らす順と返す値、その所在を置く。
対応は TASK-401（private spec 側の記録に従う。ポインタのみ）。

## 所在

どれも `crates/contract/src/backend_vulkan/texture.rs`。

| 項目 | 事実 |
| ---- | ---- |
| 操作 | `VulkanDevice` の `TextureOps::create_view`。view は作らず、下位の API を呼ばない。`destroy_view` は何もしない |
| 照らし | `check_view_request` |
| 表の照らし | `TextureTable::issued_source` |
| 作成のときの値 | `TextureEntry` の `source`（記述子の値。名前と `view_formats` は持たない）と `format`（image を作った `VkFormat`） |
| 描画先と storage の用途の答え | `RecordedUsage`。公開の能力の問合せの値は変えない |
| image view の値への写し | `plan_view` |
| 試験 | `backend_vulkan::texture::texture_view_request_tests`・`backend_vulkan::texture::texture_view_plan_tests`。device に触らない |

## 動き

### 照らす順と返す値

最初に当たった 1 件を返す。試験は、注記の無いものは `texture_view_request_tests` のもの。

| 順 | 照らすこと | 返す値 | 試験 |
| -- | ---------- | ------ | ---- |
| 0 | 実効の版が 1.3 未満の device | `Unsupported`（以降は照らさない） | `a_device_below_1_3_is_unsupported_before_every_check` |
| 1 | ロストの後 | `DeviceLost` | `a_lost_device_is_reported_before_the_handle_and_the_descriptor` |
| 2 | 別の device の handle | `DeviceMismatch` | `a_foreign_handle_is_a_mismatch_before_the_descriptor` |
| 3 | 表に無い識別子・世代違い・表から外した handle | `InvalidArgument`（`create_view:` で始まる） | `unknown_stale_and_destroyed_handles_are_rejected_before_the_descriptor` |
| 4 | core の `resolve_texture_view`（[texture-view-descriptor](texture-view-descriptor.md)） | その検査のエラーのまま（`InvalidArgument`・`CapabilityInsufficient`） | `ranges_outside_the_texture_keep_the_core_error`・`a_cube_array_view_is_checked_for_the_capability_then_not_mapped` |
| 5 | image view へ写さない組（下の一覧） | `Unsupported` | 下の一覧 |
| 6 | どれにも当たらない | `Unsupported { op: "create_view", backend: Vulkan }` | device の要る試験 `queries_return_the_creation_values_for_every_kind`（`crates/contract/tests/backend_vulkan_texture.rs`） |

- 4 の mip と層の数は、handle ではなく表の値で照らす（`the_recorded_values_decide_the_range_not_the_handle`）
- 4 の描画先と storage の用途は、テクスチャの作成の用途で通る。形式の要素を持たない能力の答えでも `CapabilityInsufficient` にしない（`attachment_and_storage_textures_pass_without_format_feature_answers`）
- 写しに使う `VkFormat` は、作成のときに選んだもの（`the_view_takes_the_format_selected_at_creation`）

### 写さない組

5 で `Unsupported` になる組。ただし `VulkanDevice` では、`CubeArray` の view と 4 サンプルのテクスチャの `D2Array` の view は
5 に届かず、4 で `CapabilityInsufficient` になる（`a_vulkan_device_stops_cube_array_and_multisample_array_at_the_capability_check`）。
この 2 つが 5 の `Unsupported` になるのは、試験の能力の代わりが、要る段階を `S2` と答えるときだけ。

| 組 | 試験 |
| -- | ---- |
| コピーの用途だけのテクスチャ | `a_copy_only_texture_has_no_view` |
| `Cube`・`CubeArray` | `a_cube_array_view_is_checked_for_the_capability_then_not_mapped` |
| 深度とステンシルの両方を持つ形式の片方の面、4 サンプルの `D2Array` | `one_aspect_of_a_combined_format_and_a_multisample_array_are_not_mapped` |

テクスチャの形式と違う形式の view は、4 で `InvalidArgument` になる（`a_format_other_than_the_texture_is_refused_by_the_core_check`）。

写し `plan_view` を単体で確かめる試験は `texture_view_plan_tests` にある。

## 確かめ方

```sh
cargo test -p fandhe-silicon-contract --features backend-vulkan --lib backend_vulkan::texture
cargo test -p fandhe-silicon-contract --features backend-vulkan,graphics --lib backend_vulkan::texture
```

## 関連

- [vulkan-texture-create](vulkan-texture-create.md)
- [texture-view-descriptor](texture-view-descriptor.md)
- [texture-view-destroy-copy](texture-view-destroy-copy.md)
