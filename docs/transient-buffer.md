# 一時資源の確保 `MemoryOps::allocate_transient`（TASK-326）

## 記録の所在

private spec 側の記録に従う（ポインタのみ）。`docs/spec/05-tasks.md` の TASK-326。

## 所在

| 項目 | 事実 |
| ---- | ---- |
| 操作 | `crates/core/src/memory/ops.rs` の `MemoryOps::allocate_transient(byte_len, usage)`。既定の実装は無く、`Result<BufferHandle, ContractError>` を返す |
| 包む型 | `ScopedDevice`（用途の門と記録の名前は `allocate_transient`）・`ValidationLayer`（用途を覚えて照らす）・`SharedMetalDevice` は、中の device の同じ操作を呼ぶ |
| 試験用の device | `StubDevice` はふつうの確保と同じに扱う |
| 場所の一覧 | `crates/contract/src/transient_region.rs` の `TransientRegions`・`TransientRange`（crate の中だけ。`unsafe` なし）。範囲の表は `PoolRangeTable` |
| 使用中の場所が渡らないことの検査 | `crates/contract/src/transient_cases.rs` の `check_handed`・`check_reuse_order`（試験のビルドだけ） |

## 背後実装の返し

| 背後実装 | 返し |
| -------- | ---- |
| Metal | 下の「Metal の置き方」 |
| CUDA | 下の「CUDA の置き方」 |
| Vulkan・GL | `Unsupported { op: "allocate_transient", backend }`。引数は見ない。ロストした GL の device は `DeviceLost` |

## Metal の置き方

`crates/contract/src/backend_metal/imp/transient_heap.rs` の `allocate_transient_buffer`。下位の呼び出しはこのファイルに閉じ、場所の一覧は `crates/contract/src/transient_region.rs` の `TransientRegions`（`unsafe` なし）が持つ。

| 項目 | 事実 |
| ---- | ---- |
| 領域 | 位置を指定して置く形の `MTLHeap`。16 MiB（`REGION_BYTES`）。storage は shared、資源の間の順序は Metal の自動の追跡（`MTLHazardTrackingMode::Tracked`） |
| 作るとき | 領域の全長に 1 つのバッファを置いて 0 で埋めてから使う |
| ふつうの確保になるもの | 領域に入らない大きさ、用途に `EXPORTABLE`・`EXPORTABLE_DMA_BUF` を含むもの |
| 場所の状態 | 生きている → 解放待ち → ゼロ化中 → 空き。`free`・`destroy` の受け付けで解放待ちに、使った投入が終わった後の手放しでゼロ化中に進み、0 で埋め終えて空きに戻る |
| `destroy` | 領域のメモリは残るので、`free` と同じく 0 で埋めて空きに戻す |
| 0 で埋められなかった場所 | 空きに戻さず、二度と渡さない |
| 領域の数 | 空きが無ければ 1 つ足す。空の領域は 1 つだけ残し、余りは手放す。残した空の領域は `release_cached_memory` で手放す。ヒントが `MemoryUsage` の device は空の領域を残さない（[metal-device-descriptor](metal-device-descriptor.md)） |
| 件数 | `pending_release_count` は解放待ちの一時資源を数え、ゼロ化中は数えない |
| 数え上げと報告 | 領域 1 つが 1 ブロック。1 つのブロックに複数の割り当てが載る（[device-resource-report](device-resource-report.md)）。`memory_report` は領域を全長で数え、空の領域は再利用の空き、ほかは使用中に入れる（[memory-usage-report](memory-usage-report.md)） |
| 常駐の集合 | ふつうのバッファと同じく入れられる。0 で埋めて空きに戻す前に、全部の集合から外れる。領域に置いた一時資源を足すと、Metal の仕様では領域全体（16 MiB）が常駐する。合計と上限も領域の全長で数え、同じ領域は 1 回だけ数える（[metal-residency](metal-residency.md)） |

## CUDA の置き方

`crates/contract/src/backend_cuda/transient_memory.rs` の `allocate_transient_buffer`（TASK-352）。バッファのメモリの型は `buffer_memory.rs` の `BufferMemory` で、どちらも `unsafe` を持たない。

| 項目 | 事実 |
| ---- | ---- |
| 領域 | ふつうの確保と同じ `alloc_zeros` で取る 16 MiB（`REGION_BYTES`）の確保 1 つ。stream の順の確保を持つ device では `cuMemAllocAsync`、持たない device では `cuMemAlloc` になる |
| 場所 | 領域の先頭から 256 バイトの倍数の位置。大きさは求めた長さ |
| ふつうの確保になるもの | 領域に入らない大きさ、用途に `EXPORTABLE`・`EXPORTABLE_DMA_BUF` を含むもの |
| 領域を足せないとき | 求めた長さの `AllocationFailed`。使用量の上限に全長の分の空きが無いときも同じ（[memory-usage-report](memory-usage-report.md)） |
| 手放した場所 | 使った投入の完了を確かめ、読み戻しと問合せの解決の転送が残っていないことを確かめてから、0 で埋める仕事を stream に積む。その完了を確かめた後の `allocate`・`allocate_transient` の入口と `release_cached_memory` で空きに戻る |
| `destroy` | 領域のメモリは残るので、`free` と同じく 0 で埋めて空きに戻す |
| 確かめられない場所 | 投入の完了を確かめられない、0 で埋める仕事を積めない、その完了を確かめられない場所は、空きに戻さず、二度と渡さない |
| 領域の数 | 空きが無ければ 1 つ足す。空の領域は 1 つだけ残し、余りは GPU に返す。残した空の領域は `release_cached_memory` で返る（[memory-usage-report](memory-usage-report.md)） |
| 件数 | `pending_release_count` は、完了を待つ一時資源を数え、0 で埋めている間の場所は数えない |
| 数え上げと報告 | 領域 1 つが 1 ブロック。1 つのブロックに複数の割り当てが載る（[device-resource-report](device-resource-report.md)） |
| 再利用の一覧 | 一時資源は入らない。ふつうの `allocate` に領域の場所が渡ることも無い |
| 待ち | 同じ領域の一時資源は cudarc の順序の印を共有する。`download_async` の別の stream の転送は、同じ領域のほかの一時資源へ先に積んだ書き込みを GPU の上で待つことがある。転送を積む呼び出しの間は、同じ領域へ書く命令を積む呼び出しが待つことがある |

## 振る舞い

- 返るのはふつうのハンドルで、読み書き・記録・手放しの操作はふつうのバッファと同じ
- 背後実装は、手放し終えた一時資源のメモリを、次の一時資源に使ってよい。呼び出し側は場所を選べず、同じメモリかを知る口も無い
- 使った投入が終わる前のメモリは、手放した後でも次へ渡らない
- 渡るメモリは全バイトが 0

## 試験

`Unsupported` の返しを確かめる試験は、Vulkan（device が要る）と GL（模擬の `every_other_operation_is_unsupported_and_calls_no_gl_function`。`crates/contract/src/backend_gl/device.rs`）にある。

| 試験 | 所在 |
| ---- | ---- |
| `live_transients_do_not_share_contents`・`a_later_transient_reads_zero`・`rejections_match_allocate` | `crates/core/tests/stub_device_memory_transient.rs` |
| `a_transient_is_checked_like_an_ordinary_buffer` | `crates/core/tests/validation_layer_checks.rs` |
| `strict_rejects_the_four_usages_webgpu_does_not_have` | `crates/core/tests/scoped_device_strict.rs` |
| `only_export_usages_need_their_own_allocation`・場所の一覧の 11 本 | `crates/contract/src/transient_region.rs` |
| わざと誤った表で検査が落ちること・場所の重なりの判定 | `crates/contract/src/transient_cases.rs` |
| `retire_disposition_follows_the_origin_and_the_request`・`cached_memory_is_the_pool_and_the_empty_regions` | `crates/contract/src/backend_metal.rs` |
| Metal の device が要る 9 本。使った投入が終わる前の場所が渡らないことは `a_place_used_by_an_unfinished_submission_is_not_handed_out` | `crates/contract/src/backend_metal/imp/transient_heap_device_tests.rs` |
| CUDA の場所の列の 6 本・範囲の計算の 2 本 | `crates/contract/src/backend_cuda/transient_memory.rs`・`buffer_memory.rs` |
| CUDA の device が要る 16 本。使った投入が終わる前の場所が渡らないことは `a_place_used_by_an_unfinished_submission_is_not_handed_out` | `crates/contract/src/backend_cuda/transient_memory_device_tests.rs` |
| `a_transient_allocation_is_unsupported`（device が要る） | `crates/contract/tests/backend_vulkan_device.rs` |

```sh
cargo test -p fandhe-silicon-core --features test-support,api-validation --test stub_device_memory_transient --test validation_layer_checks --test scoped_device_strict
cargo test -p fandhe-silicon-contract --all-features --lib -- transient_region transient_cases retire_disposition cached_memory transient_memory buffer_memory
# Metal の device が要る（macOS）
cargo test -p fandhe-silicon-contract --all-features --lib -- --ignored --test-threads=1 transient_heap_device_tests
# CUDA の device が要る
cargo test -p fandhe-silicon-contract --all-features --lib -- --ignored --test-threads=1 --nocapture transient_memory_device_tests
```

使用中の場所が渡らないことの検査 `check_handed` は 1 つで、場所の一覧の試験・わざと誤った表の試験・Metal と CUDA の device の要る試験が同じ関数を呼ぶ。
