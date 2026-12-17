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

## 破棄での完了通知の試験（3/6）

### 所在

- 試験: `crates/core/tests/device_cancel_notify.rs`（feature `fault-injection`）
- 試験用の device はこのファイルの中だけにあり、公開 API ではない。故障の差し込みの口は `FaultStub` を返す

### 試験用の device の動き

- 門が仕込まれている間の投入は `Pending` で、`OpenGate` の後の `poll` が未配達の登録を配る
- `destroy` は、破棄の印を立て、未配達の登録を全部表から外し、錠を手放してから 1 回ずつ `Cancelled` を渡し、その後にロストを記録する。先にロストしていれば `Lost` を渡す
- 破棄の後の `poll` は `Lost`（`poll_ex` は `CompletionStateEx::Lost`）で、破棄の後の登録にはその呼び出しの中で `Lost` を 1 回渡す
- `Drop` は門を開けて残りを `Complete` で渡し、`Cancelled` は渡さない。`destroy` の後の `Drop` は何も渡さない
- 渡された関数の中から queue の `poll`・`on_complete` を呼んでも止まらない

### 対応するテスト

- `destroy_delivers_cancelled_once_before_it_returns`
- `nothing_is_delivered_again_after_destroy`
- `destroy_delivers_cancelled_to_every_registration`
- `destroy_delivers_cancelled_to_a_completed_but_undelivered_registration`
- `destroy_does_not_touch_a_delivered_registration`
- `poll_after_destroy_is_lost`
- `registration_after_destroy_delivers_lost_once`
- `destroy_after_a_loss_delivers_lost`
- `drop_delivers_complete_and_never_cancelled`
- `a_callback_may_call_the_queue_during_destroy`
- `destroy_records_the_loss_after_delivering_cancelled`

### 確かめ方

```bash
cargo test -p fandhe-silicon-core --features fault-injection --test device_cancel_notify
```

## ロストの理由の試験（4/6）

### 所在

- 試験: `crates/core/tests/device_cancel_notify.rs`（3/6 と同じファイル。feature `fault-injection`）
- 通知先は `DeviceLostNotify::set_lost_callback` で登録し、記録は `FaultStub` が持つ

### 動き

- `destroy` は `Destroyed` を 1 回通知する
- `Drop` は通知せず、登録した通知先の関数は queue とともに落ちる
- 別の理由で先にロストしていれば、その理由の 1 回だけを通知し、`Destroyed` は通知しない
- 未完了の投入の完了通知があるときは、`Cancelled` と `Destroyed` がそれぞれ 1 回渡る

### 対応するテスト

- `destroy_notifies_destroyed_once`
- `drop_does_not_notify_a_loss`
- `destroy_after_a_loss_notifies_only_the_first_reason`
- `destroy_delivers_cancelled_and_notifies_destroyed_once_each`

### 確かめ方

```bash
cargo test -p fandhe-silicon-core --features fault-injection --test device_cancel_notify
```

## 生成の失敗の試験（5/6）

### 所在

- 試験: `crates/core/tests/device_cancel_notify.rs`（3/6 と同じファイル。feature `fault-injection`）
- 失敗の段は、試験の中の `DeviceProvider` の実装がスレッドごとの値で選ぶ

### 動き

- 最初の段の失敗も途中の段の失敗も `ContractError::DeviceUnavailable` を返す
- 途中の段で失敗したとき、作った部分は 1 回だけ落ち、ロストは記録も通知もされない
- 返った値の `failure_class()` は `FailureClass::Initialization`
- 失敗の後の同じ要求は device を返し、その通知先には前の失敗の分が届かない

### 対応するテスト

- `request_failing_at_the_start_is_device_unavailable`
- `request_failing_midway_drops_the_part_without_a_loss`
- `request_failure_is_an_initialization_failure`
- `request_after_a_failure_gives_a_device_without_an_earlier_loss`

### 確かめ方

```bash
cargo test -p fandhe-silicon-core --features fault-injection --test device_cancel_notify
```
