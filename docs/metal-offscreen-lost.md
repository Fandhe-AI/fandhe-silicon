# Metal の模擬のロストの後の描画先の作成の試験（TASK-383）の所在と本リポの現状

TASK-383 の作業のうち、模擬のロストの後の描画先の作成の試験の所在と、本リポで観測できる事実を置く。
spec の本文は転記しない（[spec-confidentiality](../.claude/rules/spec-confidentiality.md)）。

## 記録の所在

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-383。ポインタのみ）。内容・理由・経緯は本書に置かない。

## 所在

| 項目 | 事実 | 確かめ方 |
| ---- | ---- | -------- |
| 試験のファイル | `crates/contract/tests/backend_metal_offscreen_lost.rs` | 同左 |
| `[[test]]` の feature | `backend-metal`・`graphics`・`fault-injection` | `crates/contract/Cargo.toml` |
| cfg | `target_os = "macos"`。macOS 以外では 0 件 | 下の「確かめ方」 |
| 模擬のロストの口 | `docs/contract-fault-injection.md` の「Metal の `fault_hooks`（TASK-2932）」の節 | 同左 |
| 描画先の作成 | `docs/metal-offscreen-checks.md` | 同左 |

## 模擬のロストの後の描画先の作成の device の要る試験（1/2）

試験は 2 本で、どちらも `#[ignore]` が付く。
入口は `MetalDeviceProvider::request`（`Metal`・`Graphics`・`ProductIndependent`）で作った device の `Device::graphics()` の 2 つの作成と、`Device::fault_hooks()` に `fandhe_silicon_core::fault::inject` で `HookFault::DeviceLost(DeviceLostReason::Unknown)` を差し込む口。
差し込みの前後で `Device::generation()` を読み、値が変わることを確かめてから作成を呼ぶ。

| 試験 | 入力 | 照らす値 |
| ---- | ---- | -------- |
| `color_target_creation_after_a_simulated_loss_is_device_lost_with_generation` | 差し込みの後に `create_offscreen_target(64, 64, Rgba8Unorm)` を 2 回 | どちらも `Err(DeviceLost { generation })`（`generation` は差し込みの後の `generation()`）。呼んだ後の `generation()` は変わらない |
| `color_and_depth_target_creation_after_a_simulated_loss_is_device_lost_with_generation` | 差し込みの後に `create_offscreen_target_with_depth(64, 64, Rgba8Unorm, Depth32Float・Less)` を 2 回 | 同上 |

`#[test]` は 2、`#[ignore` は 2。

## 確かめ方

```bash
cargo test -p fandhe-silicon-contract --features backend-metal,graphics,fault-injection --test backend_metal_offscreen_lost
cargo clippy -p fandhe-silicon-contract --target aarch64-apple-darwin --all-targets --features backend-metal,graphics,fault-injection -- -D warnings
```

macOS 以外では `running 0 tests`、device の無い macOS では `ignored` の件数が 2 になる。device の所在は `docs/metal-device-request.md`（TASK-158）。
