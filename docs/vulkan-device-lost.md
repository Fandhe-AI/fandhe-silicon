# Vulkan の背後実装の模擬のロストの後の操作の拒否と作り直し（TASK-187）の所在と本リポの現状

TASK-187 の作業のうち、Vulkan の背後実装の模擬のロストの後の操作の拒否の所在と、本リポで観測できる事実を置く。
spec の本文は転記しない（[spec-confidentiality](../.claude/rules/spec-confidentiality.md)）。

## 記録の所在

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-187。ポインタのみ）。内容・理由・経緯は本書に置かない。

## 所在

| 項目 | 事実 | 確かめ方 |
| ---- | ---- | -------- |
| 実装のファイル | `crates/contract/src/backend_vulkan.rs` | 同左 |
| `lost_result` | `lost` と `generation` を受け、device に触らずに `Ok(())` か `DeviceLost { generation }` を返す | `git grep -n -F "fn lost_result(" -- crates/contract/src/backend_vulkan.rs` |
| `check_not_lost` | `VulkanDevice` のメソッド。`is_lost` の値と呼んだ時点の `generation()` を `lost_result` に渡す | `git grep -n -F "fn check_not_lost(" -- crates/contract/src/backend_vulkan.rs` |
| `is_lost` | `VulkanDevice` のメソッド。feature `fault-injection` のビルドでは模擬のロストの状態を読み、ほかのビルドでは常に偽 | `git grep -n -F "fn is_lost(" -- crates/contract/src/backend_vulkan.rs` |
| 照らしを呼ぶ所 | `allocate`・`upload`・`download_blocking`・`download_async`・`copy_buffer_to_buffer`・`clear_buffer`・`submit`・`submit_many`・`dispatch_ex` で `check_not_lost` を呼ぶ。`poll` は `is_lost` を読み、真なら `Lost` を返す | `git grep -n -e "check_not_lost()" -e "if self.is_lost()" -- crates/contract/src/backend_vulkan.rs` |
| ほかの頁の照らす順 | [vulkan-buffer-pool](vulkan-buffer-pool.md)・[vulkan-upload-download](vulkan-upload-download.md)・[vulkan-copy-clear](vulkan-copy-clear.md)・[vulkan-command-submit](vulkan-command-submit.md) の照らす順と回収は、ロストしていないときの動き。ロスト済みなら `DeviceLost` を返す（`poll` は `Lost`） | 上の行のコマンド |
| 模擬のロストの口 | [vulkan-simulated-device-lost](vulkan-simulated-device-lost.md) | 同左 |

## ロストの後の操作の拒否（1/3）

device に触らない試験（`crates/contract/src/backend_vulkan.rs` の `lost_check_tests`）は次のとおり。

| 試験 | 内容 |
| ---- | ---- |
| `lost_result_passes_when_not_lost` | `lost` が偽なら、世代 1・7・`u64::MAX` で `Ok(())` |
| `lost_result_carries_the_given_generation_when_lost` | `lost` が真なら、世代 1・7・`u64::MAX` で、その世代を載せた `DeviceLost` |

## 確かめ方

```sh
cargo test -p fandhe-silicon-contract --features backend-vulkan --lib backend_vulkan::lost_check_tests
```

2 件が通る。
