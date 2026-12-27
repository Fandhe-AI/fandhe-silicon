# 常駐の集合の帳簿（TASK-1824）の所在と本リポの現状

常駐の集合の中身・確定・投入への付与の数・合計の上限を、device に触れずに判定する純粋な型の所在と、本リポで観測できる事実を置く。
spec の本文は転記しない（[spec-confidentiality](../.claude/rules/spec-confidentiality.md)）。

## 記録の所在

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-1824。ポインタのみ）。内容・理由・経緯は本書に置かない。

## 所在

| 項目 | 事実 | 確かめ方 |
| ---- | ---- | -------- |
| 帳簿 | `crates/core/src/memory/residency_ledger.rs` の `ResidencyLedger`・`ResidencyChange` | 同ファイル |
| 試験 | `crates/core/tests/memory_residency_ledger.rs` と、識別子が尽きる経路は帳簿と同じファイルの単体試験（どちらも device は要らない） | `cargo test -p fandhe-silicon-core --lib residency_ledger`・`cargo test -p fandhe-silicon-core --test memory_residency_ledger` |
| 呼ぶ背後実装 | Metal（[metal-residency](metal-residency.md)） | `git grep -n ResidencyLedger -- crates/contract` |

## 操作の判定

| 操作 | 通るとき | 断るとき |
| ---- | -------- | -------- |
| `create_set` | 空の集合を足して識別子を返す | 識別子が尽きたら `AllocationFailed` |
| `release_set` | 集合を外して `true` | 表に無ければ `false` |
| `add`・`remove` | 変更を保留する。重複の追加と、入っていない資源の削除は何も変えない | 表に無い集合は `InvalidArgument`。`add` は、資源がどれかの集合の確定した中身か保留にある間、前と違う大きさも `InvalidArgument` |
| `add_in_block` | ブロックに置いた資源を足す変更を保留する。重複の追加は何も変えない | `add` と同じ場合に加えて、入っている資源の、前と違うブロックと、`add` との足し方の違い。同じブロックの資源がある間の、前と違うブロックの大きさ。どれも `InvalidArgument` |
| `commit` | 保留を確定し、足す資源と外す資源を返す | 表に無い集合、確定の後の合計が上限を超える・あふれるなら `InvalidArgument` |
| `set_limit` | 上限を変える。`None` は上限なし | 今の合計より小さければ `InvalidArgument` |
| `attach` | 同じ集合を 1 つにまとめて返す | 表に無い集合は `InvalidArgument`、まとめた数が容量を超えれば `CapacityExceeded` |
| `retire` | 資源を全集合から外し、確定した中身に入れていた集合を返す。ほかの保留は確定しない | - |

- 断った操作は、確定した中身・保留・上限のどれも変えない
- 合計は全集合の確定した中身で数え、同じ資源は 1 回だけ数える
- `add_in_block` で足した資源は、資源の大きさでなくブロックの大きさを合計に入れ、同じブロックは 1 回だけ数える。ブロックの番号は、資源の識別子と同じ値でも別のものとして扱う
