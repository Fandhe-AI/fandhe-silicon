# Vulkan の背後実装の描画先の作成の入力の検査と失敗の値の試験（TASK-397）の所在と本リポの現状

Vulkan の背後実装の `create_offscreen_target`・`create_offscreen_target_with_depth` が 0 と上限超えの大きさに返す値を、公開の口から確かめる試験の所在を置く。
spec の本文は転記しない（[spec-confidentiality](../.claude/rules/spec-confidentiality.md)）。

## 記録の所在

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-397。ポインタのみ）。

## 所在

| 項目 | 事実 | 確かめ方 |
| ---- | ---- | -------- |
| 入力の検査 | `crates/contract/src/backend_vulkan/graphics.rs` の `plan_targets`・`check_target_limits` | 同ファイル |
| 作成の 2 つの口 | 同ファイルの `impl GraphicsOps for VulkanDevice`（作る形・表・破棄は [vulkan-offscreen-target](vulkan-offscreen-target.md)） | 同ファイル |
| device の要る試験 | `crates/contract/tests/backend_vulkan_offscreen_checks.rs`（`#![cfg(not(target_arch = "wasm32"))]`。feature は `backend-vulkan`・`graphics`） | 下の「確かめ方」 |

## 試験（1/4）

| 試験の名前 | 呼ぶ口 | 入力 | 照らす値 |
| ---------- | ------ | ---- | -------- |
| `zero_and_over_limit_sizes_are_invalid_argument_through_the_public_device` | `VulkanDeviceProvider::request`（`Vulkan`・`Graphics`・`ProductIndependent`）の device の `graphics()` の `create_offscreen_target`・`create_offscreen_target_with_depth`（深度は `Depth32Float`） | 6 つの大きさ（0×720・1280×0・0×0・上限+1×1・1×上限+1・`u32::MAX`×`u32::MAX`）× 3 形式（`Rgba8Unorm`・`Bgra8Unorm`・`Rgba32Float`）。上限は `limits().max_texture_size` | どの呼び出しも `Err(InvalidArgument(_))`。拒否の前後に作って破棄した 1×1 の `Rgba8Unorm` の識別子が 1 つだけ進む |

## 試験（2/4）

| 試験の名前 | 呼ぶ口 | 入力 | 照らす値 |
| ---------- | ------ | ---- | -------- |
| `simulated_allocation_failure::a_simulated_allocation_failure_leaves_the_device_creating_targets` | `FaultInjecting`（`AllocationFails`・`PassThrough`）の `allocate_with` の中の `create_offscreen_target`・`create_offscreen_target_with_depth`（深度は `Depth32Float`） | 1280×720 の `Rgba32Float`（`requested_bytes` は 1280×720×16） | `AllocationFails` 越しの 2 つの口は `Err(AllocationFailed { requested_bytes })` で内側を呼ばない。その後の `PassThrough` 越しの作成は通り、識別子が 1 つだけ進む |

`requested_bytes` はデコレータが返す値で、背後実装が計算した値は見ない。この 1 本だけが feature `fault-injection` の下にある。

## 確かめ方

device の要る試験は `#[ignore]` 付きで、次のコマンドでは走らない（コンパイルと lint だけ通る）。

```bash
cargo test -p fandhe-silicon-contract --features backend-vulkan,graphics --test backend_vulkan_offscreen_checks
cargo clippy -p fandhe-silicon-contract --all-targets --features backend-vulkan,graphics -- -D warnings
cargo test -p fandhe-silicon-contract --features backend-vulkan,graphics,fault-injection --test backend_vulkan_offscreen_checks
cargo clippy -p fandhe-silicon-contract --all-targets --features backend-vulkan,graphics,fault-injection -- -D warnings
```
