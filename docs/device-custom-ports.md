# 利用者が実装した device を具体型へ戻す口（TASK-2929）

`crates/core` の `Device` の supertrait と、`&dyn Device` から実装した型へ戻す関数 `as_custom` の所在と動きをまとめる。
private spec 側の記録に従う（ポインタのみ）。

## 所在

| 名前 | 役割 | 確かめ方 |
| ---- | ---- | -------- |
| `Device: Capabilities + Any`（`crates/core/src/device.rs`） | 利用者も実装できる trait。実装する型は `'static` | 下の試験 |
| `as_custom`（同上） | `&dyn Device` の具体型が `T` なら `Some(&T)`、違えば `None`。`unsafe` なし | doctest と `crates/core/tests/device_as_custom.rs` |
| `crates/upper/tests/custom_device_ports.rs` | 利用者の型を `UpperDevice::new` へ渡せることを確かめる | 下の「確かめ方」 |

## 動き

- 型の照合は `core::any::Any` の `downcast_ref` だけで行う。`Box<dyn Device>` は `&*boxed` で渡す。
- `Device` は閉じていない。利用者の値をそのまま `run_f32_probe` と `UpperDevice::new` へ渡せる。
- 拡張の口を上書きしない型の既定の返し:
    - `fault::inject(device.fault_hooks(), ..)` は `UnsupportedExtensionDefault { op: "fault_hooks" }`
    - `run_f32_probe` は `Unsupported { op, .. }`

## 試験

| 試験 | feature | 確かめること |
| ---- | ------- | ------------ |
| `device_as_custom.rs` の型の一致・不一致・`Box`・同じ型の 2 値 | なし | `Some` と `None` の返し分け |
| 同 `StubDevice` の戻し | `test-support` | `StubDevice` は自分の型だけに `Some` |
| 同 `fault_hooks` の既定 | `fault-injection` | 上の既定の返し |
| 同 `run_f32_probe` への受け渡し | `native-blocking-wait` | `Unsupported` |
| `custom_device_ports.rs` | なし・`native-blocking-wait` | queue・バッファの包み・`wait_blocking` が通る |

## 確かめ方

```sh
cargo test -p fandhe-silicon-core --test device_as_custom
cargo test -p fandhe-silicon-core --features test-support,fault-injection,native-blocking-wait --test device_as_custom
cargo test -p fandhe-silicon-upper --test custom_device_ports
cargo test -p fandhe-silicon-upper --features native-blocking-wait --test custom_device_ports
```

## 能力の問合せの鍵と値（2/6）

`crates/core/src/capability.rs` に 3 つの鍵と 2 つの値を置く。3 つの鍵は `FEATURE_QUERY_KEYS`・`DOWNLEVEL_QUERY_KEYS`・`LIMIT_QUERY_KEYS`・`TEXTURE_FORMAT_QUERY_KEYS` のどれにも入れない（試験が確かめる）。

| 名前 | 種類 | 値 |
| ---- | ---- | -- |
| `API_DEVICE_AS_CUSTOM` | 鍵 | `api:wgpu/src/api/device.rs:as_custom:40` |
| `API_DEVICE_FROM_CUSTOM` | 鍵 | `api:wgpu/src/api/device.rs:from_custom:46` |
| `API_INSTANCE_FROM_CORE` | 鍵 | `api:wgpu/src/api/instance.rs:from_core:419` |
| `CUSTOM_PORT_AVAILABLE` | 値 | 段階 `S2`・理由なし・根拠 `RuntimeApi` |
| `CORE_PORT_UNSUPPORTED` | 値 | 段階 `Unsupported`・理由 `NoApi`・根拠なし |

### 共通の検査

- `check_custom_ports`（`capability_rule`・feature `test-support`）は、device の 2 つの鍵に `CUSTOM_PORT_AVAILABLE`、`API_INSTANCE_FROM_CORE` に `CORE_PORT_UNSUPPORTED` を `query` と `query_ex` の両方で求める。
- 違反は鍵ごとに `CapabilityRuleViolation::CustomPortMismatch { feature, level, query }` として全部集めて返す。

### 試験用の device

`StubDevice` は 3 つの鍵に上の値を返し、プロファイルと所有形態によらず `check_custom_ports` を通す。

### 試験と確かめ方

`crates/core/tests/capability_custom_ports.rs`（`test-support`）が、鍵と値の等号、鍵の一覧の外にあること、表と試験用の device での合格、行の欠落・理由違い・根拠違い・段階の食い違い・`query` だけの実装の拒否を確かめる。

```sh
cargo test -p fandhe-silicon-core --features test-support --test capability_custom_ports
```

## Metal の返し（3/6）

`crates/contract/src/backend_metal.rs` の `metal_capability_of` が、WebGPU の口の分岐の直後、表と捕捉の値を引く前に 3 つの鍵を返す。`graphics` の有無・捕捉の値・probe の結果・台帳によらず値は同じで、`query`・`query_ex` はこの関数を通る（`metal_capability_with_probe`・`metal_capability_with_ledger` を経ても変わらない）。

| 鍵 | 返す値 |
| -- | ------ |
| `API_DEVICE_AS_CUSTOM`・`API_DEVICE_FROM_CUSTOM` | `CUSTOM_PORT_AVAILABLE` |
| `API_INSTANCE_FROM_CORE` | `CORE_PORT_UNSUPPORTED` |

試験は `custom_port_tests`（device に触れない。どの OS でも流れる）。

| 試験 | feature | 確かめること |
| ---- | ------- | ------------ |
| `custom_ports_return_the_fixed_value_for_every_capture_and_probe` | なし | 全捕捉・全 probe・台帳で値が固定 |
| `custom_ports_are_outside_every_key_list_table_probe_and_ledger` | なし | 鍵の一覧・3 つの表・probe の登録・台帳のどれにも無い |
| `custom_ports_pass_the_common_check` | `test-support` | `check_custom_ports` と `check_query` が通る |
| `other_keys_keep_their_values` | なし・`graphics` | ほかの鍵の値が変わらない |

```sh
cargo test -p fandhe-silicon-contract --features backend-metal,test-support --lib custom_port_tests
```

## Metal の device の要る試験（4/6）

`crates/contract/src/backend_metal.rs` の `imp` の中の `custom_port_device_tests` にある（macOS でだけビルドされる）。すべて `#[ignore]` 付きで、`make verify` では流れない。

| 試験 | 開く device | 確かめること | `#[ignore]` |
| ---- | ----------- | ------------ | ----------- |
| `custom_ports_return_the_fixed_value_over_the_device` | `ProductIndependent`（`ComputeOnly`、`graphics` 有効なら `Graphics` も） | 3 つの鍵の `query_ex` が決めた値、`query` が同じ段階 | あり |
| `metal_devices_return_only_to_their_own_type` | `ProductIndependent`・`Shared`（`ComputeOnly`） | `as_custom` が作った型にだけ `Some`、もう一方の Metal の型と利用者の型は `None` | あり |
| `a_user_device_returns_to_its_own_type` | `ProductIndependent`（`ComputeOnly`） | 利用者が実装した device は自分の型に `Some`（値を保つ）、Metal の型は `None`。Metal の device は利用者の型に `None` | あり |
| `custom_port_queries_do_not_change_with_device_state` | `ProductIndependent`（`ComputeOnly`） | 確保・書き込み・空の投入の前後で、3 つの鍵の値と `generation()` が同じ | あり |

```sh
cargo test -p fandhe-silicon-contract --features backend-metal --lib custom_port_device_tests -- --ignored
```

## 公開の口だけから呼ぶ契約テスト（5/6）

`crates/contract/tests/backend_metal_custom_ports.rs` にある。`required-features` は `backend-metal` と `test-support` で、macOS でだけビルドされる。すべて `#[ignore]` 付きで、`make verify` では流れない。`MetalDeviceProvider::request`・`Device`・`check_custom_ports`・`as_custom` の公開の口だけを使い、`backend_metal` の中の型は使わない。利用者の device は、内側に試験用の device を持つ `UserDevice` で、`Device` の必須のメソッドを内側へ委ねる。

| 試験 | 開く device | 確かめること | `#[ignore]` |
| ---- | ----------- | ------------ | ----------- |
| `custom_ports_return_the_fixed_value_over_the_public_api` | `ProductIndependent`（`ComputeOnly`） | 3 つの鍵の `query_ex` が決めた値、`query` が同じ段階、`check_custom_ports` が `Ok` | あり |
| `metal_device_does_not_return_to_a_user_type` | `ProductIndependent`（`ComputeOnly`） | `as_custom` が利用者の型と試験用の device の型に `None` | あり |
| `a_user_device_returns_to_its_own_type` | `ProductIndependent`（`ComputeOnly`） | 利用者の device は自分の型に `Some`、Metal の device は利用者の型に `None` | あり |
| `custom_ports_are_absent_from_every_query_list` | `ProductIndependent`（`ComputeOnly`） | `query_list` の 4 つの識別のどの行にも 3 つの鍵が無い | あり |

```sh
cargo test -p fandhe-silicon-contract --features backend-metal,test-support --test backend_metal_custom_ports -- --ignored
```
