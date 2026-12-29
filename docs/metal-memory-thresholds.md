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
