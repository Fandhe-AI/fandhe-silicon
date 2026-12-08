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
| 表 | `request` を呼んだスレッドごとに 1 つ。場所ごとに `MetalDevice` への弱い参照を持つ。別のスレッドとは共有しない | `backend_metal.rs` の `SHARED_DEVICES` |
| 返す値 | 同じ `MetalDevice` を指す値。識別子・世代・バッファの表・ロストの状態が共有した値どうしで同じ。`ownership()` は `Shared` | `backend_metal.rs` の `SharedMetalDevice` |
| 新しく作る場合 | 場所が空、全部の持ち主が落ちた後、ロスト済みのとき | `empty_or_dropped_slots_give_none`・`live_slot_gives_the_same_value_unless_lost` |
| 共有しない相手 | `ProductIndependent` と `Imported` の device は表に入れず、共有もしない | `request_inner` の `shared` の分岐 |
| `destroy` と `Drop` | `destroy` は最後の 1 つだけが中の device を破棄し、ほかは参照を手放す。最後の 1 つが落ちると既存の `Drop` が完了していない投入を待って解放する。新しい `Drop` は無い | `SharedMetalDevice::destroy` |
| 差し込みの入口 | `MetalDefaultDeviceNoneProvider`・`MetalCommandQueueNoneProvider` は表を読まず書かない | `request_lets_shared_reach_the_default_device`・`checks_run_before_the_device_is_created_for_ownership` |
