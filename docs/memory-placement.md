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

`AllocationDescriptor` は、大きさ・用途・置き場を `new` で受け、write-combined の指定を `with_write_combined` で、予算を超えるなら確保を失敗させる指定を `with_within_budget` で替える。欄は非公開で、読む口を持つ。

`validate_placement` は、次の組を `InvalidArgument` にする。大きさと、背後実装が扱う置き場かは見ない。

- `GpuOnly`・`TileOnly` と write-combined の指定
- `GpuOnly` と、`UPLOAD`・`DOWNLOAD`・`MAP_READ`・`MAP_WRITE` のどれかを含む用途

## 能力の鍵

`crates/core/src/memory/capability_key.rs`。

| 定数 | 鍵 | 問うこと |
| ---- | -- | -------- |
| `MEMORY_PLACEMENT` | `cap:MEMORY_PLACEMENT` | 置き場を指定した確保（`allocate_placed`）を使えるか。使えない背後実装は非対応（理由 `NotSupported`） |
| `UNIFIED_MEMORY` | `cap:UNIFIED_MEMORY` | device が統合メモリか |
| `MANAGED_MEMORY_EXPLICIT_ONLY` | `cap:MANAGED_MEMORY_EXPLICIT_ONLY` | 明示に確保した managed のメモリだけを共有できる区分か |
| `MANAGED_MEMORY_SOFTWARE_COHERENT` | `cap:MANAGED_MEMORY_SOFTWARE_COHERENT` | 整合をソフトウェアが取る区分か |
| `MANAGED_MEMORY_HARDWARE_COHERENT` | `cap:MANAGED_MEMORY_HARDWARE_COHERENT` | 整合をハードウェアが取る区分か |
| `MANAGED_MEMORY_LIMITED` | `cap:MANAGED_MEMORY_LIMITED` | 共有に制限がある区分か |
| `MANAGED_MEMORY_KEYS` | 区分の 4 つをこの順に並べた一覧 | - |

背後実装の値:

| 背後実装 | `UNIFIED_MEMORY` | 区分の 4 つ |
| -------- | ---------------- | ----------- |
| Metal | `hasUnifiedMemory` が真なら `S2`、偽なら `Unsupported`（`NotSupported`）。能力の捕捉に失敗していれば `S0` | `Unsupported`（`NoApi`） |
| Vulkan | `S0`（値を読む手段をつないでいない） | `Unsupported`（`NoApi`） |
| CUDA | 属性 `CU_DEVICE_ATTRIBUTE_INTEGRATED` が 1 なら `S2`、0 なら `Unsupported`（`NotSupported`）。読めないか、0・1 のどちらでもなければ `S0` | 当てはまる 1 つが `S2`、ほかの 3 つは `Unsupported`（`NotSupported`）。区分を決められなければ 4 つとも `S0` |
| GL | `Unsupported`（`NotSupported`） | 同左 |

`STRICT_WEBGPU_COMPLIANCE` の旗があるとき、6 つとも非対応（理由 `NotSupported`）になる。旗を持つ包みは、下の操作の 6 つの method を、中の device を呼ばずに `Unsupported` で拒む。

### CUDA の区分の決め方

`crates/contract/src/placement_support.rs` の `managed_paradigm_of`。device を作るときに属性を読む。

- `CONCURRENT_MANAGED_ACCESS` が 0 なら `MANAGED_MEMORY_LIMITED`
- それが 1 で `PAGEABLE_MEMORY_ACCESS` が 0 なら `MANAGED_MEMORY_EXPLICIT_ONLY`
- どちらも 1 なら、`PAGEABLE_MEMORY_ACCESS_USES_HOST_PAGE_TABLES` が 0 で `MANAGED_MEMORY_SOFTWARE_COHERENT`、1 で `MANAGED_MEMORY_HARDWARE_COHERENT`

前の値で区分が決まるときは、後ろの値を見ない。決めるのに使う値が読めないか、0・1 のどちらでもないときは、近い区分に寄せない。

## 操作

`crates/core/src/memory/ops.rs` の `MemoryOps` の必須の method（既定の本体なし。feature の条件なし）。`allocate` は変わらず、どの置き場になるかを約束しない。

| method | すること |
| ------ | -------- |
| `allocate_placed` | 記述子の置き場に確保する。新しいバッファの全バイトは 0 |
| `is_write_combined` | `CpuVisible`・`Unified` で確保したバッファの、write-combined の指定を返す。ほかのバッファは `InvalidArgument` |
| `prefetch_buffer`・`advise_buffer` | `Unified` のバッファの範囲を移す・使われ方を助言する。中身は変えない。扱う実装は CUDA だけで、ほかは `Unsupported` |
| `discard_buffer`・`discard_and_prefetch_buffer` | `Unified` のバッファの範囲の内容が要らないことを知らせる。扱う実装は無く、どれも `Unsupported` |

`allocate_placed` を扱う実装は、大きさ（`allocate` と同じ値）、組の誤り（`InvalidArgument`）、扱わない置き場（`Unsupported`）の順に照らす。拒否では何も変えず、ほかの置き場に替えて確保することは無い。通った指定は、続けて `allocate` と同じ使用量の上限（`set_memory_limit`）に照らし、超えれば保留の回収・再利用・確保の前に `AllocationFailed` を返す。上限の照らしが見る増分は、同じ大きさ・同じ確保の種類のバッファが再利用の一覧にあれば 0、無ければ確保の長さ。予算の指定がある確保は、上限の次に予算を照らす（[memory-usage-report](memory-usage-report.md) の「予算を指定した確保」）。

置き場つきの確保を扱わない実装は、引数を読まずに `Unsupported` を返す。device を失った後は、6 つとも `DeviceLost` を返す。背後実装ごとの扱いは次の表。

| 背後実装 | `allocate_placed`・`is_write_combined` | ほかの 4 つ |
| -------- | --------------------------------------- | ----------- |
| Metal | `CpuVisible`・`GpuOnly` と、統合メモリの device の `Unified`。`TileOnly` は `Unsupported` | `Unsupported` |
| CUDA | `GpuOnly` と、managed のメモリがある device の `Unified` と、ホストのメモリを写せる device の `CpuVisible`。ほかは `Unsupported`。`is_write_combined` は `CpuVisible` が確保のときの指定、`Unified` が `false`、`GpuOnly` が `InvalidArgument` | `prefetch_buffer`・`advise_buffer` は `Unified` のバッファで扱う。捨てる 2 つは `Unsupported` |
| Vulkan・GL | `Unsupported` | `Unsupported` |

包む型（`ScopedDevice`・`ValidationLayer`）は中の device の値を返す。`StubDevice` は `CpuVisible` だけを扱う。

`MemoryOps` を実装する側は 6 つの method を足す。扱わない実装は `Unsupported` を返す。

## Metal の確保

`crates/contract/src/backend_metal.rs` の `BufferClass`・`issue_buffer`。

| 指定 | Metal の確保 |
| ---- | ------------ |
| `CpuVisible`・`Unified` | shared の storage |
| `GpuOnly` | private の storage。長さは 4 の倍数に切り上げる（ハンドルの `size()` は求めた値） |
| write-combined | shared の storage に加えて、CPU のキャッシュの指定を write-combined にする |

- 統合メモリでない device の `Unified` は `Unsupported`。統合メモリかが分からない（能力の捕捉に失敗した）ときは `BackendFailure`
- 解放したバッファは、大きさ・置き場・write-combined の指定がすべて同じ確保だけが使い回す。置き場を指定しない `allocate` の確保とも分ける
- `GpuOnly` の新しいバッファは、GPU の命令で全バイトを 0 にし、終わるまで待ってから返す。先に投入した仕事が終わるまで待つことがある。0 にできなければ払い出さない
- `GpuOnly` のバッファは使い回さない。解放すると、使った投入が終わった後にネイティブの資源を手放す
- `GpuOnly` と `QUERY_RESOLVE` の組は `Unsupported`（問合せの結果の解決は、CPU が解決先へ書く）
- CPU がバッファの中身に触れる 2 つの関数は、触れる直前に、Metal のバッファが shared の storage かを照らす
- 拒否は、解放の保留の回収・再利用の一覧からの取り出し・Metal の確保より前に返す
- device を失った後は、置き場つきの確保・`is_write_combined`・ほかの 4 つの操作とも `DeviceLost`

## CUDA の確保

`crates/contract/src/backend_cuda.rs` の `allocate_placed`・`allocate_device_memory`。`GpuOnly` は `allocate` と同じ device のメモリで、再利用の一覧も同じ鍵（長さと用途）で分け合う。予算の指定がある確保は、使用量の上限の後、保留の回収の前に照らす。

`Unified` は managed のメモリ（`backend_cuda/managed_memory.rs`）、`CpuVisible` はページロックしたホストのメモリ（`backend_cuda/host_memory.rs`）。確保と解放の本体は同じ（`allocate_unpooled_memory`・`release_unpooled_block`）。

- 全バイトを 0 にして、stream の同期を確かめてから返す
- CPU から直接は読み書きしない。`upload`・読み戻し・コピー・dispatch は、device のメモリと同じく stream に積む
- 再利用の一覧に入れない。`free` と破棄は待たない。使った投入の完了の後で stream に印を積み、その完了を後の呼び出し（`poll`・`submit`・`allocate`・`release_cached_memory` ほか）が確かめてから解放する。それまでは `pending_release_count` と使用量の上限に数える。印を確かめられないときは同期を確かめてから解放し、確かめられなければ解放せずに手放す
- `Unified` は、managed のメモリが無い device では `Unsupported`、あるかを読めなかった device では `BackendFailure`
- `CpuVisible` は、属性 `CU_DEVICE_ATTRIBUTE_CAN_MAP_HOST_MEMORY` が 0 の device では `Unsupported`、読めなかったか 0・1 のどちらでもない device では `BackendFailure`
- write-combined の指定との組は、`Unified` では `Unsupported`、`CpuVisible` では確保に `CU_MEMHOSTALLOC_WRITECOMBINED` を足す。指定が無ければ足さない
- `CpuVisible` の確保には `CU_MEMHOSTALLOC_DEVICEMAP` を付け、カーネルと転送には `cuMemHostGetDevicePointer_v2` で取った番地を渡す
- `CpuVisible` の確保も使用量の上限に数える。`memory_report` の heap には足さない
- ページロックしたメモリの総量には、専用の上限も既定の上限も無い。1 回の確保は `max_buffer_bytes()` までで、総量を止めるのは `set_memory_limit` の上限（ほかのバッファと合わせて数える）だけ。device を作ったときは上限なしなので、設定しなければ、下位の確保が失敗するまで確保できる
- 台帳から外れた後も、下位のメモリが残ることがある。落とすときに別のスレッドが context に失敗を記録すると、下位の解放が失敗しうる。確保の途中の 0 埋めの後に GPU の仕事の終わりを確かめられなかった確保は、台帳に載せずに手放す。どちらも使用量の上限には数えない
- `cuMemHostAlloc` は、device の属性 `CU_DEVICE_ATTRIBUTE_PAGEABLE_MEMORY_ACCESS_USES_HOST_PAGE_TABLES` が真の環境では、メモリを固定しないことがある。固定されたかは調べない

`prefetch_buffer`・`advise_buffer`（`backend_cuda/managed_memory.rs`）:

- `Unified` でないバッファと、確保の外の範囲は、下位の API を呼ばずに `InvalidArgument`。ほかの照らしを通った長さ 0 は、下位の API を呼ばずに `Ok`
- `prefetch_buffer` は、解決の結果や読み戻しを待っているバッファを `InvalidArgument` で断る。`advise_buffer` はどちらも受ける
- `prefetch_buffer` は device の stream に積むので、先に投入した仕事の後に動く。CPU と GPU が managed のメモリを同時に使えない device は `Unsupported`、使えるかを読めなければ `BackendFailure`（長さ 0 でも、この照らしが先）

## Metal の `download_blocking` の待ち

`crates/contract/src/backend_metal.rs` の `read_after_wait`・`HeldRead`。

| 場面 | 動き |
| ---- | ---- |
| ロスト・ハンドル・用途・範囲の誤り | 待たずにそのエラー |
| 長さ 0 | 待たずに空 |
| そのバッファを使った投入が残っている | 全部終わるまで待って読む。期限は無く、待つ間は device の錠を持たない |
| 待って読み終えるまでの、そのバッファを使う記録・投入・`upload`・対応付け | `InvalidArgument`。ほかの読み戻しと、ほかのバッファの操作は拒まない |
| 待った投入が失敗 | 内容を渡さず `BackendFailure`（`op` は `download_blocking`） |
| バッファを最後に使った投入が、呼ぶ前に失敗して終わっていた | 同じ `BackendFailure`。後の投入がそのバッファを使っているか、確保の全体を書く `upload` が成功した後は見ない。長さ 0 は見ない |
| 待つ間に device を失った | 内容を渡さず `DeviceLost` |
| 終わったと確かめられない投入が残る | 内容を渡さず `BackendFailure` |

完了の callback と `download_async` の配達は、この中では行わず、次の駆動で行う。`upload` は、使った投入が残っていれば `InvalidArgument` を返す。

## Metal で CPU の演算と GPU の処理が同じバッファを順に使う順

CPU の演算と GPU の処理が同じバッファを順に使うときは、次の順に呼ぶ。

1. 対応付け（`map_async`）。そのバッファを使う先の投入が終わってから届き、届く前のビューは `InvalidArgument`
2. CPU の演算
3. 解除（`unmap`）
4. 投入

解除の前は、そのバッファを使う記録と投入が `InvalidArgument` になり、拒んだ仕事は動かない。

## 試験

| ファイル | 確かめること |
| -------- | ------------ |
| `crates/core/tests/memory_placement.rs` | 記述子の値・組の検査・鍵の文字列と並び |
| `crates/core/tests/placed_allocation_stub.rs` | `StubDevice` と `ValidationLayer` での操作の値 |
| `crates/core/tests/scoped_device_forward.rs`・`validation_layer_forward.rs` | 包む型が中の値を変えずに返すこと |
| `crates/contract/src/backend_gl/device.rs` の `every_other_operation_is_unsupported_and_calls_no_gl_function` | GL の返し |
| `crates/contract/src/placement_support.rs` の `the_loss_is_returned_before_unsupported` | 背後実装が使う返しのマクロの 6 つの操作（Metal が使うのは中身を移す・助言する・捨てる 4 つ、CUDA が使うのは捨てる 2 つ）が、ロストの後は `DeviceLost`、それまでは `Unsupported` を返すこと |
| Vulkan の `resource_report_device_tests.rs` の `placed_allocations_are_refused` | Vulkan の返しと `MEMORY_PLACEMENT` の鍵の答え（device が要るので `#[ignore]`） |
| CUDA の `resource_report_device_tests.rs` の `a_gpu_only_allocation_is_accepted_and_a_tile_only_one_is_refused`・`a_budgeted_allocation_is_refused_without_changing_anything` | CUDA の置き場の扱いと、中身を移す・助言する・捨てる 4 つの操作の拒否と、予算の指定がある確保の拒否（device が要るので `#[ignore]`） |
| CUDA の `resource_report_device_tests.rs` の `a_lost_device_refuses_placed_allocations` | device を失った後の置き場つきの確保・`is_write_combined`・上の 4 つの操作が `DeviceLost` を返すこと（feature `fault-injection`。device が要るので `#[ignore]`） |
| CUDA の `resource_report_device_tests.rs` の `a_unified_allocation_is_zeroed_readable_and_never_pooled` | `Unified` の 0・書いて読み戻す値・再利用の一覧に入らないこと（device が要るので `#[ignore]`） |
| CUDA の `resource_report_device_tests.rs` の `a_unified_buffer_is_copied_cleared_and_destroyed` | `Unified` のバッファの `Unified` どうしと `allocate` の device のメモリとの間のコピー・クリアの値と、破棄で再利用の一覧に入らずに手放すこと（device が要るので `#[ignore]`） |
| CUDA の `resource_report_device_tests.rs` の `a_kernel_reads_and_writes_unified_buffers_with_a_free_right_after_the_submit` | カーネルが `Unified` のバッファを読み書きした値と、投入の直後に `free` しても出力の値が変わらないこと。投入がまだ未完了に見えたときは、手放していないことも照らす（未完了の間に `free` できたかは決まらない。device が要るので `#[ignore]`） |
| CUDA の `resource_report_device_tests.rs` の `prefetch_and_advise_keep_the_contents_and_discard_stays_unsupported` | 移す・助言するの前後で中身が変わらないことと、長さ 0 の返しと、拒否（device が要るので `#[ignore]`） |
| CUDA の `host_memory_device_tests.rs` の `a_cpu_visible_allocation_is_zeroed_readable_and_never_pooled`・`a_failed_cpu_visible_allocation_leaves_nothing`・`a_cpu_visible_allocation_counts_against_the_memory_limit` | `CpuVisible` の 0・書いて読み戻す値・再利用の一覧に入らないこと、失敗した確保が何も残さないこと、使用量の上限と予算の指定の扱い（feature `native-blocking-wait`。device が要るので `#[ignore]`） |
| CUDA の `host_memory_device_tests.rs` の `an_allocation_past_a_page_is_used_to_its_last_byte` | 1 ページを超え、ページの境で終わらない長さの確保の、書いて読み戻す値とコピーの値が最後のバイトまで合うこと（feature `native-blocking-wait`。device が要るので `#[ignore]`） |
| CUDA の `host_memory_device_tests.rs` の `a_drop_after_an_earlier_failure_frees_the_memory_and_keeps_the_record` | context に前の失敗の記録が残っていて、context を結んでいないスレッドで落としても、同期が context をそのスレッドに結び、解放が失敗を残さず、前の記録が残ること（feature `native-blocking-wait`。device が要るので `#[ignore]`） |
| CUDA の `host_memory_device_tests.rs` の `the_driver_reports_the_flags_each_allocation_was_given` | write-combined の指定が `cuMemHostGetFlags` の旗と `is_write_combined` の両方に出ること。写せるかの属性と、device の番地がホストの番地と同じかは出力だけする（feature `native-blocking-wait`。device が要るので `#[ignore]`） |
| CUDA の `host_memory_device_tests.rs` の `a_cpu_visible_buffer_is_copied_cleared_and_destroyed`・`a_cpu_visible_buffer_is_copied_to_and_from_a_unified_one`・`a_cpu_visible_buffer_is_mapped_in_both_directions`・`a_timestamp_is_resolved_into_a_cpu_visible_buffer` | `CpuVisible` どうし・device のメモリ・`Unified` との間のコピー、クリア、登録した読み戻し、対応付け、問合せの解決の値と、破棄で再利用の一覧に入らずに手放すこと（feature `native-blocking-wait`。device が要るので `#[ignore]`） |
| CUDA の `host_memory_device_tests.rs` の `a_kernel_reads_and_writes_cpu_visible_buffers`・`a_kernel_launched_with_attributes_uses_cpu_visible_buffers` | カーネルが `CpuVisible` のバッファを読み書きした値（束縛のずれが 0 と 64 バイト。ふつうの起動と、cluster の大きさを付けた起動）。cluster の大きさを受けない device では、後者は記録が断られることを照らし、値を照らしていないことを 1 行で出力する（feature `native-blocking-wait`。device が要るので `#[ignore]`） |
| CUDA の `host_memory_device_tests.rs` の `dropping_the_device_releases_cpu_visible_buffers_a_kernel_uses`・`a_lost_device_releases_cpu_visible_buffers` | カーネルの投入と、それが使うバッファ（1 本は `free` 済み）を残して device を落としたとき、どれも解放し、失敗の記録が残らないこと。模擬のロストの後の `free` と device の破棄でも同じこと（後者は feature `fault-injection` も要る。feature `native-blocking-wait`。device が要るので `#[ignore]`） |
| CUDA の `host_memory_device_tests.rs` の `a_free_while_a_kernel_is_unfinished_keeps_the_memory`・`a_free_waits_for_its_stream_mark` | 門で止めたカーネルが使うバッファと、使った投入の無いバッファの `free` が、門を開けるまで手放さず、カーネルの出力の値も変わらないこと（feature `fault-injection`・`native-blocking-wait`。device が要るので `#[ignore]`） |
| `backend_cuda.rs` の `a_range_of_a_managed_block_is_checked_without_overflow` | 範囲の照らし（device に触らない） |
| `backend_cuda.rs` の `a_placement_picks_its_memory_or_is_refused_or_unknown` | 置き場の照らし（device に触らない） |
| `backend_cuda/host_memory.rs` の単体試験 | 確保の中の範囲の番地の計算と、確保に渡す旗（device に触らない） |
| `backend_cuda.rs` の `a_prefetch_is_accepted_refused_or_unknown` | `prefetch_buffer` の、CPU と GPU が managed のメモリを同時に使えるかの照らし（device に触らない） |
| `backend_cuda/managed_memory.rs` の `each_advice_maps_to_its_set_value_and_location` | 助言を下位の API の値と場所へ写すこと（device に触らない） |
| `crates/contract/tests/backend_cuda_budget_source.rs` | CUDA の予算の照らしが、回収と下位の確保より前にあること（ソースの字句。device に触らない） |
| `crates/contract/tests/backend_cuda_managed_source.rs` | CUDA の managed とホストの確保が、0 埋めと stream の同期の後に台帳に載ること、解放が印の完了か同期の確認の後になること、ホストの側の読み書きの口が無いこと、ホストの確保を落とすときは前の失敗の記録を取り出してから同期することと、`prefetch_buffer` が下位の呼び出しの前に照らすことと、`advise_buffer` が解決と読み戻しの待ちを照らさないこと（ソースの字句。device に触らない） |
| `crates/contract/src/placement_support.rs` の単体試験 | 鍵の値の区別 |
| 背後実装ごとの `resource_report_device_tests.rs` の `the_unified_memory_keys_answer_what_is_known` | Vulkan・CUDA・Metal の鍵の値（device が要るので `#[ignore]`）。CUDA は属性を読み直して照らし、読んだ値を出力する |
| `backend_metal.rs` の `taking_the_cache_takes_every_buffer_class` | 再利用の空きを手放すとき、確保の種類に依らず全部を取り出すこと（device に触らない） |
| `backend_metal.rs` の `pool_growth_counts_another_class_as_new_memory` | 使用量の上限の照らしに渡す増分が、同じ鍵の空きがあるときだけ 0 になること（device に触らない） |
| `backend_metal.rs` の `pool_reuses_only_the_same_class`・`only_a_gpu_only_buffer_rounds_its_native_length_up`・`retire_disposition_keeps_gpu_only_buffers_out_of_the_pool`・`a_class_tells_a_wrong_argument_an_unsupported_placement_and_an_unknown_answer_apart` | 再利用の鍵・下位に求める長さ・解放のときの扱い・置き場の照らし（device に触らない） |
| `crates/contract/src/backend_metal/imp/placement_device_tests.rs` | Metal の確保（device が要るので `#[ignore]`） |
| `backend_metal.rs` の `blocking_read_result_reads_only_after_every_submission_succeeded` | 待った後の判定（device に触らない） |
| `backend_metal.rs` の `gate_device_tests` の `download_blocking_*` 4 本と `uses_of_the_buffer_are_refused_only_while_download_blocking_waits` | 待ち・待つ間の拒否・検査の順・失敗・ロスト（device が要るので `#[ignore]`） |
| `crates/contract/src/backend_metal/imp/cpu_gpu_order_device_tests.rs` | `Unified` のバッファを CPU の演算と dispatch が順に使う値と、解除の前の投入・記録の拒否（feature `cpu-ops` が要る。device が要るので `#[ignore]`） |
| `backend_metal.rs` の `gate_device_tests` の `a_mapping_is_refused_while_download_blocking_waits` | `download_blocking` が待つ間の対応付けの拒否（device が要るので `#[ignore]`） |
| `crates/contract/tests/backend_metal_multi_queue.rs` の `host_access_waits_for_a_submission_of_another_queue` | 足した queue の投入の間の `upload` の拒否と、読み戻し・対応付けの待ち（device が要るので `#[ignore]`） |
| `crates/core/tests/strict_gate.rs` | 旗の有無での鍵の答え |

## 確かめ方

```sh
cargo test -p fandhe-silicon-core --test memory_placement
cargo test -p fandhe-silicon-core --features api-validation,test-support --test placed_allocation_stub
cargo test -p fandhe-silicon-contract --features backend-vulkan --lib placement_support
cargo test -p fandhe-silicon-contract --features backend-metal,fault-injection,native-blocking-wait --lib -- --ignored placement_device_tests
cargo test -p fandhe-silicon-contract --features backend-metal,fault-injection,native-blocking-wait --lib -- --ignored cpu_gpu_order_device_tests a_mapping_is_refused_while_download_blocking_waits
cargo test -p fandhe-silicon-contract --features backend-metal,fault-injection,native-blocking-wait --test backend_metal_multi_queue -- --ignored
cargo test -p fandhe-silicon-core --all-features --test strict_gate
```
