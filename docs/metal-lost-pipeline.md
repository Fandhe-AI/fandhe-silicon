# Metal の背後実装のロストの後のパイプラインの生成とロストの理由（TASK-557）の所在と本リポの現状

TASK-557 の作業のうち、Metal の背後実装のロストの後のパイプラインの生成と、ロストの理由の所在と、本リポで観測できる事実を置く。
spec の本文は転記しない（[spec-confidentiality](../.claude/rules/spec-confidentiality.md)）。

## 記録の所在

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-557。ポインタのみ）。内容・理由・経緯は本書に置かない。

## 所在

| 項目 | 事実 | 確かめ方 |
| ---- | ---- | -------- |
| 実装のファイル | `crates/contract/src/backend_metal.rs` | 同左 |
| `create_pipeline` | `imp` の `impl ComputeOps for MetalDevice`。最初に `check_not_lost` を呼ぶ | `git grep -n -F "fn create_pipeline(" -- crates/contract/src/backend_metal.rs` |
| `compile_and_write_binary_archive`・`create_pipeline_from_archive_path`・`create_pipeline_checked_from_metallib` | `imp` の `impl ArtifactHooks for MetalDevice`（feature `artifact-inspection`）。どれも最初に `check_not_lost` を呼ぶ | `git grep -n -e "fn compile_and_write_binary_archive(" -e "fn create_pipeline_from_archive_path(" -e "fn create_pipeline_checked_from_metallib(" -- crates/contract/src/backend_metal.rs` |
| ロストの後の操作の拒否の部品 | [metal-device-lost](metal-device-lost.md)・[metal-device-loss-detection](metal-device-loss-detection.md) | 同左 |
| 検証の報告の受け口の登録 | [metal-on-complete](metal-on-complete.md) | 同左 |

## ロストの後のパイプラインの生成と device の要る試験（1/2）

どの試験も Metal の device に触るので `#[ignore]` を付け、通常の確認では走らず `ignored` と数えられる。

| 試験 | 呼ぶ口 | 試験が照らす値 |
| ---- | ------ | -------------- |
| `create_pipeline_after_a_simulated_loss_returns_device_lost_before_the_input_checks` | 具体型の device の `create_pipeline`・`create_pipeline_checked`・`create_pipeline_with_requirements` と、`Device::compute` から得た `create_pipeline` | ロストの前は、`CudaC` の入力が `ArtifactRejected { kind: "unsupported-input", .. }`、重複した slot が `InvalidArgument("duplicate slot in binding layout: 0")`。理由 `Unknown` の模擬のロストの後は、`Msl`・MSL でないソースの `Msl`・`MslSpecialized`・`MslWithOptions`・`CudaC`・`Wgsl`・重複した slot と、引数の宣言が合う `create_pipeline_checked`、要求の宣言が空の `create_pipeline_with_requirements` が `Err(DeviceLost { generation: generation() })`。2 回繰り返しても同じで、世代とパイプラインの表の件数・次の識別子は変わらない |
| `only_a_simulated_loss_given_the_reason_notifies_validation_error` | 具体型の device の `set_lost_callback`・`set_validation_callback`・`fault_hooks`・`submit`・`poll`・`create_pipeline` | 検証の報告を模す差し込みは `Err(UnsupportedExtensionDefault { op: "simulate_validation_report" })` で、世代は変わらず、通知は 0 件で、その後の `create_pipeline` は通る。理由に `Unknown`・`ValidationError("injected")` を指定した模擬のロストは、通知の列がその理由の 1 件で、世代が進む。試験のビルドだけの差し込みで投入に `DEVICE_LOSS_CODES` の値を持たせた検出のロストは、`poll` が `Lost`、通知の列が `Unknown` の 1 件で、世代が進む。どのロストでも、検証の報告の受け口に登録した関数は呼ばれず、届けた数と届けなかった数は 0 で、その後の `create_pipeline` は、重複した slot にも `Err(DeviceLost { generation: generation() })`。その呼び出しの後も、受け口に登録した関数は呼ばれず、2 つの数は 0 |
| `artifact_entries_after_a_simulated_loss_return_device_lost` | `Device::artifact_hooks` から得た `compile_and_write_binary_archive`・`create_pipeline_from_archive_path`・`create_pipeline_checked_from_metallib` | ロストの前は、相対パスの `compile_and_write_binary_archive`・`create_pipeline_from_archive_path` が `InvalidArgument("artifact path must be absolute")`、重複した slot の宣言の `create_pipeline_checked_from_metallib` が `InvalidArgument("duplicate slot in binding layout: 0")`。理由 `Unknown` の模擬のロストの後は、同じ入力が 3 つとも `Err(DeviceLost { generation: generation() })`。2 回繰り返しても同じで、世代とパイプラインの表の件数・次の識別子は変わらない |

| 置き場 | cfg・feature |
| ------ | ------------ |
| `crates/contract/src/backend_metal.rs` の `imp::lost_pipeline_device_tests`（macOS だけ） | `test`・`fault-injection`。`artifact_entries_after_a_simulated_loss_return_device_lost` は `artifact-inspection` も |

## 確かめ方

macOS では次の 1 行で 3 本が `ignored` と数えられる（`imp` は macOS だけにあるので、ほかの OS では 0 本）。

```sh
cargo test -p fandhe-silicon-contract --features backend-metal,fault-injection,artifact-inspection --lib backend_metal::imp::lost_pipeline_device_tests
```

macOS 以外では、型検査だけを次の 1 行で流す（`aarch64-apple-darwin` の target を入れてから流す。`rust-toolchain.toml` の `targets` には無い）。

```sh
cargo clippy -p fandhe-silicon-contract --target aarch64-apple-darwin --all-targets --features backend-metal,fault-injection,artifact-inspection -- -D warnings
```

## 段

| 段 | 内容 | Issue |
| -- | ---- | ----- |
| 1/2 | ロストの後のパイプラインの生成を拒み、device の要る試験を足す | #15337 |
