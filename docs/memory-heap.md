# 明示のヒープと大きさの問合せの口（TASK-1817）の所在と本リポの現状

明示のヒープの操作・バッファに要る大きさの問合せ・ヒープの能力の鍵の所在と、本リポで観測できる事実を置く。
spec の本文は転記しない（[spec-confidentiality](../.claude/rules/spec-confidentiality.md)）。

## 記録の所在

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-1817。ポインタのみ）。内容・理由・経緯は本書に置かない。

## 型

`crates/core/src/memory/heap.rs`。公開のパスは `fandhe_silicon_core::memory`。

| 型 | 中身 |
| -- | ---- |
| `HeapDescriptor` | 大きさと用途を `new` で受ける。欄は非公開で、読む口を持つ。値は検査しない |
| `HeapHandle` | ヒープのハンドル。`Clone`・`Copy` を持たない。欄は非公開 |
| `BufferRequirements` | 大きさ（`size`）と整列（`alignment`） |
| `PurgeableState` | `NonVolatile`・`Volatile`・`Empty` |
| `DedicatedRequirement` | `Required`・`Preferred`・`NotRequired` |

## 能力の鍵

`crates/core/src/memory/capability_key.rs`。

| 定数 | 鍵 | 問うこと |
| ---- | -- | -------- |
| `MEMORY_HEAP` | `cap:MEMORY_HEAP` | 下の操作を使えるか |

Metal は使える値（`CUSTOM_PORT_AVAILABLE`）を返す。Vulkan・CUDA・GL は非対応（理由 `NotSupported`）を返す。`StubDevice` は行の無い鍵と同じ `UNLISTED_FEATURE_QUERY` を返す。

鍵が使える値でも、Metal の `dedicated_requirement` は `Unsupported` を返す。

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
| Metal | `create_heap`・`place_buffer`・`heap_max_available`・`heap_purgeable_state`・`buffer_requirements` は下の節のとおり。`dedicated_requirement` は `Unsupported` | `DeviceLost` | 下の節のとおり。失った後は何もしない |
| Vulkan・CUDA・GL | `Unsupported` | `DeviceLost` | 何もしない |
| `StubDevice` | `Unsupported` | - | 何もしない |

包む型は次のとおり。

- `ScopedDevice`: 中の device へ渡し、記録を付けた包みは 1 行を書く。`STRICT_WEBGPU_COMPLIANCE` の旗があるとき、`Result` を返す 6 つは中の device を呼ばずに `Unsupported`。`release_heap` は中へ渡す
- `ValidationLayer`: 中の device へ渡す。`place_buffer` が返したハンドルの用途を覚え、用途の照らしに使う

## Metal の背後実装

| 場所 | 中身 |
| ---- | ---- |
| `crates/contract/src/backend_metal/heap_places.rs` | ヒープの一覧・場所の範囲の表・解放を受けた印・場所を片づける順。下位の API を呼ばない |
| `crates/contract/src/backend_metal/imp/heap.rs` | 作成・配置・解放・続いた空き・purgeable の状態・大きさの問合せ |

- ヒープは位置を指定して置く形で、storage は shared、資源の追跡は有効。作るときに全体を 0 で埋める
- 位置は呼び手が指定し、範囲の表で空きと照らした後にだけ下位へ渡す。下位は重なりを見ない
- 手放した場所は、使った投入が終わってから 0 で埋め、そのバッファを手放した後に空きへ戻す。0 で埋められなかった場所は空きに戻さない。その場所のバッファを手放した後は、解放を受けたヒープを手放すのを妨げない
- 解放を受けたヒープは、置いたバッファの場所が全部片づいた後に手放す。残ったヒープは device の `Drop` で落ちる。ただし、落とさずに忘れた対応付けのビューがある device は、ほかのメモリと同じくヒープも残す
- purgeable の状態は、状態を変えずに読む。状態を書く操作は無い。Metal が 3 つの状態のほかの値を返せば `BackendFailure`
- 使用量（`set_memory_limit`・`memory_report`）と常駐の集合の合計は、ヒープの全長を 1 回数える。リソースの作成の閾値は、作成のときにだけ照らす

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
| Vulkan・CUDA の `resource_report_device_tests.rs` の `heap_operations_are_unsupported` | 返しと鍵の答え（device が要るので `#[ignore]`） |
| `crates/contract/src/backend_metal/heap_places.rs` の試験 | 重なる・ずれた位置の拒み、空きに戻る順、解放を受けたヒープの扱い、0 埋め・手放し・空きの順、0 埋めの成否ごとの扱い、下位の物を落とさずに空にする操作、purgeable の状態の値の写し、下位の物を借りる口の拒み（device に触らない） |
| `crates/contract/src/backend_metal.rs` の `retire_disposition_follows_the_origin_and_the_request` | 置いたバッファの手放し方（device に触らない。feature `native-handles`） |
| `crates/contract/src/backend_metal/imp/heap_device_tests.rs` | 中身の 0、拒否が何も変えないこと、解放と使用量・常駐・閾値、GPU が使う間の場所、対応付けの待ち、忘れたビューがある device のヒープ、状態の読み取りが値と中身を変えないこと（`reading_the_purgeable_state_does_not_change_it`）、続いた空きの最大の大きさに収まる配置（`the_largest_free_size_can_be_placed`）（device が要るので `#[ignore]`） |
| `crates/contract/tests/backend_metal_memory_threshold_source.rs` | 作成の閾値の照らしが、ヒープを作る呼び出しより前にあること（ソースの字句） |
| `crates/contract/src/backend_metal/imp/placement_device_tests.rs` の `the_heap_key_is_available_while_the_dedicated_query_is_unsupported` | Metal の鍵の答えと、残る 1 つの返し（device が要るので `#[ignore]`） |

## 確かめ方

```sh
cargo test -p fandhe-silicon-core --features test-support --test memory_heap_types
cargo test -p fandhe-silicon-core --test memory_placement
cargo test -p fandhe-silicon-core --all-features --test strict_gate
cargo test -p fandhe-silicon-contract --features backend-vulkan --lib placement_support
cargo test -p fandhe-silicon-contract --features backend-metal --lib backend_metal::heap_places
```
