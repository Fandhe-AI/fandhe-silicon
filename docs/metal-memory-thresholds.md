# Metal のメモリの予算の閾値 `MemoryBudgetThresholds`（TASK-1397）

## 記録の所在

private spec 側の記録に従う（ポインタのみ）。`docs/spec/05-tasks.md` の TASK-1397。

## 現状（1/6）

base は `9ff38057`。コードと公開テストが示す事実だけを置く。

| 項目 | 事実 |
| ---- | ---- |
| 閾値の型 | `fandhe_silicon_core::instance::MemoryBudgetThresholds`。欄は `for_resource_creation`・`for_device_loss`（どちらも `Option<u8>`。既定は `None`） |
| 閾値を運ぶ口 | `InstanceDescriptor` の欄から、束ねる instance が背後実装の部品へ `PartContext` で渡す。Metal の部品は無く、`request_with` と `BundledInstance` は Metal の device を作らない（[instance-adapter](instance-adapter.md)） |
| `MetalDeviceProvider::request` | `DeviceRequest` だけを受け、閾値を受けない |
| 予算と使用量 | `MemoryOps::memory_report` が `recommendedMaxWorkingSetSize` と `currentAllocatedSize` を読む（[memory-usage-report](memory-usage-report.md)） |
| ロストの経路 | 理由 `Unknown` の実際のロストと模擬のロストは、同じ本体で世代を取り直し、通知先を 1 回呼ぶ（[metal-device-lost](metal-device-lost.md)） |
| 通知先の登録 | Metal の device の `set_lost_callback` は、feature `fault-injection` の下にある |

確かめ方:

```bash
grep -n 'memory_budget_thresholds' crates/contract/src/instance.rs crates/contract/src/instance/part.rs
grep -n 'fn memory_report' crates/contract/src/backend_metal.rs
grep -n -B1 'impl DeviceLostNotify for MetalDevice' crates/contract/src/backend_metal.rs
```

## 資源の作成の閾値（2/6）

`MetalDevice` は閾値の値を持つ。`MetalDeviceProvider::request` で作る device は 2 欄とも `None` で、下の照らしは下位の値を読まずに通る。
`None` でない値を渡す公開の口は無い。

`for_resource_creation` があるとき、作成は `(usage + size) * 100 >= budget * percent` なら `AllocationFailed { requested_bytes: size }` を返し、作成の Metal の API を呼ばない。
`usage` は `currentAllocatedSize`、`budget` は `recommendedMaxWorkingSetSize` のこの時点の値で、和と積は `u128` で計算する。

| 作成の操作 | `size` |
| ---------- | ------ |
| `allocate`・`allocate_placed`・`allocate_transient` | 受けた `byte_len` |
| `create_texture` | 失敗の値に載せる長さ（mip 0 の全部の層・サンプル） |
| `create_offscreen_target`・`create_offscreen_target_with_depth` | 描画先 1 つずつの、1 画素のバイト数 × 幅 × 高さ |
| `create_query_set` | 個数 × 問合せ 1 つの結果のバイト数 |

- 予算が 0（読めない）の device に閾値を指定した要求は、コマンドキューを作る前に `Unsupported`（`op` は `request`）。閾値を指定した要求は、`Shared` でも共有の表を読み書きしない

| 試験（どの OS でも流れる） | 確かめること |
| ------------------------- | ------------ |
| `the_budget_threshold_is_reached_at_the_exact_share`・`the_budget_threshold_does_not_wrap_at_the_largest_values` | 比べる式の境界と、大きい値で折り返さないこと |
| `a_creation_over_the_threshold_reports_the_requested_bytes`・`thresholds_need_a_readable_budget` | 返すエラーの値 |
| `every_resource_creation_is_checked_before_metal_is_called`・`a_thresholded_request_checks_the_budget_and_skips_the_shared_table` | 作成の操作が Metal の API の前に照らすこと（ソースの字句） |

```bash
cargo test -p fandhe-silicon-contract --no-default-features --features backend-metal,graphics --lib threshold
cargo test -p fandhe-silicon-contract --features backend-metal,graphics --test backend_metal_memory_threshold_source
```

## 喪失の閾値（3/6）

`for_device_loss` があるとき、ロストを照らす所（操作の先頭など）で `usage * 100 >= budget * percent` を読み、当たれば実際のロストの検出と同じ印を立てる。
ロストへの移しと通知は、実際のロストと同じ本体が行い、理由は `DeviceLostReason::Unknown`。
通知先の登録は、ほかのロストと同じく feature `fault-injection` の下にある。

| 試験（どの OS でも流れる） | 確かめること |
| ------------------------- | ------------ |
| `the_loss_threshold_is_observed_before_the_lost_state_is_answered` | ロストを照らす所が、値を返す前に閾値を読み、同じ印を使うこと（ソースの字句） |
