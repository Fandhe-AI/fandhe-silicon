# Metal の背後実装の拡張アクセサ（TASK-195）の所在と本リポの現状

TASK-195 の作業のうち、Metal の device が返す 4 つの拡張アクセサの所在と、本リポで観測できる事実を置く。
spec の本文は転記しない（[spec-confidentiality](../.claude/rules/spec-confidentiality.md)）。

## 記録の所在

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-195。ポインタのみ）。内容・理由・経緯は本書に置かない。

## 所在

| 項目 | 事実 | 確かめ方 |
| ---- | ---- | -------- |
| 試験のファイル | `crates/contract/tests/backend_metal_hooks.rs`。公開の `Device` の口だけを呼ぶ | 下の「確かめ方」 |
| feature の組 | `backend-metal`・`ext-interop`・`fault-injection`・`artifact-inspection`（`crates/contract/Cargo.toml` の `[[test]]` の `required-features`） | `git grep -n -A2 'name = "backend_metal_hooks"' -- crates/contract/Cargo.toml` |
| 上書きの場所 | `crates/contract/src/backend_metal.rs` の `impl Device for MetalDevice` | `git grep -n "impl Device for MetalDevice\|fn fault_hooks\|fn artifact_hooks" -- crates/contract/src/backend_metal.rs` |

## 4 つのアクセサの返り

| アクセサ | 返り | 上書き | 裏の feature |
| -------- | ---- | ------ | ------------ |
| `external_interop()` | `None` | なし（`Device` の既定） | `ext-interop` |
| `physical_gpu_id()` | `None` | なし（`Device` の既定） | `ext-interop` |
| `fault_hooks()` | `Some` | `impl Device for MetalDevice` が自身を返す | `fault-injection` |
| `artifact_hooks()` | `Some` | `impl Device for MetalDevice` が自身を返す | `artifact-inspection` |

## device の要る試験（1/2）

`metal_device_reports_the_four_extension_accessors_through_dyn_device` が、`MetalDeviceProvider::request`（`Profile::ComputeOnly`・`DeviceOwnership::ProductIndependent`）で得た `Box<dyn Device>` に 4 つの返りを照らす。
`#[ignore = "touches the Metal device; run only in a dedicated device session"]` を付けている。

feature ごとの既存の試験との対応:

| ファイル | 試験 | 照らす返り |
| -------- | ---- | ---------- |
| `backend_metal_ext_interop.rs` | `metal_device_reports_no_interop_and_no_physical_gpu_id` | `external_interop()`・`physical_gpu_id()` が `None` |
| `backend_metal_fault.rs` | `fault_hooks_are_present_and_the_loss_moves_the_generation_once` | `fault_hooks()` が `Some` |
| `backend_metal_artifact_errors.rs` | `a_metallib_that_cannot_be_loaded_is_rejected_with_the_metallib_kind`・`a_bad_archive_is_binary_archive_and_a_missing_entry_is_compute_pipeline_kind` | `artifact_hooks()` から hooks を取る |

## 確かめ方

```sh
cargo test -p fandhe-silicon-contract --features backend-metal,ext-interop,fault-injection,artifact-inspection --test backend_metal_hooks -- --list
cargo test -p fandhe-silicon-contract --features backend-metal,ext-interop,fault-injection,artifact-inspection --test backend_metal_hooks -- --ignored
```
