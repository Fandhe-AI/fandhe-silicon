# バッファの確保の数え上げと割り当ての報告（TASK-204）

## 記録の所在

private spec 側の記録に従う（ポインタのみ）。`docs/spec/05-tasks.md` の TASK-204。

## 所在

| 項目 | 事実 |
| ---- | ---- |
| 数え上げと台帳 | `crates/contract/src/resource_ledger.rs` の `ResourceCounts`・`BlockLedger`（crate の中だけ。`unsafe` なし） |
| 読み出し | `crates/core/src/device.rs` の `Device::internal_counters`・`Device::allocator_report`（既定の本体なし。feature の条件なし） |
| 数える背後実装 | `crates/contract/src/backend_vulkan.rs`・`backend_cuda.rs`・`backend_metal.rs` の `impl Device for` の 2 つの method |
| GL | `crates/contract/src/backend_gl/device.rs` の `GlDevice` は、`allocate` が `Ok` を返さないので、確保と解放の数は 0、報告は空、遅延解放の件数は `None`（[gl-device](gl-device.md)） |
| 包む型 | `ScopedDevice`・`ValidationLayer`・`SharedMetalDevice` は中の device の値をそのまま返す |
| 試験用の device | `StubDevice` は 1 つのバッファを 1 つのブロックとして数える。遅延解放の件数は `None` |
| 報告の型 | [allocator-report-types](allocator-report-types.md) |

## 数え方

数えるのはバッファだけで、テクスチャ・描画先・問合せの組は数えない。

| 出来事 | 変わる値 |
| ------ | -------- |
| `allocate` が `Ok`（再利用の一覧から取り出したとき） | 作成 +1 |
| `allocate` が `Ok`（新しく確保したとき） | 作成 +1・下位の確保 +1・保持中の大きさがブロックの大きさだけ増える |
| 発行済みのハンドルの `free`・`destroy` | 解放 +1。手放しを遅らせるときも、受け付けた時点で数える |
| ブロックを下位へ返した | 下位の解放 +1・保持中の大きさがブロックの大きさだけ減る |
| `allocate` の失敗 | 作成と下位の確保は数えない。確保の中で先に行う回収や再利用の一覧の空け直しで下位へ返した分は、下位の解放として数える |
| 別の device のハンドルや表に無いハンドルの解放 | 変わらない |

割り当ての報告は、発行済みのバッファを割り当てに、まだ返していない下位の確保をブロックに載せる。1 つのブロックに入る割り当ては 1 つまで。
再利用の一覧にあるバッファと、手放しを待つバッファは、割り当てが無く使用中 0 のブロックとして載る。名前と利用者データは `None`。
読み出しは失敗せず、回収も投入の駆動もしない。遅延解放の件数は `pending_release_count` と同じ値。

| 背後実装 | ブロックの大きさ | 割り当ての大きさ |
| -------- | ---------------- | ---------------- |
| Vulkan | `vkAllocateMemory` に渡した大きさ | 確保の長さ |
| CUDA | 確保の長さ | 確保の長さ |
| Metal | 確保の長さ | 確保の長さ |

CUDA で、手放してよいことを確かめられずに GPU へ返さなかったバッファは、使用中 0 のブロックとして載り続け、下位の解放に数えない。

Metal で、呼び出し元から取り込んだバッファは、確保も解放も数えず、報告にも載せない。

## `Device` を実装する側

2 つの method は必須で、数えた値だけを返す。ほかの device を包む型は、中の device の値を返す。

## 試験

device に触らない試験は、`resource_ledger` の 5 本と `crates/core/tests/device_resource_report.rs` の 3 本。後者は `StubDevice` と、それを包む 2 つの型の値を照らす。GL の値は `backend_gl::device` の `every_operation_is_unsupported_and_calls_no_gl_function` が照らす。device の要る試験は、共通の本体 `crates/contract/src/resource_report_cases.rs` を背後実装ごとのファイルから呼ぶ。

| 背後実装 | ファイル | 本数 |
| -------- | -------- | ---- |
| Vulkan | `crates/contract/src/backend_vulkan/resource_report_device_tests.rs` | 7 |
| CUDA | `crates/contract/src/backend_cuda/resource_report_device_tests.rs` | 6 |
| Metal | `crates/contract/src/backend_metal/imp/resource_report_device_tests.rs` | 4 |

取り込んだバッファの試験は `crates/contract/src/backend_metal.rs` の `freeing_an_imported_buffer_keeps_its_contents_and_the_pool`（feature `native-handles`）。

```text
cargo test -p fandhe-silicon-core --features api-validation,test-support --test device_resource_report
cargo test -p fandhe-silicon-contract --features backend-vulkan --lib resource_ledger
cargo test -p fandhe-silicon-contract --no-default-features --features backend-gl --lib backend_gl::device
cargo test -p fandhe-silicon-contract --features backend-vulkan,fault-injection,native-blocking-wait --lib -- --ignored resource_report_device_tests
cargo test -p fandhe-silicon-contract --features backend-cuda,fault-injection,native-blocking-wait --lib -- --ignored resource_report_device_tests
cargo test -p fandhe-silicon-contract --features backend-metal,fault-injection,native-blocking-wait --lib -- --ignored resource_report_device_tests
```
