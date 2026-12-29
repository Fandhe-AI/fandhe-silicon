# 加速構造の作成と非対応の返しを模擬するスタブの所在（TASK-685）

## 所在

| 項目 | 内容 |
| ---- | ---- |
| 実装 | `crates/core/src/fault/ray_tracing.rs` |
| 公開のパス | `fandhe_silicon_core::fault::ray_tracing::{RayTracingSupport, StubRayTracing}` |
| feature の条件 | `fault-injection` |

## 動き

背後実装も `Device` も使わない模擬で、`Capabilities` と `FaultHooks` を実装する。

### 作成と解放

- `create_blas` と `create_tlas` は、模擬のロスト（`DeviceLost`）、種類による不在（`Unsupported`）の順に照らし、次に引数の照らしの代わりの `check_arguments` を呼ぶ。ロストか不在なら呼ばない。`check_arguments` の `Err` はそのまま返す。
- 識別子は BLAS と TLAS で共通の連番で、1 から数え、使い回さない。尽きたら `BackendFailure`。
- `create_tlas` は空の槽を `max_instances` 個持つ値を返し、確保できなければ `AllocationFailed`。上限は照らさない。
- 失敗した作成は、数も識別子も変えない。
- `free_blas` は、別の device・別の世代・知らない識別子の handle には何もしない。
- `created_count` は、解放していない BLAS の数と、作った TLAS の数の和。TLAS は落としても減らない。

### 問合せ

| 種類 | 作成の 4 つの鍵 | 圧縮の 2 つの鍵 | `blas.rs:handle:189` | 作成 |
| ---- | ---- | ---- | ---- | ---- |
| `Available` | 使える | 使える | 非対応（`NotSupported`） | 作る |
| `WithoutCompaction` | 使える | 非対応（`NotSupported`） | 同左 | 作る |
| `NotSupported` | 非対応（`NotSupported`、根拠 `RuntimeApi`） | 同左 | 非対応（`NotSupported`） | `Unsupported` |
| `NotEnabled` | 使える | 使える | 非対応（`NotSupported`） | `Unsupported` |
| `SameGpuVulkan` | 非対応（`ProvidedBySameGpu { Vulkan }`） | 同左 | 非対応（`NotSupported`） | `Unsupported` |

- 鍵は `api:wgpu/src/api/` で始まる。作成の 4 つは `blas.rs:new:82`・`blas.rs:set_blas:95`・`device.rs:create_blas:754`・`device.rs:create_tlas:777`、圧縮の 2 つは `blas.rs:prepare_compaction_async:327`・`blas.rs:ready_for_compaction:337`。
- 「使える」は段階 `S2`・根拠 `RuntimeApi`。ほかの鍵は `UNLISTED_FEATURE_QUERY`。
- `limits` は 3 項目とも 0。

### 故障の差し込み

`simulate_device_lost` だけを受け、ほかの口は既定の実装のまま。

## 試験

| ファイル | 内容 |
| -------- | ---- |
| `crates/core/tests/ray_tracing_stub.rs` | 作成と解放・スタブの BLAS を指すインスタンス・種類ごとの問合せの値・作れない種類の返し・照らしの順 |
| `crates/core/src/fault/ray_tracing.rs`（単体試験） | 識別子が尽きたときの返し・圧縮を許すかの値の保持 |

## 確かめ方

```sh
cargo test -p fandhe-silicon-core --features fault-injection --test ray_tracing_stub
cargo test -p fandhe-silicon-core --features fault-injection --lib fault::ray_tracing
make verify
```
