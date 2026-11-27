# Vulkan の背後実装のバッファの確保・再利用の一覧・ゼロ化（TASK-327）の所在と本リポの現状

TASK-327 の作業のうち、Vulkan の背後実装の確保の上限 `max_buffer_bytes`、`allocate`・`upload`・`download_blocking`・`free`、再利用の一覧とゼロ化の所在と、本リポで観測できる事実を置く。
spec の本文は転記しない（[spec-confidentiality](../.claude/rules/spec-confidentiality.md)）。

## 記録の所在

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-327。ポインタのみ）。内容・理由・経緯は本書に置かない。

## 所在

| 項目 | 事実 | 確かめ方 |
| ---- | ---- | -------- |
| 実装 | `crates/contract/src/backend_vulkan.rs` の 1 ファイル | `crates/contract/src/backend_vulkan.rs` |
| 部品 | `capture_buffer_limits`・`select_memory_type`・`memory_type_for`・`buffer_usage_flags`・`allocation_failure`・`access_range`・`ReusePool`・`remove_issued`・`RawBuffer`・`destroy_raw_buffer` | `grep -n 'fn capture_buffer_limits\|fn select_memory_type\|fn memory_type_for\|fn buffer_usage_flags\|fn allocation_failure\|fn access_range\|struct ReusePool\|fn remove_issued\|struct RawBuffer\|fn destroy_raw_buffer' crates/contract/src/backend_vulkan.rs` |
| cfg | feature `backend-vulkan` かつ `not(target_arch = "wasm32")`。`download_blocking` は feature `native-blocking-wait` の下 | `crates/contract/src/lib.rs` |
| 試験 | 同じファイルの `tests` module。device に触るのは `#[ignore = "requires a Vulkan device"]` 付きの試験だけで、通常の `cargo test` では流れない | `cargo test -p fandhe-silicon-contract --features backend-vulkan --lib backend_vulkan` |

## 確保の上限・確保・ゼロ化・再利用の一覧（1/3）

### 確保の上限

device を作る時点（`request`）で 1 回だけ捕捉し、`limits().max_buffer_bytes` と `CommandQueue::max_buffer_bytes` は同じ値を返す。

| 実効の版（instance に指定した版と物理 device の `apiVersion` の小さいほう） | 呼び出し | `max_buffer_bytes` |
| ---- | -------- | ------------------ |
| 1.3 以上 | `get_physical_device_properties2`（`pNext` に `VkPhysicalDeviceMaintenance3Properties` と `VkPhysicalDeviceMaintenance4Properties`） | `maxStorageBufferRange`・`maxBufferSize`・`maxMemoryAllocationSize` の最小 |
| 1.3 未満（variant が 0 以外の版を含む） | 呼ばない | 0（`allocate` は上限の検査で拒む） |

`maxMemoryAllocationSize` は 1 回の確保の上限としても持ち、バッファの要る大きさがそれを超えるときは `vkAllocateMemory` を呼ばずに拒む。

### `allocate`

| 順 | 照らし・処理 | 結果 |
| -- | ------------ | ---- |
| 1 | `byte_len` が 0 | `InvalidArgument("allocation length must not be zero")` |
| 2 | `byte_len` が `max_buffer_bytes` を超える（`validate_allocation_size`） | `InvalidArgument` |
| 3 | 識別子を払い出す（尽きたら確保しない） | `AllocationFailed` |
| 4 | 同じ長さ・同じ用途のバッファが再利用の一覧にあれば取り出す（全バイト 0 済み） | 表に入れて `Ok` |
| 5 | 無ければ新しく作る: `create_buffer` → `get_buffer_memory_requirements` → メモリ型の選択 → `allocate_memory` → `bind_buffer_memory` → `map_memory`（offset 0・`WHOLE_SIZE`。解かずに持つ）→ 全バイトを 0 にする | 表に入れて `Ok` |

- バッファの旗は 1.0 core の値だけ。`TRANSFER_SRC`・`TRANSFER_DST` は常に付け、`STORAGE`・`UNIFORM`・`VERTEX`・`INDEX`・`INDIRECT` をそれぞれ `STORAGE_BUFFER`・`UNIFORM_BUFFER`・`VERTEX_BUFFER`・`INDEX_BUFFER`・`INDIRECT_BUFFER` に写す。ほかの用途は旗を足さない
- メモリ型は、要るメモリ型のビットが許す型のうち `HOST_VISIBLE | HOST_COHERENT` を両方持つ最初のもの

| 失敗 | 返す値 |
| ---- | ------ |
| `ERROR_OUT_OF_HOST_MEMORY`・`ERROR_OUT_OF_DEVICE_MEMORY` | `AllocationFailed { requested_bytes: byte_len }` |
| 要る大きさが 1 回の確保の上限を超える | `AllocationFailed { requested_bytes: byte_len }` |
| 合うメモリ型が無い | `BackendFailure { op: "allocate", .. }` |
| ほかの `VkResult` | `BackendFailure { op: "allocate", detail: "<呼び出し>: <VkResult>", .. }` |

### `upload`・`download_blocking`

ハンドルで表の項目を引いた後、表に記録した用途（`upload` は `UPLOAD`、`download_blocking` は `DOWNLOAD`。足りなければ操作の名前を前置した `InvalidArgument`）を範囲（`validate_buffer_range`。`InvalidArgument`）より先に `access_range` で照らす。
通れば永続にマップした領域へ直に写す・領域から写して返す。
この背後実装は投入を受け付けない（`submit` は `Unsupported`）ので、`download_blocking` が待つ投入は無い。
`download_async`・`copy_buffer_to_buffer`・`clear_buffer` は `Unsupported` のまま。

### `free` と再利用の一覧

- 自 device の表にあるバッファは表から外し、確保の長さの全バイトを 0 にしてから再利用の一覧へ回す（呼び出しの中で同期的に行う）
- 一覧の鍵は (確保の長さ, 申告の用途のビット)。一覧は 16 件・合計 64 MiB まで持ち、超える分は native の資源を解放する

試験（device に触らない）:

| 試験 | 確かめること |
| ---- | ------------ |
| `buffer_limits_take_the_minimum_of_the_three_values_from_1_3` | 版 1.3・1.4 で性質を 1 回だけ読み、3 つの値のどれが最小でもその値になり、1 回の確保の上限を持つ |
| `buffer_limits_stay_zero_below_1_3_without_reading` | 版 1.0・1.1・1.2・variant が 0 以外の 1.3 で性質を読まず、どちらの値も 0 |
| `select_memory_type_requires_host_visible_and_coherent_within_the_type_bits` | `type_bits` が許す型の中から 2 つの性質を両方持つ最初の型を選び、無ければ `None` |
| `memory_type_for_rejects_an_oversized_requirement_before_choosing_a_type` | 要る大きさが 1 回の確保の上限を超えると `AllocationFailed`、上限ちょうどは通り、合う型が無いと `BackendFailure` |
| `buffer_usage_flags_use_only_1_0_core_flags` | 用途の 13 の値ごとの旗と、2^13 通りの組のすべてで旗が 1.0 core の範囲に収まり `TRANSFER_SRC`・`TRANSFER_DST` を含む |
| `allocation_failure_maps_out_of_memory_to_allocation_failed` | メモリ不足の 2 つが `AllocationFailed`、ほかが呼び出しの名前を前置した `BackendFailure` |
| `access_range_checks_the_usage_before_the_range` | 用途を範囲より先に照らし、確保長ちょうどまで通し、範囲の超過と `u64` のあふれを拒む |
| `reuse_pool_takes_the_same_key_last_in_first_and_counts` | 同じ鍵のバッファだけを後に入れたものから取り出し、再利用の回数と、直前に入れたものと同じ番号だった回数を数える |
| `reuse_pool_is_bounded_and_drains` | 件数の上限と合計の上限を超える `put` がバッファを返し、`drain` が全部を返して空にする |
| `remove_issued_matches_the_id_and_the_generation` | 識別子と払い出しの世代がともに合う項目だけを外す |

device の要る試験（`#[ignore]`）:

| 試験 | 確かめること |
| ---- | ------------ |
| `max_buffer_bytes_of_an_opened_device_follows_an_independent_query` | `open_device` が保持した物理 device から独立に取得した 3 つの値の最小が `limits().max_buffer_bytes` と `max_buffer_bytes()` に等しく、1 回の確保の上限も等しい（実効の版が 1.3 未満ならどちらも 0）。値を 1 行で標準出力に出す |
| `crates/contract/tests/backend_vulkan_device.rs` の `allocate_follows_the_limit_and_queue_operations_are_unsupported` | 上限が 4 以上なら 4 バイトの確保が通り、0 なら `InvalidArgument`。投入は `Unsupported` |

確かめ方: `cargo test -p fandhe-silicon-contract --features backend-vulkan --lib backend_vulkan`。

unsafe の block の数は、期待値を管理する試験 `crates/contract/tests/backend_vulkan_unsafe_count.rs` が確かめる（`cargo test -p fandhe-silicon-contract --test backend_vulkan_unsafe_count`）。

## 段

| 段 | 内容 | Issue |
| -- | ---- | ----- |
| 1/3 | 確保の上限を捕捉し、確保・転送・解放と再利用の一覧とゼロ化を実装する | #4369 |

## 確保の数と長さの上限の補い

- 新しく `vkAllocateMemory` を呼ぶ前に、使用中のバッファと再利用の一覧の数の合計を `maxMemoryAllocationCount` に照らす。届いたときは、一覧を全部解放して空きができるなら解放して確保し、使用中だけで届くなら `AllocationFailed` を返して下位を呼ばない（`plan_allocation_count` の単体試験）。
- 公開する `max_buffer_bytes` は `isize::MAX` 以下に抑える（マップした領域を `&mut [u8]` で借りる前提。`buffer_limits_never_exceed_isize_max`）。
