# 別 device の `SubmitToken` の試験（TASK-353）の所在と本リポの現状

TASK-353 の作業のうち、別の device が返した `SubmitToken` を受け側の device の 4 つの操作に渡した結果の試験の所在と、本リポで観測できる事実を置く。
spec の本文は転記しない（[spec-confidentiality](../.claude/rules/spec-confidentiality.md)）。

## 記録の所在

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-353。ポインタのみ）。内容・理由・経緯は本書に置かない。

## 所在

| 項目 | 事実 | 確かめ方 |
| ---- | ---- | -------- |
| 試験のファイル | `crates/contract/tests/backend_metal_foreign_token.rs` | 同左 |
| `[[test]]` の feature | `backend-metal`・`native-blocking-wait` | `crates/contract/Cargo.toml` |
| cfg | `target_os = "macos"`。macOS 以外では 0 件 | 下の「確かめ方」 |
| 試験のファイル（Vulkan） | `crates/contract/tests/backend_vulkan_foreign_token.rs` | 同左 |
| `[[test]]` の feature（Vulkan） | `backend-vulkan`・`native-blocking-wait` | `crates/contract/Cargo.toml` |
| cfg（Vulkan） | `not(target_arch = "wasm32")` | 同左 |
| 試験のファイル（CUDA） | `crates/contract/tests/backend_cuda_foreign_token.rs` | 同左 |
| `[[test]]` の feature（CUDA） | `backend-cuda`・`native-blocking-wait` | `crates/contract/Cargo.toml` |
| cfg（CUDA） | `not(target_arch = "wasm32")` | 同左 |

## Metal の試験（1/6）

入口は `MetalDeviceProvider::request`（`Metal`・`ComputeOnly`・`ProductIndependent`）で作った 2 つの device（`first`・`second`）の `Device::queue()` の `poll`・`poll_ex`・`on_complete`・`wait_blocking`。どの試験にも `#[ignore]` が付く。

3 つの印を使う。

| 印 | 作り方 |
| -- | ------ |
| `own` | `first` に空の記録先を投入して得た印。`wait_blocking` で待ち済み |
| `natural` | `second` に空の記録先を投入して得た印 |
| `worst` | `SubmitToken::__backend_new(own.generation, own.sequence, natural.__backend_device_id())` で作った印 |

試験の前提として、`worst` は `own` と番号・世代が同じで、device の識別子だけが違う。

| 試験 | 入力 | 照らす値 |
| ---- | ---- | -------- |
| `poll_and_poll_ex_report_lost_for_a_foreign_token_with_the_same_sequence` | `first` の `poll`・`poll_ex` | `own` の `poll` は `Complete`。`natural`・`worst` の `poll` は `CompletionState::Lost`、`poll_ex` は `CompletionStateEx::Lost` |
| `on_complete_reports_lost_in_the_call_for_a_foreign_token` | `first` の `on_complete` に `natural`・`worst` | 戻った直後に、積んだ値がどちらも `[CompletionState::Lost]`。続けて `poll(own)` を呼んでも増えない |
| `wait_blocking_rejects_a_foreign_token_with_a_mismatch` | `first` の `wait_blocking` に `natural`・`worst`、`second` の `wait_blocking` に `natural` | `first` は `Err(ContractError::DeviceMismatch)`、`second` は `Ok(())` |
| `a_rejected_foreign_token_leaves_the_receiving_device_unchanged` | `natural`・`worst` で 4 つの操作を呼んだ後 | `first` の `poll(own)` が `Complete`、`wait_blocking(own, None)` が `Ok(())`、次の投入の `sequence` が `own.sequence + 1` |

## Vulkan の試験（2/6）

入口は `VulkanDeviceProvider::request`（`Vulkan`・`ComputeOnly`・`ProductIndependent`）で作った 2 つの device（`first`・`second`）の `Device::queue()` の `poll`・`poll_ex`・`on_complete`・`wait_blocking`。どの試験にも `#[ignore]` が付き、本体を別のスレッドで流して 30 秒で打ち切る。

印は Metal の節の `own`・`natural`・`worst` と同じ作り方で、試験の前提も同じ。

| 試験 | 入力 | 照らす値 |
| ---- | ---- | -------- |
| `poll_and_poll_ex_report_lost_for_a_foreign_token_with_the_same_sequence` | `first` の `poll`・`poll_ex` | `own` の `poll` は `Complete`。`natural`・`worst` の `poll` は `CompletionState::Lost`、`poll_ex` は `CompletionStateEx::Lost` |
| `on_complete_reports_lost_in_the_call_for_a_foreign_token` | `first` の `on_complete` に `natural`・`worst` | 戻った直後に、積んだ値がどちらも `[CompletionState::Lost]`。続けて `poll(own)` を呼んでも増えない |
| `wait_blocking_rejects_a_foreign_token_with_a_mismatch` | `first` の `wait_blocking` に `natural`・`worst`、`second` の `wait_blocking` に `natural` | `first` は `Err(ContractError::DeviceMismatch)`、`second` は `Ok(())` |
| `a_rejected_foreign_token_leaves_the_receiving_device_unchanged` | `natural`・`worst` で 4 つの操作を呼んだ後 | `first` の `poll(own)` が `Complete`、`wait_blocking(own, None)` が `Ok(())`、次の投入の `sequence` が `own.sequence + 1` |

## CUDA の試験（4/6）

入口は `CudaDeviceProvider::request`（`Cuda`・`ComputeOnly`・`ProductIndependent`）で作った 2 つの device（`first`・`second`）の `Device::queue()` の `poll`・`poll_ex`・`on_complete`・`wait_blocking`。どの試験にも `#[ignore]` が付き、本体を別のスレッドで流して 30 秒で打ち切る。

印は Metal の節の `own`・`natural`・`worst` と同じ作り方で、試験の前提も同じ。

| 試験 | 入力 | 照らす値 |
| ---- | ---- | -------- |
| `poll_and_poll_ex_report_lost_for_a_foreign_token_with_the_same_sequence` | `first` の `poll`・`poll_ex` | `own` の `poll` は `Complete`。`natural`・`worst` の `poll` は `CompletionState::Lost`、`poll_ex` は `CompletionStateEx::Lost` |
| `on_complete_reports_lost_in_the_call_for_a_foreign_token` | `first` の `on_complete` に `natural`・`worst` | 戻った直後に、積んだ値がどちらも `[CompletionState::Lost]`。続けて `poll(own)` を呼んでも増えない |
| `wait_blocking_rejects_a_foreign_token_with_a_mismatch` | `first` の `wait_blocking` に `natural`・`worst`、`second` の `wait_blocking` に `natural` | `first` は `Err(ContractError::DeviceMismatch)`、`second` は `Ok(())` |
| `a_rejected_foreign_token_leaves_the_receiving_device_unchanged` | `natural`・`worst` で 4 つの操作を呼んだ後 | `first` の `poll(own)` が `Complete`、`wait_blocking(own, None)` が `Ok(())`、次の投入の `sequence` が `own.sequence + 1` |

## 確かめ方

```bash
cargo test -p fandhe-silicon-contract --features backend-metal,native-blocking-wait --test backend_metal_foreign_token
cargo clippy -p fandhe-silicon-contract --target aarch64-apple-darwin --all-targets --features backend-metal,native-blocking-wait -- -D warnings
cargo test -p fandhe-silicon-contract --features backend-vulkan,native-blocking-wait --test backend_vulkan_foreign_token
cargo clippy -p fandhe-silicon-contract --all-targets --features backend-vulkan,native-blocking-wait -- -D warnings
cargo test -p fandhe-silicon-contract --features backend-cuda,native-blocking-wait --test backend_cuda_foreign_token
cargo clippy -p fandhe-silicon-contract --all-targets --features backend-cuda,native-blocking-wait -- -D warnings
```

`--ignored` を付けない `cargo test` は、macOS 以外では `running 0 tests`。
Vulkan の試験は、`--ignored` を付けない `cargo test` では `4 ignored` になる。
CUDA の試験も、`--ignored` を付けない `cargo test` では `4 ignored` になる。
