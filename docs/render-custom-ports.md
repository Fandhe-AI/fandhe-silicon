# 描画パイプラインと描画パスを利用者の具体型へ戻す行の能力の問合せ（TASK-867）

描画パイプラインと描画パスの `as_custom` に当たる 2 行を、能力の問合せの鍵と値として `crates/core` に置く。新しい関数・trait は足さない。
private spec 側の記録に従う（ポインタのみ）。

## 所在

| 名前 | 役割 | 確かめ方 |
| ---- | ---- | -------- |
| `API_RENDER_PIPELINE_AS_CUSTOM`・`API_RENDER_PASS_AS_CUSTOM`・`CUSTOM_PORT_AVAILABLE`（`crates/core/src/capability.rs`） | 2 つの鍵と返す値 | 下の試験 |
| `check_render_custom_ports`（`crates/core/src/capability_rule.rs`。`test-support`） | 2 鍵の値の共通の検査 | 下の試験 |
| `StubCaps`・`StubDevice` の返し（`crates/core/src/stub_device.rs`。`test-support`） | 試験用の device が 2 鍵に値を返す | 下の試験 |
| `metal_capability_of`（`crates/contract/src/backend_metal.rs`） | Metal が 2 鍵に値を返す分岐 | 下の「Metal の返し（2/4）」 |
| 試験の module `render_custom_port_tests`（`crates/contract/src/backend_metal.rs`） | device に触れない単体試験 | 下の「Metal の返し（2/4）」 |
| 試験の module `render_custom_port_device_tests`（`crates/contract/src/backend_metal.rs` の `imp` の中） | device の要る試験 | 下の「Metal の device の要る試験（3/4）」 |
| `crates/core/tests/capability_render_custom_ports.rs` | device に触れない統合テスト | 下の「確かめ方」 |
| `crates/contract/tests/backend_metal_render_custom_ports.rs` | 公開の口だけから呼ぶ契約テスト | 下の「公開の口だけから呼ぶ契約テスト（3/4）」 |

## 能力の問合せの鍵と値（1/4）

| 鍵 | 文字列 | 値 |
| -- | ------ | -- |
| `API_RENDER_PIPELINE_AS_CUSTOM` | `api:wgpu/src/api/render_pipeline.rs:as_custom:34` | `CUSTOM_PORT_AVAILABLE`（段階 `S2`・理由なし・根拠 `RuntimeApi`） |
| `API_RENDER_PASS_AS_CUSTOM` | `api:wgpu/src/api/render_pass.rs:as_custom:410` | 同上 |

2 鍵は機能・downlevel・上限・形式の 4 つの鍵の一覧のどれにも入らない。

### 共通の検査

- `check_render_custom_ports(&D)`: `D: Capabilities + ?Sized`
- 照らす条件: 各鍵で `query` の段階が `S2`、`query_ex` の値が `CUSTOM_PORT_AVAILABLE` と等しい
- 違反: `CapabilityRuleViolation::CustomPortMismatch { feature, level, query }` を鍵ごとに全部集めて返す。表に行が無く `S0` を返す実装も違反になる

### 試験用の device

プロファイル・所有形態によらず 2 鍵に `CUSTOM_PORT_AVAILABLE` を返し、`check_render_custom_ports` を通す。既存の `check_custom_ports` の結果は変わらない。

### 試験と確かめ方

試験は、鍵の文字列と値、鍵の一覧との無関係、共通の規則 `check_query`・`check_query_ex`、試験用の device の全プロファイル・所有形態での `Ok`、行の欠落・`Unsupported`・理由違い・根拠違い・`query` と `query_ex` の食い違い・`query` だけの実装の拒否を確かめる。

```sh
cargo test -p fandhe-silicon-core --features test-support --test capability_render_custom_ports
```

## Metal の返し（2/4）

`metal_capability_of` の `API_DEVICE_AS_CUSTOM`・`API_DEVICE_FROM_CUSTOM` の分岐の隣に、2 鍵のとき `CUSTOM_PORT_AVAILABLE` を返す分岐を置く。表と捕捉の値を読まず、捕捉・probe・プロファイル・feature `graphics` の有無によらない固定の値になる。`metal_capability_with_probe`・`metal_capability_with_ledger`・`query`・`query_ex` はこの関数を通るので、どの経路でも同じ値になる。

| 試験 | 確かめる中身 | cfg |
| ---- | ------------ | --- |
| `render_custom_ports_return_the_fixed_value_for_every_capture_and_probe` | 捕捉の値のすべてと probe の 3 通りで、3 つの関数が `CUSTOM_PORT_AVAILABLE` を返す | なし |
| `render_custom_ports_are_outside_every_key_list_table_probe_and_ledger` | 4 つの鍵の一覧・3 つの表・probe の登録・台帳のどこにも無く、ほかの口の鍵と違う | なし |
| `render_custom_ports_pass_the_common_check` | `check_render_custom_ports` と `check_custom_ports` が全組で `Ok` | `test-support` |
| `other_keys_keep_their_values` | custom の 3 鍵・WebGPU の 2 鍵・鍵の一覧の各鍵の値が変わらない | なし |
| `user_device_finds_its_pipeline_by_handle_ids` | 利用者の device を `as_custom` で戻し、`PipelineHandle` の識別で自分の表を引ける。device の識別が違う handle・表に無い識別は引けない。別の型には `None` | なし |
| `user_device_finds_its_render_pass_by_encoder_ids` | 同じことを `RenderEncoder` の識別で確かめる | `graphics` |

```sh
cargo test -p fandhe-silicon-contract --features backend-metal,test-support --lib render_custom_port_tests
cargo test -p fandhe-silicon-contract --features backend-metal,test-support,graphics --lib render_custom_port_tests
```

## Metal の device の要る試験（3/4）

`crates/contract/src/backend_metal.rs` の `imp` の中の `render_custom_port_device_tests` にある（macOS でだけビルドされ、`graphics` と `test-support` が要る）。すべて `#[ignore]` 付きで、`make verify` では流れない。利用者の device は、内側に試験用の device を持つ型で、device の識別を `__backend_next_device_id` から取る。

| 試験 | 開く device | 確かめること | `#[ignore]` |
| ---- | ----------- | ------------ | ----------- |
| `render_custom_ports_return_the_fixed_value_over_the_device` | `ProductIndependent`（`ComputeOnly`・`Graphics`） | 2 つの鍵の `query_ex` が `CUSTOM_PORT_AVAILABLE`、`query` が同じ段階、`check_render_custom_ports` が `Ok` | あり |
| `metal_pipeline_handles_are_not_found_in_a_user_table` | `ProductIndependent`（`Graphics`） | Metal が作った `PipelineHandle` の device の識別が利用者のものと違い、同じ識別の項目があっても利用者の表から引けない。利用者が作った handle は引ける。`as_custom` は Metal の device で `MetalDevice` に `Some`・利用者の型に `None`、利用者の device で利用者の型に `Some`・`MetalDevice` に `None` | あり |
| `metal_render_encoders_are_not_found_in_a_user_table` | `ProductIndependent`（`Graphics`） | 描画先から作った `RenderEncoder` について、同じことを確かめる | あり |
| `render_custom_port_queries_do_not_change_with_device_state` | `ProductIndependent`（`Graphics`） | 確保・描画先の作成・パイプラインの作成・記録先の作成の前後で、2 つの鍵の値と `generation()` が同じ | あり |

```sh
cargo test -p fandhe-silicon-contract --features backend-metal,test-support,graphics --lib render_custom_port_device_tests -- --ignored
```

## 公開の口だけから呼ぶ契約テスト（3/4）

`crates/contract/tests/backend_metal_render_custom_ports.rs` にある。`required-features` は `backend-metal`・`test-support`・`graphics` で、macOS でだけビルドされる。すべて `#[ignore]` 付きで、`make verify` では流れない。`MetalDeviceProvider::request`・`Device`・`GraphicsOps`・`check_render_custom_ports`・`as_custom` の公開の口だけを使い、`backend_metal` の中の型は使わない。利用者の device は、内側に試験用の device を持つ `UserDevice` で、`Device` の必須のメソッドを内側へ委ね、device の識別は `__backend_next_device_id` から取る。

| 試験 | 開く device | 確かめること | `#[ignore]` |
| ---- | ----------- | ------------ | ----------- |
| `render_custom_ports_return_the_fixed_value_over_the_public_api` | `ProductIndependent`（`ComputeOnly`・`Graphics`） | 2 つの鍵の `query_ex` が決めた値、`query` が同じ段階、`check_render_custom_ports` が `Ok` | あり |
| `metal_pipeline_handles_are_not_found_in_a_user_table_over_the_public_api` | `ProductIndependent`（`Graphics`） | Metal が作った `PipelineHandle` は利用者の表から引けず、利用者が作った handle は引ける。`as_custom` は利用者の型と試験用の device の型で期待どおり | あり |
| `metal_render_encoders_are_not_found_in_a_user_table_over_the_public_api` | `ProductIndependent`（`Graphics`） | `RenderEncoder` について同じことを確かめる | あり |
| `render_custom_port_queries_do_not_change_with_device_state_over_the_public_api` | `ProductIndependent`（`Graphics`） | device の状態を変える操作の前後で、2 つの鍵の値と `generation()` が同じ | あり |

```sh
cargo test -p fandhe-silicon-contract --features backend-metal,test-support,graphics --test backend_metal_render_custom_ports -- --ignored
```
