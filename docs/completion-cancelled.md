# 完了状態のキャンセルの値

TASK-1558 の、`CompletionState` のキャンセルの値の所在と動きを、コードと公開テストが示す範囲でまとめる。

## 完了状態の値の追加（2/6）

### 所在

- 型: `crates/core/src/error.rs` の `CompletionState`
- 既定の写し: `crates/core/src/execution/submit.rs` の `CommandQueue::poll_ex`

### 値の動き

- `CompletionState` は `Pending`・`Complete`・`Lost`・`Cancelled` の閉じた 4 値。`#[non_exhaustive]` は付けず。`derive`（`Debug, Clone, Copy, PartialEq, Eq`）は変えていない
- `Cancelled` は、完了通知が終端の結果を伝えずに取り消されたことを表す。処理が止まったことは表さない
- `CompletionStateEx`・`DeviceLostReason`・`ContractError` の値は足していない
- `poll_ex` の既定の本体は `Cancelled` を `CompletionStateEx::Lost` に写す。`Pending`・`Complete`・`Lost` の写しは変えていない。`RuntimeError`・`Unknown` は既定の本体からは出ない
- 網羅の `match` は `_` の腕を使わず `Cancelled` の腕を持つ。`crates/contract/src/backend_cuda.rs` と `crates/contract/src/backend_metal.rs` の `Lost` を扱う腕は、`Cancelled` を `Lost` と同じ失敗の側で扱う

### 対応するテスト

- `crates/core/tests/completion_state_closed.rs`: `completion_state_is_closed_four_values`（`_` なしの網羅の `match`）、`cancelled_differs_from_every_other_value`
- `crates/core/tests/poll_ex_default.rs`: `poll_ex_default_maps_cancelled_to_lost`、`poll_ex_default_never_returns_runtime_error_or_unknown`（一覧に `Cancelled` を含む）
- `crates/core/tests/validation_intake.rs`: `completion_state_is_unchanged_by_the_intake`（4 値の網羅）

### 確かめ方

```bash
cargo test -p fandhe-silicon-core --test completion_state_closed --test poll_ex_default --test validation_intake
git grep -n 'Cancelled' -- crates/core/src crates/contract/src
```
