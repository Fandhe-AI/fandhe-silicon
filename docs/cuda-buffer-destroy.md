# CUDA の背後実装のバッファの明示の破棄の内部の入口（TASK-350）の所在と本リポの現状

TASK-350 の作業のうち、CUDA の背後実装の内部の入口 `destroy_buffer` と、手放しの行き先を持つ項目の型の所在、本リポで観測できる事実を置く。
spec の本文は転記しない（[spec-confidentiality](../.claude/rules/spec-confidentiality.md)）。

## 記録の所在

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-350。ポインタのみ）。内容・理由・経緯は本書に置かない。

## 所在

| 項目 | 事実 | 確かめ方 |
| ---- | ---- | -------- |
| 入口 | `crates/contract/src/backend_cuda.rs` の `CudaDevice::destroy_buffer`。`MemoryOps` の口ではなく、契約の口からは呼ばない。この module の試験だけが呼ぶ | `git grep -n "fn destroy_buffer" -- crates/contract/src/backend_cuda.rs` |
| `free` との違い | `free` はゼロ化して再利用の一覧へ回す。`destroy_buffer` はゼロ化も一覧への回しもせず、`release_slice` に渡して手放す | `git grep -n "fn release_slice\|fn retire_entry" -- crates/contract/src/backend_cuda.rs` |
| 共通の検査 | 別 device の識別子・表に無い識別子・世代の違うハンドルは何もしない。表から外すときに `resolves.release` も呼ぶ | `remove_issued_on_held_entries_ignores_forged_ids` |
| 手放しの行き先 | 手放しを遅らせる列の項目 `Held` が `ReleaseTo`（`Pool`・`Native`）を持つ。`free` は `Pool` で積む | `git grep -n "enum ReleaseTo\|struct Held" -- crates/contract/src/backend_cuda.rs` |
| 次の一歩 | 純粋関数 `release_step`。`Pool` は最後に使った投入の完了だけで決まる。`Native` は完了を確かめていない投入がある、または解決の転送が残る間は手放さない | `release_step_holds_native_items_while_a_transfer_remains` |
| 使用中のとき | 待たず、拒まない。手放しを遅らせる列（`pending`）に行き先つきで積み、既存の回収の点（`release_finished` を呼ぶ 5 か所）で手放す。回収の点は足していない | `pending_releases_take_ready_keeps_order_and_destination`・`take_ready_with_release_step_holds_native_until_the_transfer_ends` |
| 完了を確かめていない投入 | 判定は `Submissions::is_unfinished` だけで行う。投入済みの処理は打ち切らず、トークンの状態も変えない | `git grep -n "fn is_unfinished" -- crates/contract/src/backend_cuda.rs` |
| 件数 | `pending_release_count` は `free` と破棄が手放しを遅らせたバッファの合計（手放しを遅らせる列の長さ）。ゼロ化の完了待ちは数えない | `git grep -n "fn pending_release_count" -- crates/contract/src/backend_cuda.rs` |
| 破棄の後の参照 | 表から外れているので、`free` の後と同じ既存の拒否になる。新しい拒否は足していない | 同上の表の外し方 |

破棄の入口に新しい同期・待ちは無く、unsafe も足していない（`release_slice` を呼ぶだけ）。

## 確かめ方

```bash
cargo test -p fandhe-silicon-contract --features backend-cuda --lib tests::
cargo test -p fandhe-silicon-contract --features backend-cuda --test backend_cuda_unsafe_count
```

device に触らない試験だけで、`--ignored` は付けない。
