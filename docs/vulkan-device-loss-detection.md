# Vulkan の背後実装の実際のデバイスロストの検出（TASK-193）の所在と本リポの現状

TASK-193 の作業のうち、Vulkan の背後実装の実際のデバイスロストの検出の所在と、本リポで観測できる事実を置く。
spec の本文は転記しない（[spec-confidentiality](../.claude/rules/spec-confidentiality.md)）。

## 記録の所在

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-193。ポインタのみ）。内容・理由・経緯は本書に置かない。

## 所在

| 項目 | 事実 | 確かめ方 |
| ---- | ---- | -------- |
| 実装のファイル | `crates/contract/src/backend_vulkan.rs` | 同左 |
| ロストとして扱う結果コード | `is_device_loss`。`VK_ERROR_DEVICE_LOST` だけが真 | `grep -n 'fn is_device_loss' crates/contract/src/backend_vulkan.rs` |
| 印を立てる所 | `VulkanDevice::note_loss`。`classify`（`vkGetFenceStatus` の結果）、`submit_recorded` の失敗の値（`vkQueueSubmit` の結果）、`observe_wait`（`vkWaitForFences` の結果）から呼ぶ | `grep -n 'fn note_loss\|self.note_loss(' crates/contract/src/backend_vulkan.rs` |
| 未回収の投入の fence の状態の取得 | `VulkanDevice::observe_pending`。投入済みの表の錠が空いていれば（`observe_if_free`）、未回収の投入の fence の状態を全部 `classify` で取得する。錠がほかの呼び出しに取られていれば取得しない。回収しない | `grep -n 'fn observe_pending\|fn observe_if_free' crates/contract/src/backend_vulkan.rs` |
| ロストへの移し | `VulkanDevice::enter_observed_loss`（印があれば `enter_marked_loss` で理由 `Unknown` で移す）と `settle_observed_loss`（移してから、ロスト済みなら `DeviceLost`） | `grep -n 'fn enter_observed_loss\|fn enter_marked_loss\|fn settle_observed_loss' crates/contract/src/backend_vulkan.rs` |
| ロストの状態 | `LostState`・`GenerationExhausted`・`lost_transition`。feature `fault-injection` の無いビルドにもある。通知先の登録（`DeviceLostNotify`）と模擬のロスト（`FaultHooks`）は `fault-injection` の下のまま | `grep -n 'struct LostState\|fn lost_transition' crates/contract/src/backend_vulkan.rs` |

## 検出の判定と移し（1/3）

ロストとして扱うのは結果コード `VK_ERROR_DEVICE_LOST` だけ。ほかの結果コードはロストへ移さず、その呼び出しの値は今までどおり（投入の部品は `BackendFailure`、`vkWaitForFences` の `VK_TIMEOUT` は `Timeout`・ほかは `BackendFailure`、`vkGetFenceStatus` のほかの失敗は未完了）。

錠の中では印（`loss_seen`）だけを立て、移しは錠の外で行う。`check_not_lost` は、`observe_pending` で未回収の投入の fence の状態を取得してから `settle_observed_loss` を呼び、ロストへ移っていれば呼んだ時点の世代の `DeviceLost` を返す（`poll` は `Lost`）。

ロストを見つけたときの値は次のとおり。

| 項目 | 値 |
| ---- | -- |
| 通知の理由 | `DeviceLostReason::Unknown`。その後に操作を重ねて呼んでも、通知は重ねて呼ばれない。通知先の登録は `fault-injection` のビルドにだけある |
| 世代 | ロストへ移したときに進み、その後に操作を重ねて呼んでも変わらない |
| その呼び出しの `poll`・`poll_ex` | `Lost` |
| その呼び出しの `allocate`・`upload`・`download_blocking`・`submit`・`submit_many`・`wait_blocking` | 移した後の世代の `Err(DeviceLost { generation })` |
| その後の操作 | 模擬のロストの後と同じ（[vulkan-device-lost](vulkan-device-lost.md)）。`Result` を返す操作は `DeviceLost`、`poll`・`poll_ex` は `Lost` |
| 移した後の `Device::destroy`・`Drop` | ロストの通知を重ねて呼ばない |

試験のビルドだけ、`VulkanDevice` の差し込みの表（`injected_results`）に置いた結果コードを、`vkGetFenceStatus`（本物の結果が signaled のときだけ）・`vkQueueSubmit`（下位の API を呼ばずに）・`vkWaitForFences` の結果として扱い、同じ印の判定（`note_loss`）に通す。製品のビルドには無い。

device に触らない試験（`loss_detection_tests`）は次のとおり。

| 試験 | 内容 |
| ---- | ---- |
| `only_device_lost_is_a_loss_code` | `VK_ERROR_DEVICE_LOST` だけが当たり、`SUCCESS`・`NOT_READY`・`TIMEOUT`・メモリ不足の 2 つ・`ERROR_INITIALIZATION_FAILED`・`ERROR_UNKNOWN` は当たらない |
| `a_fence_status_is_substituted_only_when_signaled` | fence の状態の差し込みは本物の結果が signaled のときだけ当たり、待ちの差し込みは本物の結果によらず当たる |
| `a_raised_mark_moves_the_state_once_with_unknown` | 印が立っていれば、3 回呼んでも、世代の取り直しと `Unknown` の通知は 1 回 |
| `no_mark_leaves_the_state_unchanged` | 印が無ければ、状態・世代・通知は変わらない |
| `a_mark_after_a_simulated_loss_does_not_notify_again` | 模擬のロストの後に印があっても、理由・世代・通知は変わらない |
| `an_exhausted_generation_source_keeps_the_state` | 世代の源が尽きていれば、状態・世代・通知を変えず `BackendFailure` |
| `a_held_lock_is_skipped_and_a_free_or_poisoned_lock_is_observed` | 錠がほかに取られていれば中身を渡さず偽、空いていれば（poison されていても）中身を渡して真 |

## 確かめ方

```bash
cargo test -p fandhe-silicon-contract --features backend-vulkan --lib loss_detection_tests
```
