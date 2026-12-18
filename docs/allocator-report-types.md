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

`check_allocator_report` は、次の順で最初に当たった不一致を `ContractError::InvalidArgument` で返す。各条件は全ブロック（全割り当て）を見終えてから次へ進む。割り当ての和とブロックの使用中の和の全体の一致は、ブロックごとの一致から従うので別には照らさない。文言の頭は doctest で確かめる。

| 条件 | 文言の頭 |
| ---- | -------- |
| 割り当てが並びの外のブロックを指す | `allocation refers to a block outside the report` |
| ブロックの使用中の大きさが、そのブロックを指す割り当ての和と違う | `block used size does not match its allocations` |
| 使用中の大きさがブロックの大きさを超える | `block used size exceeds the block size` |

## 計数器の試験

`crates/core/tests/allocator_counters.rs`（TASK-1455）。外の crate と同じ公開のパス `fandhe_silicon_core::allocator_report::{InternalCounters, ResourceKind}` だけを使い、feature なしで動く。

| 試験 | 確かめること |
| ---- | ------------ |
| `every_short_event_sequence_matches_a_model` | 出来事 7 種の長さ 0〜6 の列の全部で、7 つの値が試験の中の `u128` の数え上げ（1 手ごとに止める）と等しい。遅延解放の件数は `None` のまま |
| `totals_are_set_as_given` | 0・1・`u64::MAX` の全部の組を `set_core_totals`・`set_backend_totals`・`set_naming_failures` で置くと同じ値が読める。置いた層の外の値と遅延解放の件数は変わらない。`released > created` で `live` は 0 |
| `counters_saturate_without_panic` | 累積が `u64::MAX` の手前から各口を 3 回ずつ呼ぶと `u64::MAX` で止まる。`held_bytes` の上下の端は `u64::MAX` と 0 で止まる |
| `pending_release_is_absent_until_set` | `new()` では `None`。置いた値がそのまま読め、`None` で戻せる。ほかの値は変わらない |
| `new_and_default_are_equal` | `new()` と `Default` が等しく、7 つの値が全部 0 |

```text
cargo test -p fandhe-silicon-core --test allocator_counters
```

## 報告の照らしの試験

`crates/core/tests/allocator_report.rs`（TASK-1455）。外の crate と同じ公開のパス `fandhe_silicon_core::allocator_report::{check_allocator_report, AllocationReport, AllocatorReport, MemoryBlockReport}` だけを使い、feature なしで動く。

| 試験 | 確かめること |
| ---- | ------------ |
| `every_small_report_is_checked_like_a_model` | ブロック 0〜2 個（大きさと使用中の大きさは 0・1・2・`u64::MAX` の全部の組）と割り当て 0〜2 個（大きさは同じ候補、ブロック番号は 0〜2）の全部の報告で、`check_allocator_report` の `Ok`／拒否と文言の頭が、試験の中の素朴な照らし（範囲の外を指す → ブロックごとの和の不一致 → ブロックの大きさを超える、の順）と等しい。`Ok` のとき `allocated_bytes()` と `used_bytes()` が等しい |
| `sums_do_not_overflow` | 大きさ `u64::MAX` の割り当て 3 つを 1 つのブロックに入れても、`allocated_bytes()` は `3 * u128::from(u64::MAX)` で、panic せずに和の不一致で拒否される |
| `allocation_fields_are_kept` | 名前なし・空文字・付け直しと、利用者データなし・0・`u64::MAX` が読む口で同じ値になる。大きさとブロック番号は変わらず、名前なしと空文字の名前は等しくない |
| `freeing_reduces_the_used_size` | 割り当てを 1 つ外して使用中の大きさを残りの和に直した報告は `Ok` で、`used_bytes()` が外した大きさだけ小さい。使用中の大きさを直さない報告は和の不一致で拒否される |

```text
cargo test -p fandhe-silicon-core --test allocator_report
```

## 完了の条件の確かめ

本書の節は、本リポで観測できる値だけを書く。完了の条件の正は private spec 側の記録に従う（ポインタのみ。`docs/spec/05-tasks.md` の TASK-1455）。

### 名前の `git grep` の件数

`git grep -n -w '<名前>' -- crates/core` の行数（公開の型・口・試験の名前。基準の tree で引いた値）。

| 段 | PR | squash | 名前と件数 |
| -- | -- | ------ | ---------- |
| 2/6 | #22489 | `69eb9995` | `ResourceKind` 33・`CoreCounters` 9・`BackendCounters` 10・`InternalCounters` 30・`record_allocate` 15・`record_free` 7・`record_lower_release` 7・`set_pending_release` 9・`record_naming_failure` 8・`set_core_totals` 8・`set_backend_totals` 7・`set_naming_failures` 5 |
| 3/6 | #22499 | `a5201416` | `AllocationReport` 28・`MemoryBlockReport` 20・`AllocatorReport` 18・`check_allocator_report` 16 |
| 4/6 | #22508 | `9fae075a` | `every_short_event_sequence_matches_a_model` 1・`totals_are_set_as_given` 1・`counters_saturate_without_panic` 1・`pending_release_is_absent_until_set` 1・`new_and_default_are_equal` 1 |
| 5/6 | #22534 | `4e8ff86e` | `every_small_report_is_checked_like_a_model` 1・`sums_do_not_overflow` 1・`allocation_fields_are_kept` 1・`freeing_reduces_the_used_size` 1 |

### 試験の件数

| コマンド | 結果 |
| -------- | ---- |
| `cargo test -p fandhe-silicon-core --test allocator_counters` | 5 passed; 0 failed; 0 ignored |
| `cargo test -p fandhe-silicon-core --test allocator_report` | 4 passed; 0 failed; 0 ignored |
| `cargo test -p fandhe-silicon-core --lib allocator_report` | 10 passed; 0 failed; 0 ignored |
| `cargo test -p fandhe-silicon-core --doc allocator_report` | 8 passed と 2 passed（`compile_fail` の 2 本）、いずれも 0 failed; 0 ignored |

### 差と run

| 項目 | 値 |
| ---- | -- |
| `#[ignore` の行頭の属性の数（`allocator_report.rs`・`allocator_counters.rs` の試験・`allocator_report.rs` の試験） | 0 |
| 依存の差（各 squash で `Cargo.lock`・`Cargo.toml`・`deps-approved.toml`） | 4 つの squash ともファイル 0 |
| unsafe の差（各 squash の `crates` の追加・削除行で `unsafe` を含む行） | 4 つの squash とも 0 行 |
| CI の run | main の push の run `50277849326`（head `c6ce57f4`。`4e8ff86e` を祖先に持つ）が success |

確かめた base は `bb14752d797dcf805fa3e22cb6416c607dfce572`。
