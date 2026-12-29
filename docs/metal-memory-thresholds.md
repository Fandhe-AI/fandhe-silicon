# Metal のメモリの予算の閾値 `MemoryBudgetThresholds`（TASK-1397）

## 記録の所在

private spec 側の記録に従う（ポインタのみ）。`docs/spec/05-tasks.md` の TASK-1397。

## 現状（1/6）

base は `9ff38057`。コードと公開テストが示す事実だけを置く。

| 項目 | 事実 |
| ---- | ---- |
| 閾値の型 | `fandhe_silicon_core::instance::MemoryBudgetThresholds`。欄は `for_resource_creation`・`for_device_loss`（どちらも `Option<u8>`。既定は `None`） |
| 閾値を運ぶ口 | `InstanceDescriptor` の欄から、束ねる instance が背後実装の部品へ `PartContext` で渡す。Metal の部品は無く、`request_with` と `BundledInstance` は Metal の device を作らない（[instance-adapter](instance-adapter.md)） |
| `MetalDeviceProvider::request` | `DeviceRequest` だけを受け、閾値を受けない |
| 予算と使用量 | `MemoryOps::memory_report` が `recommendedMaxWorkingSetSize` と `currentAllocatedSize` を読む（[memory-usage-report](memory-usage-report.md)） |
| ロストの経路 | 理由 `Unknown` の実際のロストと模擬のロストは、同じ本体で世代を取り直し、通知先を 1 回呼ぶ（[metal-device-lost](metal-device-lost.md)） |
| 通知先の登録 | Metal の device の `set_lost_callback` は、feature `fault-injection` の下にある |

確かめ方:

```bash
grep -n 'memory_budget_thresholds' crates/contract/src/instance.rs crates/contract/src/instance/part.rs
grep -n 'fn memory_report' crates/contract/src/backend_metal.rs
grep -n -B1 'impl DeviceLostNotify for MetalDevice' crates/contract/src/backend_metal.rs
```

## 資源の作成の閾値（2/6）

`MetalDevice` は閾値の値を持つ。`MetalDeviceProvider::request` で作る device は 2 欄とも `None` で、下の照らしは下位の値を読まずに通る。
`None` でない値を渡す公開の口は無い。

`for_resource_creation` があるとき、作成は `(usage + size) * 100 >= budget * percent` なら `AllocationFailed { requested_bytes: size }` を返し、作成の Metal の API を呼ばない。
`usage` は `currentAllocatedSize`、`budget` は `recommendedMaxWorkingSetSize` のこの時点の値で、和と積は `u128` で計算する。

| 作成の操作 | `size` |
| ---------- | ------ |
| `allocate`・`allocate_placed`・`allocate_transient` | 受けた `byte_len` |
| `create_texture` | 失敗の値に載せる長さ（mip 0 の全部の層・サンプル） |
| `create_offscreen_target`・`create_offscreen_target_with_depth` | 描画先 1 つずつの、1 画素のバイト数 × 幅 × 高さ |
| `create_query_set` | 個数 × 問合せ 1 つの結果のバイト数 |

- 予算が 0（読めない）の device に閾値を指定した要求は、コマンドキューを作る前に `Unsupported`（`op` は `request`）。閾値を指定した要求は、`Shared` でも共有の表を読み書きしない

| 試験（どの OS でも流れる） | 確かめること |
| ------------------------- | ------------ |
| `the_budget_threshold_is_reached_at_the_exact_share`・`the_budget_threshold_does_not_wrap_at_the_largest_values` | 比べる式の境界と、大きい値で折り返さないこと |
| `a_creation_over_the_threshold_reports_the_requested_bytes`・`thresholds_need_a_readable_budget` | 返すエラーの値 |
| `every_resource_creation_is_checked_before_metal_is_called`・`a_thresholded_request_checks_the_budget_and_skips_the_shared_table` | 作成の操作が Metal の API の前に照らすこと（ソースの字句） |

```bash
cargo test -p fandhe-silicon-contract --no-default-features --features backend-metal,graphics --lib threshold
cargo test -p fandhe-silicon-contract --features backend-metal,graphics --test backend_metal_memory_threshold_source
```

## 喪失の閾値（3/6）

`for_device_loss` があるとき、ロストを照らす所（操作の先頭など）で `usage * 100 >= budget * percent` を読み、当たれば実際のロストの検出と同じ印を立てる。
ロストへの移しと通知は、実際のロストと同じ本体が行い、理由は `DeviceLostReason::Unknown`。
通知先の登録は、ほかのロストと同じく feature `fault-injection` の下にある。

| 試験（どの OS でも流れる） | 確かめること |
| ------------------------- | ------------ |
| `the_loss_threshold_is_observed_before_the_lost_state_is_answered` | ロストを照らす所が、値を返す前に閾値を読み、同じ印を使うこと（ソースの字句） |

## device の要る試験: 作成の閾値（4/6）

`crates/contract/src/backend_metal/imp/memory_threshold_device_tests.rs`。どれも `#[ignore]` で、流していない。
閾値を超える状態は、照らしに使う予算を試験専用の欄 `budget_override` で小さくするか、割合を 0 にして作る。閾値を指定した要求は、試験専用の `request_with_thresholds` を通る。

| 試験 | 確かめること |
| ---- | ------------ |
| `each_buffer_operation_is_refused_before_the_allocation` | 3 つのバッファの作成が要求の長さの `AllocationFailed` で、Metal の確保を呼ばず、使用中の量が増えない |
| `the_current_usage_is_added_to_the_requested_size` | 持っているバッファの分を足して比べる |
| `no_threshold_refuses_nothing` | 閾値が無ければ、小さい予算でも断らない |
| `a_reused_buffer_is_counted_like_a_new_one` | 再利用の一覧にある大きさでも同じに断る |
| `textures_and_targets_are_refused`（`graphics`） | テクスチャと描画先の作成を断る |
| `query_sets_are_refused` | 問合せの組の作成を断る |
| `a_requested_threshold_reaches_the_device` | 要求した閾値が device に届く（割合 0 は断り、255 は通す） |
| `a_thresholded_shared_request_does_not_take_the_shared_device` | 閾値を指定した `Shared` の要求は、指定の無い共有の device を受け取らない |

確保の大きさは、再利用の一覧にあるバッファを使う場合も、要求の長さで数える。

```bash
cargo test -p fandhe-silicon-contract --features backend-metal,graphics --lib memory_threshold_device_tests -- --ignored --test-threads=1
```

## device の要る試験: 喪失の閾値（5/6）

同じファイルの `loss` module（feature `fault-injection` の下）。どれも `#[ignore]` で、流していない。

| 試験 | 確かめること |
| ---- | ------------ |
| `crossing_the_loss_threshold_loses_the_device_once` | 確保で閾値を越えると、次の操作が `DeviceLost`。通知先は理由 `Unknown` で 1 回、世代は 1 回だけ進む |
| `no_loss_without_a_threshold_or_below_it` | 閾値が無いときと届かないときは失わない |
| `a_requested_loss_threshold_reaches_the_device` | 要求した閾値が device に届く |
| `a_buffer_in_flight_stays_held_after_the_threshold_loss` | 閾値で失った後に `free` したコピー元は、コピーが終わるまで `pending_release_count` が 1 のまま |

作成が閾値を越えさせた場合、その作成は成功し、次の操作が `DeviceLost` を返す。

```bash
cargo test -p fandhe-silicon-contract --features backend-metal,fault-injection --lib memory_threshold_device_tests::loss -- --ignored --test-threads=1
```
