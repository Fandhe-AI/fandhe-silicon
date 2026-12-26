# グループの数をバッファから読む dispatch の操作

`CommandQueue::dispatch_indirect_ex` の引数・既定の本体・包む型の転送・Metal の動き・試験・確かめ方。
対応は TASK-807・TASK-777（private spec 側の記録に従う。ポインタのみ）。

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

## Metal の動き

`MetalDevice` が既定の本体を上書きする。記録の値と表を引く前の照らしは `crates/contract/src/backend_metal/indirect_dispatch.rs`、
記録と投入は `crates/contract/src/backend_metal.rs` の `record_dispatch`（`dispatch_ex` と共通）・`prepare_groups`・`encode_run`。

記録の時点に、次の順で照らす。拒否は記録先を変えない。

| 順 | 照らすもの | 食い違ったときの値 |
| -- | ---------- | ------------------ |
| 1 | device を失っていないか・記録先が開いているか | `dispatch_ex` と同じ |
| 2 | `limits().max_dispatch_dims` のどの次元も `u32::MAX` か（`MetalDevice` を開いて得た device はいつも満たす） | `Unsupported` |
| 3 | パイプライン・束縛・`indirect` がこの device のものか | `DeviceMismatch` |
| 4 | `indirect_offset` が 4 の倍数か、続けて 12 バイトが `indirect` に収まるか | `InvalidArgument` |
| 5 | パイプライン・束縛・`indirect` が表にあるか、`indirect` の大きさが確保の長さと同じか | `InvalidArgument` |
| 6 | 束縛の用途（`STORAGE`）、続けて `indirect` の用途（`INDIRECT`） | `InvalidArgument` |
| 7 | グループの数を除く引数の値・能力の要求・読み戻しの待ち（`indirect` を含む） | `dispatch_ex` と同じ |

- グループの数は GPU が dispatch の開始の直前に読む。同じ記録先の前の dispatch が書いた数を読み、その dispatch 自身の書き込みは自分の数に影響しない
- グループの数の値は照らさない。0 の次元があれば何も実行されず、エラーも返らない
- `indirect` は、束縛のバッファと同じに、投入が終わるまで使用中に数える（書き込みの拒否・解放の保留）。投入の前に解放していれば、投入が `InvalidArgument` を返し、何も積まない
- 1 つのバッファを束縛と `indirect` の両方に渡せる
- 記録した計算の dispatch を製品のビルドの投入が通さないことは `dispatch_ex` と同じ（[metal-dispatch-record](metal-dispatch-record.md)）

## 試験

| 試験 | 確かめること |
| ---- | ------------ |
| `dispatch_default_impl` の `dispatch_indirect_ex_is_unsupported_by_default` | 既定の本体の値。`dispatch_ex` は 0 回 |
| `scoped_device_forward` の `an_indirect_dispatch_passes_through_the_wrapper_unchanged` | `indirect`・`indirect_offset`・大きさが変わらずに中へ届く |
| `validation_layer_forward` の `an_indirect_dispatch_passes_through_the_layer_unchanged` | 同上 |
| `validation_layer_checks` の `dispatch_indirect_ex_checks_the_bindings_then_the_arguments_buffer` | 用途の照らしの順。食い違えば中を呼ばない。両方の用途を持つ 1 つのバッファは束縛と `indirect` の両方に渡せる |
| `device_trace_ops` の `an_indirect_dispatch_is_written_with_its_arguments_buffer` | 記録の行の全文 |
| `backend_metal/indirect_dispatch.rs` の単体の試験 8 本 | Metal の照らしの順と文・使用中の数え方・解放済みの拒否・製品の投入の門（device に触らない） |
| `backend_metal/imp/indirect_dispatch_device_tests.rs` の 8 本 | 直接の dispatch との一致・前の dispatch が書いた数・自分の数の書き換え・65,535 を超える数・0・拒否・使用中の扱い（Metal の device が要る。`#[ignore]` 付き。1 本は feature `fault-injection` が要る） |

包む型がどの method も転送することは、`scoped_device_forward`・`validation_layer_forward` の `every_declared_method_is_forwarded` と、`dispatch_call_probe` の `the_probe_forwards_every_method_of_the_traits` が確かめる。

## 確かめ方

```sh
cargo test -p fandhe-silicon-core --all-features --test dispatch_default_impl --test scoped_device_forward --test device_trace_ops --test validation_layer_forward --test validation_layer_checks
cargo test -p fandhe-silicon-contract --all-features --lib -- dispatch_call_probe backend_metal::indirect_dispatch
```
