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
