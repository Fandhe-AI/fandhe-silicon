# 明示のヒープと大きさの問合せの口（TASK-1817）の所在と本リポの現状

明示のヒープの操作・バッファに要る大きさの問合せ・ヒープの能力の鍵の所在と、本リポで観測できる事実を置く。
spec の本文は転記しない（[spec-confidentiality](../.claude/rules/spec-confidentiality.md)）。

## 記録の所在

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-1817。ポインタのみ）。内容・理由・経緯は本書に置かない。

## 型

`crates/core/src/memory/heap.rs`。公開のパスは `fandhe_silicon_core::memory`。

| 型 | 中身 |
| -- | ---- |
| `HeapDescriptor` | 大きさと用途の集合を `new` で受ける。欄は非公開で、読む口を持つ。値は検査しない |
| `HeapHandle` | ヒープのハンドル。`Clone`・`Copy` を持たない。欄は非公開 |
| `BufferRequirements` | 大きさ（`size`）と整列（`alignment`） |
| `PurgeableState` | `NonVolatile`・`Volatile`・`Empty` |
| `DedicatedRequirement` | `Required`・`Preferred`・`NotRequired` |

## 能力の鍵

`crates/core/src/memory/capability_key.rs`。

| 定数 | 鍵 | 問うこと |
| ---- | -- | -------- |
| `MEMORY_HEAP` | `cap:MEMORY_HEAP` | 下の操作を使えるか |

Metal・Vulkan・CUDA・GL は非対応（理由 `NotSupported`）を返す。`StubDevice` は行の無い鍵と同じ `UNLISTED_FEATURE_QUERY` を返す。

## 操作

`crates/core/src/memory/ops.rs` の `MemoryOps` の必須の method（既定の本体なし。feature の条件なし）。

| method | 求めること |
| ------ | ---------- |
| `create_heap` | 記述子の指定でヒープを作る |
| `place_buffer` | ヒープの指定の位置にバッファを置く |
| `release_heap` | ヒープを手放す。ハンドルを値で受けて消費する。戻り値は無い |
| `heap_max_available` | 指定の整列で置ける、続いた空きの最大の大きさ |
| `heap_purgeable_state` | ヒープの purgeable の状態 |
| `buffer_requirements` | 長さと用途のバッファに要る大きさと整列 |
| `dedicated_requirement` | 長さと用途のバッファに専用の確保が要るか |

## 実装ごとの返し

| 実装 | `Result` を返す 6 つ | device を失った後 | `release_heap` |
| ---- | -------------------- | ----------------- | -------------- |
| Metal・Vulkan・CUDA・GL | `Unsupported` | `DeviceLost` | 何もしない |
| `StubDevice` | `Unsupported` | - | 何もしない |

包む型は次のとおり。

- `ScopedDevice`: 中の device へ渡し、記録を付けた包みは 1 行を書く。`STRICT_WEBGPU_COMPLIANCE` の旗があるとき、`Result` を返す 6 つは中の device を呼ばずに `Unsupported`。`release_heap` は中へ渡す
- `ValidationLayer`: 中の device へ渡す。`place_buffer` が返したハンドルの用途を覚え、用途の照らしに使う

## 実装する側が足す物

`MemoryOps` を実装する型は 7 つの method を足す。扱わない実装は `Result` を返す 6 つで `Unsupported` を返し、`release_heap` は何もしない。

## 試験

| ファイル | 確かめること |
| -------- | ------------ |
| `crates/core/tests/memory_heap_types.rs` | 記述子とハンドルの値・`StubDevice` の返し（feature `test-support`） |
| `crates/core/tests/memory_placement.rs` | 鍵の文字列と、ほかの一覧に入らないこと |
| `crates/core/tests/scoped_device_forward.rs`・`validation_layer_forward.rs` の `heap_arguments_reach_the_inner_device` | 包む型が引数と戻り値を変えずに渡すこと |
| `crates/core/tests/validation_layer_forward.rs` の `the_layer_remembers_the_usage_of_a_heap_placed_buffer` | 置いたバッファの用途の記憶 |
| `crates/core/tests/scoped_device_strict.rs` の `strict_rejects_a_heap_of_any_usage` ほか | 旗のある包みの拒み |
| `crates/core/tests/device_trace_ops.rs` の `heap_operations_are_written_with_their_numbers` | 記録の行の欄 |
| `crates/core/tests/strict_gate.rs` | 旗の有無での鍵の答え |
| `crates/contract/src/placement_support.rs` の `the_heap_key_follows_whether_the_operations_run`・`the_loss_is_returned_before_unsupported_for_the_heap_operations` | 鍵の値と、返しのマクロのロストの前後の値（device に触らない） |
| `crates/contract/src/backend_gl/device.rs` の `every_other_operation_is_unsupported_and_calls_no_gl_function` ほか | GL の返し |
| 背後実装ごとの `heap_operations_are_unsupported`（Vulkan・CUDA の `resource_report_device_tests.rs`、Metal の `placement_device_tests.rs`） | 返しと鍵の答え（device が要るので `#[ignore]`） |

## 確かめ方

```sh
cargo test -p fandhe-silicon-core --features test-support --test memory_heap_types
cargo test -p fandhe-silicon-core --test memory_placement
cargo test -p fandhe-silicon-core --all-features --test strict_gate
cargo test -p fandhe-silicon-contract --features backend-vulkan --lib placement_support
```
