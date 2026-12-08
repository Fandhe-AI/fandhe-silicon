# Vulkan の背後実装の問合せの組（TASK-616）の所在と本リポの現状

Vulkan の背後実装の device は、`Device::query_sets()` で問合せの組の操作の口を返す。`Timestamp` の組の作成・破棄・種類と個数・刻みの周期が動く。
spec の本文は転記しない（[spec-confidentiality](../.claude/rules/spec-confidentiality.md)）。

## 記録の所在

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-616。ポインタのみ）。

## 所在

| 項目 | 事実 | 確かめ方 |
| ---- | ---- | -------- |
| 本体 | `crates/contract/src/backend_vulkan/query.rs` の `impl QuerySetOps for VulkanDevice`。子モジュールは非公開。`query_sets()` は `Some`（プロファイルによらない） | 同ファイル |
| 捕捉 | 同じファイルの `capture`。`open_device` が 1 回だけ呼び、`VulkanDevice` の欄に持つ。使えるのは、使う queue family の `timestamp_valid_bits` が 0 でなく、`timestamp_compute_and_graphics` が真で、`timestamp_period` が正かつ有限のとき | 同ファイル |
| 表 | 同じファイルの `QuerySetTable`。`Buffers` の欄で、バッファの表と同じ錠に置く。錠の順はバッファの表、次に投入済みの表 | `grep -n 'queries' crates/contract/src/backend_vulkan.rs` |
| 下位の呼び出し | 同じファイルの `QueryCalls` と、その実物の `VulkanQueryCalls`。`unsafe` はこの実物の中だけにある | 同ファイル |
| 破棄を遅らせる | 参照する投入が終わっていない組は、破棄を遅らせ、回収の点（`retire_finished`）で手放す | 同ファイルの `release_finished_pools` |
| device の破棄 | `Drop` が、表に残る組と遅らせていた組を `texture::destroy_all` の後に手放す。投入の資源を漏らすときは手放さない | `crates/contract/src/backend_vulkan.rs` の `Drop` |
| 試験 | `backend_vulkan::query::tests`。device に触らない | 下の「確かめ方」 |
| unsafe の個数 | `crates/contract/tests/backend_vulkan_unsafe_count.rs` の `src/backend_vulkan/query.rs` の行 | `cargo test -p fandhe-silicon-contract --test backend_vulkan_unsafe_count` |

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
| `write_timestamp`・`resolve_query_set` | `Unsupported`（`op` は同名） |

## 確かめ方

```text
cargo test -p fandhe-silicon-contract --features backend-vulkan --lib query::tests
cargo test -p fandhe-silicon-contract --test backend_vulkan_unsafe_count
```
