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

## 件数の読み出し（3/6）

- 所在: `crates/core/src/error_scope.rs`。公開のパスは `fandhe_silicon_core::error_scope::ErrorScope::suppressed_count`（feature の条件なし）
- 署名: `ErrorScope::suppressed_count(&self) -> u64`
- 動き:
    - 範囲が値を持たずに数えた、2 件目以降の件数を返す。呼んでも範囲は開いたままで、件数と最初の値は変わらない
    - 最も内側でない範囲の件数も読める
    - 件数は `u64` の飽和加算で数える
    - `pop` の戻りに件数は無いので、`pop` の前に読む
- 数えるのは、受け皿（`record_returned`・`capture_unreturned`）へ渡した値

試験は `suppressed_count_saturates_at_max`・`suppressed_count_reads_a_non_innermost_scope` と `ErrorScope` の doctest 3 本。

確かめ方:

```sh
cargo test -p fandhe-silicon-core --lib error_scope
cargo test -p fandhe-silicon-core --doc error_scope
make doctest-error-code-check
```
