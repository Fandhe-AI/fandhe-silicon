# Vulkan の背後実装の描画先の作成（TASK-393）の所在と本リポの現状

Vulkan の背後実装は、feature `graphics` の下で、`Profile::Graphics` で作った device の `Device::graphics()` から描画の口を返す。描画先の作成の 2 つ（`create_offscreen_target`・`create_offscreen_target_with_depth`）と破棄（`destroy_offscreen_target`）だけが動く。その所在と、本リポで観測できる事実を置く。
spec の本文は転記しない（[spec-confidentiality](../.claude/rules/spec-confidentiality.md)）。

## 記録の所在

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-393。ポインタのみ）。

## 所在

| 項目 | 事実 | 確かめ方 |
| ---- | ---- | -------- |
| 描画の口 | `crates/contract/src/backend_vulkan/graphics.rs` の `impl GraphicsOps for VulkanDevice`。子モジュールは非公開 | 同ファイル |
| cfg | feature `backend-vulkan` と `graphics`、かつ `not(target_arch = "wasm32")` | `crates/contract/src/lib.rs`・`crates/contract/src/backend_vulkan.rs` |
| 作成の前の照らし | 同じファイルの `check_target_request`。中で `plan_targets`（大きさ・バイト数・形式）と `check_target_limits`（形式ごとの上限と framebuffer の上限）を呼ぶ。作る image の全部が後者を通った値が `CheckedTargets` で、非公開の module `checked` の `new` だけが作り、作成はこの値だけを受ける | 同ファイル |
| 作成と後始末 | 同じファイルの `create_and_register`（識別子の払い出し・作成・表へ入れる）と `create_raw_targets`・`create_raw_target`・`release_target_parts` | 同ファイル |
| 下位の呼び出し | 同じファイルの `TargetCalls` と、その実物の `VulkanTargetCalls`。`unsafe` はこの実物の中だけにある | 同ファイル |
| 破棄で外す描画先の選び | 同じファイルの `take_target` | 同ファイル |
| 描画先の表 | 同じファイルの `TargetTable`。バッファの表 `Buffers` の欄 `targets` に置く | `grep -n 'targets: graphics::TargetTable' crates/contract/src/backend_vulkan.rs` |
| 確保の数の照らし | `crates/contract/src/backend_vulkan.rs` の `admit_native_allocation`。バッファの `allocate` と描画先の作成が使う | 同ファイル |
| `graphics()` | 同じファイルの `impl Device for VulkanDevice` | 同ファイル |
| 試験 | `backend_vulkan::graphics::tests`。device に触らない | 下の「確かめ方」 |
| unsafe の個数 | `crates/contract/tests/backend_vulkan_unsafe_count.rs` の `src/backend_vulkan/graphics.rs` の行（block 9） | `cargo test -p fandhe-silicon-contract --test backend_vulkan_unsafe_count` |

## 描画先の作成と破棄（1/3）

### 口

| 要求 | `graphics()` |
| ---- | ------------ |
| `Profile::Graphics` | `Some` |
| `Profile::ComputeOnly` | `None` |

### 作成で照らす順と返す値

`create_offscreen_target(width, height, format)` と `create_offscreen_target_with_depth(width, height, color_format, depth)` は同じ順で照らす。深度つきは、色と深度の両方を照らし終えてから image を作る。

| 順 | 照らすこと | 返す値 |
| -- | ---------- | ------ |
| 1 | ロスト済み | `DeviceLost`（呼んだ時点の世代） |
| 2 | 幅か高さが 0、または `limits().max_texture_size` を超える。上限ちょうどは次へ進む | `InvalidArgument` |
| 3 | 1 画素のバイト数 × 幅 × 高さのあふれ | `InvalidArgument` |
| 4 | Vulkan の形式に写せない形式 | `Unsupported` |
| 5 | 実効の版が 1.3 未満 | `Unsupported` |
| 6 | 形式と用途の組の問合せ（`vkGetPhysicalDeviceImageFormatProperties`）が `VK_ERROR_FORMAT_NOT_SUPPORTED`、または 1 mip・1 層・1 サンプルの 2 次元の image を作れない答え | `Unsupported` |
| 7 | 幅か高さが、問合せの `maxExtent` か `maxFramebufferWidth`・`maxFramebufferHeight` を超える | `InvalidArgument` |
| 8 | 識別子が尽きた、または生きている確保の数が `maxMemoryAllocationCount` に届いている（再利用の一覧を解放しても足りない） | `AllocationFailed` |

`limits().max_texture_size` の値ちょうどでも、形式ごとの上限か framebuffer の上限がそれより小さければ、順 7 で拒む。形式と用途の組の問合せは作成のたびに呼ぶ。`Unsupported` の `op` は呼んだ操作の名前、`backend` は `Vulkan`。

### 作る資源

| 項目 | 色 | 深度 |
| ---- | -- | ---- |
| 形式 | `Rgba8Unorm` は `R8G8B8A8_UNORM`、`Bgra8Unorm` は `B8G8R8A8_UNORM`、`Rgba32Float` は `R32G32B32A32_SFLOAT` | `Depth32Float` は `D32_SFLOAT` |
| 用途 | `COLOR_ATTACHMENT` と `TRANSFER_SRC` | `DEPTH_STENCIL_ATTACHMENT` |
| image | 2 次元・1 mip・1 層・1 サンプル・`OPTIMAL`・`EXCLUSIVE`・初めの配置は `UNDEFINED` | 同じ（幅と高さも色と同じ） |
| view | 2 次元・全体・面は `COLOR` | 2 次元・全体・面は `DEPTH` |

- メモリは image ごとに 1 回の専用の確保。型は、image が許す型のうち `DEVICE_LOCAL` を持つ最初のもの。`PROTECTED`・`LAZILY_ALLOCATED`・`DEVICE_COHERENT_AMD`・`DEVICE_UNCACHED_AMD` を持つ型と、要る大きさがヒープの大きさを超える型は選ばない
- `depth` は `format` だけを読む
- image に初めの中身は書かない。この口には、描画先へ描く操作も、描画先の中身を読み出す操作も無い（どれも `Unsupported`）
- 返す handle は、呼んだ時点の device の世代・1 から増える識別子・device の識別子を持つ。識別子は再利用しない。深度つきは、色・深度の順に続いた 2 つの識別子を払い出す

### 途中の失敗

| 失敗 | 返す値 |
| ---- | ------ |
| 問合せ・image の作成・確保・結び付け・view の作成の `VK_ERROR_OUT_OF_HOST_MEMORY`・`VK_ERROR_OUT_OF_DEVICE_MEMORY` | `AllocationFailed`。`requested_bytes` は失敗した描画先の 1 画素のバイト数 × 幅 × 高さ |
| 合うメモリ型が無い（要る大きさが 1 回の確保の上限を超えるときを含む） | 同じ `AllocationFailed`。`vkAllocateMemory` は呼ばない |
| ほかの結果コード | `BackendFailure`。`detail` は `<呼び出し>: <VkResult>` |

失敗を返す前に、作り終えた分を view・image・メモリの順に 1 回ずつ解放する。深度の作成に失敗したときは、色の資源も同じ順で解放し、深度の値を返す。表には、全部を作り終えた描画先だけが入る。下位の作成の失敗は、`allocate` と同じく device のロストの印を立てない。

### 破棄

- `destroy_offscreen_target(target)` は、表から外してその場で view・image・メモリの順に解放する。描画先を使う投入は無い
- 別の device の handle と、世代と識別子の組が表に無い handle は何もしない
- ロストの後も、ロストの前に作った描画先を解放する
- 破棄しなかった描画先は、device の破棄の中で、`vkDestroyDevice` の前に解放する。queue の仕事の完了を確かめられずに投入の資源を手放すときは、描画先も破棄せずに手放す

### ほかの操作

`Result` を返すほかの操作は、引数を見ずに `Unsupported { op: <メソッド名>, backend: Vulkan }` を返す。シェーダーの入力を受けるパイプラインの作成もこれに入る。`create_render_encoder`・`create_render_encoder_with_depth` は、同じ値を `__backend_new_rejected` で載せた記録先を返す。

### 確かめ方

```bash
cargo test -p fandhe-silicon-contract --features backend-vulkan,graphics --lib backend_vulkan::graphics
```

`test result: ok. 21 passed; 0 failed; 0 ignored` の形で通る。device に触らない。

| 試験 | 確かめること |
| ---- | ------------ |
| `plan_rejects_zero_and_over_limit_sizes` | 幅か高さの 0 と上限 + 1 が、深度の有無によらず `InvalidArgument`。上限ちょうどは通る |
| `plan_rejects_a_byte_count_overflow` | バイト数のあふれが `InvalidArgument` |
| `plan_gives_the_color_image_and_then_the_depth_image` | 色・深度の順の 2 件で、形式・用途・面・大きさ・バイト数が上の表の値 |
| `plan_maps_every_color_format` | 色の 3 形式の写しとバイト数 |
| `limits_accept_the_exact_extent_and_reject_one_more` | `maxExtent` と framebuffer の上限のちょうどが通り、幅・高さのどちらが 1 つ超えても `InvalidArgument` |
| `limits_map_the_query_failure` | 問合せの失敗の 3 通りの写し |
| `limits_reject_an_answer_without_a_single_sample_2d_image` | mip・層・奥行きが 0、または 1 サンプルを含まない答えが `Unsupported` |
| `select_takes_the_first_plain_device_local_type` | `DEVICE_LOCAL` で、除く 4 つの性質を持たない最初の型を、許された型の中から選ぶ |
| `select_respects_the_allocation_limit_and_the_heap_size` | 要る大きさが 1 回の確保の上限かヒープの大きさを超える型を選ばない。ちょうどは選ぶ |
| `a_pair_is_created_in_order_and_released_view_image_memory` | 色・深度の順に作り、1 件ずつ view・image・メモリの順に解放する |
| `a_rejected_depth_limit_creates_no_image` | 色と深度を問い合わせ終えてから作る。深度が上限を超えるか使えない形式なら、色の image も作らない |
| `a_failure_releases_only_what_was_created_and_returns_the_failed_target_bytes` | 4 つの呼び出し × 色・深度 × 2 つの結果コードの失敗で、後に続く呼び出しが作り終えた分の解放だけで、値が失敗した側のもの |
| `without_a_memory_type_the_image_is_destroyed_and_nothing_is_allocated` | 合う型が無いと、image を壊して `AllocationFailed`。確保は呼ばない |
| `a_refused_allocation_count_calls_nothing_and_releases_the_color` | 数の上限で拒まれた描画先は何も作らない。深度で拒まれたら色を解放する |
| `the_request_is_checked_in_order_before_any_query` | ロスト・入力・実効の版の順に照らし、どれかに落ちれば問合せを呼ばない。全部を通ると色・深度の順に問い合わせる |
| `created_targets_enter_the_table_with_consecutive_ids` | 識別子を作成の前に払い出し、全部を作り終えてから、続いた識別子と渡した世代で表に入れる |
| `a_failed_creation_leaves_the_table_empty_and_does_not_reissue_its_ids` | 失敗した作成は表に何も入れず、その識別子は次の作成で使わない |
| `exhausted_ids_create_nothing` | 識別子が足りなければ、下位の作成を呼ばずに `AllocationFailed` |
| `take_ignores_foreign_stale_and_unknown_handles` | 別の device・世代違い・識別子違い・外した後の handle は表を変えない。合う handle だけが 1 件を外す |
| `the_table_issues_ids_from_one_and_never_wraps` | 識別子が 1 から続き、尽きたら表を変えずに `None` |
| `targets_count_as_allocations_in_use` | 描画先が、使用中の確保の数に入る |

上の試験は下位の呼び出しを記録するだけの値に差し替えている。次は device に触るので、上の試験では確かめていない。

- `VulkanTargetCalls` が Vulkan に渡す値（image の mip・層・サンプル・並べ方・初めの配置、view の範囲）と、Vulkan が返す結果
- `create_offscreen_target`・`create_offscreen_target_with_depth`・`destroy_offscreen_target` が上の関数へ渡す値と、錠の取り方
- ロスト済みの device の作成と破棄
- device の破棄の中の、残りの描画先の解放と、投入の資源を手放すときの扱い

`crates/contract/tests/backend_vulkan_device.rs` の `graphics_request_returns_a_device_with_feature_graphics`（`#[ignore = "requires a Vulkan device"]`）は、`Profile::Graphics` の device の `graphics()` が `Some` であることを確かめる。device が要るので `--ignored` を付けたときだけ走る。

## 段

| 段 | 内容 | Issue |
| -- | ---- | ----- |
| 1/3 | 描画先の作成と破棄と、device に触らない試験 | #4629・#4630 |
