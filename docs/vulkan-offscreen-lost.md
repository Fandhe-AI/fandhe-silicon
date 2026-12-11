# Vulkan の背後実装の模擬のロストの後の描画先の作成（TASK-398）の所在と本リポの現状

模擬のロストの後に描画先の作成の 2 つの口が返す値と、それを公開の口から照らす試験の所在を置く。
spec の本文は転記しない（[spec-confidentiality](../.claude/rules/spec-confidentiality.md)）。

## 記録の所在

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-398。ポインタのみ）。

## 所在

| 項目 | 事実 | 確かめ方 |
| ---- | ---- | -------- |
| 作成の 2 つの口 | `crates/contract/src/backend_vulkan/graphics.rs` の `impl GraphicsOps for VulkanDevice` の `create_offscreen_target`・`create_offscreen_target_with_depth`。どちらも `create_targets` から `check_target_request` を通り、最初にロストを照らす | 同左 |
| lib の試験 | 同じファイルの `device_tests::after_a_simulated_loss_creation_is_rejected_and_earlier_targets_are_released`。cfg は `feature = "fault-injection"`。`#[ignore]` | `git grep -n after_a_simulated_loss_creation_is_rejected_and_earlier_targets_are_released -- crates/contract/src` |
| 統合試験 | `crates/contract/tests/backend_vulkan_offscreen_lost.rs` の `create_offscreen_target_after_a_simulated_loss_returns_device_lost`。`#![cfg(not(target_arch = "wasm32"))]`、feature は `backend-vulkan`・`graphics`・`fault-injection` の 3 つ。`#[ignore = "requires a Vulkan device"]` | `grep -n '^#\[ignore' crates/contract/tests/backend_vulkan_offscreen_lost.rs` |

関連の頁: [vulkan-offscreen-target](vulkan-offscreen-target.md)・[vulkan-device-lost](vulkan-device-lost.md)。

## ロストの後の作成の返す値

統合試験は `VulkanDeviceProvider::request`（`Profile::Graphics`）で得た device の `generation()` を読んでから `HookFault::DeviceLost` を差し込み、もう一度 `generation()` を読む。ロストの後の値はロストの前の値より大きい。ロストの前に描画先は作らない。成功側の値は `.map(|_| ())` で `()` に写してから比べる。

| 入口 | 入力 | 返す値 |
| ---- | ---- | ------ |
| `create_offscreen_target` | 1280 × 720・`Rgba8Unorm` | `Err(ContractError::DeviceLost { generation })`。`generation` はロストの後に読んだ `device.generation()` と等しい |
| `create_offscreen_target_with_depth` | 1280 × 720・`Rgba8Unorm`・`Depth32Float`・`Less`・書込み有効・clear 1.0 | 同上 |

## 確かめ方

```bash
cargo clippy -p fandhe-silicon-contract --all-targets --features backend-vulkan,graphics,fault-injection -- -D warnings
cargo test -p fandhe-silicon-contract --features backend-vulkan,graphics,fault-injection --test backend_vulkan_offscreen_lost
```

`--ignored` を付けないと、後者は `0 passed; 0 failed; 1 ignored` の形で通る。

## 段

| 段 | 内容 | Issue |
| -- | ---- | ----- |
| 1/2 | device の要る統合試験と頁 | #17496 |
| 2/2 | 完了の条件の確かめ | #17497 |
