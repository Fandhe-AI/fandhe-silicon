# Metal の常駐の集合と合計の上限（TASK-1824）の所在と本リポの現状

Metal の背後実装が持つ常駐の集合と合計の上限の所在と、本リポで観測できる事実を置く。
spec の本文は転記しない（[spec-confidentiality](../.claude/rules/spec-confidentiality.md)）。

## 記録の所在

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-1824。ポインタのみ）。内容・理由・経緯は本書に置かない。

## 所在

| 項目 | 事実 | 確かめ方 |
| ---- | ---- | -------- |
| 操作 | `crates/contract/src/backend_metal.rs` の `impl MemoryOps for MetalDevice`（共通の口は [memory-residency](memory-residency.md)） | 同ファイル |
| 集合の表 | `crates/contract/src/backend_metal/residency.rs` の `ResidencyTable`。判定は [residency-ledger](residency-ledger.md) の帳簿 | 同ファイル |
| 使える device の規則 | 同 `backend_metal.rs` の `RESIDENCY_SET_RULE`・`residency_sets_available`（macOS 15 以降で、Apple の GPU family の世代が 6 以上） | 同ファイル |
| 依存の feature | `objc2-metal` の `MTLResidencySet` | `crates/contract/Cargo.toml` |

## 操作の返す値

ロストした device では、どの操作も先に `DeviceLost` を返す。規則に合わない device では、集合の型と selector を呼ばずに `Unsupported { op, backend }` を返す。

| 操作 | 使える device で |
| ---- | ---------------- |
| `create_residency_set` | 空の集合。Metal が作れなければ `BackendFailure` |
| `residency_set_add`・`residency_set_remove` | 変更を保留する。別の device の集合・バッファは `DeviceMismatch`、表に無いものは `InvalidArgument` |
| `residency_set_commit` | 保留した変更を Metal の集合に当てる。合計が上限を超えるなら `InvalidArgument` で、中身も保留も変わらない |
| `set_residency_limit` | 上限を変える。今の合計より小さければ `InvalidArgument` |
| `release_residency_set` | 集合を手放す。ロストの後も通る |
| `set_residency_priority` | `Unsupported { op, backend }` |

- 合計は、集合に入れたバッファの確保の長さの和。同じバッファは 1 回だけ数える
- 領域に置いた一時資源（[transient-buffer](transient-buffer.md)）を集合に入れると、Metal の仕様ではヒープである領域全体（16 MiB）が常駐する。合計と上限はバッファの確保の長さだけを数えるので、常駐する量は合計や上限を超えうる
- 手放したバッファは、再利用の一覧へ回すか資源を手放す前に、全部の集合から外れる。投入が使っていれば、外れるのは回収の点
- 集合の中身と合計の上限は、投入が使うバッファを変えない

## 試験

| 試験 | 確かめること |
| ---- | ------------ |
| `backend_metal.rs` の `residency_rule_tests`、`backend_metal/residency.rs` の `tests`（device は要らない） | 使える device の規則、確定・断り・手放したバッファの除去が集合に届く形 |
| `backend_metal.rs` の `residency_device_tests`（device が要る。macOS） | Metal の集合の中身を読んで照らす |

```sh
cargo test -p fandhe-silicon-contract --features backend-metal --lib residency
```

device の要る試験は、macOS で次を流す。

```sh
cargo test -p fandhe-silicon-contract --features backend-metal,native-blocking-wait,fault-injection --lib residency_device_tests -- --ignored --test-threads=1
```
