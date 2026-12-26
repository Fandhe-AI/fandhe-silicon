# グループの数をバッファから読む dispatch の操作

`CommandQueue::dispatch_indirect_ex` の引数・既定の本体・包む型の転送・試験・確かめ方。
対応は TASK-807（private spec 側の記録に従う。ポインタのみ）。

## 所在

| 項目 | 値 |
| ---- | -- |
| 定義 | `crates/core/src/execution/submit.rs` の `CommandQueue::dispatch_indirect_ex` |
| 公開のパス | `fandhe_silicon_core::execution::CommandQueue` |
| feature の条件 | なし |
| 引数の値の型 | `DispatchIndirectArgs`（12 バイト。[indirect-args-types](indirect-args-types.md)） |

既定の本体を持ち、`CommandQueue` を実装する型が書き足す必要は無い。`dyn CommandQueue` 越しに呼べる。

## 引数

`dispatch_ex` の `dispatch_dims` を、次の 2 つに代えた並び。ほかの引数の型は `dispatch_ex` と同じ。

| 引数 | 型 | 意味 |
| ---- | -- | ---- |
| `indirect` | `&BufferHandle` | グループの数（x・y・z の `u32`。リトルエンディアンの 12 バイト）を置いたバッファ。`bindings` とは別の引数で渡し、`bindings` の並びには数えない |
| `indirect_offset` | `u64` | `indirect` の中の開始位置（バイト） |

## 既定の本体

引数を読まず、`dispatch_ex` も呼ばず、`UnsupportedExtensionDefault { op: "dispatch_indirect_ex" }` を返す。

## 包む型の転送

| 包む型 | 動き |
| ------ | ---- |
| device を包む型（`crates/core/src/scoped_device.rs`） | 中の同じ操作を 1 回呼ぶ。`Err` の複製を範囲へ入れる |
| 検証の層（[validation-layer](validation-layer.md)） | 束縛の用途（`STORAGE`）を並びの順に、続けて `indirect` の用途（`INDIRECT`）を照らしてから、中の同じ操作を 1 回呼ぶ |
| 試験用の呼び出しの控え（[metal-dispatch-bindings](metal-dispatch-bindings.md)） | 中へ渡し、束縛・定数を 1 件控える。`indirect` は控えない |

呼び出しの記録（[device-descriptor](device-descriptor.md)）の行の名前は `queue.dispatch_indirect_ex`。
欄は `encoder`・`pipeline`・`indirect`・`indirect_offset`・`slot`・`buffer`・`offset`・`constants`・`threads_x`・`threads_y`・`threads_z`・`threadgroup_memory` の順で、
`slot`・`buffer`・`offset` は束縛の数だけ繰り返す。

## 試験

| 試験 | 確かめること |
| ---- | ------------ |
| `dispatch_default_impl` の `dispatch_indirect_ex_is_unsupported_by_default` | 既定の本体の値。`dispatch_ex` は 0 回 |
| `scoped_device_forward` の `an_indirect_dispatch_passes_through_the_wrapper_unchanged` | `indirect`・`indirect_offset`・大きさが変わらずに中へ届く |
| `validation_layer_forward` の `an_indirect_dispatch_passes_through_the_layer_unchanged` | 同上 |
| `validation_layer_checks` の `dispatch_indirect_ex_checks_the_bindings_then_the_arguments_buffer` | 用途の照らしの順。食い違えば中を呼ばない。両方の用途を持つ 1 つのバッファは束縛と `indirect` の両方に渡せる |
| `device_trace_ops` の `an_indirect_dispatch_is_written_with_its_arguments_buffer` | 記録の行の全文 |

包む型がどの method も転送することは、`scoped_device_forward`・`validation_layer_forward` の `every_declared_method_is_forwarded` と、`dispatch_call_probe` の `the_probe_forwards_every_method_of_the_traits` が確かめる。

## 確かめ方

```sh
cargo test -p fandhe-silicon-core --all-features --test dispatch_default_impl --test scoped_device_forward --test device_trace_ops --test validation_layer_forward --test validation_layer_checks
cargo test -p fandhe-silicon-contract --all-features --lib -- dispatch_call_probe
```
