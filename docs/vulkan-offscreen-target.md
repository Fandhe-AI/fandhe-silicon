# Vulkan の背後実装の描画先の作成（TASK-393）の所在と本リポの現状

Vulkan の背後実装は、feature `graphics` の下で、`Profile::Graphics` で作った device の `Device::graphics()` から描画の口を返す。描画先の作成の 2 つ（`create_offscreen_target`・`create_offscreen_target_with_depth`）と破棄（`destroy_offscreen_target`）だけが動く。その所在と、本リポで観測できる事実を置く。
spec の本文は転記しない（[spec-confidentiality](../.claude/rules/spec-confidentiality.md)）。

## 記録の所在

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-393。ポインタのみ）。

## 所在

| 項目 | 事実 | 確かめ方 |
| ---- | ---- | -------- |
| 描画の口 | `crates/contract/src/backend_vulkan/graphics.rs` の `impl GraphicsOps for VulkanDevice`。子モジュールは非公開 | 同ファイル |
| cfg | feature `backend-vulkan` と `graphics`、かつ `not(target_arch = "wasm32")`。Apple の target では `backend-vulkan-portability` も要る（[vulkan-apple-build](vulkan-apple-build.md)） | `crates/contract/src/lib.rs`・`crates/contract/src/backend_vulkan.rs` |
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

- メモリは image ごとに 1 回の専用の確保。型は、image が許す型のうち `DEVICE_LOCAL` を持つ最初のもの。`PROTECTED`・`LAZILY_ALLOCATED`・`DEVICE_COHERENT_AMD`・`DEVICE_UNCACHED_AMD` を持つ型と、要る大きさがヒープの大きさを超える型は選ばない。選びは `MemoryTable::select` で、バッファの確保と共通（試験は `crates/contract/src/backend_vulkan.rs` の `select_memory_type_skips_excluded_types_and_heaps_that_are_too_small`）
- `depth` は `format` だけを作成に使う。全体を描画先の表に残し、記録先の作成が読む（[vulkan-render-encoder.md](vulkan-render-encoder.md)）
- image に初めの中身は書かない。描画先へ描くのは `submit_render` だけで、契約の crate の単体試験のほかのビルドでは `Unsupported` を返す（[vulkan-render-submit.md](vulkan-render-submit.md)）。描画先の中身を読み出すのは `copy_target_to_buffer` の写しだけで、契約の crate の単体試験のほかのビルドでは `Unsupported` を返す（[vulkan-target-copy.md](vulkan-target-copy.md)）。単体試験のビルドでは、中身の無い色の描画先は写しの投入の先頭で 0 に消去する
- 返す handle は、呼んだ時点の device の世代・1 から増える識別子・device の識別子を持つ。識別子は再利用しない。深度つきは、色・深度の順に続いた 2 つの識別子を払い出す

### 途中の失敗

| 失敗 | 返す値 |
| ---- | ------ |
| 問合せ・image の作成・確保・結び付け・view の作成の `VK_ERROR_OUT_OF_HOST_MEMORY`・`VK_ERROR_OUT_OF_DEVICE_MEMORY` | `AllocationFailed`。`requested_bytes` は失敗した描画先の 1 画素のバイト数 × 幅 × 高さ |
| 合うメモリ型が無い（要る大きさが 1 回の確保の上限を超えるときを含む） | 同じ `AllocationFailed`。`vkAllocateMemory` は呼ばない |
| ほかの結果コード | `BackendFailure`。`detail` は `<呼び出し>: <VkResult>` |

失敗を返す前に、作り終えた分を view・image・メモリの順に 1 回ずつ解放する。深度の作成に失敗したときは、色の資源も同じ順で解放し、深度の値を返す。表には、全部を作り終えた描画先だけが入る。下位の作成の失敗は、`allocate` と同じく device のロストの印を立てない。

### 破棄

- `destroy_offscreen_target(target)` は、表から外して view・image・メモリの順に解放する。使った投入が 1 つでも終わっていない描画先の解放は、使った投入が全部終わった後の回収の点まで遅らせる（[vulkan-render-submit.md](vulkan-render-submit.md)）
- 別の device の handle と、世代と識別子の組が表に無い handle は何もしない
- ロストの後も、ロストの前に作った描画先を解放する
- 破棄しなかった描画先は、device の破棄の中で、`vkDestroyDevice` の前に解放する。queue の仕事の完了を確かめられずに投入の資源を手放すときは、描画先も破棄せずに手放す

### ほかの操作

描画パイプラインの作成の 2 つは、入力を照らしてから返す（[vulkan-render-pipeline.md](vulkan-render-pipeline.md)）。`draw`・`draw_ex` は引数を照らして記録先に描画を覚える（[vulkan-render-encoder.md](vulkan-render-encoder.md)）。`submit_render` の照らす順と返す値は [vulkan-render-submit.md](vulkan-render-submit.md) にある。`Result` を返すほかの操作は、引数を見ずに `Unsupported { op: <メソッド名>, backend: Vulkan }` を返す。記録先の作成の 2 つは、描画先を照らして記録先を作る（同）。

### 確かめ方

```bash
cargo test -p fandhe-silicon-contract --features backend-vulkan,graphics --lib backend_vulkan::graphics
```

`test result: ok. 23 passed; 0 failed; 10 ignored` の形で通る。流れる 23 本は device に触らず、次の表の 19 本と「device に触らない試験」の 3 本と、[vulkan-render-submit.md](vulkan-render-submit.md) の 1 本。10 本は device が要る試験で、`--ignored` を付けたときだけ走る。

| 試験 | 確かめること |
| ---- | ------------ |
| `plan_rejects_zero_and_over_limit_sizes` | 幅か高さの 0 と上限 + 1 が、深度の有無によらず `InvalidArgument`。上限ちょうどは通る |
| `plan_rejects_a_byte_count_overflow` | バイト数のあふれが `InvalidArgument` |
| `plan_gives_the_color_image_and_then_the_depth_image` | 色・深度の順の 2 件で、形式・用途・面・大きさ・バイト数が上の表の値 |
| `plan_maps_every_color_format` | 色の 3 形式の写しとバイト数 |
| `limits_accept_the_exact_extent_and_reject_one_more` | `maxExtent` と framebuffer の上限のちょうどが通り、幅・高さのどちらが 1 つ超えても `InvalidArgument` |
| `limits_map_the_query_failure` | 問合せの失敗の 3 通りの写し |
| `limits_reject_an_answer_without_a_single_sample_2d_image` | mip・層・奥行きが 0、または 1 サンプルを含まない答えが `Unsupported` |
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

## device の要る試験（2/3）

Vulkan の device に触る試験。どれも `#[ignore = "requires a Vulkan device"]` を付けていて、`--ignored` を付けたときだけ走る。

### 公開の口からの試験

`crates/contract/tests/backend_vulkan_offscreen_target.rs`（`required-features` は `backend-vulkan` と `graphics`）。

| 試験 | 確かめること |
| ---- | ------------ |
| `graphics_device_creates_a_target_owned_by_the_same_device` | `Profile::Graphics` の device の `graphics()` が `Some` で、`create_offscreen_target(1280, 720, Rgba8Unorm)` が `Ok` を返し、handle の device の識別子と世代が、同じ device の `allocate` の handle の値と等しい |
| `graphics_device_creates_color_and_depth_targets_with_distinct_ids` | `create_offscreen_target_with_depth(1280, 720, Rgba8Unorm, ..)`（`Depth32Float`・`Less`・書き込み有効・消去の値 1.0）が `Ok((色, 深度))` を返し、識別子が違い、device の識別子と世代が等しい |
| `graphics_device_creates_bgra8unorm_and_rgba32float_targets` | `create_offscreen_target(1280, 720, ..)` が `Bgra8Unorm`・`Rgba32Float` のどちらでも `Ok` を返し、handle の device の識別子と世代が、同じ device の `allocate` の handle の値と等しい |
| `compute_only_device_has_no_graphics_ops` | `Profile::ComputeOnly` の device の `graphics()` が `None` |

### 下位の呼び出しを読む試験

`crates/contract/src/backend_vulkan/graphics.rs` の `device_tests`。公開の操作を、具体型の device で呼ぶ。

| 試験 | 確かめること |
| ---- | ------------ |
| `a_color_target_is_an_rgba8_image_in_device_local_memory` | 問合せ・image・確保・結び付け・view を 1 回ずつ、この順に呼ぶ。image の作成に渡す形式は `R8G8B8A8_UNORM`、大きさは 1280 × 720、用途は上の表のもの。Vulkan が返した要る大きさは 1280 × 720 × 4 バイト以上で、その大きさを、`DEVICE_LOCAL` を持ち除く性質を持たない、ヒープに入る型から確保する。破棄は view・image・メモリの順 |
| `a_bgra8_color_target_is_a_b8g8r8a8_image_in_device_local_memory` | 形式が `B8G8R8A8_UNORM` で、そのほかは上の `Rgba8Unorm` の試験と同じ形で照らす |
| `a_color_target_in_rgba32float_is_an_r32g32b32a32_sfloat_image` | 形式が `R32G32B32A32_SFLOAT` で、要る大きさは 1280 × 720 × 16 バイト以上。そのほかは上と同じ形で照らす |
| `a_depth_target_is_a_d32_sfloat_image_of_the_color_size` | 色と深度を両方問い合わせてから、色・深度の順に作る。深度の image の作成に渡す形式は `D32_SFLOAT` で、大きさは色と同じ 1280 × 720。片方ずつ破棄できる |
| `a_failure_partway_releases_the_created_resources_and_the_device_keeps_creating` | image の作成・確保・結び付け・view の作成 × 色・深度 × 2 つの結果コードの 16 通りで 1 つの呼び出しを失敗させ、Vulkan が作り終えた分だけを 1 回ずつ解放し、表に何も残らない。同じ device で次の作成が通り、失敗した作成の識別子は使わない |
| `buffers_and_targets_share_the_allocation_count_limit` | `maxMemoryAllocationCount` の控えを 2 に下げた device で、届いた後の描画先とバッファの確保が、下位の確保を呼ばずに `AllocationFailed`。1 つ空くと、深度つきの作成は色までを作り、深度で拒んで色を解放する。再利用の一覧のバッファは、足りないときに解放される |
| `destroying_a_foreign_stale_or_released_handle_does_nothing` | 別の device・世代違い・識別子違い・破棄した後の handle の破棄は、下位の API を呼ばず、表も変えない |
| `dropping_the_device_releases_the_remaining_targets` | 破棄しなかった描画先を、device の破棄の中で、作った順に view・image・メモリの順で 1 回ずつ解放する |
| `after_a_simulated_loss_creation_is_rejected_and_earlier_targets_are_released`（feature `fault-injection` の下） | 模擬のロストの後の 2 つの作成は、下位の API を呼ばずに今の世代の `DeviceLost`。ロストの前に作った描画先は、`destroy_offscreen_target` と device の破棄のどちらでも 1 回ずつ解放される |

- 呼び出しの順と渡した値は、試験のビルドだけにある控え（同じファイルの `probe`）から読む。公開の操作と device の破棄が使う下位の呼び出しの口 `device_calls` が、試験のビルドでは実物の `VulkanTargetCalls` を控える包みに入れる。失敗させる呼び出しだけは Vulkan を呼ばずに結果コードを返す。公開の面と製品のビルドには出ない
- Vulkan には、作った image の形式と大きさを読み戻す呼び出しが無い。形式・大きさ・用途は 2 段で確かめる。device の要る試験は、下位の呼び出しの口の `create_image` に渡した内容（`TargetSpec`）を読む。その内容から `vkCreateImage` に渡す値を作る `image_create_info` の欄は、下の device に触らない試験が確かめる
- 実効の版が 1.3 以上の device が要る。1.3 未満の device では `Profile::Graphics` の `request` が `DeviceUnavailable` を返し、`Profile::ComputeOnly` の試験のほかは落ちる
- この試験は Vulkan の検証レイヤーを有効にしない。製品の instance も層を要求しないので、検証の報告を見るときは、Vulkan のローダの環境変数で層を足して流す

### device に触らない試験

| 試験 | 確かめること |
| ---- | ------------ |
| `the_create_infos_describe_a_single_2d_image_and_its_whole_view` | `VulkanTargetCalls` が image と view の作成に渡す値（`image_create_info`・`view_create_info`）の欄が、「作る資源」の表のとおり。`pNext` と旗は空 |
| `the_probe_notes_each_call_and_withholds_only_the_failed_one` | 上の控える包みが、呼び出しを順に中へ渡し、失敗させる呼び出しだけを渡さない |
| `the_probe_numbers_a_reused_handle_as_the_later_target` | 破棄の後に同じ値の handle が返っても、上の控えが、後から作った描画先の番号と内容に付ける |

どれも `backend_vulkan::graphics::tests` にある。上限の問合せと `image_create_info` は、種類・並べ方・旗を同じ定数（`IMAGE_TYPE`・`IMAGE_TILING`・`IMAGE_FLAGS`）から、形式・用途を同じ `TargetSpec` から取る。

### 確かめ方（2/3）

device に触らずに数だけ確かめる（`--ignored` は付けない）:

```bash
cargo test -p fandhe-silicon-contract --features backend-vulkan,graphics,fault-injection --lib backend_vulkan::graphics::device_tests
cargo test -p fandhe-silicon-contract --features backend-vulkan,graphics --test backend_vulkan_offscreen_target
```

前者は `13 ignored`（`fault-injection` が無いと 10）、後者は `4 ignored` の形で通る。前者のうち 2 本は TASK-874 の試験で、[vulkan-render-submit.md](vulkan-render-submit.md) にある。前者のうち別の 2 本と後者のうち 1 本は TASK-395 の試験で、[vulkan-offscreen-target-formats.md](vulkan-offscreen-target-formats.md) にある。前者のうち別の 2 本（`targets_of_other_sizes_are_created_with_the_bytes_of_their_image`・`a_target_at_the_size_limit_is_created_or_reports_its_exact_cause`）は TASK-396 の試験で、[vulkan-offscreen-sizes.md](vulkan-offscreen-sizes.md) にある。

## 完了の条件の確かめ（3/3）

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-393。ポインタのみ）。

時点のコミット: `d63f8cae`。

### 内容の項目と試験

| 内容の項目 | 引く試験 | device |
| ---------- | -------- | ------ |
| `create_offscreen_target(1280, 720, Rgba8Unorm)` が `Ok` の handle を返す | `graphics_device_creates_a_target_owned_by_the_same_device`・`a_color_target_is_an_rgba8_image_in_device_local_memory` | 要る（`#[ignore]`） |
| `create_offscreen_target_with_depth(1280, 720, Rgba8Unorm, ..)`（`Depth32Float`・`Less`・書き込み有効・消去の値 1.0）が `Ok((色, 深度))` を返す | `graphics_device_creates_color_and_depth_targets_with_distinct_ids` | 要る（`#[ignore]`） |
| 深度が `D32_SFLOAT` の image で、色と同じ大きさ | 作る関数に渡した内容: `a_depth_target_is_a_d32_sfloat_image_of_the_color_size`。その内容から Vulkan に渡す値: `the_create_infos_describe_a_single_2d_image_and_its_whole_view` | 前者は要る（`#[ignore]`）、後者は要らない |
| 作成の前の照らし・途中の失敗の後始末・破棄 | `plan_rejects_zero_and_over_limit_sizes`・`limits_accept_the_exact_extent_and_reject_one_more`・`a_pair_is_created_in_order_and_released_view_image_memory`・`a_failure_releases_only_what_was_created_and_returns_the_failed_target_bytes`・`the_request_is_checked_in_order_before_any_query`・`take_ignores_foreign_stale_and_unknown_handles` | 要らない |

### 確かめる項目

| # | 確かめる項目 | 方法 | 結果 |
| - | ------------ | ---- | ---- |
| 1 | 試験の宣言 | `graphics.rs` の `device_tests` を `awk '/^mod device_tests/{f=1} f'` で切り出して `grep -c '^[[:space:]]*#\[test\]'`、`grep -c '^[[:space:]]*#\[ignore'`。`backend_vulkan_offscreen_target.rs` の同じ 2 つ。試験の名前は下の (1) の `git grep` | `device_tests` は `#[test]` が 11、`#[ignore` が 11。`backend_vulkan_offscreen_target.rs` は `#[test]` が 4、`#[ignore` が 4。`git grep` の出力は 11 行 |
| 2 | device に触らない試験 | `cargo test -p fandhe-silicon-contract --features backend-vulkan,graphics --lib backend_vulkan::graphics`（`--ignored` は付けていない） | `test result: ok. 22 passed; 0 failed; 10 ignored; 0 measured; 189 filtered out` |
| 3 | 公開の口の試験の数 | `cargo test -p fandhe-silicon-contract --features backend-vulkan,graphics --test backend_vulkan_offscreen_target`（`--ignored` は付けていない） | `test result: ok. 0 passed; 0 failed; 4 ignored; 0 measured; 0 filtered out` |
| 4 | 型検査 | `cargo clippy -p fandhe-silicon-contract --all-targets --features backend-vulkan,graphics -- -D warnings`、同じコマンドの `--all-features` | 2 組とも終了コード 0 |
| 5 | 依存 | `git diff --stat fd93ed3b^ fd93ed3b -- Cargo.lock deps-approved.toml`、`git diff --stat b49bfdb2^ b49bfdb2 -- Cargo.lock deps-approved.toml`、`git diff <段>^ <段> -- crates/contract/Cargo.toml`（2 つの段それぞれ）、`make deps-check` | `Cargo.lock`・`deps-approved.toml` の差は 2 つとも出力なし。`crates/contract/Cargo.toml` の差は、`fd93ed3b` が出力なし、`b49bfdb2` が `[[test]] name = "backend_vulkan_offscreen_target"`・`required-features = ["backend-vulkan", "graphics"]` の節 1 つの追加。`make deps-check` は終了コード 0 |
| 6 | unsafe の個数 | `cargo test -p fandhe-silicon-contract --test backend_vulkan_unsafe_count`、`git diff -U0 <段>^ <段> -- crates \| grep '^[-+]' \| grep -v -e '^--- ' -e '^+++ ' \| grep -c unsafe`（2 つの段それぞれ） | `test result: ok. 1 passed; 0 failed`。`unsafe` を含む足し・消しの行の数は `fd93ed3b` が 9、`b49bfdb2` が 0 |
| 7 | main の push の CI | `gh run view 47943204949 --json conclusion,headSha,jobs`。`git merge-base --is-ancestor <段> <headSha>`（2 つの段それぞれ） | run の conclusion `success`、headSha `0b5ee30be01c88643471565fd45eb814847a0c50`。`make verify (fmt + clippy + test)`・`make verify + build-profiles (macos-latest)`・`make deny (cargo-deny)` が `success`。`fd93ed3b`・`b49bfdb2` はどちらも headSha の祖先（終了コード 0） |

(1) の `device_tests` は `mod device_tests` からファイルの末尾までで、TASK-395 の試験 2 本と TASK-396 の試験 2 本、`fault-injection` の下の試験も含む。(2) の `ignored` は `fault-injection` を付けずに流すので、(1) の `#[ignore` の数より 1 少ない。(5)・(6) の `fd93ed3b^`・`b49bfdb2^` は、各段の 1 つ前のコミット。

(1) の出力（`git grep -n -e "fn <11 本の名前>" d63f8cae -- crates/contract/src/backend_vulkan/graphics.rs crates/contract/tests/backend_vulkan_offscreen_target.rs`）。

```text
d63f8cae:crates/contract/src/backend_vulkan/graphics.rs:1343:    fn plan_rejects_zero_and_over_limit_sizes() {
d63f8cae:crates/contract/src/backend_vulkan/graphics.rs:1410:    fn limits_accept_the_exact_extent_and_reject_one_more() {
d63f8cae:crates/contract/src/backend_vulkan/graphics.rs:1478:    fn a_pair_is_created_in_order_and_released_view_image_memory() {
d63f8cae:crates/contract/src/backend_vulkan/graphics.rs:1546:    fn a_failure_releases_only_what_was_created_and_returns_the_failed_target_bytes() {
d63f8cae:crates/contract/src/backend_vulkan/graphics.rs:1631:    fn the_request_is_checked_in_order_before_any_query() {
d63f8cae:crates/contract/src/backend_vulkan/graphics.rs:1733:    fn take_ignores_foreign_stale_and_unknown_handles() {
d63f8cae:crates/contract/src/backend_vulkan/graphics.rs:1792:    fn the_create_infos_describe_a_single_2d_image_and_its_whole_view() {
d63f8cae:crates/contract/src/backend_vulkan/graphics.rs:2017:    fn a_color_target_is_an_rgba8_image_in_device_local_memory() {
d63f8cae:crates/contract/src/backend_vulkan/graphics.rs:2066:    fn a_depth_target_is_a_d32_sfloat_image_of_the_color_size() {
d63f8cae:crates/contract/tests/backend_vulkan_offscreen_target.rs:30:fn graphics_device_creates_a_target_owned_by_the_same_device() {
d63f8cae:crates/contract/tests/backend_vulkan_offscreen_target.rs:48:fn graphics_device_creates_color_and_depth_targets_with_distinct_ids() {
```

## 段

| 段 | 内容 | Issue |
| -- | ---- | ----- |
| 1/3 | 描画先の作成と破棄と、device に触らない試験 | #4629・#4630 |
| 2/3 | device の要る試験 | #4631・#4632・#4633 |
| 3/3 | 完了の条件の確かめ | #4634 |
