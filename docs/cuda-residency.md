# CUDA の背後実装の常駐の操作（TASK-1826）の所在と本リポの現状

CUDA の背後実装が、常駐の操作と、集合を付ける投入に返す値と、常駐の鍵の問合せに返す値の所在を置く。
spec の本文は転記しない（[spec-confidentiality](../.claude/rules/spec-confidentiality.md)）。

## 記録の所在

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-1826。ポインタのみ）。内容・理由・経緯は本書に置かない。

## 所在

| 項目 | 事実 | 確かめ方 |
| ---- | ---- | -------- |
| 型 | `crates/core/src/memory/residency.rs` の `ResidencySetHandle`・`ResidencyPriority` | 同ファイル |
| 操作 | `crates/core/src/memory/ops.rs` の `MemoryOps` の 7 つと、`crates/core/src/execution/submit.rs` の `submit_with_residency_sets`（[memory-residency](memory-residency.md)） | 同ファイル |
| CUDA の返し | `crates/contract/src/backend_cuda.rs` の `impl MemoryOps for CudaDevice`・`impl CommandQueue for CudaDevice` と `refuse_residency` | 同ファイル |
| CUDA の問合せ | 同ファイルの `cuda_capability_of`（機能の 4 つの鍵）と `residency_limit_of`・`listed_limit_of`（上限の 2 つの鍵） | 同ファイル |

## 操作の返す値

| 操作 | ロストの前 | ロストの後 |
| ---- | ---------- | ---------- |
| `create_residency_set`・`residency_set_add`・`residency_set_remove`・`residency_set_commit`・`set_residency_priority`・`set_residency_limit` | `Unsupported { op, backend }`（`op` は呼んだ操作の名前） | `DeviceLost`（呼んだ時点の世代） |
| `release_residency_set` | 何もしない | 何もしない |
| `submit_with_residency_sets`（集合の列が空でない） | 何も投入せずに `Unsupported { op, backend }` | `DeviceLost` |
| `submit_with_residency_sets`（集合の列が空） | `submit_many` と同じ | `submit_many` と同じ |

- 引数は読まない。渡したハンドルがこの device のものかも照らさない
- `set_residency_limit` は、上限なしの `None` にも同じ値を返す

## 問合せの返す値

`xlimit:max_residency_sets_per_queue` と `xlimit:max_residency_sets_per_command_buffer` は、`query_value` が
`Unsupported`・`NoApi`・根拠なし・値なしを返す。取得の失敗（`S0`）とも、行の無い鍵（`UnknownFeature`）とも違う。
`query`・`query_ex` も同じ段階と理由を返す。

`cap:RESIDENCY_SET`・`cap:RESIDENCY_LIMIT`・`cap:RESIDENCY_PRIORITY`・`cap:PAGEABLE_DEVICE_MEMORY` は、`query_ex` が
`Unsupported`・`NoApi`・根拠なしを返す。device の属性にも probe の結果にも依らない。
この答えに当てると、`pageable_device_memory` を `true` にした `DeviceDescriptor` の `check_requirements` は `CapabilityInsufficient` になる。

[CUDA Driver API の Memory Management](https://docs.nvidia.com/cuda/cuda-driver-api/group__CUDA__MEM.html)・
[Unified Addressing](https://docs.nvidia.com/cuda/cuda-driver-api/group__CUDA__UNIFIED.html)・
[Stream Ordered Memory Allocator](https://docs.nvidia.com/cuda/cuda-driver-api/group__CUDA__MALLOC__ASYNC.html) の頁に、
資源の集合を常駐させる関数・資源ごとの常駐の優先度を設定する関数・常駐させる合計の上限を設定する関数は無い。

## 試験

| 試験 | 場所 | device |
| ---- | ---- | ------ |
| `refuse_residency_names_the_operation`・`refuse_residency_returns_the_loss_first`・`the_set_counts_are_unsupported_because_there_is_no_api`・`the_four_keys_are_unsupported_because_there_is_no_api`・`a_descriptor_that_requests_pageable_memory_is_insufficient` | `backend_cuda::residency_tests` | 要らない |
| `every_residency_operation_is_unsupported`・`the_set_counts_are_unsupported_through_every_query`・`the_four_keys_are_unsupported_through_both_queries`・`every_residency_operation_is_lost_after_a_loss` | `crates/contract/tests/backend_cuda_residency.rs` | 要る（`#[ignore]`） |
| 値の検査と、提供しない `StubDevice` の返し | `crates/core/tests/memory_residency.rs` | 要らない |

## 確かめ方

```bash
cargo test -p fandhe-silicon-core --all-features --test memory_residency
cargo test -p fandhe-silicon-contract --all-features --lib residency_tests
# CUDA の device が要る
cargo test -p fandhe-silicon-contract --all-features --test backend_cuda_residency -- --ignored
```
