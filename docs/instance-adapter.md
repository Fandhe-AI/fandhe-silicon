# instance の記述子と閾値の型（TASK-2967）

## 所在

- 実装: `crates/core/src/instance.rs`
- 公開のパス: `fandhe_silicon_core::instance`（feature の条件なし）
- 型: `InstanceDescriptor`・`MemoryBudgetThresholds`
- 試験: `crates/core/tests/instance_descriptor.rs`
- 頁が参照する、ほかの module の型: `BackendSet`（`fandhe_silicon_core::backend_set`）・`InstanceFlags`（`fandhe_silicon_core::instance_flags`）

## 記述子と閾値の型（2/8）

| 型 | 欄 | 既定 | derive・`Default` | 作り方 |
| -- | -- | ---- | ----------------- | ------ |
| `InstanceDescriptor` | `backends: BackendSet`・`flags: InstanceFlags`・`memory_budget_thresholds: MemoryBudgetThresholds` | `BackendSet::all()`・空・2 欄とも `None` | `Debug`・`Clone`・`PartialEq`・`Eq`。`Default` は手書き | `default()` の後に欄へ代入する。構造体の式では作れない |
| `MemoryBudgetThresholds` | `for_resource_creation: Option<u8>`・`for_device_loss: Option<u8>` | 2 欄とも `None` | `Debug`・`Clone`・`Copy`・`PartialEq`・`Eq`・`Hash`・`Default` | `default()` の後に欄へ代入する。構造体の式では作れない |

閾値の単位は、予算に対する百分率。`None` は、その欄の閾値で拒まないことを表す。どちらの型も値を持つだけで、背後実装を呼ぶ動きは持たない。

| 試験 | 確かめること |
| ---- | ------------ |
| `descriptor_defaults_to_all_backends_no_flags_no_thresholds` | 既定の 3 欄の値 |
| `thresholds_keep_every_assigned_value` | 閾値の 2 欄に 0・100・255・`None` を代入すると、その値がそのまま返り、もう一方の欄は変わらない |
| `values_differing_in_one_field_are_not_equal` | 欄が 1 つだけ違う値は等しくない |

## 確かめ方

```text
cargo test -p fandhe-silicon-core --test instance_descriptor
cargo test -p fandhe-silicon-core --doc instance::
```
