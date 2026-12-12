# CUDA の背後実装の表示先の鍵の非対応の返し（TASK-203）の所在と本リポの現状

TASK-203 の作業のうち、CUDA の背後実装の `Capabilities::query`・`query_ex` が表示先の鍵 `FEATURE_SURFACE` に返す値の所在と、本リポで観測できる事実を置く。
spec の本文は転記しない（[spec-confidentiality](../.claude/rules/spec-confidentiality.md)）。

## 記録の所在

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-203。ポインタのみ）。内容・理由・経緯は本書に置かない。

## 所在

| 項目 | 事実 | 確かめ方 |
| ---- | ---- | -------- |
| 実装のファイル | `crates/contract/src/backend_cuda.rs` | `git grep -n 'FEATURE_SURFACE' crates/contract/src/backend_cuda.rs` |
| 返す値 | 同じファイルの `PROVIDED_BY_VULKAN_QUERY` | `git grep -n 'PROVIDED_BY_VULKAN_QUERY' crates/contract/src/backend_cuda.rs` |
| 分岐 | 同じファイルの `cuda_capability_of`。表を引く前に `FEATURE_SURFACE` を等値で比べて返す | `git grep -n 'fn cuda_capability_of' crates/contract/src/backend_cuda.rs` |
| 試験の module | 同じファイルの `surface_query_tests`（device に触らない）と `surface_query_device_tests`（device の要る） | `git grep -n 'mod surface_query' crates/contract/src/backend_cuda.rs` |

## 表示先の鍵の値と試験（1/2）

`cuda_capability_of`（`CudaDevice` の `query`・`query_ex` が呼ぶ）は、`FEATURE_SURFACE` に、device を作る時点で捕捉した値と probe の結果を読まずに答える。

| 鍵 | level | 理由 | 根拠 |
| -- | ----- | ---- | ---- |
| `FEATURE_SURFACE` | `Unsupported` | `ProvidedBySameGpu { backend: Vulkan }` | なし |

試験は、期待を `CapabilityQuery` のリテラルで書き、値全体を比べる。

| 試験 | 照らす値 |
| ---- | -------- |
| `surface_query_tests::surface_is_unsupported_and_provided_by_a_vulkan_device_on_the_same_gpu_for_every_snapshot` | compute capability 1.0・5.3・7.4・7.5・9.0・99.9 × 属性（不明・偽・真）の 18 通りで、`cuda_capability_of` が上の表の値 |
| `surface_query_tests::the_surface_answer_is_told_apart_from_the_other_unsupported_reasons` | 理由が `NoApi`・`NotSupported`・`UnknownFeature` のどれとも異なり、値全体が `UNLISTED_FEATURE_QUERY` と異なる |
| `surface_query_tests::the_surface_answer_ignores_the_probe_result` | probe の結果が、なし・全部通る・全部通らない、のどれでも `cuda_capability_with_probe` が上の表の値 |
| `surface_query_tests::keys_next_to_the_surface_key_stay_unlisted` | `feature:surface`・`feature:SURFACE `・`feature:SURFACES` が `UNLISTED_FEATURE_QUERY` と等しい |
| `surface_query_device_tests::surface_is_provided_by_a_vulkan_device_on_the_same_gpu_over_the_device` | 開いた device の `query_ex` が上の表の値で、`query` が `Unsupported`。`surface: level=<段階> reason=<理由> evidence=<根拠>` の 1 行を標準出力に出す |
| `surface_query_device_tests::the_surface_answer_differs_from_an_unlisted_key_over_the_device` | 開いた device で、`FEATURE_SURFACE` の理由が `feature:any` の理由と異なり、後者が `UnknownFeature` |

| module | `cfg` | device |
| ------ | ----- | ------ |
| `surface_query_tests` | `#[cfg(test)]` | 触らない |
| `surface_query_device_tests` | `#[cfg(test)]`。2 本とも `#[ignore = "requires a CUDA device"]` | 要る |

## 確かめ方

```bash
cargo test -p fandhe-silicon-contract --features backend-cuda --lib backend_cuda::surface_query_tests
cargo test -p fandhe-silicon-contract --features backend-cuda --lib backend_cuda::surface_query_device_tests
cargo test -p fandhe-silicon-contract --features backend-cuda --test backend_cuda_unsafe_count
```

1 本目は `4 passed; 0 failed; 0 ignored`。2 本目は `0 passed; 0 failed; 2 ignored`。3 本目は `1 passed`。
device の無い環境では、device の要る試験は 2 件が `ignored` と数えられる。

## 段

| 段 | 題 | Issue |
| -- | -- | ----- |
| 1/2 | 表示先の鍵の非対応の返しと試験・頁を足す | #13709 |
