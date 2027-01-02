# Metal の背後実装の device の作成・再利用・要求の照らしの今の姿（TASK-1423）

`MetalDeviceProvider` の `request`、解放したバッファの再利用の一覧、要求の照らしについて、本リポのコードと公開の試験で観測できる事実を置く。
spec の本文は転記しない（[spec-confidentiality](../.claude/rules/spec-confidentiality.md)）。ポインタ: TASK-1423。
取得・診断・確保の全体は [metal-device-request](metal-device-request.md)、所有形態は [metal-device-ownership](metal-device-ownership.md) を見る。

## 所在

| 物 | 場所 |
| -- | ---- |
| `MetalDeviceProvider`・`request_described`・`request_inner`・`request_build` | `crates/contract/src/backend_metal.rs`（`cfg(target_os = "macos")` の内側） |
| `check_memory_hints`・`finish_request` | `crates/contract/src/backend_metal/device_request.rs`（macOS 以外でも組まれる） |
| `shared_slot`・`upgrade_unless_lost`・`SizePool`・`retire`・`retire_disposition`・`take_cached` | 同じファイル（macOS 以外でも組まれる側） |
| `DeviceProvider` | `crates/core/src/device.rs` |
| `DeviceDescriptor` と検査 | `crates/core/src/device_descriptor.rs` |
| `__backend_begin_trace`・`TraceRecording` | `crates/core/src/device_trace.rs` |
| `__backend_scoped`・`__backend_scoped_with_trace` | `crates/core/src/scoped_device.rs` |

## device の作成

`DeviceProvider` が持つ作成の口は、`request(DeviceRequest)` と、記述子を受ける `request_with_descriptor`（[device-descriptor](device-descriptor.md)）の 2 つ。
`MetalDeviceProvider` は両方を `request_described` へ渡す。`request` は既定の記述子を渡すので、結果は既定の記述子の `request_with_descriptor` と同じ。
`request_described` は次のとおり動く。

1. `note_request_call` を呼ぶ（feature `fault-injection` のビルドだけで回数を数える）
2. `request_inner` を、差し込みなし（`Faults::default()`）、共有の表を使う指定、既定の閾値（`MemoryBudgetThresholds::default()`）と記述子で呼ぶ
3. 成功した device を `finish_request` に渡す（申告を照らし、記録を始めて包む）

`request_inner` は `request_build` を既定の `ShaderLogOptions` で呼ぶ。`request_build` の順は次のとおりで、最初に当たった拒否を返す。

| 順 | すること | 拒否 |
| -- | -------- | ---- |
| 1 | 背後実装が Metal かを見る | `InvalidCombination` |
| 2 | 要求の背後実装がビルドに含まれるかを見る（`check_backend_in_build`） | 同関数が返す値 |
| 3 | `profile` を見る（`Graphics` は contract の feature `graphics` が要る。`CpuOnly` と未知の値は拒む） | `InvalidCombination` |
| 4 | 所有形態を見る（`Imported` は中身の型を照らす） | `InvalidCombination` |
| 5 | 記述子の値を照らす（`check_values`） | `InvalidArgument` |
| 6 | ヒントを照らして device の動き（`ReleasedMemory`）に写す（`check_memory_hints`。扱うのは `Performance` と `MemoryUsage`） | `Unsupported { op: "request(memory hints)" }` |
| 7 | ログの指定を照らす（`log_buffer_of`。`request_described` は既定の指定を渡す） | 同関数が返す値 |
| 8 | `Shared` なら共有の表を見る。共有できる device があれば、それを返す | なし |
| 9 | device を得る（`Imported` は渡された device、ほかは `MTLCreateSystemDefaultDevice`） | `DeviceUnavailable` |
| 10 | 閾値の値が読めるかを照らし（`check_thresholds_readable`）、ログを受ける指定があれば用意し、コマンドキューを作る | 各関数が返す値。キューが得られなければ `DeviceUnavailable` |
| 11 | 識別子と世代を払い出し、上限の表を作り、`MetalDevice::new` で device を作って閾値・承諾・ヒントから決まる動きを持たせる | 通し番号が尽きたら `DeviceUnavailable`。`maxThreadsPerThreadgroup` の値の変換（`workgroup_size_of`）の失敗は同関数が返す値 |
| 12 | `Shared` なら共有の表に弱い参照を置く | なし |

`finish_request` は、新しい device と共有の表から受け取った device の両方に、次の順で当たる。失敗したら device を手放してから返す（共有の device は参照を 1 つ手放すだけ）。

| 順 | すること | 拒否 |
| -- | -------- | ---- |
| 1 | 機能・上限・ページ可能の申告を照らす（`check_requirements`） | `CapabilityInsufficient`・`LimitInsufficient`（値の形の誤りは `InvalidArgument`） |
| 2 | 記録を始める（`__backend_begin_trace`。`Trace::Off` はファイルを作らない） | `DeviceUnavailable` |
| 3 | `__backend_scoped_with_trace` で包んで返す | なし |

### `Shared` の共有

- 表は thread local の `SHARED_DEVICES` で、`profile`（`ComputeOnly`・`Graphics`）ごとに弱い参照を 1 つ持つ（番号は `shared_slot`）
- `upgrade_unless_lost` は、持ち主が全部落ちた参照とロスト済みの device を返さない。その場合は新しく作る
- 共有した device は `SharedMetalDevice` で包んで返し、その外側を `__backend_scoped_with_trace` が包む
- `use_table` は、閾値が既定でないか、記述子に実験機能の承諾があるか、ヒントが `MemoryUsage` だと偽になる。偽の要求は共有の表を読み書きせず、新しい device を作る
- 機能・上限・ページ可能の申告と `trace` は `use_table` に関わらず、`finish_request` が要求ごとに受けた記述子で当たる

## 再利用の一覧

`MetalDevice` は、解放したバッファを再利用の一覧（`SizePool`）に置くかを、記述子の `memory_hints` で決める。
`Performance`（既定）の device は一覧に置き、`MemoryUsage` の device は置かない。`Manual` は作成を断る。

| 段 | 関数 | 動き |
| -- | ---- | ---- |
| 解放 | `free`・`destroy` → `release_buffer` | `free` は `ReleaseTo::Pool`、`destroy` は `ReleaseTo::Native`。使った投入が終わっていないか、ビューを貸している間は保留の一覧に置く |
| 回収 | `release_finished` → `finish_release` | 保留のうち、使った投入が終わってビューも戻った物を外し、常駐の集合から外してから `let_go` に渡す |
| 行き先 | `let_go` → `release_to_for` → `retire_disposition` | `MemoryUsage` の device は `ReleaseTo::Pool` を `ReleaseTo::Native` に読み替える。出どころ・置き場の種類・`ReleaseTo` で、参照を手放す・0 で埋めて一覧へ・ネイティブの資源を手放す・0 で埋めて場所を戻す、のどれかに決まる |
| 一覧へ | `retire_entry` → `retire` | 一覧が受け入れる大きさだけ 0 で埋めて入れる。入らない物は手放す |
| 取り出し | `issue_buffer` | 大きさと種類が同じ物が一覧にあれば使い、無ければ Metal のバッファを新しく作る |
| 一時資源の領域 | `finish_transient` → `finish_region` | 0 で埋めた場所を空きへ戻す。`Performance` の device は空の領域を 1 つ残し、`MemoryUsage` の device は空の領域を全部手放す |
| 手放し | `release_cached_memory` → `take_cached` | 一覧のバッファと、一時資源の空の領域を手放し、その長さの合計を返す |

- `retire_disposition` が 0 で埋めて一覧へ回すのは、`allocate` の系で作った `GpuOnly` でないバッファを `ReleaseTo::Pool` で手放すときだけ（`MemoryUsage` の device ではこの組にならない）
- `MemoryUsage` の device でも、投入の完了かビューの返却を待って保留の一覧に置く動きは同じ。手放すのはその後の回収
- 一覧の上限は、件数 16（`POOL_MAX_ENTRIES`）と大きさの合計 64 MiB（`POOL_MAX_BYTES`）

## 要求の照らし

### 作成のとき

- `DeviceRequest` の組の次に、記述子の値とヒントを Metal の API より前に照らす（上の表の 5・6）
- 機能・上限・ページ可能の申告は、device を作った後に adapter の能力の問合せに当てる。申告は `query` と `limits()` の値を変えない
- `trace` が `Directory` なら記録を始めて包む。`Device::trace_status` は、記録つきなら `Recording`（書き込みが失敗して止まれば `Stopped`）、記録なしなら `NotRecording`

### パイプラインを作るとき

| 口 | 照らし |
| -- | ------ |
| `create_pipeline_with_requirements` | `check_experimental_use` の後、`accept_compute_request` の中の `check_requirements`（どちらも Metal の API を呼ぶ前） |
| `new_render_pipeline_requiring` | `check_experimental_use` の後、`check_requirements`（どちらも `new_render_pipeline` を呼ぶ前） |

- 承諾の無い device（`request` で作った device を含む）は、上の表の 2 つの口で `feature:EXPERIMENTAL_` の鍵の要求を宣言した作成を、能力を照らす前に `InvalidArgument` で返す。宣言しない作成は承諾を見ない
- 承諾は能力の照らしを緩めない。`FEATURE_EXPERIMENTAL_COOPERATIVE_MATRIX` の行は、Apple の family が 7 以上なら満たす側になる（`METAL_FEATURE_TABLE`）
- `PAGEABLE_DEVICE_MEMORY` の問合せは、捕捉の値に依らず `Unsupported`（理由 `NoApi`。`metal_residency_query`）なので、`pageable_device_memory` を指定した作成は `CapabilityInsufficient`

## 公開の試験

「device」の欄が「要る」の試験は `#[ignore]` が付き、`--ignored` を付けたときだけ走る。

| 確かめること | 試験 | 場所 | device |
| ------------ | ---- | ---- | ------ |
| 要求の組の拒否と照らす順 | `request_rejects_other_backends_as_invalid_combination`・`request_rejects_cpu_only_as_invalid_combination`・`request_rejects_graphics_without_the_graphics_feature`・`request_rejects_imported_with_a_mismatched_payload_as_invalid_combination`・`request_checks_backend_and_profile_before_the_imported_payload`・`request_checks_profile_before_ownership` | `crates/contract/tests/backend_metal_request.rs`（macOS） | 要らない |
| ほかの背後実装の provider を呼ばない | `metal_request_failures_call_no_other_backend_provider` | `crates/contract/tests/backend_metal_request_no_other_provider.rs`（macOS） | 要らない |
| 戻りが 1 か所で包まれる | `each_provider_wraps_the_device_it_returns` | `crates/contract/tests/scoped_provider_wiring.rs` | 要らない |
| 値の誤り・扱わないヒントの拒否と、背後実装の違いが先に当たること | `a_descriptor_with_a_wrong_value_is_an_invalid_argument`・`manual_hints_are_unsupported`・`the_backend_mismatch_comes_before_the_descriptor_values` | `crates/contract/tests/backend_metal_request.rs`（macOS） | 要らない |
| 値とヒントは device の取得の前、ほかの指定は取得まで進むこと | `values_and_hints_are_refused_before_the_device_is_taken`・`other_settings_reach_the_device` | `backend_metal.rs` の `described_request_tests`（macOS） | 要らない |
| 申告の照らし・記録の開始・拒否で device が手放されること | `performance_keeps_memory_usage_returns_and_manual_is_refused`・`no_claim_wraps_without_a_recording`・`a_met_claim_changes_neither_the_query_nor_the_limits`・`claims_are_checked_before_the_recording_and_refusals_drop_the_device`・`a_recording_is_made_only_for_an_accepted_device_that_asks_for_it` | `backend_metal/device_request.rs`（試験用の device。feature `test-support`） | 要らない |
| 照らす順（ソースの字句） | `values_and_hints_are_checked_before_the_shared_table_and_metal`・`the_memory_hint_reaches_the_device_and_keeps_returning_devices_off_the_shared_table`・`releases_are_rerouted_only_after_the_submissions_finish`・`claims_are_checked_after_the_device_and_before_the_recording`・`consent_is_checked_before_the_capabilities_and_the_compile` | `crates/contract/tests/backend_metal_descriptor_source.rs` | 要らない |
| 共有の表の場所と、取り出しの条件 | `slots_differ_for_compute_and_graphics_only`・`empty_or_dropped_slots_give_none`・`live_slot_gives_the_same_value_unless_lost` | `backend_metal.rs` の `shared_table_tests` | 要らない |
| `Shared` の共有と作り直し | `two_shared_requests_share_one_device_and_its_buffers`・`a_loss_on_one_shared_device_reaches_the_other_and_the_next_request_is_new`・`a_shared_request_on_another_thread_gets_a_different_device` | `crates/contract/tests/backend_metal_shared.rs`（macOS） | 要る |
| 解放の行き先 | `retire_disposition_follows_the_origin_and_the_request`・`retire_disposition_keeps_gpu_only_buffers_out_of_the_pool` | `backend_metal.rs` | 要らない |
| `MemoryUsage` の行き先と、空の領域の手放し | `every_combination_has_the_expected_disposition`・`a_release_waits_for_its_submission_before_it_is_rerouted`・`only_a_returning_device_gives_back_every_empty_region`・`a_region_with_a_held_place_is_not_given_back` | `backend_metal.rs` の `released_memory_tests` | 要らない |
| 一覧の上限と、ゼロ化してから入れる順 | `pool_rejects_past_the_entry_limit_and_keeps_its_contents`・`pool_rejects_past_the_byte_limit_and_overflow`・`retire_zeroes_then_puts_when_the_pool_accepts`・`retire_does_not_zero_a_size_the_pool_will_not_accept`・`cached_memory_is_the_pool_and_the_empty_regions` | `backend_metal.rs` | 要らない |
| 再利用と保留 | `reused_buffers_never_expose_previous_contents_over_1000_rounds`・`the_pool_is_bounded_and_matches_only_the_same_length`・`the_pending_list_decides_when_a_freed_buffer_returns_to_the_pool`・`destroying_an_unused_buffer_skips_the_reuse_pool` | `backend_metal.rs` | 要る |
| 一覧の手放し | `releasing_the_cache_returns_only_pooled_buffers` | `crates/contract/src/backend_metal/imp/resource_report_device_tests.rs` | 要る |
| 満たさない申告・満たす申告・ページ可能の指定 | `an_unmet_feature_claim_returns_no_device`・`a_limit_claim_above_the_device_value_returns_no_device`・`a_met_claim_changes_neither_the_query_nor_the_limits`・`a_pageable_memory_claim_returns_no_device` | `crates/contract/src/backend_metal/imp/device_descriptor_device_tests.rs` | 要る |
| 断った後の共有の device | `a_refused_shared_request_leaves_the_shared_device_usable` | `crates/contract/src/backend_metal/imp/device_descriptor_device_tests.rs` | 要る |
| 承諾の有無とパイプラインの作成（描画の 1 本は feature `graphics`） | `an_experimental_declaration_without_consent_makes_no_pipeline`・`an_experimental_declaration_with_consent_follows_the_capability`・`a_render_pipeline_declaration_follows_the_consent` | `crates/contract/src/backend_metal/imp/device_descriptor_device_tests.rs` | 要る |
| 記録の行・始められない記録先・指定の無いとき・要求ごとのファイル | `a_recording_holds_one_line_per_operation`・`a_recording_that_cannot_begin_returns_no_device`・`no_trace_setting_makes_no_file`・`a_refused_claim_makes_no_recording`・`each_shared_request_has_its_own_recording` | `crates/contract/src/backend_metal/imp/device_descriptor_device_tests.rs` | 要る |
| 投入をはさんだ確保と解放の繰り返しで、ヒントごとの保持の件数とバイト数 | `repeated_allocations_are_kept_only_with_the_performance_hint` | `crates/contract/src/backend_metal/imp/device_descriptor_device_tests.rs` | 要る |
| 全部空いた一時資源の領域を、ヒントごとに残すか手放すか | `empty_transient_regions_are_kept_only_with_the_performance_hint` | `crates/contract/src/backend_metal/imp/device_descriptor_device_tests.rs` | 要る |
| 使用量の上限を指定しない device で、確保の成否と新しいバッファの中身が 0 であることがヒントで変わらない | `the_hint_changes_neither_the_result_nor_the_zeroed_contents` | `crates/contract/src/backend_metal/imp/device_descriptor_device_tests.rs` | 要る |
| 協調行列の問合せの値 | `selected_features_return_the_expected_values` | `crates/contract/tests/backend_metal_capability.rs` | 要る |
| ページ可能の問合せの値 | `the_four_keys_follow_the_rule` | `backend_metal.rs` | 要らない |
| 記述子の値の検査と申告の照らし（core の型） | `the_first_mistake_is_consent_then_level_then_range`・`features_come_before_limits_and_the_first_failure_stops`・`pageable_memory_is_checked_after_the_features_and_the_limits` | `crates/core/tests/device_descriptor_values.rs`・`device_descriptor_requirements.rs` | 要らない |
| 記録の開始（core） | `off_begins_nothing`・`a_missing_directory_a_file_and_an_empty_path_are_refused_without_a_path` | `crates/core/tests/device_trace_file.rs` | 要らない |

- `device_descriptor_values.rs` などの core の試験は core の型と関数を確かめる物で、Metal の口は通らない
- Metal の device の上の申告・記録・承諾・メモリのヒントの試験は `crates/contract/src/backend_metal/imp/device_descriptor_device_tests.rs` にある。どれも `#[ignore]` で、流していない

## 確かめ方

- device に触らない試験: `cargo test -p fandhe-silicon-contract --features backend-metal,fault-injection,native-blocking-wait,test-support`（macOS 向けの試験は macOS で走る）
- device の要る試験の手順: [metal-run-procedure](metal-run-procedure.md)
- 記述子の申告・承諾・記録・メモリのヒントの、device の要る試験（流していない）:

```bash
cargo test -p fandhe-silicon-contract --features backend-metal,graphics --lib device_descriptor_device_tests -- --ignored --test-threads=1
```
