# 上の層の完了の受け渡しの口の所在（TASK-2397）

## 記録の所在

private spec 側の記録に従う（ポインタのみ）。`docs/spec/05-tasks.md` の TASK-2397。

## 所在

| 項目 | 内容 |
| ---- | ---- |
| 関数 | `Queue::poll`・`Queue::poll_ex`・`Queue::on_submitted_work_done`・`UpperDevice::poll`・`UpperDevice::wait`・`UpperDevice::push_error_scope`・`UpperDevice::on_uncaptured_error`（`crates/upper/src/device.rs`） |
| doctest | `on_submitted_work_done` の rustdoc に、通る例 1 本と `Send` でない閉包を拒む `compile_fail` 1 本。`UpperDevice` の rustdoc に、`native-blocking-wait` の有無で `wait` の通る例・拒む例が切り替わる 1 本。`push_error_scope` の rustdoc に、通る例 1 本と範囲の値を別のスレッドへ移せないことを示す `compile_fail` 1 本。`on_uncaptured_error` の rustdoc に、wasm32 以外で `Send` でない閉包を拒む `compile_fail` 1 本 |
| 統合テスト | `crates/upper/tests/upper_work_done_poll.rs`・`crates/upper/tests/upper_device_poll_wait.rs`（`wait` の試験は `native-blocking-wait` の下）・`crates/upper/tests/upper_error_scope.rs`・`crates/upper/tests/upper_completion.rs`・`crates/upper/tests/upper_device_wait.rs` |

## 投入ごとの完了状態と完了通知

| 関数 | 呼ぶ契約の操作 | 動き |
| ---- | -------------- | ---- |
| `Queue::poll` | `poll(token)` | 1 回呼び、値のまま返す |
| `Queue::poll_ex` | `poll_ex(token)` | 1 回呼び、値のまま返す |
| `Queue::on_submitted_work_done` | `on_complete(token, callback)` | 1 回呼び、閉包をそのまま渡す |

- 3 つとも `SubmitId` を引数に取る。上の層は印も閉包も保持しない。
- 閉包は渡した `SubmitId` の投入についてだけ呼ばれ、ほかの投入の完了は伝えない。
- `on_submitted_work_done` の閉包は、wasm32 以外では `Send` を求め、wasm32 では求めない。
- `UpperDevice` と `Queue` の欄は `&dyn Device` の 1 つのまま。

## device 全体の完了の確かめと待ち

| 関数 | 呼ぶ契約の操作 | 動き |
| ---- | -------------- | ---- |
| `UpperDevice::poll` | `poll_device()` | 1 回呼び、値のまま返す |
| `UpperDevice::wait` | `wait_device(timeout)` | 1 回呼び、結果を値のまま返す |

- `wait` は feature `native-blocking-wait` のビルドにだけある。
- `UpperDevice` の欄は `&dyn Device` の 1 つのまま。

## エラーの範囲と捕捉されなかったエラー

| 関数 | 呼ぶ契約の操作 | 動き |
| ---- | -------------- | ---- |
| `UpperDevice::push_error_scope` | `errors()` の `push_error_scope(filter)` | 1 回呼び、範囲の値をそのまま返す |
| `UpperDevice::on_uncaptured_error` | `errors()` の `set_uncaptured_error_callback(handler)` | 1 回呼び、処理をそのまま渡す |

- 範囲は返った値の `pop` で閉じる。返る範囲の値は `Send` でない。
- 処理は、wasm32 以外では `Send` を求める。
- `UpperDevice` の欄は `&dyn Device` の 1 つのまま。
- doctest は `UpperDevice` の rustdoc に、通る例 1 本と `compile_fail` 2 本（範囲の値を別のスレッドへ移す例・`Send` でない処理を渡す例）。`cargo test -p fandhe-silicon-upper --doc` で流れる。

## 完了通知と完了状態の試験

| ファイル | 試験 |
| -------- | ---- |
| `crates/upper/tests/upper_work_done_poll.rs` | 3 本（呼び出しが 1 回・別の device の印は `Lost`・閉包の受け渡し） |
| `crates/upper/tests/upper_completion.rs` | `work_done_maps_to_on_complete_once`・`work_done_passes_lost_as_is`・`work_done_keeps_no_token`・`poll_values_pass_through`・`unknown_is_not_rounded`・`poll_calls_once` |

- 試験用の device は、`poll`・`poll_ex`・`wait_blocking` に故障の筋書き（`PassThrough`・`CompletionUnknown`・`RuntimeError`）を差し込める。
- 筋書きごとに、上の層の `poll`・`poll_ex` の値は、同じ筋書きの別の device へ契約の口を直接呼んだ値と等しい。記録は 1 回の呼び出しにつき `Poll` が 1 件。
- 完了通知は、同じ device の印では `Complete`、別の device の印では `Lost` で 1 回だけ呼ばれる。登録の前後で `UpperDevice`・`Queue` の大きさは変わらない。
- 流し方: `cargo test -p fandhe-silicon-upper --test upper_completion`（feature なしと `--features native-blocking-wait`）。

## device 全体の完了待ちの試験

| ファイル | 試験 |
| -------- | ---- |
| `crates/upper/tests/upper_device_wait.rs` | `device_poll_passes_all_five`・`device_wait_passes_value`・`device_wait_uses_default_body` |

- `poll` は、差し替えた 5 つの完了状態をそのまま返す。1 回の呼び出しにつき記録が 1 件。
- `wait` は、結果と期限をそのまま渡す。`wait` の試験は `native-blocking-wait` の下。
- 契約の既定の本体を通る device では、`poll` が `Unknown`、`wait` が `Unsupported`（`op` は `wait_device`）。
- 流し方: `cargo test -p fandhe-silicon-upper --test upper_device_wait`（feature なしと `--features native-blocking-wait`）。

## エラーの範囲と捕捉されなかったエラーの試験

| ファイル | 試験 |
| -------- | ---- |
| `crates/upper/tests/upper_error_scope.rs` | 既存の 3 本（範囲が一致する値を返す・種類が違う値を捕捉しない・処理が通知を受ける）。`scope_captures_returned_error_as_is`・`scope_without_error_pops_none`・`scope_kind_mismatch_is_skipped`・`non_innermost_pop_is_rejected`・`uncaptured_error_reaches_handler_as_is`・`uncaptured_without_handler_is_retained`・`wasm_callbacks_accept_non_send` |

- 新しい 7 本の device は、包んだ試験用の device。
- 範囲は、呼び手へ戻った `Err` と同じ値を `pop` で返す。種類が違う範囲の `pop` は `None`。`wait_blocking` を使う 2 本は `native-blocking-wait` の下。
- 最も内側でない範囲の `pop` は `InvalidArgument` を返し、panic しない。
- 登録した処理は、配送された値を 1 回受ける。未登録なら契約の側の `take_uncaptured_errors` が同じ値を返す。
- `wasm_callbacks_accept_non_send` は wasm32 だけで組み、`Send` でない閉包を渡す関数の型検査だけを行う（実行しない）。
- 流し方: `cargo test -p fandhe-silicon-upper --test upper_error_scope`（feature なしと `--features native-blocking-wait`）。

## 確かめ方

- `cargo test -p fandhe-silicon-upper --doc`（feature なしと `--features native-blocking-wait`）
- `cargo test -p fandhe-silicon-upper --test upper_work_done_poll`
- `cargo test -p fandhe-silicon-upper --features native-blocking-wait --test upper_device_poll_wait`
- `make upper-source-check`
