# CUDA の背後実装のロスト・能力不足・取り違えの後の compute の操作の試験の対応（TASK-814）

TASK-814 の作業のうち、CUDA の背後実装の compute の操作（パイプラインの生成・`dispatch`・`dispatch_ex`）に、模擬のロストの後・要求より低い能力の段階・別の device や払い出していないハンドルを渡す既存の試験を、入力ごとに引けるようにまとめる。
spec の本文は転記しない（[spec-confidentiality](../.claude/rules/spec-confidentiality.md)）。

## 記録の所在

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-814。ポインタのみ）。内容・理由・経緯は本書に置かない。

## 所在

どの試験も `#[ignore = "requires a CUDA device"]` を付ける。`backend_cuda` の module 自体は `backend-cuda` を有効にした wasm32 以外のビルドにだけ入る。

| 置き場 | 種別 | 条件 |
| ------ | ---- | ---- |
| `crates/contract/src/backend_cuda.rs` の `lost_pipeline_device_tests` | lib の module | `#[cfg(all(test, feature = "fault-injection"))]` |
| 同じファイルの `requirement_pipeline_device_tests` | lib の module | `#[cfg(all(test, feature = "fault-injection"))]` |
| 同じファイルの `requirement_dispatch_device_tests` | lib の module | `#[cfg(all(test, feature = "fault-injection"))]` |
| 同じファイルの `dispatch_handle_device_tests` | lib の module | `#[cfg(all(test, feature = "native-blocking-wait", feature = "fault-injection"))]` |
| `crates/contract/tests/backend_cuda_capability_insufficient.rs` | 結合試験 | `required-features = ["backend-cuda", "fault-injection"]` |
| `crates/contract/tests/backend_cuda_device_lost.rs` | 結合試験 | `required-features = ["backend-cuda", "native-blocking-wait", "fault-injection"]` |

## 試験と入力の対応

期待の列は拒否の種類と、試験が見る値を書く。

| 入力 | 入口 | 試験（ファイル・module・関数） | 期待の値 | `#[ignore]` |
| ---- | ---- | ------------------------------ | -------- | ----------- |
| 模擬のロストの後のパイプラインの生成 | `create_pipeline`・`create_pipeline_checked`・`Device::compute` 越し | `backend_cuda.rs`・`lost_pipeline_device_tests`・`create_pipeline_after_the_loss_returns_device_lost_without_compiling` | 呼んだ時点の世代の `DeviceLost { generation }`。NVRTC の呼び出し口と下位の呼び出しの回数は増えず、パイプラインの表も変わらない。2 回繰り返しても同じで、世代も変わらない | 付き |
| 模擬のロストの後の、要求つきのパイプラインの生成 | `create_pipeline_with_requirements`・`create_pipeline_checked_with_requirements` | `backend_cuda.rs`・`requirement_pipeline_device_tests`・`create_pipeline_with_requirements_after_the_loss_returns_device_lost_first` | 宣言・入力・slots・能力のどの誤りよりも先に `DeviceLost { generation }`。回数と表は変わらない | 付き |
| 要求より低い段階（生成） | `create_pipeline_with_requirements`（`Device::compute` 越しと `create_pipeline_checked_with_requirements` を含む） | `backend_cuda.rs`・`requirement_pipeline_device_tests`・`create_pipeline_with_requirements_returns_a_shortage_without_compiling` | 最初の 1 件の `CapabilityInsufficient`。下位の API に入らず、表も変わらない | 付き |
| 要求より低い段階（生成・公開の口） | `Device::compute` の `create_pipeline_with_requirements` | `crates/contract/tests/backend_cuda_capability_insufficient.rs`・`a_real_shortage_names_the_feature_and_both_levels_through_the_compute_port` | `CapabilityInsufficient { feature, required, actual }`。空の宣言は通る | 付き |
| 要求より低い段階（投入） | `dispatch`・`dispatch_ex`・`dispatch_checked` | `backend_cuda.rs`・`requirement_dispatch_device_tests`・`dispatch_ex_rechecks_the_pipeline_requirements_before_recording` | 満たすパイプラインは 3 つの口で記録される。足りないパイプラインは `CapabilityInsufficient` で、記録の数は変わらない | 付き |
| 別の device のバッファ・パイプライン | `dispatch`・`dispatch_ex` | `backend_cuda.rs`・`dispatch_handle_device_tests`・`another_devices_handles_are_rejected_by_dispatch_and_the_same_ids_stay_intact` | `DeviceMismatch`。記録は変わらず、別の device の同じ識別子のバッファの値も変わらない | 付き |
| ロストの前に作ったハンドルでの投入 | `dispatch`・`dispatch_ex` | `backend_cuda.rs`・`dispatch_handle_device_tests`・`dispatch_after_a_loss_returns_device_lost_before_checking_the_handles` | `DeviceLost { generation }`。別の device のハンドルでも、解放したバッファのハンドルでも `DeviceLost` が先に返る。記録は変わらない | 付き |
| ロストの後に並べた操作（公開の `Device` 越し） | `dispatch` ほか | `crates/contract/tests/backend_cuda_device_lost.rs`・`the_listed_operations_are_lost_through_the_public_device` | `DeviceLost`（`poll`・`poll_ex` は `Lost`）。2 回繰り返しても同じ | 付き |
| 払い出していない識別子・解放したバッファの束縛 | `dispatch`・`dispatch_ex` | `backend_cuda.rs`・`dispatch_handle_device_tests`・`unknown_and_freed_buffers_are_rejected_by_dispatch_before_recording` | `InvalidArgument`（文は `dispatch_ex: unknown buffer handle`）。記録は変わらず、再利用したバッファの値も変わらない | 付き |

## 確かめ方

```bash
cargo test -p fandhe-silicon-contract --features backend-cuda,fault-injection,native-blocking-wait --lib backend_cuda::lost_pipeline_device_tests
cargo test -p fandhe-silicon-contract --features backend-cuda,fault-injection,native-blocking-wait --lib backend_cuda::requirement_pipeline_device_tests
cargo test -p fandhe-silicon-contract --features backend-cuda,fault-injection,native-blocking-wait --lib backend_cuda::requirement_dispatch_device_tests
cargo test -p fandhe-silicon-contract --features backend-cuda,fault-injection,native-blocking-wait --lib backend_cuda::dispatch_handle_device_tests
cargo test -p fandhe-silicon-contract --features backend-cuda,fault-injection,native-blocking-wait --test backend_cuda_capability_insufficient --test backend_cuda_device_lost
cargo clippy -p fandhe-silicon-contract --all-targets --features backend-cuda,fault-injection,native-blocking-wait -- -D warnings
```

device の無い環境では、試験は `ignored` と数えられる。
