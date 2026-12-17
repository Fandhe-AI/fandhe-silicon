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

## 完了の条件の確かめ（6/6）

TASK-1558 の 2/6〜5/6 が足した値と試験を、base `b0e5818db252813b3d5e449cba6c5d5de5a69fea` で 1 つずつ引いた出力を置く。記録の正は private spec 側の記録に従う（ポインタのみ）。

### 値・試験の所在

宣言は `git grep -nE '^ *fn <名前>\b' <base> -- <ファイル>` で引き、`crates/contract/src` の腕は `git grep -n 'CompletionState::Cancelled' <base> -- crates/contract/src` で引いた。出力は `パス:行:宣言` の形で、先頭の `<base>:` は落とした。

#### 2/6（`94e96d3e`）

```text
crates/core/src/error.rs:232:    Cancelled,
crates/core/src/execution/submit.rs:344:            CompletionState::Cancelled => CompletionStateEx::Lost,
crates/contract/src/backend_cuda.rs:2483:                CompletionState::Lost | CompletionState::Cancelled => {
crates/contract/src/backend_cuda.rs:2536:                    CompletionState::Lost | CompletionState::Cancelled => {
crates/contract/src/backend_cuda.rs:5156:            CompletionState::Lost | CompletionState::Cancelled => {
crates/contract/src/backend_cuda.rs:7989:                    CompletionState::Lost | CompletionState::Cancelled => {
crates/contract/src/backend_metal.rs:2464:        CompletionState::Lost | CompletionState::Cancelled => Err(ContractError::BackendFailure {
crates/contract/src/backend_metal.rs:41302:                CompletionState::Cancelled => {
```

足した試験と、4 値に直した既存の試験。

```text
crates/core/tests/completion_state_closed.rs:18:fn completion_state_is_closed_four_values() {
crates/core/tests/completion_state_closed.rs:29:fn cancelled_differs_from_every_other_value() {
crates/core/tests/poll_ex_default.rs:108:fn poll_ex_default_maps_cancelled_to_lost() {
crates/core/tests/poll_ex_default.rs:114:fn poll_ex_default_never_returns_runtime_error_or_unknown() {
crates/core/tests/validation_intake.rs:104:fn completion_state_is_unchanged_by_the_intake() {
```

#### 3/6（`24038b51`）

出力のうち `destroy_records_the_loss_after_delivering_cancelled` は、約束しない 2 つの通知の順を照らしていたので、この確かめの後に外した。通知が 1 回ずつ届くことは 4/6 の `destroy_delivers_cancelled_and_notifies_destroyed_once_each` が照らす。

```text
crates/core/tests/device_cancel_notify.rs:390:fn destroy_delivers_cancelled_once_before_it_returns() {
crates/core/tests/device_cancel_notify.rs:405:fn nothing_is_delivered_again_after_destroy() {
crates/core/tests/device_cancel_notify.rs:421:fn destroy_delivers_cancelled_to_every_registration() {
crates/core/tests/device_cancel_notify.rs:438:fn destroy_delivers_cancelled_to_a_completed_but_undelivered_registration() {
crates/core/tests/device_cancel_notify.rs:451:fn destroy_does_not_touch_a_delivered_registration() {
crates/core/tests/device_cancel_notify.rs:465:fn poll_after_destroy_is_lost() {
crates/core/tests/device_cancel_notify.rs:475:fn registration_after_destroy_delivers_lost_once() {
crates/core/tests/device_cancel_notify.rs:491:fn destroy_after_a_loss_delivers_lost() {
crates/core/tests/device_cancel_notify.rs:508:fn drop_delivers_complete_and_never_cancelled() {
crates/core/tests/device_cancel_notify.rs:521:fn a_callback_may_call_the_queue_during_destroy() {
crates/core/tests/device_cancel_notify.rs:547:fn destroy_records_the_loss_after_delivering_cancelled() {
```

#### 4/6（`48f04ead`）

```text
crates/core/tests/device_cancel_notify.rs:605:fn destroy_notifies_destroyed_once() {
crates/core/tests/device_cancel_notify.rs:616:fn drop_does_not_notify_a_loss() {
crates/core/tests/device_cancel_notify.rs:631:fn destroy_after_a_loss_notifies_only_the_first_reason() {
crates/core/tests/device_cancel_notify.rs:650:fn destroy_delivers_cancelled_and_notifies_destroyed_once_each() {
```

#### 5/6（`b0e5818d`）

```text
crates/core/tests/device_cancel_notify.rs:738:fn request_failing_at_the_start_is_device_unavailable() {
crates/core/tests/device_cancel_notify.rs:746:fn request_failing_midway_drops_the_part_without_a_loss() {
crates/core/tests/device_cancel_notify.rs:759:fn request_failure_is_an_initialization_failure() {
crates/core/tests/device_cancel_notify.rs:770:fn request_after_a_failure_gives_a_device_without_an_earlier_loss() {
```

### 値の数

`git show <rev>:crates/core/src/error.rs | sed -n '/^pub enum <型> {/,/^}/p' | grep -cE '^    [A-Z]'` で、型の宣言の中の値を数えた。

| 型 | 2/6 の前（`94e96d3e^`） | base |
| -- | ----------------------- | ---- |
| `CompletionState` | 3 | 4 |
| `DeviceLostReason` | 4 | 4 |

base の値の名前は、同じコマンドの `-c` を外して引いた。

```text
CompletionState: Pending, Complete, Lost, Cancelled
DeviceLostReason: Destroyed, Unknown, ValidationError(String), Unrecoverable(String)
```

### `#[ignore]` の数

行頭の属性の行だけを数える。コマンドは `git show <base>:<ファイル> | grep -cE '^[[:space:]]*#\[ignore'`。

| ファイル | 数 |
| -------- | -- |
| `crates/core/src/error.rs` | 0 |
| `crates/core/src/execution/submit.rs` | 0 |
| `crates/core/tests/completion_state_closed.rs` | 0 |
| `crates/core/tests/poll_ex_default.rs` | 0 |
| `crates/core/tests/validation_intake.rs` | 0 |
| `crates/core/tests/device_cancel_notify.rs` | 0 |

`crates/contract/src` の 2 ファイルは数が多いので、各段の squash での増減を下の表の末尾の列に置く。

### 依存と unsafe の差

各段の squash そのものの差で測る。依存の差は `git show --format= <sha> -- Cargo.lock deps-approved.toml Cargo.toml | wc -l`、`crates/core/Cargo.toml` の差は `git show --format= <sha> -- crates/core/Cargo.toml | wc -l`、unsafe の差は `git show --format= -U0 <sha> -- crates` の変更行（`---`・`+++` を除く）のうち `unsafe` を含む行の数、`#[ignore]` の増減は `git show --format= -U0 <sha>` の変更行のうち行頭の `#[ignore` の属性の行の数。

| 段 | squash | 依存の差（行） | `crates/core/Cargo.toml` の差（行） | unsafe の差（行） | `#[ignore]` の増減（行） |
| -- | ------ | -------------- | ------------------------------------ | ----------------- | ------------------------ |
| 2/6 | `94e96d3e` | 0 | 0 | 0 | 0 |
| 3/6 | `24038b51` | 0 | 15 | 0 | 0 |
| 4/6 | `48f04ead` | 0 | 0 | 0 | 0 |
| 5/6 | `b0e5818d` | 0 | 0 | 0 | 0 |

3/6 の `crates/core/Cargo.toml` の差は `[[test]]` の項目 `device_cancel_notify` だけで、依存の行は無い。

### CI の run

5/6 のマージを含む main の push の run は `49963518653`（head は `b0e5818db252813b3d5e449cba6c5d5de5a69fea`）で、結論は success。
