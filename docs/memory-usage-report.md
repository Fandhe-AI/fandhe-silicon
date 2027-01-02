# device のメモリの使用量・予算・上限の報告（TASK-1827）

## 記録の所在

private spec 側の記録に従う（ポインタのみ）。`docs/spec/05-tasks.md` の TASK-1827。

## 型と純粋関数

| 物 | 場所 |
| -- | ---- |
| 型と関数 | `crates/core/src/memory/usage_report.rs`（feature の条件なし。`unsafe` なし） |
| 公開のパス | `fandhe_silicon_core::memory::{MemoryReport, HeapReport, HeapKinds, HeldMemory, MemoryValue, MemoryEvents, MemoryEvent, MemoryEventKind, check_memory_limit, check_memory_budget}` |
| 試験 | `crates/core/tests/memory_usage_report.rs`（6 本）と doctest |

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

`crates/contract/src/resource_ledger.rs` の `BlockLedger` が、下位へ確保してまだ返していないバッファごとに、`allocate` が受けた長さを持つ。和と最大はこの長さで数え、下位が丸めた大きさでは数えない。数えるのはバッファだけで、テクスチャ・描画先・呼び出し元から取り込んだバッファ・基盤が中で使う領域は数えない。CUDA の一時資源は、領域ごとに全長（16 MiB）で数える。使っている場所・0 で埋めている場所・渡せなくなった場所のある領域は使用中に、どれも無い空の領域は再利用の空きに入る。

Metal の一時資源の領域も、バッファごとではなく領域ごとに全長（16 MiB）で数える。使っている場所・手放しを待つ場所・0 で埋めている場所・渡せなくなった場所のある領域は、空きの場所も含めて使用中に、どれも無い空の領域は再利用の空きに入る（[transient-buffer](transient-buffer.md)）。

Metal の明示のヒープ（[memory-heap](memory-heap.md)）も、置いたバッファごとではなくヒープごとに全長で数え、返すまで使用中に入る。上限は作るときに照らし、中への配置では数え直さない。

| 値 | 求め方 |
| -- | ------ |
| 再利用の空き | 再利用の一覧からすぐに取り出せるバッファの長さの和。Metal と CUDA では、一時資源の空の領域の全長も足す |
| 使用中 | 全部の和から再利用の空きを引いた残り。手放しを待つ分と、0 で埋めている間の分を含む（GL は確保の呼び出しの中で埋め終える） |
| 最大 | 全部の和の最大。再利用の一覧への出し入れでは変わらない。戻すと、いまの和になる |

試験は同じファイルの `the_peak_follows_requested_lengths_until_reset` と、ブロックの全長で数えることを照らす `allocations_in_one_block_are_listed_and_summed`。

```text
cargo test -p fandhe-silicon-contract --features backend-vulkan --lib resource_ledger
```

## 操作

`crates/core/src/memory/ops.rs` の `MemoryOps` の必須の method（既定の本体なし。feature の条件なし）。

| method | 失敗 |
| ------ | ---- |
| `memory_report` | しない。device を失った後も呼べる |
| `reset_peak_memory` | しない |
| `set_memory_limit` | 失った後は `DeviceLost`、扱わない背後実装は `Unsupported` |
| `release_cached_memory` | 同上。返せたことを確かめられなければ `BackendFailure` |
| `take_memory_events` | 出来事を受けない device は `Unsupported` |

`memory_report` は読むだけで回収しない。device を失った後は、読めていた下位の値が `QueryFailed` になり、数えた量・heap の種類・確保の上限は残る。

| 背後実装 | heap の一覧 | 予算・使用量 | 上限・手放し | 出来事 |
| -------- | ----------- | ------------ | ------------ | ------ |
| Vulkan | device のメモリの性質の並び。種類は heap の旗と、その heap を指すメモリ型の性質の和 | `QueryFailed`（値を読む手段をつないでいない） | `Unsupported` | `Unsupported` |
| CUDA | 1 つ。device local で、大きさは device のメモリの総量 | `QueryFailed`（同上） | どちらも扱う | `Unsupported` |
| Metal | 1 つ。統合メモリの device では device local・host visible・host coherent で、大きさはホストの物理メモリの大きさ（`NSProcessInfo` の `physicalMemory`）。別に持つ device では device local だけで、大きさは `Unsupported` | 予算は `recommendedMaxWorkingSetSize`、使用量は `currentAllocatedSize` | どちらも扱う | `Unsupported` |
| GL | 空（値を読む手段をつないでいない）。数えた量は、GL から消していないバッファの確保の長さの和で、再利用の空きは無い（[gl-buffer-create](gl-buffer-create.md)） | 和が `QueryFailed` | `Unsupported` | `Unsupported` |

Metal の予算と物理メモリの大きさが 0 のときは `QueryFailed`。使用量は device の全部の資源の分なので、基盤が数えた量と合うとは限らない。

CUDA の再利用の空きは、ゼロ化の完了を確かめたバッファと、一時資源の空の領域（[transient-buffer](transient-buffer.md)）を数える。

包む型（`ScopedDevice`・`ValidationLayer`）は中の device の値を返す。`StubDevice` は上限を扱い、再利用の空きを持たない。

### 予算を指定した確保

置き場つきの確保の記述子の `with_within_budget(true)` は、予算を超えるなら確保を失敗させる指定。照らしは `check_memory_budget`（`crates/core/src/memory/usage_report.rs`）で、使用量とこの確保で増える量の和が予算を超えれば `AllocationFailed`、予算か使用量が `QueryFailed` なら `BackendFailure`、`Unsupported` なら `Unsupported`。順は、引数の検査、使用量の上限、予算。拒否は回収・再利用・確保より前で、件数と数えた量を変えない。

| 実装 | 指定がある確保 |
| ---- | -------------- |
| Metal | `recommendedMaxWorkingSetSize` と `currentAllocatedSize` のその時点の値で照らす。再利用の一覧に同じ鍵の空きがあれば、増える量は 0。`GpuOnly` は 4 の倍数に切り上げた長さで数える。後からの確保（ほかの device・process を含む）で予算を超えないことは約束しない |
| CUDA | `GpuOnly`・`Unified`・`CpuVisible` の置き場つきの確保を扱う。予算と使用量が「取得の失敗」なので、指定がある確保は `BackendFailure`（失った後は `DeviceLost`） |
| Vulkan・GL | 置き場つきの確保を扱わないので、指定に依らず `Unsupported`（失った後は `DeviceLost`） |
| `StubDevice` | heap を持たないので、上限の次に `BackendFailure` |

模擬の予算は、`FaultScript::SimulatedBudget` と `FaultInjecting::allocate_placed_with`（feature `fault-injection`）。指定がある確保で、内側の報告の使用量と要求の大きさの和が偽の予算を超えれば、内側を呼ばない。

試験は `memory_usage_report.rs`・`placed_allocation_stub.rs`・`fault_decorator_budget.rs`（core）、`backend_metal_budget_source.rs`・`backend_cuda_budget_source.rs`（contract。ソースの字句）と、Metal と CUDA の device の要る `a_budgeted_allocation_is_refused_without_changing_anything`。

### CUDA の上限と手放し

`allocate` と `allocate_transient` は、長さの検査、使用量の上限の照らし、保留の回収と完了の callback、0 で埋め終えたことの確かめ、再利用、下位の確保の順に進む。この照らしで断るときは、解放の保留・再利用の一覧・下位の確保の回数・数えた量のどれも変えない。置き場を指定した確保（`allocate_placed` の `GpuOnly`。[memory-placement](memory-placement.md)）も、記述子の照らしの後は `allocate` と同じ順で同じ上限を照らし、増える量も `allocate` と同じ。`Unified`（managed のメモリ）と `CpuVisible`（ページロックしたホストのメモリ）の置き場も同じ上限を照らすが、再利用の一覧を使わないので、増える量は常に確保の長さになる。

| 確保 | 増える量 |
| ---- | -------- |
| `allocate` | 同じ長さ・同じ用途の、0 で埋め終えたバッファが再利用の一覧にあれば 0、無ければ確保の長さ |
| `allocate_transient` | 領域の空きに置ければ 0、領域を足すなら全長の 16 MiB。ふつうの確保に回るもの（[transient-buffer](transient-buffer.md)）は `allocate` と同じ |

空きに置けても、上限をいまの量より下げた後は断る。断るときの `requested_bytes` は呼び出し側の長さ。使った投入が終わっていても回収していない物と、0 で埋め終えたことを確かめていない物は空きに数えないので、`free` の直後の同じ長さの確保を断ることがある。`release_cached_memory` は 0 で埋め終えたことも確かめるので、保留に無い物はこれで手放せる。

照らしは入口の 1 回だけで、同じ錠の中で、増える長さか、使う空き（再利用の一覧の 1 件、または領域の場所）を押さえる。押さえた物は確保が終わるまで残り、失敗・callback の panic・device のロストで抜けたときも戻る。完了の callback の中や別のスレッドの確保は、押さえた分を引いた残りで照らされ、自分の入口で断られる。押さえた空きは `release_cached_memory` でも返らない。よって、入口を通った確保は後で上限で断られず、台帳の和は、確保が入口を通った時の上限を超えない。押さえた長さは `memory_report` の量に入らない。

`release_cached_memory` は、0 で埋め終えたことを確かめてから、再利用の一覧のバッファと一時資源の空の領域を 1 つずつ GPU へ返し、その長さの和を返す。領域は全長（16 MiB）で数える。再利用の一覧のバッファと空の領域で stream の完了を待つのは、memory pool を持たない device で GPU へ返すときだけ。

| 物 | 扱い |
| -- | ---- |
| 投入が使っていて保留にあるバッファ | 返さず、回収もしない |
| 0 で埋めている間のバッファ | 一覧に残す |
| 0 で埋め終えたことを確かめられないバッファ | 一覧から外して GPU へ返すが、和に入れない。返せたことを確かめられなければ、一覧のバッファも空の領域も返さずに `BackendFailure` |
| 0 で埋め終えて余った一時資源の領域 | GPU へ返すが、和に入れない。返せたことを確かめられなければ、一覧のバッファも空の領域も返さずに `BackendFailure` |
| 空でない一時資源の領域 | 返さない |
| 解放を待つ managed とホストの確保（`Unified`・`CpuVisible` の置き場） | 積んだ印の完了を確かめられた分は GPU へ返すが、和に入れない。未完了の分は待たずに保留に残す。印を確かめられない分は、stream の同期を確かめてから返す。返せたことを確かめられなければ、一覧のバッファも空の領域も返さずに `BackendFailure` |
| 問合せの解決先で、転送の終わりを確かめていないバッファ | 保留にあるので返さない。ほかの空きは返す |
| GPU へ返せたことを確かめられないバッファと空の領域 | そこで止めて `BackendFailure`。それは使用中に数え続け、残りは再利用の空きに置く |

再利用の回数と最大は変わらない。保留の件数（`pending_release_count`）は、解放を待つ managed とホストの確保を手放した分だけ減りうる。

### Metal の上限と手放し

`allocate` は、長さの検査、使用量の上限の照らし、保留の回収、再利用の一覧、Metal の確保の順に進む。この照らしで断るときは、解放の保留・再利用の一覧・確保の API の呼び出しの回数・数えた量のどれも変えない。置き場を指定した確保（`allocate_placed`。[memory-placement](memory-placement.md)）も、記述子の照らしの後は同じ順で同じ上限を照らす。

増える量は、同じ長さ・同じ確保の種類のバッファが再利用の一覧にあれば 0、無ければ確保の長さ。一覧にあっても、上限をいまの量より下げた後は断る。

下位に確保を求めるとき（一時資源の領域を足すときと、ヒープを作るときを含む）は、表の錠の中でもう一度照らして長さを押さえ、確保の後に記録する。別のスレッドの確保は押さえた分を引いた残りで照らされるので、同時の確保でも和は上限を超えない。このとき断られる確保は、保留の回収を済ませていることがある。失敗で抜けると長さは戻り、押さえた長さは `memory_report` の量に入らない。

`release_cached_memory` は、再利用の一覧のバッファと、一時資源の空の領域を全部 Metal へ返し、その長さの和を返す。領域は全長（16 MiB）で数える。投入が使っていて保留にあるバッファと、空でない領域は返さず、回収もしない。再利用の回数・保留の件数・最大は変わらない。常駐の集合に入れた一時資源は、領域が空になる前に集合から外れているので、集合の中身と合計も変わらない。

### `MemoryOps` を実装する側

5 つの method は必須。バッファを持たない実装は、量が 0 で heap の一覧が空の報告と、`Unsupported` を返す。上限を扱う実装は、`check_memory_limit` の照らしを回収・再利用の一覧からの取り出し・下位の確保の前に行う。

### Metal の一時資源と上限

`allocate_transient` も同じ上限を照らす。順は、長さの検査、上限の照らし、保留の回収、領域の作成と Metal の確保。増える量は、領域の空きに置ければ 0、領域を足すなら全長の 16 MiB で、ふつうの確保に回るもの（[transient-buffer](transient-buffer.md)）は `allocate` と同じ。断るときの `requested_bytes` は呼び出し側の長さ。このため、長さが小さくても、領域を足す余地が上限に無ければ断る。使った投入が終わっていても回収していない場所は空きに数えないので、回収すれば置ける確保も断ることがある。空の領域も使用量の和に入るので、上限を和より下げた後は空の領域に置ける確保も断る。`release_cached_memory` で領域を返すと、和はその分だけ減る。

試験は、device の要る `the_memory_limit_counts_a_transient_region_whole`・`a_refused_transient_allocation_does_not_reclaim`（feature `fault-injection` と `native-blocking-wait`）。領域の一覧の増える量は、device に触らない `transient_region` の試験が照らす。

### 試験

device に触らない試験は `crates/core/tests/device_resource_report.rs` の 2 本（`the_memory_report_follows_allocations_and_the_peak_resets`・`the_memory_limit_refuses_only_what_exceeds_it`）と、背後実装の単体の `heap_kinds_join_the_heap_flag_with_its_memory_types`（Vulkan）・`pool_ready_bytes_leave_out_the_zeroing_side`（CUDA）・`metal_heap_keeps_unknown_values_apart_from_zero`（Metal）。GL の値は、模擬の GL を使う `backend_gl::device` の `a_buffer_is_allocated_zeroed_counted_and_deleted_once`・`a_missing_mark_loses_the_device_and_a_release_still_deletes_later` が照らす。

device の要る試験は、共通の本体 `crates/contract/src/resource_report_cases.rs` を、背後実装ごとの `resource_report_device_tests.rs` から呼ぶ。

| 試験 | Vulkan | CUDA | Metal |
| ---- | ------ | ---- | ----- |
| `held_memory_follows_every_step` | あり | あり | あり |
| `unconnected_memory_operations_are_refused` | あり | あり | あり |
| `a_lost_device_keeps_only_its_own_amounts`（feature `fault-injection`） | あり | あり | あり |
| `a_deferred_release_keeps_its_block_until_reclaim`（feature `fault-injection`・`native-blocking-wait`。報告を読んでも回収しないことも照らす） | あり | あり | あり |
| heap の一覧 | `heaps_are_listed_with_unknown_budgets` | `the_heap_is_listed_with_an_unknown_budget` | `the_heap_is_read_from_the_device` |

Metal の手放しの試験は `releasing_the_cache_returns_only_pooled_buffers`・`releasing_the_cache_leaves_deferred_releases`（feature `fault-injection` と `native-blocking-wait`）、device に触らない単体は `pool_drain_returns_every_entry_and_keeps_the_reuse_count`。一時資源の空の領域は、device の要る `an_empty_region_is_cached_and_released`・`a_region_used_by_a_submission_is_not_released` と、device に触らない `cached_memory_is_the_pool_and_the_empty_regions` が照らす。

Metal の上限の試験は `the_memory_limit_refuses_only_what_exceeds_it`・`a_refused_allocation_does_not_reclaim`（feature `fault-injection` と `native-blocking-wait`）。device に触らない単体は `the_limit_is_checked_against_requested_lengths`（台帳）と `pool_contains_only_listed_lengths_and_changes_nothing`。同時の確保と失敗は `resource_ledger` の `concurrent_reservations_never_exceed_the_limit`・`an_abandoned_reservation_gives_its_length_back`、押さえる順は `backend_metal_memory_threshold_source.rs`（ソースの字句）。

CUDA の上限の試験は `the_memory_limit_refuses_only_what_exceeds_it`・`the_memory_limit_counts_a_transient_region_whole`・`a_failed_allocation_gives_its_length_back_to_the_limit` と、feature `fault-injection` と `native-blocking-wait` の `a_refused_allocation_does_not_reclaim`・`an_allocation_inside_a_callback_is_refused_at_its_own_entrance`・`a_panicking_callback_gives_the_hold_back`。device に触らない単体は `a_reserved_length_counts_only_toward_the_limit`（台帳）、`pool_contains_only_ready_buffers_of_the_same_key`・`a_held_buffer_is_left_for_its_allocation`・`an_interleaved_allocation_is_refused_at_its_own_entrance`・`no_order_of_steps_exceeds_the_limit`・`a_hold_is_given_back_once_unless_it_was_handed_over`・`a_held_place_is_kept_from_other_allocations_and_releases`・`an_unused_place_is_cancelled_or_placed_again`・`placing_again_returns_the_region_it_leaves_surplus`。

CUDA の手放しの試験は `releasing_the_cache_returns_only_pooled_buffers`・`a_dropped_zeroing_is_not_part_of_the_released_amount`・`an_unconfirmed_release_stops_and_keeps_the_rest`・`an_unconfirmed_release_of_a_dropped_zeroing_fails_the_release`・`the_cache_is_released_while_a_resolve_transfer_remains`・`releasing_the_cache_leaves_unfinished_buffers`（feature `fault-injection` と `native-blocking-wait`）、device に触らない単体は `pool_pop_ready_leaves_the_zeroing_side_and_the_reuse_count`・`a_resolve_destination_stays_out_of_the_pool_while_its_transfer_remains`・`release_all_passes_every_item_and_reports_an_unconfirmed_one`。一時資源の領域は `crates/contract/src/backend_cuda/transient_memory_device_tests.rs` の `an_empty_region_is_cached_and_released`・`an_unconfirmed_release_of_an_empty_region_fails_the_release`・`surplus_regions_are_not_part_of_the_released_amount`・`an_unconfirmed_release_of_a_surplus_region_fails_the_release`・`a_region_with_a_held_or_lost_place_is_not_released` が照らす（流し方は [transient-buffer](transient-buffer.md)）。

```text
cargo test -p fandhe-silicon-core --features api-validation,test-support --test device_resource_report
cargo test -p fandhe-silicon-contract --features backend-vulkan,fault-injection,native-blocking-wait --lib -- --ignored resource_report_device_tests
cargo test -p fandhe-silicon-contract --features backend-cuda,fault-injection,native-blocking-wait --lib -- --ignored resource_report_device_tests
cargo test -p fandhe-silicon-contract --features backend-metal,fault-injection,native-blocking-wait --lib -- --ignored resource_report_device_tests
```

## 確かめ（8/8）

base は `379cf402`。device の要る試験は、宣言の数だけを数える。

| 段 | PR | squash |
| -- | -- | ------ |
| 1/8 | #23171 | `fba1f342` |
| 2/8 | #23179 | `d92e817d` |
| 3/8 | #23230 | `d19afb20` |
| 4/8 | #23262 | `07f7f2f9` |
| 5/8 | #23276 | `5e258e5d` |
| 6/8 | #23284 | `efa07de5` |
| 追加 1/1 | #23298 | `9448ca3d` |
| 7/8 | #23348 | `757b828d` |

| # | 確かめる項目 | 方法 | 結果 |
| - | ------------ | ---- | ---- |
| (1) | Metal の device の要る試験の宣言 | base の 3 つのファイルの `#[test]`・`#[ignore` の属性の行を数える | 出力 (1)。どの試験にも `#[ignore` がある（ファイルの全部の数） |
| (2) | device に触らない試験 | 出力 (2) のコマンド | 出力 (2)。失敗は 0 |
| (3) | 依存と CI の設定 | 8 つの squash の親との差と `make deps-check` の終了コード | 出力 (3)。差は `757b828d` の `crates/core/Cargo.toml` の `[[test]]` の 1 項目（空行を入れて 4 行）で、依存の行は同じ |
| (4) | unsafe | 8 つの squash の親との `crates` の差の、`unsafe` を含む行を数える | 出力 (4)。どれも 0 行 |
| (5) | CI | `4e7ae725` の main の push の run | 出力 (5)。success |

出力 (1):

```text
$ for f in src/backend_metal/imp/resource_report_device_tests.rs src/backend_metal/imp/transient_heap_device_tests.rs src/backend_metal/imp/placement_device_tests.rs; do echo "$f $(git show 379cf402:crates/contract/$f | grep -c '^ *#\[test\]') $(git show 379cf402:crates/contract/$f | grep -c '^ *#\[ignore')"; done
src/backend_metal/imp/resource_report_device_tests.rs 15 15
src/backend_metal/imp/transient_heap_device_tests.rs 9 9
src/backend_metal/imp/placement_device_tests.rs 10 10
```

出力 (2)（Linux で実行。`running` と `test result:` の行。`finished in` から後は省く）:

```text
$ cargo test -p fandhe-silicon-core --all-features --test memory_usage_report
running 6 tests
test result: ok. 6 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out
$ cargo test -p fandhe-silicon-core --all-features --test device_resource_report
running 5 tests
test result: ok. 5 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out
$ cargo test -p fandhe-silicon-core --all-features --test placed_allocation_stub
running 6 tests
test result: ok. 6 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out
$ cargo test -p fandhe-silicon-core --all-features --test fault_decorator_budget
running 2 tests
test result: ok. 2 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out
$ cargo test -p fandhe-silicon-contract --features backend-metal,backend-vulkan --lib -- resource_ledger transient_region metal_heap cached_memory pool_drain pool_contains
running 24 tests
test result: ok. 24 passed; 0 failed; 0 ignored; 0 measured; 1064 filtered out
$ cargo test -p fandhe-silicon-contract --features backend-metal --test backend_metal_budget_source
running 3 tests
test result: ok. 3 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out
```

出力 (3):

```text
$ for c in fba1f342 d92e817d d19afb20 07f7f2f9 5e258e5d efa07de5 9448ca3d 757b828d; do echo "== $c"; git diff --stat $c^ $c -- Cargo.lock deps-approved.toml deny.toml Cargo.toml '*/Cargo.toml' .github | cut -c2-; done
== fba1f342
== d92e817d
== d19afb20
== 07f7f2f9
== 5e258e5d
== efa07de5
== 9448ca3d
== 757b828d
crates/core/Cargo.toml | 4 ++++
1 file changed, 4 insertions(+)
$ git diff -U0 757b828d^ 757b828d -- crates/core/Cargo.toml | grep '^[-+][^-+]'
+[[test]]
+name = "fault_decorator_budget"
+required-features = ["fault-injection"]
$ make deps-check > /dev/null 2>&1; echo "exit=$?"
exit=0
```

出力 (4):

```text
$ for c in fba1f342 d92e817d d19afb20 07f7f2f9 5e258e5d efa07de5 9448ca3d 757b828d; do echo "$c $(git diff -U0 $c^ $c -- crates | grep '^[-+]' | grep -v -e '^--- ' -e '^+++ ' | grep -c unsafe)"; done
fba1f342 0
d92e817d 0
d19afb20 0
07f7f2f9 0
5e258e5d 0
efa07de5 0
9448ca3d 0
757b828d 0
```

出力 (5)（squash が run の commit の祖先であることの終了コードと、run の結果と、macOS の job のログにある試験の名前の数。名前は重なりを除く）:

```text
$ for c in fba1f342 d92e817d d19afb20 07f7f2f9 5e258e5d efa07de5 9448ca3d 757b828d; do git merge-base --is-ancestor $c 4e7ae725; echo "$c exit=$?"; done
fba1f342 exit=0
d92e817d exit=0
d19afb20 exit=0
07f7f2f9 exit=0
5e258e5d exit=0
efa07de5 exit=0
9448ca3d exit=0
757b828d exit=0
$ gh run view 52300449091 --json conclusion,headSha,jobs --jq '.conclusion, .headSha, (.jobs[]|select(.name|test("^make (verify|deny)"))|"\(.name): \(.conclusion)")'
success
4e7ae725a93b12110bb7e1952ec2cab541dadc1a
make verify (fmt + clippy + test): success
make deny (cargo-deny): success
make verify + build-profiles (macos-latest): success
$ gh run view --job 161752299202 --log | grep -oE '(resource_ledger::tests|transient_region::tests|backend_metal::imp::(resource_report|transient_heap|placement)_device_tests)::[a-z0-9_]+ \.\.\. (ok|ignored|FAILED)' | sort -u | sed 's/::[a-z0-9_]* \.\.\. / /' | sort | uniq -c | sed "s/^ *//"
10 backend_metal::imp::placement_device_tests ignored
15 backend_metal::imp::resource_report_device_tests ignored
9 backend_metal::imp::transient_heap_device_tests ignored
9 resource_ledger::tests ok
11 transient_region::tests ok
```
