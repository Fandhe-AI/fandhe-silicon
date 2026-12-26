# 割り当ての方針の値と範囲の表

TASK-1799・TASK-1817。private spec の本文は写さない（[spec-confidentiality](../.claude/rules/spec-confidentiality.md)）。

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

## 位置を指定して置く口と、続いた空き（TASK-1817）

`LongLived` の表だけが受ける。ほかの方針の表は `InvalidArgument`。

| 口 | 入力 | 返し |
| -- | ---- | ---- |
| `PoolRangeTable::allocate_at` | 位置・大きさ・整列 | その位置の `PoolRange`。`[位置, 位置 + 大きさ)` の全部が空きのときだけ取れる |
| `PoolRangeTable::largest_free` | 整列 | 整列の倍数に始まる、最も長い続いた空きの大きさ。無ければ 0 |

生きている・解放待ち・ゼロ化中の範囲は、どれも空きではない。取った範囲の進み方は `allocate` で取った範囲と同じ。

`allocate_at` は次の順に照らし、最初に当たったものを `InvalidArgument` で返す。`AllocationFailed` は返さない。

| 誤り | 文言 |
| ---- | ---- |
| `LongLived` でない | `placing at an offset requires the long-lived strategy`（`largest_free` は `the largest free size requires …`） |
| 大きさ 0・整列の誤り・計算のあふれ | `allocate` と同じ |
| 位置が整列の倍数でない | `offset … is not a multiple of the alignment …` |
| 終わりがあふれる・表の大きさを超える | `range at offset … does not fit in … bytes` |
| 空きでない範囲と重なる | `range at offset … overlaps a range that is not free` |

`crates/core/tests/memory_pool_range_place.rs` に、公開のパスだけを使う統合試験がある。

| 試験 | 示す動き |
| ---- | -------- |
| `every_placement_matches_the_byte_model` | 大きさ 6 の表で、1 つ目の範囲の位置・大きさ・4 つの状態と、生きたまま置く 2 つ目の範囲の位置・大きさの、置ける全部の組に、全部の位置・大きさ・整列を当て、バイトごとの表と同じ結果になる |
| `the_largest_free_size_is_exactly_what_can_be_taken` | 同じ組で、返した大きさは取れ、1 バイト多いと取れない |
| `a_place_is_free_only_after_zeroing` | 解放待ち・ゼロ化中の間は同じ位置を断り、ゼロ化の後に取れる |
| `refusals_name_the_reason_in_order` | 断る理由と、照らす順 |
| `other_strategies_refuse_a_position` | ほかの 3 つの方針の表は断り、表は変わらない |
| `sizes_near_the_end_of_u64_do_not_wrap` | `u64` の端の位置・大きさで、あふれが断られる |

確かめは `cargo test -p fandhe-silicon-core --test memory_pool_range_place`。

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

## 完了の条件の確かめ

本書の節は、本リポで観測できる値だけを書く。完了の条件の正は private spec 側の記録に従う（ポインタのみ。`docs/spec/05-tasks.md` の TASK-1799）。

### 名前の `git grep` の件数

`git grep -n -w '<名前>' -- crates/core` の行数（公開の型・口・試験の名前。基準の tree で引いた値）。`new`・`byte_len`・`strategy`・`allocate`・`release`・`reclaim`・`free`・`offset`・`size` は `git grep -n 'fn <名前>' -- <ファイル>` の行数で、`pool_range.rs` の 8 名（`free` を除く）と `virtual_block.rs` の 7 名（`release`・`reclaim` を除く）がどれも各 1。

| 段 | PR | squash | 名前と件数 |
| -- | -- | ------ | ---------- |
| 2/8 | #22510 | `57ce7d17` | `PoolStrategy` 45・`PoolRangeTable` 39・`PoolRange` 16・`ReleasedRange` 7・`ZeroingRange` 8・`finish_zeroing` 17・試験 `three_allocations_do_not_overlap`・`invalid_allocations_leave_table_unchanged`・`space_returns_only_after_zeroing`・`zero_length_table_is_rejected`・`foreign_range_is_rejected_and_returned`・`linear_reuses_only_after_all_returned`・`stack_returns_in_reverse_order`・`ring_wraps_around_without_overlap`・`long_lived_fills_gap_out_of_order`（各 1） |
| 3/8 | #22520 | `23ece72e` | `counts_toward_pending_release` 5・`counted_pending_releases` 16・試験 `only_long_lived_is_not_counted`・`pending_release_count_follows_release_reclaim_and_finish`（各 1） |
| 4/8 | #22526 | `48d5f890` | `VirtualBlock` 26・`VirtualStrategy` 32・`VirtualEnd` 77・`VirtualAllocation` 12・試験 `general_rejects_upper_without_changing_state`・`free_of_another_block_is_rejected_and_returned`・`linear_ends_do_not_cross`・`linear_lower_free_waits_for_order`・`linear_upper_free_waits_for_order`・`linear_upper_free_in_stack_order_returns_at_once`・`general_free_merges_neighbors`・`upper_offset_is_aligned_down`・`invalid_arguments_are_rejected_on_both_ends`（各 1） |
| 5/8 | #22532 | `542d8336` | `linear_returns_the_whole_pool_after_all_ranges`・`stack_returns_from_the_top`・`ring_wraps_and_returns_the_oldest_first`・`long_lived_reuses_in_any_order_and_merges`・`allocations_are_aligned`・`allocation_errors_keep_the_table`（各 1） |
| 6/8 | #22536 | `4be4cb4f` | `long_lived_releases_are_not_counted`・`zeroing_ranges_are_not_counted`・`released_and_zeroing_ranges_are_not_reused`・`zeroing_range_reports_its_bounds`・`ranges_from_another_table_are_rejected`（各 1） |
| 7/8 | #22540 | `17028e83` | `general_allocations_do_not_overlap`・`general_reuses_freed_ranges_and_merges`・`linear_lower_and_upper_do_not_overlap`・`linear_returns_the_last_on_each_end`・`general_rejects_the_upper_end`・`virtual_errors_keep_the_state`（各 1） |

引いた tree は `06406ce3dcc028c9813cc1ea0f20248d4e3f9b4e`。

### 試験の件数

| コマンド | 結果 |
| -------- | ---- |
| `cargo test -p fandhe-silicon-core --test memory_pool_range` | 11 passed; 0 failed; 0 ignored |
| `cargo test -p fandhe-silicon-core --test memory_virtual_block` | 6 passed; 0 failed; 0 ignored |
| `cargo test -p fandhe-silicon-core --lib memory::pool_range` | 11 passed; 0 failed; 0 ignored |
| `cargo test -p fandhe-silicon-core --lib memory::range_set` | 0 passed; 0 failed; 0 ignored |
| `cargo test -p fandhe-silicon-core --lib memory::virtual_block` | 9 passed; 0 failed; 0 ignored |
| `cargo test -p fandhe-silicon-core --doc memory::pool_range` | 3 passed; 0 failed; 0 ignored（`compile_fail` の 1 本は別の実行で 1 passed） |
| `cargo test -p fandhe-silicon-core --doc memory::virtual_block` | 3 passed; 0 failed; 0 ignored（`compile_fail` の 1 本は別の実行で 1 passed） |

### doctest

| 項目 | 値 |
| ---- | -- |
| `make doctest-error-code-check` | `doctest error codes ok` |
| `compile_fail` の doctest | `pool_range.rs` に 1 本・`virtual_block.rs` に 1 本（どちらも `E0599`）。`range_set.rs` は 0 本 |

### 差と run

| 項目 | 値 |
| ---- | -- |
| `#[ignore` の行頭の属性の数（`memory_pool_range.rs`・`memory_virtual_block.rs`・`pool_range.rs`・`range_set.rs`・`virtual_block.rs`） | 0 |
| `#[ignore` の増減（各 squash の差の行） | 6 つの squash とも 0 |
| 依存の差（各 squash で `Cargo.lock`・`Cargo.toml`・`deps-approved.toml`・`crates/core/Cargo.toml`） | 6 つの squash ともファイル 0 |
| unsafe の差（各 squash の `crates` の追加・削除行で `unsafe` を含む行） | 6 つの squash とも 0 行 |
| CI の run | main の push の run `50287325526`（head `7c73e226`。`17028e83` を祖先に持つ）が success |

確かめた base は `06406ce3dcc028c9813cc1ea0f20248d4e3f9b4e`。
