# Metal の背後実装の device の作成・再利用・要求の照らしの今の姿（TASK-1423）

`MetalDeviceProvider` の `request`、解放したバッファの再利用の一覧、要求の照らしについて、本リポのコードと公開の試験で観測できる事実を置く。
spec の本文は転記しない（[spec-confidentiality](../.claude/rules/spec-confidentiality.md)）。ポインタ: TASK-1423。
取得・診断・確保の全体は [metal-device-request](metal-device-request.md)、所有形態は [metal-device-ownership](metal-device-ownership.md) を見る。

## 所在

| 物 | 場所 |
| -- | ---- |
| `MetalDeviceProvider`・`request_inner`・`request_build` | `crates/contract/src/backend_metal.rs`（`cfg(target_os = "macos")` の内側） |
| `shared_slot`・`upgrade_unless_lost`・`SizePool`・`retire`・`retire_disposition`・`take_cached` | 同じファイル（macOS 以外でも組まれる側） |
| `DeviceProvider` | `crates/core/src/device.rs` |
| `DeviceDescriptor` と検査 | `crates/core/src/device_descriptor.rs` |
| `__backend_begin_trace`・`TraceRecording` | `crates/core/src/device_trace.rs` |
| `__backend_scoped`・`__backend_scoped_with_trace` | `crates/core/src/scoped_device.rs` |

## device の作成

`DeviceProvider` が持つ作成の口は、`request(DeviceRequest)` と、記述子を受ける `request_with_descriptor`（[device-descriptor](device-descriptor.md)）の 2 つ。
`MetalDeviceProvider` は後者を上書きしないので、値の誤りは `InvalidArgument`、既定の記述子は `request` と同じ結果、ほかは `Unsupported` になる。
`MetalDeviceProvider::request` は次のとおり動く。

1. `note_request_call` を呼ぶ（feature `fault-injection` のビルドだけで回数を数える）
2. `request_inner` を、差し込みなし（`Faults::default()`）、共有の表を使う指定、既定の閾値（`MemoryBudgetThresholds::default()`）で呼ぶ
3. 成功した device を `__backend_scoped` で包んで返す

`request_inner` は `request_build` を既定の `ShaderLogOptions` で呼ぶ。`request_build` の順は次のとおりで、最初に当たった拒否を返す。

| 順 | すること | 拒否 |
| -- | -------- | ---- |
| 1 | 背後実装が Metal かを見る | `InvalidCombination` |
| 2 | 要求の背後実装がビルドに含まれるかを見る（`check_backend_in_build`） | 同関数が返す値 |
| 3 | `profile` を見る（`Graphics` は contract の feature `graphics` が要る。`CpuOnly` と未知の値は拒む） | `InvalidCombination` |
| 4 | 所有形態を見る（`Imported` は中身の型を照らす） | `InvalidCombination` |
| 5 | ログの指定を照らす（`log_buffer_of`。`request` は既定の指定を渡す） | 同関数が返す値 |
| 6 | `Shared` なら共有の表を見る。共有できる device があれば、ここで返す | なし |
| 7 | device を得る（`Imported` は渡された device、ほかは `MTLCreateSystemDefaultDevice`） | `DeviceUnavailable` |
| 8 | 閾値の値が読めるかを照らし（`check_thresholds_readable`）、ログを受ける指定があれば用意し、コマンドキューを作る | 各関数が返す値。キューが得られなければ `DeviceUnavailable` |
| 9 | 識別子と世代を払い出し、上限の表を作り、`MetalDevice::new` で device を作る | 通し番号が尽きたら `DeviceUnavailable`。`maxThreadsPerThreadgroup` の値の変換（`workgroup_size_of`）の失敗は同関数が返す値 |
| 10 | `Shared` なら共有の表に弱い参照を置く | なし |

### `Shared` の共有

- 表は thread local の `SHARED_DEVICES` で、`profile`（`ComputeOnly`・`Graphics`）ごとに弱い参照を 1 つ持つ（番号は `shared_slot`）
- `upgrade_unless_lost` は、持ち主が全部落ちた参照とロスト済みの device を返さない。その場合は新しく作る
- 共有した device は `SharedMetalDevice` で包んで返し、その外側を `__backend_scoped` が包む

## 再利用の一覧

`MetalDevice` は、解放したバッファを再利用の一覧（`SizePool`）に置く。作成の要求の側に、この動きを切り替える指定は無い。

| 段 | 関数 | 動き |
| -- | ---- | ---- |
| 解放 | `free`・`destroy` → `release_buffer` | `free` は `ReleaseTo::Pool`、`destroy` は `ReleaseTo::Native`。使った投入が終わっていないか、ビューを貸している間は保留の一覧に置く |
| 回収 | `release_finished` → `finish_release` | 保留のうち、使った投入が終わってビューも戻った物を外し、常駐の集合から外してから `let_go` に渡す |
| 行き先 | `let_go` → `retire_disposition` | 出どころ・置き場の種類・`ReleaseTo` で、参照を手放す・0 で埋めて一覧へ・ネイティブの資源を手放す・0 で埋めて場所を戻す、のどれかに決まる |
| 一覧へ | `retire_entry` → `retire` | 一覧が受け入れる大きさだけ 0 で埋めて入れる。入らない物は手放す |
| 取り出し | `issue_buffer` | 大きさと種類が同じ物が一覧にあれば使い、無ければ Metal のバッファを新しく作る |
| 手放し | `release_cached_memory` → `take_cached` | 一覧のバッファと、一時資源の空の領域を手放し、その長さの合計を返す |

- `retire_disposition` が 0 で埋めて一覧へ回すのは、`allocate` の系で作った `GpuOnly` でないバッファを `ReleaseTo::Pool` で手放すときだけ
- 一覧の上限は、件数 16（`POOL_MAX_ENTRIES`）と大きさの合計 64 MiB（`POOL_MAX_BYTES`）

## 要求の照らし

### 作成のとき

- `request` が照らすのは、上の表の `DeviceRequest` の組と、device を得るまでの失敗
- Metal の背後実装は `request_with_descriptor` を上書きしないので、既定でない `DeviceDescriptor`（必要な機能・上限の申告、実験機能の承諾、`MemoryHints`、`Trace`、`pageable_device_memory`）では device を作らない
- Metal の背後実装のコードは `check_values`・`check_requirements` を呼ばない（`check_values` は core の既定の中身が呼ぶ）
- `request` は `__backend_begin_trace` を呼ばず、記録なしの `__backend_scoped` で包むので、呼び出しの記録のファイルは作られない
- 記録の書き込みの失敗は `Device::trace_status` で読める。Metal の device は記録を付けないので `NotRecording` を返す

### パイプラインを作るとき

| 口 | 能力の照らし |
| -- | ------------ |
| `create_pipeline_with_requirements` | `accept_compute_request` の中の `check_requirements`（Metal の API を呼ぶ前） |
| `new_render_pipeline_requiring` | `check_requirements`（`new_render_pipeline` を呼ぶ前） |

- どちらも、実験機能の承諾（`check_experimental_use`）は照らさない。`feature:EXPERIMENTAL_` の鍵の要求も、能力の照らしだけを通る
- `FEATURE_EXPERIMENTAL_COOPERATIVE_MATRIX` の行は、Apple の family が 7 以上なら満たす側になる（`METAL_FEATURE_TABLE`）
- `PAGEABLE_DEVICE_MEMORY` の問合せは、捕捉の値に依らず `Unsupported`（理由 `NoApi`。`metal_residency_query`）

## 公開の試験

「device」の欄が「要る」の試験は `#[ignore]` が付き、`--ignored` を付けたときだけ走る。

| 確かめること | 試験 | 場所 | device |
| ------------ | ---- | ---- | ------ |
| 要求の組の拒否と照らす順 | `request_rejects_other_backends_as_invalid_combination`・`request_rejects_cpu_only_as_invalid_combination`・`request_rejects_graphics_without_the_graphics_feature`・`request_rejects_imported_with_a_mismatched_payload_as_invalid_combination`・`request_checks_backend_and_profile_before_the_imported_payload`・`request_checks_profile_before_ownership` | `crates/contract/tests/backend_metal_request.rs`（macOS） | 要らない |
| ほかの背後実装の provider を呼ばない | `metal_request_failures_call_no_other_backend_provider` | `crates/contract/tests/backend_metal_request_no_other_provider.rs`（macOS） | 要らない |
| 戻りが 1 か所で包まれる | `each_provider_wraps_the_device_it_returns` | `crates/contract/tests/scoped_provider_wiring.rs` | 要らない |
| 共有の表の場所と、取り出しの条件 | `slots_differ_for_compute_and_graphics_only`・`empty_or_dropped_slots_give_none`・`live_slot_gives_the_same_value_unless_lost` | `backend_metal.rs` の `shared_table_tests` | 要らない |
| `Shared` の共有と作り直し | `two_shared_requests_share_one_device_and_its_buffers`・`a_loss_on_one_shared_device_reaches_the_other_and_the_next_request_is_new`・`a_shared_request_on_another_thread_gets_a_different_device` | `crates/contract/tests/backend_metal_shared.rs`（macOS） | 要る |
| 解放の行き先 | `retire_disposition_follows_the_origin_and_the_request`・`retire_disposition_keeps_gpu_only_buffers_out_of_the_pool` | `backend_metal.rs` | 要らない |
| 一覧の上限と、ゼロ化してから入れる順 | `pool_rejects_past_the_entry_limit_and_keeps_its_contents`・`pool_rejects_past_the_byte_limit_and_overflow`・`retire_zeroes_then_puts_when_the_pool_accepts`・`retire_does_not_zero_a_size_the_pool_will_not_accept`・`cached_memory_is_the_pool_and_the_empty_regions` | `backend_metal.rs` | 要らない |
| 再利用と保留 | `reused_buffers_never_expose_previous_contents_over_1000_rounds`・`the_pool_is_bounded_and_matches_only_the_same_length`・`the_pending_list_decides_when_a_freed_buffer_returns_to_the_pool`・`destroying_an_unused_buffer_skips_the_reuse_pool` | `backend_metal.rs` | 要る |
| 一覧の手放し | `releasing_the_cache_returns_only_pooled_buffers` | `crates/contract/src/backend_metal/imp/resource_report_device_tests.rs` | 要る |
| 協調行列の問合せの値 | `selected_features_return_the_expected_values` | `crates/contract/tests/backend_metal_capability.rs` | 要る |
| ページ可能の問合せの値 | `the_four_keys_follow_the_rule` | `backend_metal.rs` | 要らない |
| 記述子の値の検査と申告の照らし（core の型） | `the_first_mistake_is_consent_then_level_then_range`・`features_come_before_limits_and_the_first_failure_stops`・`pageable_memory_is_checked_after_the_features_and_the_limits` | `crates/core/tests/device_descriptor_values.rs`・`device_descriptor_requirements.rs` | 要らない |
| 記録の開始（core） | `off_begins_nothing`・`a_missing_directory_a_file_and_an_empty_path_are_refused_without_a_path` | `crates/core/tests/device_trace_file.rs` | 要らない |

- `DeviceDescriptor` と記録の試験は core の型と関数を確かめる物で、Metal の `request` は通らない
- `request` が記述子を受けないこと、記録を始めないこと、承諾を照らさないことを直接確かめる試験は無い（上の記述はソースによる）

## 確かめ方

- device に触らない試験: `cargo test -p fandhe-silicon-contract --features backend-metal,fault-injection,native-blocking-wait`（macOS 向けの試験は macOS で走る）
- device の要る試験の手順: [metal-run-procedure](metal-run-procedure.md)
