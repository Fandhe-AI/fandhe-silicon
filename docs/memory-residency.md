# メモリの常駐の口（TASK-1826）の所在と本リポの現状

メモリの常駐の能力を問い合わせる鍵 4 つと、device の記述子の対応する欄の所在と、本リポで観測できる事実を置く。
spec の本文は転記しない（[spec-confidentiality](../.claude/rules/spec-confidentiality.md)）。

## 記録の所在

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-1826。ポインタのみ）。内容・理由・経緯は本書に置かない。

## 鍵

`crates/core/src/memory/capability_key.rs`。公開のパスは `fandhe_silicon_core::memory`。

| 定数 | 鍵 | 問うこと |
| ---- | -- | -------- |
| `RESIDENCY_SET` | `cap:RESIDENCY_SET` | 常駐の集合を作り、投入に付けられるか |
| `RESIDENCY_LIMIT` | `cap:RESIDENCY_LIMIT` | 集合の中身の合計に上限を設定できるか |
| `RESIDENCY_PRIORITY` | `cap:RESIDENCY_PRIORITY` | バッファごとに優先度を設定できるか |
| `PAGEABLE_DEVICE_MEMORY` | `cap:PAGEABLE_DEVICE_MEMORY` | device のメモリを追い出してよいという指定で device を作れるか |
| `RESIDENCY_CAPABILITY_KEYS` | 上の 4 つをこの順に並べた一覧 | - |

- 鍵があることは、使えることを意味しない。値は能力の問合せの結果で決まる
- `STRICT_WEBGPU_COMPLIANCE` の旗があるとき、4 つとも非対応（理由 `NotSupported`）になる

## 記述子の欄

`DeviceDescriptor` の `pageable_device_memory`（既定は `false`）。`true` のとき、`check_requirements` が `PAGEABLE_DEVICE_MEMORY` を照らし、`S2` に届かなければ `CapabilityInsufficient` を返す。詳しくは [device-descriptor](device-descriptor.md)。

## 試験

| ファイル | 確かめること |
| -------- | ------------ |
| `crates/core/tests/residency_capability_keys.rs` | 鍵の文字列・並びと、ほかの一覧と重ならないこと |
| `crates/core/tests/strict_gate.rs` | 旗の有無での答え |
| `crates/core/tests/device_descriptor_requirements.rs` | 欄の照らし |

## 確かめ方

```sh
cargo test -p fandhe-silicon-core --test residency_capability_keys
cargo test -p fandhe-silicon-core --test device_descriptor_requirements
cargo test -p fandhe-silicon-core --all-features --test strict_gate
```
