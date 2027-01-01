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
| 統合試験 | `crates/contract/tests/backend_vulkan_offscreen_lost.rs` の `create_offscreen_target_after_a_simulated_loss_returns_device_lost`。`#![cfg(not(target_arch = "wasm32"))]`、feature は `backend-vulkan`・`graphics`・`fault-injection` の 3 つ。`#[ignore = "requires a Vulkan device"]`。Apple の target では `backend-vulkan-portability` も要る（[vulkan-apple-build](vulkan-apple-build.md)） | `grep -n '^#\[ignore' crates/contract/tests/backend_vulkan_offscreen_lost.rs` |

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

## 完了の条件の確かめ（2/2）

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-398。ポインタのみ）。

時点のコミット: `47a4ace2`。1/2 は `812a2343`（#22138 の squash）。`812a2343^` は 1/2 の 1 つ前のコミットで、下の差はこの範囲で取る。

| # | 確かめる項目 | 方法 | 結果 |
| - | ------------ | ---- | ---- |
| 1 | 試験の宣言 | `grep -c '^#\[test\]' crates/contract/tests/backend_vulkan_offscreen_lost.rs`、`grep -c '^#\[ignore' crates/contract/tests/backend_vulkan_offscreen_lost.rs` | `#[test]` は 1、`#[ignore` は 1 |
| 2 | 試験の名前 | 下の (2) の `git grep` | 下の (2) の出力（2 行。統合試験と lib の試験の名前が残る） |
| 3 | 型検査と数え | `cargo clippy -p fandhe-silicon-contract --all-targets --features backend-vulkan,graphics,fault-injection -- -D warnings`、`cargo test -p fandhe-silicon-contract --features backend-vulkan,graphics,fault-injection --test backend_vulkan_offscreen_lost`（`--ignored` は付けていない） | clippy は終了コード 0。`test result: ok. 0 passed; 0 failed; 1 ignored; 0 measured; 0 filtered out` |
| 4 | `make build-profiles` | `make build-profiles` | 終了コード 0 |
| 5 | 公開 API の検査 | `make public-api-sdk-check`、`make public-api-check` | どちらも終了コード 0 |
| 6 | unsafe の差 0 | `cargo test -p fandhe-silicon-contract --features backend-vulkan --test backend_vulkan_unsafe_count`、`git diff 812a2343^..812a2343 -- crates/contract/tests/backend_vulkan_unsafe_count.rs`、`git diff -U0 812a2343^..812a2343 -- crates \| grep '^[-+]' \| grep -v -e '^--- ' -e '^+++ ' \| grep -c unsafe` | `test result: ok. 1 passed; 0 failed; 0 ignored`。個数テストの差は出力なし。unsafe を含む差の行は 0 |
| 7 | 依存の差 0 | `git diff --stat 812a2343^..812a2343 -- Cargo.lock deps-approved.toml`、`git diff 812a2343^..812a2343 -- crates/contract/Cargo.toml`、`make deps-check` | 1 つ目は出力なし。2 つ目は新しい `[[test]]` の `backend_vulkan_offscreen_lost`（`required-features` は `backend-vulkan`・`graphics`・`fault-injection`）の 1 節だけ。`make deps-check` は終了コード 0 |
| 8 | main の push の CI | `gh run view 48886677957 --json conclusion,headSha,jobs`、`git merge-base --is-ancestor 812a2343 812a23431df9d11c5e298739ea2e2f325f0e6930`、`gh run view 48886677957 --log --job 150343368588`・`--job 150343642362` の `backend_vulkan_offscreen_lost` の部分 | conclusion `success`、headSha `812a23431df9d11c5e298739ea2e2f325f0e6930`。`make verify (fmt + clippy + test)`・`make verify + build-profiles (macos-latest)`・`make deny (cargo-deny)` が `success`。`--is-ancestor` は終了コード 0。試験は Linux・macOS の `make verify` と `make build-profiles` の 4 か所で `ignored, requires a Vulkan device` |

(2) の出力。

```text
47a4ace2:crates/contract/src/backend_vulkan/graphics.rs:2308:    fn after_a_simulated_loss_creation_is_rejected_and_earlier_targets_are_released() {
47a4ace2:crates/contract/tests/backend_vulkan_offscreen_lost.rs:39:fn create_offscreen_target_after_a_simulated_loss_returns_device_lost() {
```

(8) の CI のログの抜き出し（Linux の `make verify`）。

```text
Running tests/backend_vulkan_offscreen_lost.rs (target/debug/build/fandhe-silicon-contract/7f80950207843a5c/out/backend_vulkan_offscreen_lost-7f80950207843a5c)

running 1 test
test create_offscreen_target_after_a_simulated_loss_returns_device_lost ... ignored, requires a Vulkan device
```

## 段

| 段 | 内容 | Issue |
| -- | ---- | ----- |
| 1/2 | device の要る統合試験と頁 | #17496 |
| 2/2 | 完了の条件の確かめ | #17497 |
