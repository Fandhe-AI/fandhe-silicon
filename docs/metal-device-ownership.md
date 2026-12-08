# Metal の背後実装の device の所有形態の所在と本リポの現状

TASK-170 の作業のうち、Metal の背後実装の `DeviceProvider::request` が `DeviceOwnership` を扱う動きの所在と、本リポで観測できる事実を置く。
spec の本文は転記しない（[spec-confidentiality](../.claude/rules/spec-confidentiality.md)）。device の取得の全体は [metal-device-request](metal-device-request.md) にある。

## 記録の所在

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-170。ポインタのみ）。

## 段

| 段 | 内容 |
| -- | ---- |
| 1/6 | `Imported` の device の取り込みと、合わない中身の拒否 |
| 2/6 | `Shared` の要求に同じ device を共有して返す |
| 3/6 | `Imported` の device の要る試験 |
| 4/6 | `Shared` の device の要る試験 |
| 5/6 | 背後実装の外から中身を読まないことの検査の試験 |
| 6/6 | 完了の条件の確かめ |

## `Imported`（1/6）

| 項目 | 事実 | 確かめ方 |
| ---- | ---- | -------- |
| 受ける中身 | `NativeDeviceHandle::new` で包んだ、Metal の device への参照を保持する値 | `grep -n '__backend_downcast_ref' crates/contract/src/backend_metal.rs` |
| 合わない中身 | `InvalidCombination`。Metal を呼ぶ前に返し、文言は取り込む型を名指す | `request_rejects_imported_with_a_mismatched_payload_as_invalid_combination` |
| 照らす順 | 背後実装、プロファイル、所有形態の中身の順。先に当たったものが返る | `request_checks_backend_and_profile_before_the_imported_payload` |
| 差し込みの入口 | 合わない中身は 3 つの入口で同じ値 | `injected_providers_reject_a_mismatched_imported_payload_like_the_real_provider` |
| 組み立て | 渡された device から上限の表と `adapter_name` を作り、その上に新しくコマンドキューを作る。呼び出し元のコマンドキューは取り込まない。作れなければ `DeviceUnavailable` | `backend_metal.rs` の `request_with` |
| `ownership()` | `Imported` を返す | `request_with` の `created.ownership` の代入 |
| `Drop` | 新しい `Drop` は無い。既存の `Drop` が完了していない投入の完了を待ち、基盤が作った資源を解放する。ネイティブの device は参照を手放すだけで、明示の `release` はしない | `backend_metal.rs` の `impl Drop for MetalDevice` |

## `Shared`（2/6）

| 項目 | 事実 | 確かめ方 |
| ---- | ---- | -------- |
| 鍵 | `profile`。`ComputeOnly` と `Graphics` は別の場所を持つ | `slots_differ_for_compute_and_graphics_only` |
| 表 | `request` を呼んだスレッドごとに場所を持つ。場所は `MetalDevice` への弱い参照を持つ。共有の動きは device の要る試験 `shared_requests_share_one_device_until_the_last_destroy` で確かめる | `backend_metal.rs` の `SHARED_DEVICES` |
| 返す値 | `ownership()` は `Shared`。`ownership()` は `two_shared_requests_share_one_device_and_its_buffers` で確かめる | `backend_metal.rs` の `SharedMetalDevice` |
| 新しく作る場合 | 場所が空、全部の持ち主が落ちた後、ロスト済みのとき | `empty_or_dropped_slots_give_none`・`live_slot_gives_the_same_value_unless_lost` |
| 共有しない相手 | `ProductIndependent` と `Imported` の device は表に入れず、共有もしない | `request_build` の `shared` の分岐 |
| `destroy` と `Drop` | 新しい `Drop` は無い。片方の `destroy` の後も他方が使え、最後の `destroy` の後は作り直すことは `shared_requests_share_one_device_until_the_last_destroy` で、ロスト後に共有しないことは `a_lost_shared_device_is_not_handed_out_again`（feature `fault-injection`）で確かめる。残りが使えることは `the_other_shared_device_stays_usable_after_dropping_one`・`the_other_shared_device_stays_usable_after_destroying_one` で、ロストの見え方は `a_loss_on_one_shared_device_reaches_the_other_and_the_next_request_is_new` で確かめる | `SharedMetalDevice::destroy` |
| 差し込みの入口 | `MetalDefaultDeviceNoneProvider`・`MetalCommandQueueNoneProvider` は表を読まず書かない | `request_lets_shared_reach_the_default_device`・`checks_run_before_the_device_is_created_for_ownership` |

## `Imported` の device の要る試験（3/6）

試験は `crates/contract/tests/backend_metal_imported.rs`（feature `backend-metal`）に置く。device に触るので `#[ignore]` を付け、`--ignored` を付けたときだけ走る。macOS 以外では 0 件になる。試験の中で既定の device を取り、その複製を `NativeDeviceHandle::new` で包んで `Imported` で要求する。

| 試験 | 確かめる動き |
| ---- | ------------ |
| `imported_device_adopts_the_given_device_and_round_trips_bytes` | `ownership()` は `Imported`。`diagnostics().adapter_name` は渡した device の `name()` と一致する。確保・書き込み・`download_async` での読み戻しが同じ値になる |
| `the_given_device_stays_usable_after_dropping_an_imported_device_with_a_submission_in_flight` | 空の投入を待たずに `Drop` しても落ちず、渡した側の device で `newCommandQueue`・`newBufferWithLength_options` が `Some` を返す |
| `the_given_device_stays_usable_after_destroying_an_imported_device_with_a_submission_in_flight` | 同じ手順を `destroy` で行っても同じ |
| `two_imported_devices_from_one_given_device_do_not_share` | 同じ device を渡した 2 つの `Imported` は世代が違い、一方のバッファを他方に渡すと `DeviceMismatch` |
| `imported_and_product_independent_devices_do_not_share` | `Imported` と `ProductIndependent` は世代が違い、バッファを互いに渡すと `DeviceMismatch` |

## `Shared` の device の要る試験（4/6）

試験は `crates/contract/tests/backend_metal_shared.rs`（feature `backend-metal`）に置く。device に触るので `#[ignore]` を付け、`--ignored` を付けたときだけ走る。macOS 以外では 0 件になる。feature `graphics`・`fault-injection` の試験は、その feature を付けたときだけ入る。

| 試験 | 確かめる動き |
| ---- | ------------ |
| `two_shared_requests_share_one_device_and_its_buffers` | 同じスレッドの 2 回の `Shared` は世代が等しく、`ownership()` は `Shared`。片方で書いた値をもう片方で読み戻せる（逆向きも） |
| `the_other_shared_device_stays_usable_after_dropping_one` | 片方を `Drop` しても残りで読み戻し・確保・書き込みができ、全部を落とした後の要求は世代が変わる |
| `the_other_shared_device_stays_usable_after_destroying_one` | 同じ手順を `destroy` で行っても同じ |
| `shared_and_product_independent_devices_do_not_share` | `ProductIndependent` とは世代が違い、バッファを互いに渡すと `DeviceMismatch` |
| `shared_and_imported_devices_do_not_share` | `Imported` とは世代が違い、バッファを互いに渡すと `DeviceMismatch`。その後の `Shared` は元の `Shared` と同じ世代 |
| `shared_requests_with_different_profiles_get_different_devices`（feature `graphics`） | `ComputeOnly` と `Graphics` は世代が違い、同じ profile の 2 回目は 1 回目と同じ世代 |
| `a_loss_on_one_shared_device_reaches_the_other_and_the_next_request_is_new`（feature `fault-injection`） | 片方に差し込んだロストが他方の確保で `DeviceLost` になり、次の `Shared` の要求は新しい device で使える |
| `a_shared_request_on_another_thread_gets_a_different_device` | 別のスレッドの `Shared` は呼んだスレッドの device と世代が違い、そのスレッドの中の 2 回は同じ世代 |

## 背後実装の外から中身を読まないことの検査の試験（5/6）

試験は `crates/contract/tests/native_handle_access_scope.rs`（feature なし・device に触れない・wasm32 では外す）に置く。`crates/*/src` の `.rs` を走査し、読めないファイルがあれば落とす。

| 試験 | 確かめる動き |
| ---- | ------------ |
| `backend_downcast_is_called_only_by_its_definition_and_backend_modules` | 読む口の語を含むファイルは `crates/core/src/device.rs` と `crates/contract/src/backend_*.rs` だけ |
| `the_scan_is_not_empty` | 走査したファイルが 0 でなく、定義がちょうど 1 つで `device.rs` にある |
| `backend_downcast_definition_is_doc_hidden` | 読む口の定義の直前に `#[doc(hidden)]` がある |
| `native_device_handle_has_no_public_field` | `NativeDeviceHandle` の本体に `pub` の欄が無い |
| `native_device_handle_debug_hides_the_payload` | `{:?}`・`{:#?}` が `NativeDeviceHandle(..)` で、`Imported` の `Debug` も中身を出さない |
| `the_checks_flag_synthetic_violations` | 合成の入力で、置き場の違反・`#[doc(hidden)]` の欠け・公開の欄を拾う |
