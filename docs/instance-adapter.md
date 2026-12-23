# instance と adapter の型と trait（TASK-2967）

## 所在

- 実装: `crates/core/src/instance.rs`
- 公開のパス: `fandhe_silicon_core::instance`
- 型と trait（feature の条件なし）: `InstanceDescriptor`・`MemoryBudgetThresholds`・`BackendError`・`RequestAdapterCallback`・`RequestDeviceCallback`・`Adapter`・`Instance`
- 型と trait（feature `sync-request` の裏）: `SyncAdapter`・`AdapterList`・`SyncInstance`
- 試験: `crates/core/tests/instance_descriptor.rs`・`crates/core/tests/instance_traits.rs`
- 頁が参照する、ほかの module の型: `BackendSet`（`fandhe_silicon_core::backend_set`）・`InstanceFlags`（`fandhe_silicon_core::instance_flags`）・`BackendKind`・`Capabilities`（`fandhe_silicon_core::capability`）・`ContractError`（`fandhe_silicon_core::error`）・`AdapterInfo`・`AdapterOptions`・`FeatureLevel`・`FeatureLevelSupport`・`NoSurface`（`fandhe_silicon_core::adapter`）・`Device`・`DeviceRequest`（`fandhe_silicon_core::device`）

## 記述子と閾値の型（2/8）

| 型 | 欄 | 既定 | derive・`Default` | 作り方 |
| -- | -- | ---- | ----------------- | ------ |
| `InstanceDescriptor` | `backends: BackendSet`・`flags: InstanceFlags`・`memory_budget_thresholds: MemoryBudgetThresholds` | `BackendSet::all()`・空・2 欄とも `None` | `Debug`・`Clone`・`PartialEq`・`Eq`。`Default` は手書き | `default()` の後に欄へ代入する。構造体の式では作れない |
| `MemoryBudgetThresholds` | `for_resource_creation: Option<u8>`・`for_device_loss: Option<u8>` | 2 欄とも `None` | `Debug`・`Clone`・`Copy`・`PartialEq`・`Eq`・`Hash`・`Default` | `default()` の後に欄へ代入する。構造体の式では作れない |

どちらの型も値を持つだけで、背後実装を呼ぶ動きは持たない。

| 試験 | 確かめること |
| ---- | ------------ |
| `descriptor_defaults_to_all_backends_no_flags_no_thresholds` | 既定の 3 欄の値 |
| `thresholds_keep_every_assigned_value` | 閾値の 2 欄に 0・100・255・`None` を代入すると、その値がそのまま返り、もう一方の欄は変わらない |
| `values_differing_in_one_field_are_not_equal` | 欄が 1 つだけ違う値は等しくない |

## instance と adapter の trait（3/8）

| 型・trait | 中身 | feature |
| --------- | ---- | ------- |
| `BackendError` | `backend: BackendKind`・`error: ContractError`。`new` で作る。`Debug`・`Clone`・`PartialEq`・`Eq` | 条件なし |
| `RequestAdapterCallback`・`RequestDeviceCallback` | 結果を受ける `FnOnce`。native は `Send` が要り、wasm32 は要らない | 条件なし |
| `Adapter` | `Capabilities + Any + Send + Sync`。`info`・`feature_level_support`（既定の実装あり）・`request_device_then` | 条件なし |
| `Instance<S = NoSurface>` | `Any + Send + Sync`。`backends`・`backend_errors`・`request_adapter_then` | 条件なし |
| `SyncAdapter` | `Adapter` を継ぐ。`request_device` | `sync-request` |
| `AdapterList` | `adapters: Vec<Box<dyn SyncAdapter>>`・`errors: Vec<BackendError>`。`new` で作る | `sync-request` |
| `SyncInstance<S = NoSurface>` | `Instance<S>` を継ぐ。`enumerate_adapters`・`request_adapter` | `sync-request` |

`BackendError` と `AdapterList` は構造体の式では作れない。

trait を実装する側が守る振る舞いは次のとおり。

- device を作る 2 つの method は `&self` を取り、呼んだ後も adapter の値は呼び手に残る
- 作成が `Ok` を返した adapter は、以後の作成に `ContractError::InvalidArgument` を返す。`Err` で終わった作成は回数に数えない
- 元の `Instance` の値が破棄された後も、adapter から device を作れるようにする
- 返した device は、`Instance`・`Adapter` の値が破棄された後も使えるように保つ
- コールバックは 1 回だけ実行する。要求を見るだけで拒めるときは method が戻る前に実行し、渡す `Result` はその場で返す method の戻り値と揃える
- `feature_level_support` の既定の実装は `info().backend` から答える
- `dyn Adapter`・`dyn Instance` は `&dyn Any` へ変換でき、`downcast_ref` で実装の型を参照できる

試験は、外の crate に置いた模擬の実装で流す。

| 試験 | 確かめること |
| ---- | ------------ |
| `trait_objects_convert_and_keep_working` | `Box<dyn SyncInstance>` から `&dyn Instance`、`Box<dyn SyncAdapter>` から `Box<dyn Adapter>` への変換と、変換の後の呼び出し |
| `adapter_callback_is_called_once_with_the_sync_value` | adapter のコールバックは成功でも拒否でも 1 回で、操作から戻った時点で呼ばれ、値がその場で返す形と同じ |
| `device_callback_is_called_once_with_the_sync_value` | device のコールバックの同じ 3 点（成功・作成の失敗・背後実装の食い違い） |
| `adapter_creates_one_device_and_allows_retry_after_failure` | 食い違いは `InvalidCombination`、失敗の後は呼び直せ、成功の後は `InvalidArgument` |
| `adapter_works_after_the_instance_is_dropped` | instance を落とした後も device を作れ、adapter を落とした後もその device を使える |
| `trait_objects_are_send_and_sync` | 4 つの trait object が `Send + Sync` |
| `concrete_types_are_reachable_through_any` | `dyn Adapter`・`dyn Instance` から実装の型を参照できる |
| `default_feature_level_support_answers_from_the_adapter_backend` | 背後実装の種類 5 と段階 2 の 10 組の答え |
| `value_types_keep_the_given_fields` | `BackendError::new`・`AdapterList::new` の欄が渡した値のまま |
| `wasm32` の module | wasm32 では `Send` でない関数がコールバックの 2 つの型に入る（型検査だけ） |

## 確かめ方

```text
cargo test -p fandhe-silicon-core --test instance_descriptor
cargo test -p fandhe-silicon-core --features test-support --test instance_traits
cargo test -p fandhe-silicon-core --doc src/instance.rs
cargo test -p fandhe-silicon-core --features sync-request --doc src/instance.rs
make wasm-verify
```
