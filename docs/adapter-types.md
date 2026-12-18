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
