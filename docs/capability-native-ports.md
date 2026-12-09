# ネイティブの物を受け渡す 5 つの行の能力の問合せ（TASK-198）

`crates/core` の能力の問合せの鍵と値、共通の検査、試験用の device の返しの所在と動きをまとめる。
private spec 側の記録に従う（ポインタのみ）。

## 能力の問合せの鍵と値（1/7）

| 名前（`crates/core/src/capability.rs`） | 種類 | 値 |
| ---- | ---- | ---- |
| `API_INSTANCE_FROM_HAL` | 鍵 | `api:wgpu/src/api/instance.rs:from_hal:335` |
| `API_INSTANCE_AS_HAL` | 鍵 | `api:wgpu/src/api/instance.rs:as_hal:372` |
| `API_DEVICE_AS_HAL` | 鍵 | `api:wgpu/src/api/device.rs:as_hal:668` |
| `API_DEVICE_CREATE_TEXTURE_FROM_HAL` | 鍵 | `api:wgpu/src/api/device.rs:create_texture_from_hal:341` |
| `API_DEVICE_CREATE_BUFFER_FROM_HAL` | 鍵 | `api:wgpu/src/api/device.rs:create_buffer_from_hal:463` |
| `NATIVE_PORT_AVAILABLE` | 値 | 段階 `S2`・理由なし・根拠 `RuntimeApi` |
| `NATIVE_PORT_NO_API` | 値 | `Unsupported`・理由 `NoApi`・根拠なし |
| `NATIVE_PORT_NOT_BUILT` | 値 | `Unsupported`・理由 `NotSupported`・根拠なし |

5 つの鍵は、鍵の一覧（`FEATURE_QUERY_KEYS`・`DOWNLEVEL_QUERY_KEYS`・`LIMIT_QUERY_KEYS`・`TEXTURE_FORMAT_QUERY_KEYS`）に入れない。

## 共通の検査

`check_native_ports(device, rows)`（`crates/core/src/capability_rule.rs`、feature `test-support`）。

- 引数: `&D`（`D: Capabilities + ?Sized`）と、鍵と値の組の列。
- 照らす条件: 行ごとに `query` の段階が値の段階と等しく、`query_ex` の値が値と等しい。
- 戻り値: 違反が無ければ `Ok(())`。違反は行の順に全部集め、変種 `NativePortMismatch { feature, level, query }` で返す。空の列は `Ok(())`。

## 試験用の device の返し

| 鍵 | 返す値 |
| ---- | ---- |
| `API_INSTANCE_FROM_HAL`・`API_INSTANCE_AS_HAL` | `NATIVE_PORT_NO_API` |
| `API_DEVICE_AS_HAL`・`API_DEVICE_CREATE_TEXTURE_FROM_HAL`・`API_DEVICE_CREATE_BUFFER_FROM_HAL` | `NATIVE_PORT_NOT_BUILT` |

## 試験と確かめ方

`crates/core/tests/capability_native_ports.rs`（device 不要）が、値の等号、鍵の重複と一覧との非一致、検査の合格、行の欠落・理由違い・根拠違い・`query` と `query_ex` の食い違い・`query` だけの実装の拒否を確かめる。

```sh
cargo test -p fandhe-silicon-core --features test-support --test capability_native_ports
```
