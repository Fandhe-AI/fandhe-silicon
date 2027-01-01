# Vulkan の背後実装の device の所有形態

Vulkan の背後実装の `DeviceProvider::request` が `DeviceOwnership` を扱う動きの所在と、本リポで観測できる事実を置く。
private spec 側の記録に従う（ポインタのみ）。`docs/spec/05-tasks.md` の TASK-171。device の取得の全体は [vulkan-device-request](vulkan-device-request.md) にある。

## 所在

| 項目 | 事実 |
| ---- | ---- |
| 実装 | `crates/contract/src/backend_vulkan.rs` の `check_request`・`created_ownership`・`SHARED_DEVICES` と `VulkanDeviceProvider::request`。`Shared` の表と、分け合う device の値は `crates/contract/src/shared_device.rs` |
| cfg | feature `backend-vulkan` かつ `not(target_arch = "wasm32")`。Apple の target では `backend-vulkan-portability` も要る（[vulkan-apple-build](vulkan-apple-build.md)） |
| 契約の文 | `VulkanDeviceProvider` の rustdoc |

## 所有形態ごとの戻り

| 所有形態 | 戻り |
| -------- | ---- |
| `ProductIndependent` | 要求のたびに新しい device |
| `Shared` | 下の節 |
| `Imported` | `Unsupported { op: "request(DeviceOwnership::Imported)", .. }`。device を作る前に返す |

## `Shared`

| 項目 | 事実 |
| ---- | ---- |
| 表 | `request` を呼んだスレッドごとに `SHARED_DEVICES` を持つ。`profile` ごとの場所に device への弱い参照を 1 つ持ち、device を生かし続けない |
| 使い回す device | 同じスレッド・同じ `profile` で、生きていてロストしていないもの。使い回すときは instance を作らず、GPU も選び直さない |
| 新しく作るとき | 場所が空、全部を手放した後、ロストの後。GPU の選び方は `ProductIndependent` と同じ。作成に失敗したら場所は変わらない |
| 分け合わない相手 | 別のスレッドの `Shared`・`ProductIndependent`。`ComputeOnly` と `Graphics` も別の device になる |
| 返す値 | `ownership()` は `Shared`。どの口も同じ device に委ねるので、バッファも投入も `errors()` も同じものになる |
| 差し込みの入口 | `VulkanLoaderMissingProvider` など 8 個は表を使わず、検査の後に差し込みの失敗を返す |

### 投入・ロスト・破棄

| 項目 | 事実 |
| ---- | ---- |
| queue | 分け合う値どうしは `VkQueue` を 1 つだけ持つ。投入は、投入済みの表と同じ錠（`QueueState`）の中だけで積む |
| 投入 | どちらから積んでも投入済みの表は 1 つ。`poll_device` は、もう片方が積んだ投入も数える |
| 使用中のバッファ | もう片方の投入が使っている間は、`upload` を `InvalidArgument` で拒む |
| 1 つを手放すとき | 参照を手放すだけで、待たずに戻る。積んだ投入と、登録した完了の通知先は残る |
| 最後の 1 つを手放すとき | device の `Drop` が、投入の終わりを待ってから資源を解放する。`destroy` でも同じ |
| 手放した後のハンドル | 次の device は識別子が違うので、前のバッファは `DeviceMismatch` になる |
| ロスト | どちらの操作で見つけても、両方が `DeviceLost` を返す |
| 要求の中のロストの照らし | 使い回す前に `loss_observed` が、終わりを確かめていない投入の fence を問い合わせる。ロストと分かれば新しい device を作る。要求の中では通知先を呼ばない。ロストの通知先は、前の device の次の操作で呼ばれる |

## 試験

device に触らないもの:

| 試験 | 確かめること |
| ---- | ------------ |
| `imported_is_unsupported`（`crates/contract/tests/backend_vulkan_request.rs`） | `Imported` は `Unsupported` |
| `a_shared_request_passes_the_checks_and_reaches_the_injected_failure`（`crates/contract/tests/backend_vulkan_fault.rs`、feature `fault-injection`） | `Shared` は検査を通り、device の作成へ進む |
| `a_created_device_reports_the_requested_ownership`（`backend_vulkan.rs` の `tests`） | 作る device の `ownership()` の値 |
| `a_mark_or_a_recorded_loss_is_known_without_a_notification`（`backend_vulkan.rs`） | 要求の中のロストの照らしは、状態を変えず、通知先を呼ばない |
| `only_shared_requests_use_the_table`（`shared_device.rs` の `tests`。下の 2 つも同じ） | 表を使うのは `Shared` だけで、ほかの所有形態は毎回作る |
| `a_shared_request_makes_a_device_when_none_can_be_shared` | `profile` の違い・ロスト・全部を手放した後で作り直す |
| `another_thread_uses_its_own_table` | 別のスレッドは別の表を使う |

表と分け合う値の部品の試験は、[cuda-device-ownership](cuda-device-ownership.md) の「試験」にもある。

```bash
cargo test -p fandhe-silicon-contract --features backend-vulkan --test backend_vulkan_request
cargo test -p fandhe-silicon-contract --features backend-vulkan,fault-injection --test backend_vulkan_fault
cargo test -p fandhe-silicon-contract --features backend-vulkan --lib a_created_device_reports_the_requested_ownership
cargo test -p fandhe-silicon-contract --features backend-vulkan --lib a_mark_or_a_recorded_loss_is_known
cargo test -p fandhe-silicon-contract --features backend-vulkan --lib shared_device
```

device の要るものは `crates/contract/tests/backend_vulkan_shared.rs`（feature `backend-vulkan`・`native-blocking-wait`）と、`backend_vulkan.rs` の `loss_detection_device_tests` に置く。どれも `#[ignore = "requires a Vulkan device"]` を付けていて、`--ignored` を付けたときだけ走る。

| 試験 | 確かめること |
| ---- | ------------ |
| `two_shared_requests_share_one_device_and_its_buffers` | 同じスレッドの 2 回の `Shared` は世代と `errors()` が同じで、互いのバッファを読める |
| `the_rest_stay_usable_until_the_last_one_is_gone` | 片方を落としても `destroy` しても残りが使え、全部を手放した後は新しい device になり、前のバッファは `DeviceMismatch` |
| `a_live_shared_device_does_not_answer_a_rejected_request` | 分け合う device が生きていても、背後実装・プロファイル・`Imported` の拒否は変わらない |
| `shared_and_product_independent_devices_do_not_share` | `ProductIndependent` とは世代が違い、互いのバッファが `DeviceMismatch` |
| `shared_requests_with_different_profiles_get_different_devices`（feature `graphics`） | `ComputeOnly` と `Graphics` は別の device |
| `another_thread_shares_its_own_device` | 別のスレッドの `Shared` は別の device |
| `a_submission_goes_on_after_the_one_that_made_it_is_gone`（feature `fault-injection`） | 投入の途中で片方を手放しても待たずに戻り、投入・使用中の拒否・完了の通知がもう片方で続く |
| `a_lost_shared_device_is_not_given_again`（feature `fault-injection`） | ロストはもう片方にも見え、次の要求は新しい device になる |
| `a_shared_request_does_not_reuse_a_device_whose_loss_was_not_seen`（`loss_detection_device_tests`、feature `fault-injection`・`native-blocking-wait`） | 操作が見つける前のロストも、次の要求の中で見つかり、その device は使い回されない。通知は前の device の次の操作で来る |
