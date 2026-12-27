# Metal の常駐の集合と合計の上限（TASK-1824）の所在と本リポの現状

Metal の背後実装が持つ常駐の集合と合計の上限の所在と、本リポで観測できる事実を置く。
spec の本文は転記しない（[spec-confidentiality](../.claude/rules/spec-confidentiality.md)）。

## 記録の所在

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-1824。ポインタのみ）。内容・理由・経緯は本書に置かない。

## 所在

| 項目 | 事実 | 確かめ方 |
| ---- | ---- | -------- |
| 操作 | `crates/contract/src/backend_metal.rs` の `impl MemoryOps for MetalDevice` と `impl CommandQueue for MetalDevice`（共通の口は [memory-residency](memory-residency.md)） | 同ファイル |
| 集合の表 | `crates/contract/src/backend_metal/residency.rs` の `ResidencyTable`。判定は [residency-ledger](residency-ledger.md) の帳簿 | 同ファイル |
| 使える device の規則 | 同 `backend_metal.rs` の `RESIDENCY_SET_RULE`・`residency_sets_available`（macOS 15 以降で、Apple の GPU family の世代が 6 以上） | 同ファイル |
| 問合せの答え | 同 `metal_residency_query`（機能の 4 つの鍵）・`metal_residency_limit_of`（数の鍵） | 同ファイル |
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
| `submit_with_residency_sets` | 集合を付けて投入する。集合の列が空なら `submit_many` と同じ |

- 合計は、集合に入れたバッファの確保の長さの和。同じバッファは、いくつの集合にあっても 1 回だけ数える
- 領域に置いた一時資源（[transient-buffer](transient-buffer.md)）を集合に入れると、Metal の仕様ではヒープである領域全体（16 MiB）が常駐する。合計にも領域の全長を入れ、同じ領域は、いくつの一時資源・集合があっても 1 回だけ数える。その領域の一時資源が全部の集合から外れると、合計から引かれる
- 領域に入らずふつうの確保になった一時資源と、取り込んだバッファは、確保の長さで数える
- 手放したバッファは、再利用の一覧へ回すか資源を手放す前に、全部の集合から外れる。投入が使っていれば、外れるのは回収の点
- 集合の中身と合計の上限は、投入が使うバッファを変えない

## 投入に付ける集合

- 1 つの投入に付けられる集合は 32 まで。同じ集合は 1 つに数え、33 以上は `CapacityExceeded` で何も投入しない
- 別の device の集合は `DeviceMismatch`、表に無い集合は `InvalidArgument` で、何も投入しない
- 付いた集合からバッファを外しても、集合を解放しても、投入の結果は変わらない。解放した集合は、投入が終わった後の回収の点で手放す

## 問合せの答え

| 鍵 | 使える device | 使えない device | 捕捉に失敗した device |
| -- | ------------- | --------------- | --------------------- |
| `cap:RESIDENCY_SET`・`cap:RESIDENCY_LIMIT` | `S2`・`RuntimeApi` | `Unsupported`・`NotSupported`・`RuntimeApi` | `S0` |
| `cap:RESIDENCY_PRIORITY`・`cap:PAGEABLE_DEVICE_MEMORY` | `Unsupported`・`NoApi`・根拠なし | 同じ | 同じ |
| `xlimit:max_residency_sets_per_command_buffer`（`query_value`） | 32・`S1`・`StaticVendorTable` | `Unsupported`・`NotSupported`・`RuntimeApi`・値なし | `capture_failed` |

`xlimit:max_residency_sets_per_queue` は `UNLISTED_LIMIT_VALUE_QUERY` を返す。

## 試験

| 試験 | 確かめること |
| ---- | ------------ |
| `backend_metal.rs` の `residency_rule_tests`、`backend_metal/residency.rs` の `tests`（device は要らない） | 使える device の規則と鍵の答え、確定・断り・手放したバッファの除去が集合に届く形、同じ領域を 1 回だけ数える合計、投入に付けられる数と解放した集合の扱い |
| `backend_metal.rs` の `residency_device_tests`（device が要る。macOS） | Metal の集合の中身と、集合を付けた投入の結果を照らす |
| `backend_metal/imp/transient_heap_device_tests.rs` の `a_region_counts_once_toward_the_residency_limit`（device が要る。macOS） | 領域に置いた一時資源と、ふつうの確保になった一時資源の、合計と上限への数え方 |

```sh
cargo test -p fandhe-silicon-contract --features backend-metal --lib residency
```

device の要る試験は、macOS で次を流す。

```sh
cargo test -p fandhe-silicon-contract --features backend-metal,native-blocking-wait,fault-injection --lib residency_device_tests -- --ignored --test-threads=1
```
