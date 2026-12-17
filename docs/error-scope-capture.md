# エラーの範囲の捕捉（TASK-1450）

エラーの範囲の捕捉の作業（TASK-1450）の所在と、本リポの現状の事実を置く頁。
private spec 側の記録に従う（ポインタのみ）。

## 種類を引く関数（2/6）

- 所在: `crates/core/src/error_scope.rs`。公開のパスは `fandhe_silicon_core::error_scope::ErrorFilter::of`（feature の条件なし）
- 署名: `ErrorFilter::of(&ContractError) -> Option<ErrorFilter>`。状態を持たず、値の中身では種類を変えない
- 値と種類の対応:

| `ContractError` の値 | 返す値 |
| -------------------- | ------ |
| `ValidationFailed`・`InvalidArgument`・`DeviceMismatch`・`InvalidCombination`・`ArtifactRejected`・`Unsupported`・`CapabilityInsufficient`・`DeviceIdentityMismatch`・`UnsupportedExtensionDefault` | `Some(Validation)` |
| `AllocationFailed` | `Some(OutOfMemory)` |
| `BackendFailure`・`CapacityExceeded` | `Some(Internal)` |
| `DeviceLost`・`Timeout`・`DeviceUnavailable` | `None` |

確かめ方:

```sh
cargo test -p fandhe-silicon-core --lib error_scope
cargo test -p fandhe-silicon-core --doc error_scope
```
