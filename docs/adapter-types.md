# adapter の選択・情報の型（TASK-1408）

## 所在

- 実装: `crates/core/src/adapter.rs`
- 公開のパス: `fandhe_silicon_core::adapter`（feature の条件なし）
- 型: `PowerPreference`・`NoSurface`・`AdapterOptions`・`DeviceType`・`FeatureLevel`・`FeatureLevelSupport`・`UnavailableReason`・`InfoValue`・`AdapterInfo`

## 型（2/6）

| 型 | 値・欄 | derive・`Default` | 作り方 |
| -- | ------ | ----------------- | ------ |
| `PowerPreference` | `None`・`LowPower`・`HighPerformance` | `Debug`・`Clone`・`Copy`・`PartialEq`・`Eq`・`Hash`・`Default`（`None`） | 値をそのまま書く |
| `NoSurface` | 値なし | `Debug`・`Clone`・`Copy`・`PartialEq`・`Eq`・`Hash`。`Default` なし | 値を作れない |
| `AdapterOptions<S = NoSurface>` | `power_preference`・`force_fallback_adapter`・`compatible_surface: Option<S>` | `Debug`・`Clone`・`PartialEq`・`Eq`。`Default` は手書きで `S` に `Default` を求めない（既定は `None`・`false`・`None`） | `default()` の後に欄へ代入する。構造体の式では作れない |
| `DeviceType` | `Other`・`IntegratedGpu`・`DiscreteGpu`・`VirtualGpu`・`Cpu` | `Debug`・`Clone`・`Copy`・`PartialEq`・`Eq`・`Hash`。`Default` なし | 値をそのまま書く |
| `FeatureLevel` | `Core`・`Compatibility` | `Debug`・`Clone`・`Copy`・`PartialEq`・`Eq`・`Hash`・`Default`（`Core`） | 値をそのまま書く |
| `FeatureLevelSupport` | `Supported`・`Unsupported(UnsupportedReason)` | `Debug`・`Clone`・`Copy`・`PartialEq`・`Eq` | 値をそのまま書く |
| `UnavailableReason` | `NoSource`・`NotExposed` | `Debug`・`Clone`・`Copy`・`PartialEq`・`Eq`・`Hash` | 値をそのまま書く |
| `InfoValue<T>` | `Known(T)`・`Unavailable(UnavailableReason)`・`ReadFailed { op, detail }` | `Debug`・`Clone`・`PartialEq`・`Eq`・`Hash` | 値をそのまま書く。取り出す補助の関数は無く、`match` で読む |
| `AdapterInfo` | 11 欄（`device_type` と `backend` は包まず、ほかの 9 欄は `InfoValue`） | `Debug`・`Clone`・`PartialEq`・`Eq` | `AdapterInfo::new(backend, device_type)` の後に欄へ代入する。ほかの 9 欄は `Unavailable(NoSource)`。構造体の式では作れない |

列挙型は `#[non_exhaustive]`（`NoSurface` を除く）。variant は外の crate から作れる。

### 確かめ方

```text
cargo test -p fandhe-silicon-core --lib adapter
cargo test -p fandhe-silicon-core --doc adapter
```

## adapter が無いときの失敗と消費済みの印（3/6）

### 失敗の句

| 定数 | 値 | 関数 | 返す値 |
| ---- | -- | ---- | ------ |
| `NO_ADAPTERS_FOUND` | `no adapters found` | `no_adapters_found(backend)` | `DeviceUnavailable` |
| `NO_FALLBACK_ADAPTER` | `no fallback adapter` | `no_fallback_adapter(backend)` | `DeviceUnavailable` |
| `NO_COMPATIBLE_ADAPTER` | `no adapter compatible with the surface` | `no_compatible_adapter(backend)` | `DeviceUnavailable` |

文字列は、句、空白、`(backend <BackendKind の Debug>)` の順。

### 消費済みの印

`AdapterConsumption` は `AtomicBool` だけを持ち、`Send`・`Sync`。`Clone` は無い。`ADAPTER_ALREADY_CONSUMED` の値は `adapter is already consumed`。

| 口 | 振る舞い |
| -- | -------- |
| `new()` | 印は立っていない |
| `is_consumed()` | 印が立っていれば `true` |
| `try_begin(op)` | 印が立っていなければ立てて `ConsumptionAttempt` を返す。立っていれば `InvalidArgument("<op>: adapter is already consumed")` を返し、印は変えない。同時に呼んでも通るのは 1 つだけ |
| `ConsumptionAttempt::commit()` | 印を立てたままにする |
| `ConsumptionAttempt` を `commit` せずに落とす | 印が戻る |

### 確かめ方

```text
cargo test -p fandhe-silicon-core --lib adapter
cargo test -p fandhe-silicon-core --doc adapter
```
