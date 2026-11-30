# Vulkan の背後実装の能力の一覧・形式単位・表示先の鍵・上限（TASK-180）の所在と本リポの現状

TASK-180 の作業のうち、Vulkan の背後実装の表示先の鍵と `limits()` の 3 項目の所在と、本リポで観測できる事実を置く。
spec の本文は転記しない（[spec-confidentiality](../.claude/rules/spec-confidentiality.md)）。

## 記録の所在

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-180。ポインタのみ）。内容・理由・経緯は本書に置かない。

## 所在

| 項目 | 事実 | 確かめ方 |
| ---- | ---- | -------- |
| `VulkanRule::NotSupported` | 能力の表の行の規則の 1 つ。`Unsupported`・`NotSupported` を返し、根拠は行の `evidence` | `grep -n 'NotSupported {' crates/contract/src/backend_vulkan.rs` |
| `VULKAN_SURFACE_TABLE` | 表示先の鍵だけの 1 行の表。3 行の表 `VULKAN_FEATURE_TABLE` は変わらない | `grep -n 'static VULKAN_SURFACE_TABLE' crates/contract/src/backend_vulkan.rs` |
| `vulkan_capability_of` | 3 行の表に行のある鍵は 3 行の表、無い鍵は `VULKAN_SURFACE_TABLE` を引く。どちらにも行の無い鍵は `UNLISTED_FEATURE_QUERY` | `grep -n -A8 'fn vulkan_capability_of' crates/contract/src/backend_vulkan.rs` |
| `limits_table` | `limits()` の 3 項目を組み立てる非公開の純粋な関数。下位の API を呼ばない | `grep -n 'fn limits_table' crates/contract/src/backend_vulkan.rs` |
| `open_device` | `limits_table` に確保の上限と物理 device の上限を渡して `limits()` の値を作る | `grep -n 'limits_table(' crates/contract/src/backend_vulkan.rs` |

## 表示先の鍵の行とテクスチャの大きさの上限（1/3）

表示先の鍵 `FEATURE_SURFACE` の `query_ex` の値:

| 捕捉 | level | unsupported_reason | evidence |
| ---- | ----- | ------------------ | -------- |
| ある | `Unsupported` | `Some(NotSupported)` | `None` |
| 無い（`None`） | `S0` | `None` | `None` |

`limits()` の 3 項目の出どころ:

| 項目 | 値の出どころ |
| ---- | ------------ |
| `max_buffer_bytes` | `limits_table` の引数（`request` の中で捕捉した確保の上限）のまま |
| `max_dispatch_dims` | `VkPhysicalDeviceLimits::maxComputeWorkGroupCount` |
| `max_texture_size` | `VkPhysicalDeviceLimits::maxImageDimension2D` |

足した単体試験（device に触らない）:

| 試験 | 照らすこと |
| ---- | ---------- |
| `surface_key_has_no_row_in_the_feature_table` | 3 行の表に表示先の鍵の行が無く、1 行の表にある |
| `surface_key_is_not_supported_for_every_capture` | 捕捉のあるどの値でも `Unsupported`・`Some(NotSupported)`・根拠なし |
| `surface_key_is_s0_without_a_capture` | 捕捉が無いとき `S0`・理由なし・根拠なし |
| `surface_key_passes_the_common_checks` | feature `test-support` で、全部の捕捉（無い場合を含む）が共通の規則の検査を通る |
| `limit_values_come_from_the_physical_device_limits` | 3 項目が渡した上限と 2 つの物理 device の上限の値になり、ほかの上限の欄の値は入らない |

確かめ方:

```sh
cargo test -p fandhe-silicon-contract --features backend-vulkan,test-support --lib backend_vulkan::tests
```

## device の要る試験（2/3）

どの試験も device を取得するので `#[ignore = "requires a Vulkan device"]` を付け、`--ignored` を付けたときだけ走る。

| 試験 | 場所 | 照らすこと |
| ---- | ---- | ---------- |
| `query_list_matches_query_ex_for_every_list` | `crates/contract/tests/backend_vulkan_capability_list.rs` | `Features`・`Downlevel`・`Limits`・`TextureFormats` の 4 一覧で、`query_list` の長さと鍵の並びが `keys()` と同じで、各要素の値が `query_ex` と等しく、共通の規則の検査を通り、`S0` が 0 件 |
| `texture_format_unit_matches_the_format_key` | 同上 | 全形式で `texture_format_features(format).format_query()` が、同じ位置の形式の鍵の `query_ex` と等しい |
| `surface_key_is_not_supported_on_a_requested_device` | 同上 | `request` で得た device（`ComputeOnly`。feature `graphics` があれば `Graphics` も）で、表示先の鍵の `query_ex` が `Unsupported`・`Some(NotSupported)`・根拠なし、`query` が `Unsupported` |
| `limits_of_an_opened_device_follow_an_independent_query` | `crates/contract/src/backend_vulkan.rs` の `mod tests` | device が保持する物理 device から独立に取得した値と、`max_dispatch_dims`（`maxComputeWorkGroupCount`）・`max_texture_size`（`maxImageDimension2D`）が等しい |

device を使わない確かめ方（統合の 3 本が `3 ignored` と数えられ、lib の 1 本が一覧に出る）:

```sh
cargo test -p fandhe-silicon-contract --features backend-vulkan,test-support --test backend_vulkan_capability_list
cargo test -p fandhe-silicon-contract --features backend-vulkan --lib backend_vulkan::tests -- --list --ignored
```

device の要る確かめ方（`list:`・`surface:`・`limits:` の行を出す）:

```sh
cargo test -p fandhe-silicon-contract --features backend-vulkan,test-support --test backend_vulkan_capability_list -- --ignored --nocapture
cargo test -p fandhe-silicon-contract --features backend-vulkan --lib backend_vulkan::tests::limits_of_an_opened_device_follow_an_independent_query -- --ignored --nocapture
```

`limits:` の行は `limits()` の 3 項目と、取得した `maxStorageBufferRange`・`maxComputeWorkGroupCount`・`maxImageDimension2D` を 1 行に並べる。`max_buffer_bytes` は行に並べるだけで、`maxStorageBufferRange` とは照らさない。
