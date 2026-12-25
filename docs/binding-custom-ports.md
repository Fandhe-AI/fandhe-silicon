# 束縛の組・束縛の組の配置・パイプラインの配置を利用者の具体型へ戻す行の能力の問合せ（TASK-430）

束縛の組・束縛の組の配置・パイプラインの配置の `as_custom` に当たる 3 行を、能力の問合せの鍵と値として `crates/core` に置く。取り出しの関数・型・trait は無い。
private spec 側の記録に従う（ポインタのみ）。

## 所在

| 名前 | 役割 |
| ---- | ---- |
| `API_BIND_GROUP_AS_CUSTOM`・`API_BIND_GROUP_LAYOUT_AS_CUSTOM`・`API_PIPELINE_LAYOUT_AS_CUSTOM`・`NATIVE_PORT_NO_API`（`crates/core/src/capability.rs`） | 3 つの鍵と返す値 |
| `check_binding_custom_ports`（`crates/core/src/capability_rule.rs`。`test-support`） | 3 鍵の値の共通の検査 |
| `StubCaps`・`StubDevice` の返し（`crates/core/src/stub_device.rs`。`test-support`） | 試験用の device が 3 鍵に値を返す |

## 鍵と値

| 鍵 | 文字列 | 値 |
| -- | ------ | -- |
| `API_BIND_GROUP_AS_CUSTOM` | `api:wgpu/src/api/bind_group.rs:as_custom:23` | `NATIVE_PORT_NO_API`（段階 `Unsupported`・理由 `NoApi`・根拠なし） |
| `API_BIND_GROUP_LAYOUT_AS_CUSTOM` | `api:wgpu/src/api/bind_group_layout.rs:as_custom:26` | 同上 |
| `API_PIPELINE_LAYOUT_AS_CUSTOM` | `api:wgpu/src/api/pipeline_layout.rs:as_custom:21` | 同上 |

- 3 鍵は機能・downlevel・上限・形式の 4 つの鍵の一覧のどれにも入らない
- `check_binding_custom_ports(&D)` は、各鍵で `query` の段階が `Unsupported`、`query_ex` の値が `NATIVE_PORT_NO_API` と等しいことを照らす。違反は `CapabilityRuleViolation::CustomPortMismatch { feature, level, query }` を鍵ごとに全部集めて返す。鍵を知らない実装が返す `UNLISTED_FEATURE_QUERY`（理由 `UnknownFeature`）も違反になる
- 試験用の device は、`backend`・プロファイルによらず 3 鍵に同じ値を返す

```sh
cargo test -p fandhe-silicon-core --features test-support --test capability_binding_custom_ports
```

## Metal の返し

`metal_capability_of`（`crates/contract/src/backend_metal.rs`）が、表と捕捉の値を読まずに 3 鍵へ `NATIVE_PORT_NO_API` を返す。`query`・`query_ex` はこの関数を通るので、捕捉の失敗・probe の結果・プロファイル・feature によらない。

| 試験 | 確かめる中身 | `#[ignore]` |
| ---- | ------------ | ----------- |
| `binding_custom_ports_are_no_api_for_every_capture_and_probe` | 捕捉の値のすべてと probe の 3 通りで、表・probe・台帳の 3 つの関数が `NATIVE_PORT_NO_API` を返す | なし |
| `binding_custom_ports_are_outside_every_table_probe_and_ledger` | 4 つの表・probe の登録・台帳のどこにも無い | なし |
| `binding_custom_ports_are_no_api_over_the_device`（`crates/contract/tests/backend_metal_capability.rs`） | 開いた device で同じ値を返し、`check_binding_custom_ports` が `Ok` | あり |

```sh
cargo test -p fandhe-silicon-contract --features backend-metal --lib binding_custom_port
cargo test -p fandhe-silicon-contract --features backend-metal,test-support --test backend_metal_capability binding_custom_ports -- --ignored
```
