# バッファの置き場の口（TASK-1814）の所在と本リポの現状

バッファの置き場の値・置き場つきの確保の記述子・統合メモリの能力の鍵の所在と、本リポで観測できる事実を置く。
spec の本文は転記しない（[spec-confidentiality](../.claude/rules/spec-confidentiality.md)）。

## 記録の所在

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-1814。ポインタのみ）。内容・理由・経緯は本書に置かない。

## 値と記述子

`crates/core/src/memory/placement.rs`。公開のパスは `fandhe_silicon_core::memory`。

| `MemoryPlacement` の値 | 意味 | CPU から読み書き |
| ---------------------- | ---- | ---------------- |
| `CpuVisible` | CPU から読み書きできるメモリ | できる |
| `GpuOnly` | GPU だけが読み書きするメモリ | できない |
| `TileOnly` | メモリの裏付けを持たない。描画の添付のための値 | できない |
| `Unified` | CPU と GPU が、写しを挟まずに同じ確保を使うメモリ | できる |

`AllocationDescriptor` は、大きさ・用途・置き場を `new` で受け、write-combined の指定を `with_write_combined` で替える。欄は非公開で、読む口を持つ。

`validate_placement` は、次の組を `InvalidArgument` にする。大きさと、背後実装が扱う置き場かは見ない。

- `GpuOnly`・`TileOnly` と write-combined の指定
- `GpuOnly` と、`UPLOAD`・`DOWNLOAD`・`MAP_READ`・`MAP_WRITE` のどれかを含む用途

## 能力の鍵

`crates/core/src/memory/capability_key.rs`。

| 定数 | 鍵 | 問うこと |
| ---- | -- | -------- |
| `UNIFIED_MEMORY` | `cap:UNIFIED_MEMORY` | device が統合メモリか |
| `MANAGED_MEMORY_EXPLICIT_ONLY` | `cap:MANAGED_MEMORY_EXPLICIT_ONLY` | 明示に確保した managed のメモリだけを共有できる区分か |
| `MANAGED_MEMORY_SOFTWARE_COHERENT` | `cap:MANAGED_MEMORY_SOFTWARE_COHERENT` | 整合をソフトウェアが取る区分か |
| `MANAGED_MEMORY_HARDWARE_COHERENT` | `cap:MANAGED_MEMORY_HARDWARE_COHERENT` | 整合をハードウェアが取る区分か |
| `MANAGED_MEMORY_LIMITED` | `cap:MANAGED_MEMORY_LIMITED` | 共有に制限がある区分か |
| `MANAGED_MEMORY_KEYS` | 区分の 4 つをこの順に並べた一覧 | - |

`STRICT_WEBGPU_COMPLIANCE` の旗があるとき、5 つとも非対応（理由 `NotSupported`）になる。

## 試験

| ファイル | 確かめること |
| -------- | ------------ |
| `crates/core/tests/memory_placement.rs` | 記述子の値・組の検査・鍵の文字列と並び |
| `crates/core/tests/strict_gate.rs` | 旗の有無での鍵の答え |

## 確かめ方

```sh
cargo test -p fandhe-silicon-core --test memory_placement
cargo test -p fandhe-silicon-core --all-features --test strict_gate
```
