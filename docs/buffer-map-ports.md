# バッファの対応付けの操作

TASK-2959。private spec の本文は写さない（[spec-confidentiality](../.claude/rules/spec-confidentiality.md)）。

## 所在

| 物 | 場所 |
| -- | ---- |
| 4 つの操作 | `crates/core/src/memory/ops.rs` の `MemoryOps` の `map_async`・`unmap`・`mapped_range`・`mapped_range_mut` |
| 向きと整列の検査 | `crates/core/src/memory/alignment.rs` の `MapMode`・`validate_map_alignment` |
| ビューの型 | `crates/core/src/memory/mapped_range.rs`（[mapped-range](mapped-range.md)） |
| device を包む型の転送 | `crates/core/src/scoped_device.rs`・`crates/core/src/validation_layer/ops.rs` |

## 操作の形

| 操作 | ハンドルの受け方 | 返し |
| ---- | ---------------- | ---- |
| `map_async` | 共有の借用 | コールバックを 1 回呼ぶ。native では `Send` を求め、wasm32 では求めない |
| `unmap` | 排他の借用 | `Result<(), ContractError>` |
| `mapped_range` | 共有の借用 | `MappedRange`。device の借用も持つ |
| `mapped_range_mut` | 排他の借用 | `MappedRangeMut`。device の借用も持つ |

- 4 つとも必須で、既定の本体と feature の条件は無い。
- 範囲・束縛の値・ビューが生きている間の `unmap` と `mapped_range_mut`、ビューが生きている間の `free` と device の `destroy` は、コンパイルが通らない。rustdoc の `compile_fail`（`E0499`・`E0502`・`E0505`）と、通る例の対で確かめる。

## 実装ごとの返し

| 実装 | 返し |
| ---- | ---- |
| Metal・Vulkan・CUDA・GL の背後実装 | ロスト済みなら `DeviceLost`、違えば `Unsupported`（`op` は操作の名前）。引数は照らさない。`map_async` は呼び出しの中でコールバックに渡す |
| 試験用の device（`StubDevice`） | `Unsupported`（`op` は操作の名前） |
| `ScopedDevice`（`__backend_scoped` の包み） | 引数を変えずに中の device へ渡す。記録つきなら 1 行を書く。`map_async` の行は結果が届いた時点で書き、`write` は書き込みの向きなら 1 |
| `ValidationLayer` | 引数を変えずに中の device へ渡す。`map_async` だけ、渡す前に用途を照らす（読み出しは `MAP_READ`、書き込みは `MAP_WRITE`）。食い違えばコールバックに `ValidationFailed` を渡し、中の device を呼ばない |

`FEATURE_MAPPABLE_PRIMARY_BUFFERS` の問合せの値（[metal-capability-query](metal-capability-query.md)・[cuda-capability-query](cuda-capability-query.md)）は device の性質から決まり、Metal と CUDA では `S2` になる device がある。その device でも、4 つの操作は `Unsupported` を返す。

## 試験

| 試験 | 確かめること |
| ---- | ------------ |
| `crates/core/tests/stub_device_memory.rs` の `mapping_operations_are_unsupported_by_name` | 試験用の device の 4 つの返し |
| `crates/core/tests/memory_map_ports.rs` | 包む 2 つの型で、引数・返しの値・ビューの中身・失敗の値が変わらない |
| `crates/core/tests/device_trace_ops.rs` の `a_mapping_line_carries_the_direction_and_the_range` | 記録の行の字句 |
| `crates/core/tests/validation_layer_checks.rs` の `map_async_checks_the_usage_of_its_direction`・`a_loss_reported_by_unmap_or_a_view_stops_the_checks` | 用途の照らしと、`DeviceLost` を受けた後に照らしが止まること |
| `crates/contract/tests/memory_map_ports_source.rs` | Metal・Vulkan・CUDA の背後実装の本体が上の表の形であること（ソースを読む。device は開かない） |
| `crates/contract/src/backend_gl/device.rs` の単体試験 `every_other_operation_is_unsupported_and_calls_no_gl_function`・`a_missing_mark_loses_the_device_and_a_release_still_deletes_later` | GL の背後実装の返し（ロストの前は `Unsupported`、後は `DeviceLost`）。模擬の GL を使う |

## 確かめ方

```sh
cargo test -p fandhe-silicon-core --all-features --test memory_map_ports --test device_trace_ops --test validation_layer_checks --test stub_device_memory
cargo test -p fandhe-silicon-contract --test memory_map_ports_source
cargo test -p fandhe-silicon-contract --features backend-gl --lib backend_gl::device
cargo test -p fandhe-silicon-core --all-features --doc memory::ops
make doctest-error-code-check
```
