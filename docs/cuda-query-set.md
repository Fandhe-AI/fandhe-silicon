# CUDA の背後実装の問合せの組（TASK-623）の所在と本リポの現状

TASK-623 の作業のうち、CUDA の背後実装の `QuerySetOps` の作成・破棄・刻みの周期と、時刻の基準の event の所在と、本リポで観測できる事実を置く。
spec の本文は転記しない（[spec-confidentiality](../.claude/rules/spec-confidentiality.md)）。

## 記録の所在

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-623。ポインタのみ）。内容・理由・経緯は本書に置かない。

## 所在

| 項目 | 事実 | 確かめ方 |
| ---- | ---- | -------- |
| 組の表と照らし | `crates/contract/src/backend_cuda/query.rs` の `QuerySetTable`・`create_in_table`・`take_query_set` | 同ファイル |
| 周期 | 同ファイルの `timestamp_period_with` | 同ファイル |
| 基準の event | 同ファイルの `record_base_event`。`CudaDevice` の欄 `base_event` が持つ | 同ファイル |
| device の口 | `crates/contract/src/backend_cuda.rs` の `impl Device for CudaDevice` の `query_sets()` が `Some` を返す | 同ファイル |
| 試験 | `backend_cuda::query::tests` | 下の「確かめ方」 |

## 作成・破棄・周期

`create_query_set` は次の順に照らす。拒否の後は、表も識別子も変えない。

| 順 | 条件 | 返す値 |
| -- | ---- | ------ |
| 1 | ロストの後 | `DeviceLost` |
| 2 | 個数が 1〜4096 の外 | `InvalidArgument` |
| 3 | 種類が `Timestamp` でない | `Unsupported`（`op` は `create_query_set`） |
| 4 | 識別子が尽きた | `AllocationFailed` |
| - | 上のどれにも当たらない | 表へ登録して handle を返す |

- 識別子は 1 から払い出し、再利用しない
- `write_timestamp`・`resolve_query_set` は記録先を変えず `Unsupported` を返す
- `destroy` は別の device の handle・表に無い handle・世代の違う handle を無視する。ロストの後も表から外す
- `timestamp_period` は 1.0 を返す。ロストの後は `DeviceLost`
- 基準の event は device の作成で作成・記録・同期の順に行う。失敗は `BackendFailure`（`op` は `record_event`）

## 確かめ方

device に触らない試験で、次のコマンドで流す。

```sh
cargo test -p fandhe-silicon-contract --features backend-cuda --lib backend_cuda::query
```
