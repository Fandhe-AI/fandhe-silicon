# CUDA の背後実装のラスタライズ・ブレンドの 5 機能の問合せの値（TASK-1193）の所在と本リポの現状

TASK-1193 の作業のうち、CUDA の背後実装の `Capabilities::query`・`query_ex` がラスタライズ・ブレンドの 5 機能に返す値の所在と、本リポで観測できる事実を置く。
spec の本文は転記しない（[spec-confidentiality](../.claude/rules/spec-confidentiality.md)）。

## 記録の所在

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-1193。ポインタのみ）。内容・理由・経緯は本書に置かない。

## 所在

| 項目 | 事実 | 確かめ方 |
| ---- | ---- | -------- |
| 表の行 | `crates/contract/src/backend_cuda.rs` の `CUDA_FEATURE_TABLE` の末尾の 5 行。規則は `CudaRule::ProvidedByVulkan`、`source` は `CUDA Driver API reference` | `grep -n 'CudaRule::ProvidedByVulkan' crates/contract/src/backend_cuda.rs` |
| 返す値 | 同じファイルの `PROVIDED_BY_VULKAN_QUERY` | 同左 |
| 規則の当て方 | 同じファイルの `evaluate`（`cuda_capability_of` から呼ばれる） | 同左 |
| device に触らない試験 | `backend_cuda.rs` の `raster_blend_feature_tests` module の 3 本 | 下の「確かめ方」 |
| device の要る試験 | `backend_cuda.rs` の `raster_blend_feature_device_tests` module の 5 本 | 下の「device の要る試験（2/3）」 |

## 5 機能の行（1/3）

`cuda_capability_of`（`CudaDevice` の `query`・`query_ex` が呼ぶ）は、次の 5 つの鍵に、device を作る時点で捕捉した compute capability とホストメモリのマップの可否の属性を読まずに答える。

| 鍵 | level | 理由 | 根拠 |
| -- | ----- | ---- | ---- |
| `FEATURE_POLYGON_MODE_LINE` | `Unsupported` | `ProvidedBySameGpu { backend: Vulkan }` | なし |
| `FEATURE_POLYGON_MODE_POINT` | `Unsupported` | `ProvidedBySameGpu { backend: Vulkan }` | なし |
| `FEATURE_CONSERVATIVE_RASTERIZATION` | `Unsupported` | `ProvidedBySameGpu { backend: Vulkan }` | なし |
| `FEATURE_DEPTH_CLIP_CONTROL` | `Unsupported` | `ProvidedBySameGpu { backend: Vulkan }` | なし |
| `FEATURE_DUAL_SOURCE_BLENDING` | `Unsupported` | `ProvidedBySameGpu { backend: Vulkan }` | なし |

表に行の無かった頃は、5 つの鍵は理由 `UnknownFeature` を返していた。段階と根拠は変わらない。

## device に触らない試験

| 試験 | 照らす値 |
| ---- | -------- |
| `raster_blend_feature_tests::the_five_keys_have_one_provided_by_vulkan_row_each` | 5 つの鍵ごとに、表の行が 1 つで、（規則, `source`）が（`CudaRule::ProvidedByVulkan`, `CUDA Driver API reference`） |
| `raster_blend_feature_tests::the_five_keys_are_provided_by_vulkan_for_every_snapshot` | 5 つの鍵 × compute capability 1.0・5.3・7.4・7.5・9.0・99.9 × 属性（不明・偽・真）で、`cuda_capability_of` が上の表の値 |
| `raster_blend_feature_tests::the_five_rows_follow_the_existing_rows` | 表の長さが 16 で、12 行目以降の鍵が上の表の並び |
| `vulkan_only_feature_tests::the_display_timing_key_has_the_only_provided_by_vulkan_row` | `ProvidedByVulkan` の行が 6 つで、鍵が表示の時刻と上の 5 つ（表の並び）。名前は表示の時刻の試験のまま |
| `vulkan_only_feature_tests::only_the_display_timing_key_is_provided_by_vulkan_for_every_snapshot` | 4 つの鍵の一覧で、`ProvidedBySameGpu` を返す鍵が表示の時刻と上の 5 つの 6 つだけ |

## 確かめ方

```bash
cargo test -p fandhe-silicon-contract --features backend-cuda --lib backend_cuda::raster_blend_feature_tests
cargo test -p fandhe-silicon-contract --features backend-cuda --lib backend_cuda::vulkan_only_feature
cargo test -p fandhe-silicon-contract --features backend-cuda,test-support --lib backend_cuda::tests
```

1 本目は `3 passed; 0 failed; 0 ignored`。2 本目は `0 failed`。3 本目は能力の表の既存の試験（`keys_without_a_row_are_unlisted`・`table_passes_the_common_checks` を含む）を流し、`0 failed`。

## device の要る試験（2/3）

どれも `#[ignore = "requires a CUDA device"]` が付く。`CudaDeviceProvider::request`（`ComputeOnly`・`ProductIndependent`）で開いた device で、`query_ex` が `Unsupported`・`ProvidedBySameGpu { backend: Vulkan }`・根拠なし、`query` が `Unsupported` であることを照らし、`query: feature=<鍵> level=<段階> reason=<理由> evidence=<根拠>` の 1 行を標準出力に出す。

| 試験 | 鍵 |
| ---- | -- |
| `raster_blend_feature_device_tests::polygon_mode_line_is_provided_by_vulkan_over_the_device` | `FEATURE_POLYGON_MODE_LINE` |
| `raster_blend_feature_device_tests::polygon_mode_point_is_provided_by_vulkan_over_the_device` | `FEATURE_POLYGON_MODE_POINT` |
| `raster_blend_feature_device_tests::conservative_rasterization_is_provided_by_vulkan_over_the_device` | `FEATURE_CONSERVATIVE_RASTERIZATION` |
| `raster_blend_feature_device_tests::depth_clip_control_is_provided_by_vulkan_over_the_device` | `FEATURE_DEPTH_CLIP_CONTROL` |
| `raster_blend_feature_device_tests::dual_source_blending_is_provided_by_vulkan_over_the_device` | `FEATURE_DUAL_SOURCE_BLENDING` |

```bash
cargo test -p fandhe-silicon-contract --features backend-cuda --lib backend_cuda::raster_blend_feature_device_tests
```

`0 passed; 0 failed; 5 ignored` になる。

## 段

| 段 | Issue |
| -- | ----- |
| 1/3 | #6489 |
| 2/3 | #6490 |
| 3/3 | #6492 |
