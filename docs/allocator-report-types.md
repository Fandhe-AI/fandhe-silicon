# allocator_report の型（TASK-1455）

## 記録の所在

private spec 側の記録に従う（ポインタのみ）。`docs/spec/05-tasks.md` の TASK-1455。

## 所在

- 実装: `crates/core/src/allocator_report.rs`
- 公開のパス: `fandhe_silicon_core::allocator_report::{ResourceKind, CoreCounters, BackendCounters, InternalCounters}`（feature の条件なし。std だけ）

## 計数器

`ResourceKind` は `#[non_exhaustive]` の列挙で、値は `Buffer` だけ。`CoreCounters`・`BackendCounters` は欄が非公開で、外から欄を並べては作れない（`compile_fail` の doctest で確かめる）。`InternalCounters` は種別ごとの 2 層と命名の失敗の数を持ち、外から作る口は `new()` と `Default` だけ。どちらも全部 0 で、遅延解放の件数は `None`。

| 口 | 振る舞い |
| -- | -------- |
| `record_allocate(kind, new_block_bytes)` | `created` を 1 増やす。`Some(b)` なら `lower_allocations` を 1 増やし `held_bytes` に `b` を足す。`None` なら背後実装の層は変えない |
| `record_free(kind)` | `released` を 1 増やす。背後実装の層は変えない |
| `record_lower_release(kind, bytes)` | `lower_releases` を 1 増やし `held_bytes` から `bytes` を引く |
| `set_pending_release(kind, count)` | 遅延解放の件数をそのまま置く |
| `record_naming_failure()` | 命名の失敗の数を 1 増やす |
| `set_core_totals`・`set_backend_totals`・`set_naming_failures` | 値をそのまま置く。照らさず、その層のほかの値と遅延解放の件数は変えない |
| `live()` | `created` から `released` を引いた値。下回るときは 0 |

算術はどれも panic しない。累積の加算は `u64::MAX` で止まり、`held_bytes` の足しは `u64::MAX` で、引きは 0 で止まる。

誤りや失敗を返した確保、呼び出しの誤りで拒んだ呼び出し、別の device のハンドルや表に無いハンドルの解放では、どの口も呼ばない。命名をしない device では、命名の失敗の数は 0 のまま。

## 確かめ方

```text
cargo test -p fandhe-silicon-core --lib allocator_report
cargo test -p fandhe-silicon-core --doc allocator_report
```

## 割り当ての報告と照らし

公開のパスは `fandhe_silicon_core::allocator_report::{AllocationReport, MemoryBlockReport, AllocatorReport, check_allocator_report}`。型の欄はどれも非公開。

- `AllocationReport::new(size, block)` で作り、`with_name`・`with_user_data` で名前と利用者データを付ける。名前の付け直しは最後の値が残る。読む口は `name`（付けていないと `None`、空の名前は `Some("")`）・`size`・`user_data`・`block`
- `MemoryBlockReport::new(size, used)`、読む口は `size`・`used`
- `AllocatorReport::new(allocations, blocks)` はどんな並びも受け、照らさない。読む口は `allocations`・`blocks`・`allocated_bytes`・`used_bytes`。和は `u128` で取り、あふれない

`check_allocator_report` は、次の順で最初に当たった不一致を `ContractError::InvalidArgument` で返す。文言の頭は doctest で確かめる。

| 条件 | 文言の頭 |
| ---- | -------- |
| 割り当てが並びの外のブロックを指す | `allocation refers to a block outside the report` |
| ブロックの使用中の大きさが、そのブロックを指す割り当ての和と違う | `block used size does not match its allocations` |
| 使用中の大きさがブロックの大きさを超える | `block used size exceeds the block size` |
| 割り当ての和とブロックの使用中の和が違う | `allocated bytes do not match the used bytes of the blocks` |
