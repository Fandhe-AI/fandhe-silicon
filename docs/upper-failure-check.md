# 失敗の値が上の層を通しても同じかを見る手順の所在

記録の所在: private spec 側の記録に従う（ポインタのみ）。`docs/spec/05-tasks.md` の TASK-2426。

## 所在

| 項目 | 内容 |
| ---- | ---- |
| 手順 | `measure/crates/upper-dispatch/src/failures.rs`（package `measure-upper-dispatch` の module `failures`） |
| 試験用の device の試験 | `measure/crates/upper-dispatch/tests/stub_failures.rs`。GPU 無しで流れる |
| 引数 | 共通の crate の `Device` と、カーネルの入力を作る関数（`failures::Kernel`）。背後実装の名前は持たない |
| 戻り値 | `Observation`（渡した物の種類・操作の名前・直接の道の値・上の層の道の値）の並び |
| 比べる関数 | `compare`。値が違う組があるときと、組が 1 つも無いときは `Err` |

直接の道は `Device` の `memory`・`queue`・`compute`・`query_sets` を呼び、上の層の道は `UpperDevice`・`Buffer`・`CommandEncoder`・`ComputePass`・`QuerySet` を通して、同じ入力を渡す。

## 手順

| 関数 | 渡す物 | 見る値 |
| ---- | ------ | ------ |
| `foreign_buffer` | 別の device のバッファ | 下の「バッファの操作」の値と、自分のバッファの中身 |
| `unusable_handles` | 知らない番号・違う世代・破棄の後の写し | 同上 |
| `allocation_limit` | 確保の上限 0 | 断られた値・上限を呼ぶ前の値へ戻した後の確保・読み書き |
| `occlusion_query_set` | 描画の印の問合せの組 | 作成の結果 |
| `destroyed_device` | 破棄した device のバッファと投入の印 | 完了の知らせの回数・`poll`・`poll_ex`・残った device の「バッファの操作」と中身 |

「バッファの操作」は次の 8 つで、`Observation::op` の名前で並ぶ。

| `op` | 直接の道 | 上の層の道 |
| ---- | -------- | ---------- |
| `write` | `upload` | `Queue::write_buffer` |
| `write_with` | `write_buffer_with` | `Queue::write_buffer_with` |
| `read` | `download_async` | `Buffer::read_async` |
| `map_write` | `map_async`（書き込み） | `Buffer::map_write_async` |
| `copy_from`・`copy_to` | `copy_buffer_to_buffer`（コピー元・コピー先） | `CommandEncoder::copy_buffer_to_buffer` |
| `clear` | `clear_buffer` | `CommandEncoder::clear_buffer` |
| `dispatch` | `dispatch_checked` | `dispatch_workgroups` |

`dispatch` は、`DISPATCH_INPUTS` の `pass_base` の束縛のバッファを差し替えて記録するだけで、投入しない。投入するのは `destroyed_device` の空の記録先だけ。非同期の知らせは、上限の時間まで `poll_device` を繰り返して待つ。

知らない番号と違う世代のハンドルは、背後実装向けの口 `BufferHandle::__backend_new` で作る。試験の入力を作るためだけに使う。

## 試験用の device で照らす値

| 渡した物 | 値 |
| -------- | -- |
| 別の device のバッファ・破棄した device のバッファ（`write`・`write_with`・`read`・`map_write`） | `DeviceMismatch` |
| 知らない番号・違う世代・破棄の後の写し（同上） | `InvalidArgument` |
| 上限 0 の確保 | `AllocationFailed { requested_bytes: 16 }` |
| 描画の印の問合せの組 | `Unsupported { op: "create_query_set", .. }` |
| 破棄した device の投入の印 | `poll`・`poll_ex` が `Lost` |
| 完了の知らせ | 道ごとに 1 回 |

`copy_from`・`copy_to`・`clear`・`dispatch` は、試験用の device がその操作自体を持たないので、2 つの道が同じ断りを返すことだけを見る。

## 確かめ方

```sh
cargo test --manifest-path measure/Cargo.toml -p measure-upper-dispatch --test stub_failures
```
