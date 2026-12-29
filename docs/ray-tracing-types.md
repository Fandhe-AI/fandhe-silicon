# 加速構造の型の所在（TASK-684）

## 所在

| 項目 | 内容 |
| ---- | ---- |
| 実装 | `crates/core/src/ray_tracing.rs` |
| 公開のパス | `fandhe_silicon_core::ray_tracing::{BlasHandle, AccelerationStructureVertexFormat}` |
| feature の条件 | 条件なし |

## 型の動き

- `BlasHandle` は世代・識別子・device の識別子を持つ不透明な handle で、`Clone`・`Copy` を持たない。欄は非公開で、背後実装向けの `__backend_new` は値を検査しない。
- `AccelerationStructureVertexFormat` は 6 値で `#[non_exhaustive]`。外の crate の `match` には `_` の腕が要る。

| 値 | `byte_size` | `component_byte_size` | `is_extended` |
| ---- | ---- | ---- | ---- |
| `Float32x3` | 12 | 4 | `false` |
| `Float32x2` | 8 | 4 | `true` |
| `Float16x2` | 4 | 2 | `true` |
| `Float16x4` | 8 | 2 | `true` |
| `Snorm16x2` | 4 | 2 | `true` |
| `Snorm16x4` | 8 | 2 | `true` |

## 試験

| ファイル | 内容 |
| -------- | ---- |
| `crates/core/src/ray_tracing.rs`（doctest） | handle の往復・構造体式と `clone` と渡した後の使用の拒否・`match` の網羅・関数の値の例 |
| `crates/core/tests/ray_tracing_handle_types.rs` | handle の 3 つの値・6 値の全部のバイト長・成分のバイト長・`is_extended` |

## 確かめ方

```sh
cargo test -p fandhe-silicon-core --test ray_tracing_handle_types
make doctest-error-code-check
make verify
```
