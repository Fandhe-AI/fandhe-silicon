# device のメモリの使用量・予算・上限の報告（TASK-1827）

## 記録の所在

private spec 側の記録に従う（ポインタのみ）。`docs/spec/05-tasks.md` の TASK-1827。

## 型と純粋関数

| 物 | 場所 |
| -- | ---- |
| 型と関数 | `crates/core/src/memory/usage_report.rs`（feature の条件なし。`unsafe` なし） |
| 公開のパス | `fandhe_silicon_core::memory::{MemoryReport, HeapReport, HeapKinds, HeldMemory, MemoryValue, MemoryEvents, MemoryEvent, MemoryEventKind, check_memory_limit}` |
| 試験 | `crates/core/tests/memory_usage_report.rs`（4 本）と doctest |

報告の値は、別の量を別の欄で持つ。

| 欄 | 意味 | 値の型 |
| -- | ---- | ------ |
| `max_buffer_bytes()` | 1 回の確保の上限 | `u64` |
| `heaps()` の `size()`・`budget()`・`usage()` | heap ごとの大きさ・予算・使用量 | `MemoryValue` |
| `total_budget()`・`total_usage()` | 全部の heap の和 | `MemoryValue` |
| `held()` の `in_use_bytes()`・`cached_bytes()`・`peak_bytes()` | 基盤が数えた使用中・再利用の空き・最大 | `u64` |
| `held()` の `limit()` | 使用量の上限 | `Option<u64>` |

`MemoryValue` は、読めた値（`Bytes`）、読む手段が無いと確かめてある（`Unsupported`）、値が分からない（`QueryFailed`）を分ける。`QueryFailed` は、問合せの失敗のほか、device を失った後と、値を読む手段をつないでいない背後実装でも返る。

和は、1 つでも `QueryFailed` があれば `QueryFailed`、無くて `Unsupported` があれば `Unsupported`。heap の並びが空のときも `QueryFailed`。読めた値の和が `u64` に入らないときも、`Unsupported` の有無に依らず `QueryFailed`。

`check_memory_limit` は、持っている量と増える量の和が上限を超えるときと、和が `u64` に入らないときに `AllocationFailed` を返す。ちょうど等しい和は通る。

```text
cargo test -p fandhe-silicon-core --test memory_usage_report
cargo test -p fandhe-silicon-core --doc memory::usage_report
```

## 基盤が数える量

`crates/contract/src/resource_ledger.rs` の `BlockLedger` が、下位へ確保してまだ返していないバッファごとに、`allocate` が受けた長さを持つ。和と最大はこの長さで数え、下位が丸めた大きさでは数えない。数えるのはバッファだけで、テクスチャ・描画先・呼び出し元から取り込んだバッファ・基盤が中で使う領域は数えない。

| 値 | 求め方 |
| -- | ------ |
| 再利用の空き | 再利用の一覧からすぐに取り出せるバッファの長さの和 |
| 使用中 | 全部の和から再利用の空きを引いた残り。手放しを待つ分と、0 で埋めている間の分を含む |
| 最大 | 全部の和の最大。再利用の一覧への出し入れでは変わらない。戻すと、いまの和になる |

試験は同じファイルの `the_peak_follows_requested_lengths_until_reset`。

```text
cargo test -p fandhe-silicon-contract --features backend-vulkan --lib resource_ledger
```
