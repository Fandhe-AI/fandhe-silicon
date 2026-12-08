# Vulkan の背後実装の問合せの組（TASK-616）の所在と本リポの現状

Vulkan の背後実装の device は、`Device::query_sets()` で問合せの組の操作の口を返す。`Timestamp` の組の作成・破棄・種類と個数・刻みの周期・時刻の書き込みの記録と投入、問合せの結果の解決の記録と投入が動く。
spec の本文は転記しない（[spec-confidentiality](../.claude/rules/spec-confidentiality.md)）。

## 記録の所在

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-616。ポインタのみ）。

## 所在

| 項目 | 事実 | 確かめ方 |
| ---- | ---- | -------- |
| 本体 | `crates/contract/src/backend_vulkan/query.rs` の `impl QuerySetOps for VulkanDevice`。子モジュールは非公開。`query_sets()` は `Some`（プロファイルによらない） | 同ファイル |
| 捕捉 | 同じファイルの `capture`。`open_device` が 1 回だけ呼び、`VulkanDevice` の欄に持つ。使えるのは、使う queue family の `timestamp_valid_bits` が 0 でなく、`timestamp_compute_and_graphics` が真で、`timestamp_period` が正かつ有限のとき | 同ファイル |
| 表 | 同じファイルの `QuerySetTable`。`Buffers` の欄で、バッファの表と同じ錠に置く。錠の順はバッファの表、次に投入済みの表 | `grep -n 'queries' crates/contract/src/backend_vulkan.rs` |
| 下位の呼び出し | 組の作成・破棄は同じファイルの `QueryCalls` と、その実物の `VulkanQueryCalls`。リセットと時刻の書き込みは投入で命令を積む `record_transfer_command` の中にある | 同ファイル・`crates/contract/src/backend_vulkan.rs` |
| 破棄を遅らせる | 参照する投入が終わっていない組は、破棄を遅らせ、回収の点（`retire_finished`）で手放す | 同ファイルの `release_finished_pools` |
| device の破棄 | `Drop` が、表に残る組と遅らせていた組を `texture::destroy_all` の後に手放す。投入の資源を漏らすときは手放さない | `crates/contract/src/backend_vulkan.rs` の `Drop` |
| 確かめた印の台帳 | `Buffers` の欄 `resolves`（core の `ResolveLedger`）。バッファの表と同じ錠に置く | `grep -n 'resolves' crates/contract/src/backend_vulkan.rs` |
| 試験 | `backend_vulkan::query::tests`。device に触らない | 下の「確かめ方」 |
| unsafe の個数 | `crates/contract/tests/backend_vulkan_unsafe_count.rs` の `src/backend_vulkan/query.rs` の行と、`src/backend_vulkan.rs` の行（投入の命令の腕を含む） | `cargo test -p fandhe-silicon-contract --test backend_vulkan_unsafe_count` |

## 作成で照らす順と返す値

| 順 | 照らすこと | 返す値 |
| -- | ---------- | ------ |
| 1 | ロストの後 | `DeviceLost`（呼んだ時点の世代）。下位を呼ばない |
| 2 | 個数が範囲の外 | `InvalidArgument` |
| 3 | 種類が `Timestamp` でない | `Unsupported`（`op` は `create_query_set`） |
| 4 | 捕捉が使えない | `Unsupported`（同上） |
| 5 | device が開いていない | `DeviceUnavailable` |
| 6 | 識別子が尽きた | `AllocationFailed`（個数 × 8 バイト）。下位を呼ばない |
| 7 | 下位の失敗 | メモリ不足 2 種は `AllocationFailed`（個数 × 8 バイト）、ほかは `BackendFailure`（`op` は `create_query_set`） |

拒否と失敗の後は、表も識別子の払い出しも変えない。識別子は 1 から払い出し、再利用しない。label は下位へ渡さない。
作らない形は `Occlusion` と `PipelineStatistics`。

## 破棄・周期・ほかの操作

| 操作 | 動き |
| ---- | ---- |
| `destroy` | この device の識別子と世代が合う組だけを表から外す。別の device・表に無い・世代違いのハンドルは何もしない。ロストの後も動く |
| `timestamp_period` | ロストの後は `DeviceLost`。使える device は捕捉した値（`f64`）、使えない device は `Unsupported`（0 を返さない） |
| `write_timestamp` | 下の「書き込みで照らす順と投入の動き」 |
| `resolve_query_set` | 下の「解決で照らす順と投入の動き」 |

## 書き込みで照らす順と投入の動き

記録の時点（`write_timestamp`）は次の順に照らす。拒否のときは記録先も表も変えない。

| 順 | 照らすこと | 返す値 |
| -- | ---------- | ------ |
| 1 | 記録先がこの device で開いていない | `InvalidArgument`（`encoder is not open on this device`） |
| 2 | ロストの後 | `DeviceLost` |
| 3 | 別の device の組 | `DeviceMismatch` |
| 4 | 表に無い・破棄済み | `InvalidArgument`（`query set handle is not live`） |
| 5 | 世代違い | `InvalidArgument`（`query set handle generation does not match`） |
| 5b | 種類や個数が表と合わない | `InvalidArgument`（`query set handle is not live`） |
| 6 | 種類が `Timestamp` でない・添字が個数以上 | `InvalidArgument`（`timestamp query index is out of range`） |
| 7 | 捕捉が使えない | `Unsupported`（`op` は `write_timestamp`） |

通れば、開いている記録先の列の末尾に書き込みを足し、記録の件数を 1 つ増やす。

投入（`submit`・`submit_ex`・`submit_many`）では、次の動きをする。

- 投入の時点に組の生存を表に照らし直す。外れれば `InvalidArgument`（`query set handle is not live`）で、何も投入せず通し番号も消費しない
- 記録の順に、書く添字だけの `vkCmdResetQueryPool`（1 個）と、段が `BOTTOM_OF_PIPE` の `vkCmdWriteTimestamp` を積む。各タイムスタンプの件の前には全体のメモリバリア（`ALL_COMMANDS` → `ALL_COMMANDS`）を置き、同じ添字への 2 回目も拒まず、先の書き込みを終えてからリセットして後の値が残る
- 問合せの記録を含む投入では、各 command buffer の先頭に全体のメモリバリア（`ALL_COMMANDS` → `ALL_COMMANDS`）を 1 つ積む
- 組を初めて使う投入では、最初の command buffer の先頭のバリアの後に、全範囲のリセットを積む
- 投入が成功したときだけ、組を初期化済みにして、最後に使った投入をその通し番号にする。失敗では変えない
- 投入が使った組の破棄は、その投入の回収まで遅らせる

## 解決で照らす順と投入の動き

記録の時点（`resolve_query_set`）は次の順に照らす。拒否のときは記録先も表も台帳も変えない。

| 順 | 照らすこと | 返す値 |
| -- | ---------- | ------ |
| 1 | 記録先がこの device で開いていない | `InvalidArgument`（`encoder is not open on this device`） |
| 2 | ロストの後 | `DeviceLost` |
| 3 | 組のハンドル（`write_timestamp` の 3〜5b と同じ） | `DeviceMismatch`・`InvalidArgument` |
| 4 | 解決先のバッファ（別の device は `DeviceMismatch`、世代違い・表に無い・大きさ違い） | `DeviceMismatch`・`InvalidArgument` |
| 5 | 解決先の用途に `QUERY_RESOLVE` が無い | `InvalidArgument`（`resolve_query_set:` で始まる） |
| 6 | 範囲・256 の倍数の offset・長さ | `InvalidArgument` |
| 7 | `query_count` が 0 | 何も記録せず `Ok` |
| 8 | 確かめていない解決先 | `InvalidArgument` |

投入（`submit`・`submit_ex`・`submit_many`）では、次の動きをする。

- 投入の時点に、組の生存と解決先のバッファの生存と範囲を表に照らし直す。外れれば `InvalidArgument` で、何も投入せず通し番号も消費しない
- 解決の件ごとに、全体のメモリバリア（`ALL_COMMANDS` → `TRANSFER`）と `vkCmdCopyQueryPoolResults` を積む。間隔は 8、旗は `TYPE_64` だけで、`WAIT`・`PARTIAL`・`WITH_AVAILABILITY` は付けない
- 書かれていない添字の値は決まらず、待たず、解決先のほかの範囲を変えない
- 解決だけの投入でも、組を使う投入として先頭のバリアと初めて使う組の全範囲のリセットを積み、最後に使った投入を記録する
- 解決先のバッファは、コピー・クリアと同じく、投入が終わるまで `free` の手放しを遅らせ、`upload`・`download_blocking` を拒む

## 確かめていない解決先の拒否

- 投入が通ると、解決先のバッファは確かめていない解決先になる。確かめた解決先になるのは、解決の投入の通し番号そのものについて、`poll`・`poll_ex` が `Complete` を返したとき、または `wait_blocking` が `Ok` を返したときだけ
- 次では確かめた解決先にならない: 回収の点（`submit`・`allocate` など）で完了を見ただけのとき、後の投入の通し番号で確かめたとき、`Pending`・`Lost`・`RuntimeError`・`Unknown`、`Ok` 以外の `wait_blocking`
- 確かめていない解決先を使う記録（コピーの両側・クリア・別の解決の解決先。バッファ全体）を含む投入は、どの投入の口でも `InvalidArgument` で拒み、記録は捨てる。`submit_many` は何も投入せず渡した記録先を全部閉じる
- 同じ投入の中で、解決より後の記録が同じ解決先を使うと拒む。解決より前の使用と、同じ投入の中の別の解決は拒まない。`submit_many` の複数の記録先は 1 つの投入として照らす
- 確かめていない解決先への `upload`・`download_blocking` は、ハンドルの照らしの後、下位を呼ばずに `InvalidArgument` で拒み、内容も状態も変えない
- 後の投入が `after` で解決の投入を待っても、確かめたことにならない
- バッファを `free` すると台帳の項目を消す

## 確かめ方

```text
cargo test -p fandhe-silicon-contract --features backend-vulkan --lib query::tests
cargo test -p fandhe-silicon-contract --test backend_vulkan_unsafe_count
```

## device の要る試験（4/5）

`crates/contract/tests/backend_vulkan_query_set.rs`（TASK-616）。公開の口だけを呼ぶ。どの試験も `#[ignore = "requires a Vulkan device"]` 付きで、通常の `cargo test` では流れない。タイムスタンプを使えない device では、組の作成が `Unsupported` であることを照らして終える。

| 試験 | 照らす動き |
| ---- | ---------- |
| `query_sets_is_some_for_each_profile` | `ComputeOnly`（feature `graphics` があれば `Graphics` も）で `query_sets()` が `Some` |
| `timestamp_period_is_positive_finite_and_stable` | 周期が呼ぶたびに同じで、正の有限値。使えない device では周期も組の作成も `Unsupported` |
| `create_reports_type_and_count_and_rejects_other_kinds_and_counts` | 種類・個数を返す。`Occlusion`・`PipelineStatistics` は `Unsupported`、個数 0・上限超えは `InvalidArgument` |
| `two_timestamps_resolve_to_nonzero_ascending_ticks` | 2 つの添字を解決し、待った後の値が 0 でなく後が前以上。解決の範囲の外は変わらない |
| `an_unconfirmed_destination_is_rejected_until_confirmed` | 確かめる前は解決先を使う投入・`upload`・`download_blocking` が `InvalidArgument`。後の投入を待っても同じで、解決の投入の `poll` が `Complete` の後は通る |
| `simulated_loss_rejects_create_write_and_period` | 模擬のロストの後の作成・周期・書き込みが `DeviceLost` |
| `destroying_a_set_used_by_a_pending_submission_still_completes` | 終わっていない投入が使う組を `destroy` しても、投入は終わり値が読める |

流し方（`--ignored` を付けたときだけ device に触る）:

```sh
cargo test -p fandhe-silicon-contract --features backend-vulkan,fault-injection,native-blocking-wait --test backend_vulkan_query_set -- --ignored
```

`Graphics` のプロファイルも照らすときは `--features` に `graphics` を足す。
