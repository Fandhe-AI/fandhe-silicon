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

## 型の外からの試験（4/6）

`crates/core/tests/adapter_types.rs` は、公開のパスだけを使う別の crate の試験で、`#![deny(unreachable_patterns)]` のもとで `#[non_exhaustive]` の型に `_` の腕を置いた `match` がコンパイルできることも確かめる。

| 試験 | 確かめること |
| ---- | ------------ |
| `device_type_has_five_values` | `DeviceType` が 5 値で、`Debug` の表記が `Other`・`IntegratedGpu`・`DiscreteGpu`・`VirtualGpu`・`Cpu` |
| `device_type_stays_non_exhaustive` | 5 つの腕と `_` の腕を持つ `match` で、各値が自分の腕に入る |
| `power_preference_defaults_to_none` | 既定値が `None`。3 値が互いに違い、3 つの腕と `_` の腕を持つ `match` が通る |
| `options_default_has_no_conditions` | `Default` を持たない表示先の型でも `AdapterOptions` の既定値が作れ、3 欄が既定。代入して読み戻せ、型の引数を省くと表示先は `None` |
| `info_new_keeps_backend_and_type` | `BackendKind` 4 値 × `DeviceType` 5 値の 20 組で、`backend`・`device_type` は渡した値、ほかの 9 欄は `Unavailable(NoSource)` |
| `info_fields_hold_each_state` | 9 欄のそれぞれに `Known`・`Unavailable(NotExposed)`・`ReadFailed` を代入して読み戻せ、`clone` は元と等しく、1 欄だけ違う値とは等しくない |
| `feature_level_values` | `FeatureLevel` の既定値が `Core`。`Supported` と `Unsupported` は違い、`Unsupported` は中身が同じときだけ等しい |
| `info_value_and_reason_stay_non_exhaustive` | `InfoValue` と `UnavailableReason` が `_` の腕を要し、4 つの状態が互いに違う。`ReadFailed` は `op` と `detail` の両方が同じときだけ等しい |

### 確かめ方

```text
cargo test -p fandhe-silicon-core --test adapter_types
```

## 失敗と印の外からの試験（5/6）

`crates/core/tests/adapter_failure.rs` は、公開のパスだけを使う別の crate の試験。期待の文字列はリテラルで書く。

| 試験 | 確かめること |
| ---- | ------------ |
| `no_adapter_errors_are_device_unavailable` | `no_adapters_found`・`no_fallback_adapter` は `BackendKind` の 4 値、`no_compatible_adapter` は 2 値で、`DeviceUnavailable` の文字列の全文と `Display` の全文が一致する |
| `no_adapter_phrases_are_fixed_and_distinct` | 句の定数 3 つの値。互いに違い、どれもほかの句の前置きでない |
| `consumption_succeeds_once` | `commit` の後は印が立ち、2 度目の `try_begin` は `InvalidArgument` で、印は立ったまま |
| `dropped_attempt_does_not_consume` | 試みの最中のほかの `try_begin` は `InvalidArgument`。`commit` せずに落とすと印が戻り、もう一度 `try_begin` が通る |
| `markers_are_independent` | 片方の印を立てても、もう片方は立たず `try_begin` が通る |
| `only_one_thread_consumes` | 8 本のスレッドが同時に `try_begin` を呼ぶと、通るのは 1 つで、ほかの 7 つは `InvalidArgument`。印の型は `Send`・`Sync` |

### 確かめ方

```text
cargo test -p fandhe-silicon-core --test adapter_failure
```
