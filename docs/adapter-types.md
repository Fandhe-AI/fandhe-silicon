# adapter の選択・情報の型（TASK-1408）

## 所在

- 実装: `crates/core/src/adapter.rs`
- 公開のパス: `fandhe_silicon_core::adapter`（feature の条件なし）
- 型: `PowerPreference`・`NoSurface`・`AdapterOptions`・`DeviceType`・`FeatureLevel`・`FeatureLevelSupport`・`UnavailableReason`・`InfoValue`・`AdapterInfo`
- 失敗の句の定数: `NO_ADAPTERS_FOUND`・`NO_FALLBACK_ADAPTER`・`NO_COMPATIBLE_ADAPTER`・`NO_FEATURE_LEVEL_ADAPTER`・`NO_PREFERRED_ADAPTER`・`ADAPTER_ALREADY_CONSUMED`
- 失敗を作る関数: `no_adapters_found`・`no_fallback_adapter`・`no_compatible_adapter`・`no_feature_level_adapter`・`no_preferred_adapter`
- 種別を判定する関数: `DeviceType::from_unified_memory`・`DeviceType::from_physical_device_type`・`DeviceType::from_integrated_attribute`
- 段階の対応を答える関数: `feature_level_support`（device の側は `Device::feature_level_support`）
- 消費済みの印: `AdapterConsumption`・`ConsumptionAttempt`
- LUID の型（TASK-2129）: `AdapterLuid`（[contract-interop-types](contract-interop-types.md)）
- 頁が参照する、ほかの module の型: `ContractError`・`UnsupportedReason`（`crates/core/src/error.rs`、公開のパスは `fandhe_silicon_core::error`）、`BackendKind`（`crates/core/src/capability.rs`）

## 型（2/6）

| 型 | 値・欄 | derive・`Default` | 作り方 |
| -- | ------ | ----------------- | ------ |
| `PowerPreference` | `None`・`LowPower`・`HighPerformance` | `Debug`・`Clone`・`Copy`・`PartialEq`・`Eq`・`Hash`・`Default`（`None`） | 値をそのまま書く |
| `NoSurface` | 値なし | `Debug`・`Clone`・`Copy`・`PartialEq`・`Eq`・`Hash`。`Default` なし | 値を作れない |
| `AdapterOptions<S = NoSurface>` | `power_preference`・`force_fallback_adapter`・`compatible_surface: Option<S>`・`feature_level: FeatureLevel` | `Debug`・`Clone`・`PartialEq`・`Eq`。`Default` は手書きで `S` に `Default` を求めない（既定は `None`・`false`・`None`・`Core`） | `default()` の後に欄へ代入する。構造体の式では作れない |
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
| `NO_FEATURE_LEVEL_ADAPTER` | `no adapter supporting the feature level` | `no_feature_level_adapter(backend)` | `DeviceUnavailable` |
| `NO_PREFERRED_ADAPTER` | `no adapter matching the power preference` | `no_preferred_adapter(backend)` | `DeviceUnavailable` |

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
| `info_new_keeps_backend_and_type` | `BackendKind` 5 値 × `DeviceType` 5 値の 25 組で、`backend`・`device_type` は渡した値、ほかの 9 欄は `Unavailable(NoSource)` |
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
| `no_adapter_errors_are_device_unavailable` | `no_adapters_found`・`no_fallback_adapter`・`no_compatible_adapter` は `BackendKind` の 5 値で、`DeviceUnavailable` の文字列の全文と `Display` の全文が一致する |
| `no_adapter_phrases_are_fixed_and_distinct` | 句の定数 3 つの値。互いに違い、どれもほかの句の前置きでない |
| `consumption_succeeds_once` | `commit` の後は印が立ち、2 度目の `try_begin` は `InvalidArgument` で、印は立ったまま |
| `dropped_attempt_does_not_consume` | 試みの最中のほかの `try_begin` は `InvalidArgument`。`commit` せずに落とすと印が戻り、もう一度 `try_begin` が通る |
| `markers_are_independent` | 片方の印を立てても、もう片方は立たず `try_begin` が通る |
| `only_one_thread_consumes` | 8 本のスレッドが同時に `try_begin` を呼ぶと、通るのは 1 つで、ほかの 7 つは `InvalidArgument`。印の型は `Send`・`Sync` |

### 確かめ方

```text
cargo test -p fandhe-silicon-core --test adapter_failure
```

## 完了の条件の確かめ（6/6）

TASK-1408 の 2/6〜5/6 の squash が足したものを、base `7222b91533a0b31e67ba6770962d34b7e380130e` で引いた出力を置く。

### 型・関数・定数・試験の名前の件数

公開の項目は `git grep -nE '^ *pub (const )?(fn|struct|enum|const) <名前>\b' <base> -- crates/core/src/adapter.rs` で引いた（`パス:行`）。`new` は 2 つの型に 1 つずつあり、2 行出る。試験の関数は `git grep -cwE 'fn <名前>' <base> -- <ファイル>` の件数を引き、各 1 件だったものは「（各 1）:」に続けて名前を中黒区切りで並べた。補助の関数は載せていない。

```text
crates/core/src/adapter.rs:14 PowerPreference
crates/core/src/adapter.rs:26 NoSurface
crates/core/src/adapter.rs:58 AdapterOptions
crates/core/src/adapter.rs:81 DeviceType
crates/core/src/adapter.rs:97 FeatureLevel
crates/core/src/adapter.rs:108 FeatureLevelSupport
crates/core/src/adapter.rs:118 UnavailableReason
crates/core/src/adapter.rs:128 InfoValue
crates/core/src/adapter.rs:171 AdapterInfo
crates/core/src/adapter.rs:291 AdapterConsumption
crates/core/src/adapter.rs:336 ConsumptionAttempt
crates/core/src/adapter.rs:218 NO_ADAPTERS_FOUND
crates/core/src/adapter.rs:220 NO_FALLBACK_ADAPTER
crates/core/src/adapter.rs:222 NO_COMPATIBLE_ADAPTER
crates/core/src/adapter.rs:224 ADAPTER_ALREADY_CONSUMED
crates/core/src/adapter.rs:243 no_adapters_found
crates/core/src/adapter.rs:249 no_fallback_adapter
crates/core/src/adapter.rs:255 no_compatible_adapter
crates/core/src/adapter.rs:199 new
crates/core/src/adapter.rs:298 new
crates/core/src/adapter.rs:306 is_consumed
crates/core/src/adapter.rs:315 try_begin
crates/core/src/adapter.rs:343 commit
```

`tests/adapter_types.rs`（各 1）: `device_type_has_five_values`・`device_type_stays_non_exhaustive`・`power_preference_defaults_to_none`・`options_default_has_no_conditions`・`info_new_keeps_backend_and_type`・`info_fields_hold_each_state`・`feature_level_values`・`info_value_and_reason_stay_non_exhaustive`

`tests/adapter_failure.rs`（各 1）: `no_adapter_errors_are_device_unavailable`・`no_adapter_phrases_are_fixed_and_distinct`・`consumption_succeeds_once`・`dropped_attempt_does_not_consume`・`markers_are_independent`・`only_one_thread_consumes`

`adapter.rs` の単体試験（`#[test]` の付いた 5 本、各 1）: `new_fills_nine_fields_with_no_source`・`adapter_failures_carry_phrase_and_backend`・`default_options_have_no_surface`・`dropped_attempt_restores_marker`・`marker_is_set_during_attempt`

### 試験の件数

```text
cargo test -p fandhe-silicon-core --test adapter_types
test result: ok. 8 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out
cargo test -p fandhe-silicon-core --test adapter_failure
test result: ok. 6 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out
cargo test -p fandhe-silicon-core --lib adapter
test result: ok. 5 passed; 0 failed; 0 ignored; 0 measured; 491 filtered out
cargo test -p fandhe-silicon-core --doc adapter
test result: ok. 4 passed; 0 failed; 0 ignored; 0 measured; 249 filtered out
test result: ok. 2 passed; 0 failed; 0 ignored; 0 measured; 108 filtered out
```

`--doc` は 2 回の実行の結果が出る。

### `#[ignore]` の数

行頭の属性の行だけを数える（`git grep -cE '^\s*#\[ignore' <base> -- <ファイル>`）。対象の 3 ファイル（`crates/core/src/adapter.rs`・`crates/core/tests/adapter_types.rs`・`crates/core/tests/adapter_failure.rs`）はどれも 0。

### 依存と unsafe の差

各段の squash の差で測る。依存は `Cargo.lock`・`deps-approved.toml`・`Cargo.toml`・`crates/core/Cargo.toml` の差の行数。unsafe は `crates` の変更行のうち `unsafe` を含む行数。`#[ignore]` は変更行のうち行頭の属性の行数。

| 段 | squash | 依存の差 | unsafe の差 | `#[ignore]` の増減 |
| -- | ------ | -------- | ----------- | ------------------ |
| 2/6 | `830efc6e` | 0 | 0 | 0 |
| 3/6 | `c70b051d` | 0 | 0 | 0 |
| 4/6 | `42b45c15` | 0 | 0 | 0 |
| 5/6 | `247b05f9` | 0 | 0 | 0 |

### CI の run

5/6 のマージ（`247b05f9fb4c22b54847e14b816c82cc60884850`）を祖先に持つ main の push の run は `50261413180`（`ci.yml`・success。head は `2335c8ca7df126daaba693b1db54b5d2fded7e65`）。

## 段階の欄と失敗の句の試験（7/8）

| 試験 | ファイル | 確かめること |
| ---- | -------- | ------------ |
| `options_default_asks_for_core_level` | `crates/core/tests/adapter_types.rs` | `AdapterOptions::default()` の段階は `Core`。段階を `Compatibility` に替えた値は、ほかの 3 欄が既定のままで、既定の値と等しくならない |
| `level_and_preference_errors_are_device_unavailable` | `crates/core/tests/adapter_failure.rs` | `no_feature_level_adapter`・`no_preferred_adapter` は `BackendKind` の 5 値の 10 組で、`DeviceUnavailable` の文字列の全文と `Display` の全文が一致する |
| `all_adapter_phrases_are_distinct` | `crates/core/tests/adapter_failure.rs` | 定数 `NO_FEATURE_LEVEL_ADAPTER`・`NO_PREFERRED_ADAPTER` の値。候補が無いときの句の定数 5 つは、どれもほかの句の前置きでない |

### 確かめ方

```text
cargo test -p fandhe-silicon-core --test adapter_types
cargo test -p fandhe-silicon-core --test adapter_failure
```

## 種別の判定（8/8）

| 関数 | 受ける値 | 返す値 |
| ---- | -------- | ------ |
| `DeviceType::from_unified_memory` | `Option<bool>` | `Some(true)` は `IntegratedGpu`、`Some(false)` は `DiscreteGpu`、`None` は `Other` |
| `DeviceType::from_physical_device_type` | `i32` | 1 は `IntegratedGpu`、2 は `DiscreteGpu`、3 は `VirtualGpu`、4 は `Cpu`、ほかの値は `Other` |
| `DeviceType::from_integrated_attribute` | 呼び出しの名前 `op` と `Result<i32, String>` | `Ok(1)` は `Ok(IntegratedGpu)`、`Ok(0)` は `Ok(DiscreteGpu)`。ほかの数は `DeviceUnavailable`（`<op>: unexpected value`）、`Err` は `DeviceUnavailable`（`<op>: <Err の文字列>`） |

| 試験（`crates/core/tests/adapter_types.rs`） | 確かめること |
| ---- | ------------ |
| `unified_memory_decides_type` | 3 つの入力のそれぞれが表の値になる |
| `physical_device_type_maps_known_values` | 0〜4 が表の値になり、`i32::MIN`・-1・5・1000000・`i32::MAX` は `Other` |
| `integrated_attribute_accepts_zero_and_one` | `Ok(1)`・`Ok(0)` が表の値になる |
| `integrated_attribute_failure_is_device_unavailable` | `Ok` の `i32::MIN`・-1・2・`i32::MAX` と `Err` は `DeviceUnavailable` で、文字列の全文が一致する |

### 確かめ方

```text
cargo test -p fandhe-silicon-core --test adapter_types
cargo test -p fandhe-silicon-core --doc adapter
```

## 段階の問合せ（9/9）

`feature_level_support(backend, level)` は `FeatureLevelSupport` を返す `const fn` で、失敗せず、device に触れない。
`Device::feature_level_support(level)` の既定は、`backend()` をこの関数に渡した値を返す。
`__backend_scoped` の包みと `ValidationLayer` は、中の device の値をそのまま返す。

| `BackendKind` | `FeatureLevel::Core` | `FeatureLevel::Compatibility` |
| ------------- | -------------------- | ----------------------------- |
| `Metal`・`Vulkan`・`Cuda` | `Supported` | `Unsupported(RequiresBackend { backend: Gl })` |
| `Dx12Compute`・`Gl`（GL と GLES） | `Unsupported(NotSupported)` | `Unsupported(NotSupported)` |

| 試験（`crates/core/tests/feature_level_support.rs`） | 確かめること |
| ---- | ------------ |
| `level_support_follows_the_backend_kind` | 5 つの種類と 2 つの段階の 10 組で、関数の値が表と一致する |
| `device_default_answers_by_its_backend_kind` | 同じ 10 組で、`Box<dyn Device>` に入れた `StubDevice` の値が表と一致する |

### 確かめ方

```text
cargo test -p fandhe-silicon-core --features test-support --test feature_level_support
cargo test -p fandhe-silicon-core --doc adapter
```
