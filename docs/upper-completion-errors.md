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

## ロストの通知先の登録

| 関数 | 呼ぶ契約の操作 | 動き |
| ---- | -------------- | ---- |
| `UpperDevice::set_device_lost_callback` | `lost_notify()` の口の `set_lost_callback(callback)` | 1 回呼び、関数をそのまま渡す。口の無い device では `Unsupported` |

- 関数は、wasm32 以外では `Send` を求め、wasm32 では求めない。rustdoc に、`Send` でない関数を拒む `compile_fail` 1 本がある。
- 呼ばれる条件と、登録し直したときの置き換えは、包んだ device の口に従う。
- `UpperDevice` の欄は `&dyn Device` の 1 つのまま。
- 試験は `crates/upper/tests/upper_device_lost.rs`。模擬のロストで、理由が変わらずに 1 回届くこと、後の登録が置き換えること、ロストの後の登録が呼ばれないこと、包んだ device を通しても届くことを照らす。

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

## 完了の条件の確かめ

本節は、本リポで観測できる値だけを書く。完了の条件の正は private spec 側の記録に従う（ポインタのみ。`docs/spec/05-tasks.md` の TASK-2397）。

### 名前の `git grep` の件数

2/8・3/8・4/8 の method は `git grep -n -F '<名前>' -- crates/upper/src/device.rs` の行数。試験の関数の名前は `git grep -n -w '<名前>' -- crates/upper/tests` の行数。基準の tree で引いた値。

| 段 | PR | squash | 名前と件数 |
| -- | -- | ------ | ---------- |
| 2/8 | #22511 | `a3e28a5a` | `pub fn poll(` 2（`Queue` と `UpperDevice`）・`pub fn poll_ex(` 1・`pub fn on_submitted_work_done` 2。試験 `poll_and_poll_ex_delegate_once_and_return_values_as_is`・`poll_passes_token_through_so_foreign_token_is_lost`・`on_submitted_work_done_delegates_once_and_passes_callback_through`（各 1） |
| 3/8 | #22519 | `b822b390` | `pub fn wait(` 1。試験 `device_poll_delegates_once_and_returns_value_as_is`・`device_wait_passes_timeout_and_returns_result_as_is`（各 1） |
| 4/8 | #22530 | `439b57a0` | `pub fn push_error_scope` 1・`pub fn on_uncaptured_error` 1。試験 `push_error_scope_captures_matching_error_and_pop_returns_it`・`push_error_scope_ignores_non_matching_kind`・`on_uncaptured_error_registers_handler_that_is_notified`（各 1） |
| 5/8 | #22539 | `bb14752d` | `work_done_maps_to_on_complete_once`・`work_done_passes_lost_as_is`・`work_done_keeps_no_token`・`poll_values_pass_through`・`unknown_is_not_rounded`・`poll_calls_once`（各 1） |
| 6/8 | #22543 | `ce9c2b04` | `device_poll_passes_all_five`・`device_wait_passes_value`・`device_wait_uses_default_body`（各 1） |
| 7/8 | #22549 | `06406ce3` | `scope_captures_returned_error_as_is`・`scope_without_error_pops_none`・`scope_kind_mismatch_is_skipped`・`non_innermost_pop_is_rejected`・`uncaptured_error_reaches_handler_as_is`・`uncaptured_without_handler_is_retained`・`wasm_callbacks_accept_non_send`（各 1） |

引いた tree は `dc41da53b9f797f9b9afea05400ec746911c95d4`。

### 試験の件数

| コマンド | 結果 |
| -------- | ---- |
| `cargo test -p fandhe-silicon-upper --test upper_completion` | 6 passed; 0 failed; 0 ignored |
| `cargo test -p fandhe-silicon-upper --features native-blocking-wait --test upper_completion` | 6 passed; 0 failed; 0 ignored |
| `cargo test -p fandhe-silicon-upper --test upper_device_wait` | 2 passed; 0 failed; 0 ignored |
| `cargo test -p fandhe-silicon-upper --features native-blocking-wait --test upper_device_wait` | 3 passed; 0 failed; 0 ignored |
| `cargo test -p fandhe-silicon-upper --test upper_error_scope` | 7 passed; 0 failed; 0 ignored |
| `cargo test -p fandhe-silicon-upper --features native-blocking-wait --test upper_error_scope` | 9 passed; 0 failed; 0 ignored |
| `cargo test -p fandhe-silicon-upper --test upper_work_done_poll` | 3 passed; 0 failed; 0 ignored |
| `cargo test -p fandhe-silicon-upper --features native-blocking-wait --test upper_work_done_poll` | 3 passed; 0 failed; 0 ignored |
| `cargo test -p fandhe-silicon-upper --test upper_device_poll_wait` | 1 passed; 0 failed; 0 ignored |
| `cargo test -p fandhe-silicon-upper --features native-blocking-wait --test upper_device_poll_wait` | 2 passed; 0 failed; 0 ignored |
| `cargo test -p fandhe-silicon-upper --doc` | 9 passed; 0 failed; 0 ignored と 15 passed; 0 failed; 0 ignored（`test result:` の 2 行） |
| `cargo test -p fandhe-silicon-upper --features native-blocking-wait --doc` | 11 passed; 0 failed; 0 ignored と 13 passed; 0 failed; 0 ignored（`test result:` の 2 行） |

### 検査の `record:`

| コマンド | `record:` の行 |
| -------- | -------------- |
| `make upper-source-check` | `commit=3fd41fd644f4 rs_files=8 build_rs=no global_state=0 env_fs=0 table_fns=7 contract_ops=14 contract_calls=3 contract_call_mismatch=0 dispatch_ex=0 failure_constructs=0` |
| `make upper-layer-check` | `commit=3fd41fd644f415378f60acbd3b8d3dd6771fd325 rs_files=21 direct_deps=3 forbid=yes unsafe_total=0 chip_deps=0 chip_paths=0 other_deps=0 measure_pkgs=7 measure_contract_pkgs=3 measure_forbidden=0` |

### wasm32 の型検査

`make wasm-verify` は成功した。upper の試験の `cargo check --tests --locked --target wasm32-unknown-unknown` は、feature なしと `--features native-blocking-wait` の 2 通りとも通った。

### 差と run

| 項目 | 値 |
| ---- | -- |
| `#[ignore` の行頭の属性の数（`crates/upper/tests/*.rs`・`crates/upper/src/`） | 0 |
| `#[ignore` の増減（各 squash の差の行） | 6 つの squash とも 0 |
| 依存の差（各 squash で `Cargo.lock`・ルートの `Cargo.toml`・`deps-approved.toml`・`crates/*/Cargo.toml`） | 5/8 だけが `crates/upper/Cargo.toml` を変え、ほかの 5 つの squash はファイル 0 |
| `crates/upper/Cargo.toml` の差 | 5/8 は dev-dependency の `fandhe-silicon-core` の feature に `fault-injection` を足した 1 行。依存の追加は無い |
| unsafe の差（各 squash の `crates` の追加・削除行で `unsafe` を含む行） | 6 つの squash とも 0 行 |
| CI の run | main の push の run `50295697664`（head `77b101ad`。`06406ce3` を祖先に持つ）が success |

確かめた base は `3fd41fd644f415378f60acbd3b8d3dd6771fd325`。
