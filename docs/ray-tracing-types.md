# 加速構造の型の所在（TASK-684）

## 所在

| 項目 | 内容 |
| ---- | ---- |
| 実装 | `crates/core/src/ray_tracing.rs`・`crates/core/src/ray_tracing/compaction.rs` |
| 公開のパス | `fandhe_silicon_core::ray_tracing::{BlasHandle, AccelerationStructureVertexFormat, Tlas, TlasInstance, BlasCompaction}` |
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

- `TlasInstance` は BLAS の識別（世代・識別子・device の識別子）の写しを持ち、BLAS を所有しない。`new` で作り、`set_blas` で差し替える。`Clone`・`PartialEq` を持つ。
- `Tlas` は識別と槽の並びを持ち、`Clone`・`Copy` を持たない。欄は非公開で、背後実装向けの `__backend_new` は空の槽を `max_instances` 個並べる。上限は呼ぶ側が先に照らす。槽の中身は照らさない。
- `__backend_new` は槽を確保できないとき `ContractError::AllocationFailed` を返す。

| 操作 | 返すもの | `lowest_unmodified` |
| ---- | ---- | ---- |
| `get` | 全部の槽 | 変えない |
| `get_mut_slice(range)` | 始まり ≤ 終わり ≤ 槽の数なら `Some`、ほかは `None` | `Some` なら、いまの値と `range.end` の大きい方（空の範囲も同じ） |
| `get_mut_single(index)` | `index` が槽の数より小さければ `Some`、ほかは `None` | `Some` なら、いまの値と `index + 1` の大きい方 |
| `lowest_unmodified` | `u32` の値。最初は 0 で、下がらない | 変えない |

`None` のときは、槽も値も変えない。

- `BlasCompaction<C>` は BLAS 1 つの圧縮の準備の状態を持つ。状態の列挙は非公開で、callback `C` は呼ばずに返す。`Clone`・`Copy` を持たない。`Default` は `new` と同じ。

| 操作 | 動き |
| ---- | ---- |
| `new` / `from_compaction` | 準備していない状態 / 圧縮で作った状態で始める |
| `begin(build, allowed, callback)` | 準備していない状態で、`build` が `Some`、`allowed` が `true` のときだけ準備中にする。ほかは `ContractError::InvalidArgument` と callback を返し、状態を変えない |
| `finish(build, size)` | 準備中で `build` が同じときだけ進み、callback と成否を返す。`size` が 0 でない `Some` なら `true` で `is_ready` が `true` の状態に、ほかは `false` で準備していない状態になる。それ以外は `None` で、何も変えない |
| `cancel` | 準備中なら callback を返し、準備していない状態にする。`is_ready` が `true` の状態は、準備していない状態にして `None`。ほかは変えずに `None` |
| `is_ready` | `finish` が `true` を返した後、`cancel` までの間だけ `true` |
| `compacted_size(build)` | `is_ready` が `true` で、`build` が同じときだけ `Some` |

## 試験

| ファイル | 内容 |
| -------- | ---- |
| `crates/core/src/ray_tracing.rs`（doctest） | handle の往復・構造体式と `clone` と渡した後の使用の拒否・`match` の網羅・関数の値の例・インスタンスと `Tlas` の使用例と拒否の例 |
| `crates/core/tests/ray_tracing_handle_types.rs` | handle の 3 つの値・6 値の全部のバイト長・成分のバイト長・`is_extended` |
| `crates/core/src/ray_tracing.rs`（単体試験） | 槽を確保できないときの `AllocationFailed` |
| `crates/core/tests/ray_tracing_tlas_instances.rs` | インスタンスの識別・`Tlas` の識別・空の槽・4 つの操作の端と槽の数を超える位置と範囲・逆向きの範囲・書いた値の読み出し |
| `crates/core/src/ray_tracing/compaction.rs`（doctest） | 準備の使用例・`clone` の拒否 |
| `crates/core/tests/ray_tracing_compaction.rs` | 4 つの状態の `begin`・断る条件と callback の戻り・大きさが 0 か無い `finish`・違う構築の `finish`・`cancel`・大きさの読み出し・操作の列の全部で callback がちょうど 1 回戻ること |

## 確かめ方

```sh
cargo test -p fandhe-silicon-core --test ray_tracing_handle_types
cargo test -p fandhe-silicon-core --test ray_tracing_tlas_instances
cargo test -p fandhe-silicon-core --test ray_tracing_compaction
cargo test -p fandhe-silicon-core --lib ray_tracing
make doctest-error-code-check
make verify
```
