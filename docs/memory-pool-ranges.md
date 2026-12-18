# 割り当ての方針の値と範囲の表

TASK-1799。private spec の本文は写さない（[spec-confidentiality](../.claude/rules/spec-confidentiality.md)）。

## 所在

| 物 | 場所 |
| -- | ---- |
| 非公開の範囲の並び | `crates/core/src/memory/range_set.rs` |
| 公開の型と試験 | `crates/core/src/memory/pool_range.rs` |
| 公開のパス | `fandhe_silicon_core::memory::{PoolStrategy, PoolRangeTable, PoolRange, ReleasedRange, ZeroingRange}` |
| feature | 条件なし |

## 方針の値と範囲の表（2/8）

device・背後実装には触れない純粋な値。範囲の値は進めるたびに消費され、`Clone`・`Copy` を持たない。

| 口 | 入力 | 返し |
| -- | ---- | ---- |
| `PoolRangeTable::new` | 大きさ・`PoolStrategy` | 表 |
| `allocate` | 大きさ・整列 | `PoolRange`（位置は整列の倍数・`size()` は渡した大きさ） |
| `release` | `PoolRange` | `ReleasedRange` |
| `reclaim` | `ReleasedRange` | `ZeroingRange` |
| `finish_zeroing` | `ZeroingRange` | なし（この後だけ位置が空きになる） |

`PoolStrategy` は `Linear`・`Stack`・`Ring`・`LongLived` の 4 値。

| 誤り | 文言の頭 |
| ---- | -------- |
| 表の大きさ 0 | `range table size must not be zero` |
| 大きさ 0 | `allocation size must not be zero` |
| 整列が 0・2 の冪でない | `alignment must be a nonzero power of two` |
| 計算のあふれ | `allocation range overflows` |
| 別の表の範囲 | `range belongs to another table` |
| 入る位置が無い | `AllocationFailed` |

誤りのとき表は変わらない。`release`・`reclaim`・`finish_zeroing` の誤りは、渡した範囲の値を一緒に返す。

## 件数の判定（3/8）

| 口 | 入力 | 返し |
| -- | ---- | ---- |
| `PoolStrategy::counts_toward_pending_release` | 方針 | `LongLived` だけ `false` |
| `PoolRangeTable::counted_pending_releases` | 表 | 数える方針なら解放待ちの範囲の数、`LongLived` なら 0 |

ゼロ化中の範囲と、`reclaim` の後の範囲は件数に入らない。

確かめ方は次の節の `--lib memory::pool_range` に加え、`cargo test -p fandhe-silicon-core --doc counted_pending` を使う。

## 仮想 allocator（4/8）

`crates/core/src/memory/virtual_block.rs` にあり、公開の名前は `fandhe_silicon_core::memory::{VirtualBlock, VirtualStrategy, VirtualEnd, VirtualAllocation}`。device に依らない純粋な値で、内部に錠を持たず `&mut self` で操作する。

| 口 | 入力 | 返し |
| -- | ---- | ---- |
| `VirtualBlock::new` | 大きさ・方針 | 区画。大きさ 0 は `InvalidArgument` |
| `VirtualBlock::allocate` | 大きさ・整列・端 | `VirtualAllocation`（`offset`・`size` を読める） |
| `VirtualBlock::free` | `VirtualAllocation` | 成功か、誤りと渡した値の組 |

- `General`: 下端だけ。位置の低い空きから合うものを取り、`free` は順に依らず直ちに空きへ戻し、隣の空きと一体になる。
- `Linear`: 下端と上端から積み、2 つの積みは交わらない。`free` は各端で最後に取った範囲から戻り、途中の範囲は印だけで、順がそろったときに戻る。
- `VirtualAllocation` は複製できない。

誤りの文言の頭は表と同じで、これに加え `General` で `Upper` を渡すと `upper end requires the linear strategy`。誤りのとき区画は変わらず、`free` の誤りは渡した値を一緒に返す。

この節の確かめは `cargo test -p fandhe-silicon-core --lib memory::virtual_block` と `cargo test -p fandhe-silicon-core --doc virtual_block`。

## 確かめ方

- `cargo test -p fandhe-silicon-core --lib memory::pool_range`
- `cargo test -p fandhe-silicon-core --doc PoolRange`
- `make doctest-error-code-check`

## 方針ごとの確保と戻しの試験（5/8）

`crates/core/tests/memory_pool_range.rs` に、公開のパスだけを使う統合試験 6 本がある。期待はリテラルで書く。

| 試験 | 示す動き |
| ---- | -------- |
| `linear_returns_the_whole_pool_after_all_ranges` | `Linear` は全部が戻ると先頭から取り直す |
| `stack_returns_from_the_top` | `Stack` は中の戻しでは空かず、一番上が戻ると続けて取れる |
| `ring_wraps_and_returns_the_oldest_first` | `Ring` は古い順に戻り、戻した分を先頭から取り直す |
| `long_lived_reuses_in_any_order_and_merges` | `LongLived` は順に依らず再利用し、隣の空きと一体になる |
| `allocations_are_aligned` | 4 方針とも位置が整列の倍数 |
| `allocation_errors_keep_the_table` | 誤りのとき表が変わらない（表の大きさ 0 の `new` の拒否を含む） |

確かめは `cargo test -p fandhe-silicon-core --test memory_pool_range`。

## 件数と範囲の状態の試験（6/8）

同じ `crates/core/tests/memory_pool_range.rs` に、遅延解放の件数と範囲の状態の進みを確かめる統合試験 5 本がある。期待はリテラルで書く。

| 試験 | 示す動き |
| ---- | -------- |
| `long_lived_releases_are_not_counted` | `LongLived` の解放は数えず、ほかの方針は数える |
| `zeroing_ranges_are_not_counted` | `reclaim` した範囲は件数から外れ、`finish_zeroing` は件数を変えない |
| `released_and_zeroing_ranges_are_not_reused` | 解放待ち・ゼロ化中の範囲は次の確保に渡らず、ゼロ化が終わると取り直せる |
| `zeroing_range_reports_its_bounds` | `ZeroingRange` の `offset`・`size` が取ったときの値と同じ |
| `ranges_from_another_table_are_rejected` | 別の表の範囲は 3 つの口とも拒み、表と渡した値は変わらない |

確かめは `cargo test -p fandhe-silicon-core --test memory_pool_range`。

## 仮想 allocator の試験（7/8）

`crates/core/tests/memory_virtual_block.rs` に、公開のパスだけを使う統合試験 6 本がある。期待はリテラルで書く。

| 試験 | 示す動き |
| ---- | -------- |
| `general_allocations_do_not_overlap` | `General` の範囲は重ならず、位置が整列の倍数で区画に収まる |
| `general_reuses_freed_ranges_and_merges` | `General` は戻した範囲を再利用し、隣の空きと一体になる |
| `linear_lower_and_upper_do_not_overlap` | `Linear` の下端と上端の積みは交わらず、満ちると `AllocationFailed` |
| `linear_returns_the_last_on_each_end` | `Linear` は各端で最後に取った範囲から、順がそろうと戻る |
| `general_rejects_the_upper_end` | `General` は `Upper` を拒み、区画は変わらない |
| `virtual_errors_keep_the_state` | 誤りのとき区画が変わらず、別の区画の値の `free` は値を返して拒む |

確かめは `cargo test -p fandhe-silicon-core --test memory_virtual_block`。
