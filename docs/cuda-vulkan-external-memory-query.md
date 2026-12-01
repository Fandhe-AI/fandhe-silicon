# CUDA の背後実装の Vulkan 専用の外部メモリの機能の問合せの値（TASK-1227）の所在と本リポの現状

TASK-1227 の作業のうち、CUDA の背後実装の `Capabilities::query`・`query_ex` が Vulkan 専用の外部メモリの 3 機能に返す値の所在と、本リポで観測できる事実を置く。
spec の本文は転記しない（[spec-confidentiality](../.claude/rules/spec-confidentiality.md)）。

## 記録の所在

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-1227。ポインタのみ）。内容・理由・経緯は本書に置かない。

## 所在

| 項目 | 事実 | 確かめ方 |
| ---- | ---- | -------- |
| 表の行 | `crates/contract/src/backend_cuda.rs` の `CUDA_FEATURE_TABLE` の 3 行。規則は `CudaRule::NoApi`、`source` は `CUDA Driver API reference` | `grep -n 'CudaRule::NoApi' crates/contract/src/backend_cuda.rs` |
| 返す値 | 同じファイルの `NO_API_QUERY` | 同左 |
| 規則の当て方 | 同じファイルの `evaluate`（`cuda_capability_of` から呼ばれる） | 同左 |
| device に触らない試験 | `backend_cuda.rs` の `vulkan_only_feature_tests` module の 4 本 | 下の「確かめ方」 |
| device の要る試験 | `backend_cuda.rs` の `vulkan_only_feature_device_tests` module の 3 本 | 下の「device の要る試験（2/3）」 |

## 外部メモリの 3 機能の行（1/3）

`cuda_capability_of`（`CudaDevice` の `query`・`query_ex` が呼ぶ）は、次の 3 つの鍵に、device を作る時点で捕捉した compute capability とホストメモリのマップの可否の属性を読まずに答える。

| 鍵 | level | 理由 | 根拠 |
| -- | ----- | ---- | ---- |
| `FEATURE_VULKAN_EXTERNAL_MEMORY_FD` | `Unsupported` | `NoApi` | なし |
| `FEATURE_VULKAN_EXTERNAL_MEMORY_WIN32` | `Unsupported` | `NoApi` | なし |
| `FEATURE_VULKAN_EXTERNAL_MEMORY_DMA_BUF` | `Unsupported` | `NoApi` | なし |

`evaluate` は、compute capability が `MIN_COMPUTE_CAPABILITY`（7.5）より低い device でも、`NoApi` の規則の行に同じ値を返す。`NoApi` のほかの表の 6 行は、鍵と規則が変わらず、7.5 より低い device では `Unsupported`・`NotSupported`・`RuntimeApi` を返す。

### device に触らない試験

| 試験 | 照らす値 |
| ---- | -------- |
| `vulkan_only_feature_tests::the_three_keys_have_no_api_rows` | 3 つの鍵ごとに、表の行が 1 つで、規則が `CudaRule::NoApi` |
| `vulkan_only_feature_tests::the_three_keys_are_no_api_for_every_snapshot` | 3 つの鍵 × compute capability 1.0・5.3・7.4・7.5・9.0・99.9 × 属性（不明・偽・真）で、`cuda_capability_of` が `Unsupported`・`NoApi`・根拠なし |
| `vulkan_only_feature_tests::the_other_six_rows_keep_their_keys_and_rules` | `NoApi` のほかの行の（鍵, 規則）の並びが、`FEATURE_EXPERIMENTAL_COOPERATIVE_MATRIX`（7.0 以上）・`FEATURE_SHADER_F16`（5.3 以上）・`FEATURE_SUBGROUP`（5.0 以上）・`FEATURE_SUBGROUP_BARRIER`（7.0 以上）・`FEATURE_SHADER_FLOAT32_ATOMIC`（2.0 以上）・`FEATURE_MAPPABLE_PRIMARY_BUFFERS`（属性） |
| `vulkan_only_feature_tests::the_other_rows_are_not_supported_below_7_5` | `NoApi` のほかの 6 行 × compute capability 1.0・5.3・7.0・7.4 × 属性（不明・偽・真）で、`cuda_capability_of` が `Unsupported`・`NotSupported`・`RuntimeApi` |

### 確かめ方

```bash
cargo test -p fandhe-silicon-contract --features backend-cuda --lib backend_cuda::vulkan_only_feature_tests
cargo test -p fandhe-silicon-contract --features backend-cuda,test-support --lib backend_cuda::tests
```

1 本目は `4 passed; 0 failed; 0 ignored` になる。2 本目は能力の表の既存の試験（`keys_without_a_row_are_unlisted`・`table_passes_the_common_checks` を含む）を流し、`0 failed` になる。

## device の要る試験（2/3）

どれも `#[ignore = "requires a CUDA device"]` が付く。`CudaDeviceProvider::request`（`ComputeOnly`・`ProductIndependent`）で開いた device で、`query_ex` が `Unsupported`・`NoApi`・根拠なし、`query` が `Unsupported` であることを照らし、`query: feature=<鍵> level=<段階> reason=<理由> evidence=<根拠>` の 1 行を標準出力に出す。

| 試験 | 鍵 |
| ---- | -- |
| `vulkan_only_feature_device_tests::external_memory_fd_is_no_api_over_the_device` | `FEATURE_VULKAN_EXTERNAL_MEMORY_FD` |
| `vulkan_only_feature_device_tests::external_memory_win32_is_no_api_over_the_device` | `FEATURE_VULKAN_EXTERNAL_MEMORY_WIN32` |
| `vulkan_only_feature_device_tests::external_memory_dma_buf_is_no_api_over_the_device` | `FEATURE_VULKAN_EXTERNAL_MEMORY_DMA_BUF` |

```bash
cargo test -p fandhe-silicon-contract --features backend-cuda --lib backend_cuda::vulkan_only_feature_device_tests
```

`0 passed; 0 failed; 3 ignored` になる。

## 段

| 段 | 内容 | Issue |
| -- | ---- | ----- |
| 1/3 | 外部メモリの 3 機能に NoApi の行を足す | #14492 |
| 2/3 | 外部メモリの 3 機能の device の要る試験を足す | #14494 |
