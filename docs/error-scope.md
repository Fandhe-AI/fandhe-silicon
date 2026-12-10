# 捕捉されなかったエラーの口とエラーの範囲（TASK-140）の所在と本リポの現状

TASK-140 の作業の所在と、本リポの現状の事実を置く。spec の本文は転記しない（[spec-confidentiality](../.claude/rules/spec-confidentiality.md)）。

## 記録の所在

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-140。ポインタのみ）。内容・理由・経緯は本書に置かない。
決定の記録は private spec 側の記録に従う（ポインタのみ）。関連する本リポの物は次のとおり。

| 物 | 文書 |
| -- | ---- |
| `crates/core/src/error.rs`（`ContractError`。TASK-269） | [contract-error-types](contract-error-types.md) |
| `crates/core/src/validation.rs`（`ValidationReporter`。TASK-554） | [validation-intake](validation-intake.md) |

## 捕捉されなかったエラーの口と保持（1/5）

型・メソッド・種類の名前は仮。コードと公開テストが示す事実だけを置く。

### 所在

- ファイル: `crates/core/src/error_scope.rs`
- 公開のパス: `fandhe_silicon_core::error_scope`（feature の条件なし）
- `ErrorFilter`: `Validation`・`OutOfMemory`・`Internal` の 3 値（`non_exhaustive`）
- 上限: `UNCAPTURED_RETENTION_LIMIT = 64`（持っておく列と、次の呼び出しで渡す列の合計）

### 振る舞い

関数の型 `UncapturedErrorCallback` は native が `FnMut(ContractError) + Send`、wasm32 は `Send` なし。

| 操作 | 入力・状態 | 動き |
| ---- | ---------- | ---- |
| `deliver_uncaptured` | `DeviceLost` | 何もしない |
| `deliver_uncaptured` | 関数が登録済みで実行中でない | 次の呼び出しで渡す列を古い順に、続けて今回の値を、lock の外で関数へ渡す |
| `deliver_uncaptured` | 関数の実行中 | 次の呼び出しで渡す列に積む。関数は呼ばない |
| `deliver_uncaptured` | 未登録 | 持っておく列に積む |
| `deliver_pending` | 登録済みで実行中でない | 次の呼び出しで渡す列を古い順に関数へ渡す |
| `deliver_pending` | 関数の実行中 | 何もしない |
| `deliver_pending` | 未登録 | 次の呼び出しで渡す列を、持っておく列の末尾へ移す |
| `set_uncaptured_error_callback` | 登録済み | 置き換える。登録の前に持っていた値は渡さない。旧関数の実行中に置き換えても、実行中の呼びは旧関数で自分の列を最後まで渡す |
| `take_uncaptured_errors` | 常に | 持っておく列を古い順に返し、上限を超えて数えた件数を返す。どちらも空にする。次の呼び出しで渡す列は含めない |

- 上限に達したあとの値は持たず、件数を `u64` の飽和加算で数える
- 関数が panic しても登録は残り、呼び切れなかった値は次の呼び出しで渡す列の先頭へ順を保って戻る

### 確かめ方

```sh
cargo test -p fandhe-silicon-core --lib error_scope
```

## 範囲の開始と終了（2/5）

TASK-140 のポインタ。`ErrorScopes::push_error_scope` で範囲を開き、返る `ErrorScope` を `pop` で閉じる。
積みは呼んだスレッドごとに持ち、基盤はスレッドを作らない。`ErrorScope` は `Send`・`Sync` を持たない。

| 操作 | 入力・状態 | 動き |
| ---- | ---------- | ---- |
| `push_error_scope` | 常に | 呼んだスレッドの積みの最も内側に開く。失敗しない |
| `pop` | 最も内側の範囲 | 最初に捕捉した値を `Ok(Some(..))`、無ければ `Ok(None)` で返して閉じる |
| `pop` | 最も内側でない | `Err(InvalidArgument)`。積みの状態は変わらず、`Drop` の退避は走らない（値と件数は外側の範囲にも口にも移らない） |
| `Drop`（`pop` せずに落ちた） | 外側に同じ種類の範囲がある | その範囲だけを外し、値と件数を最も内側のその範囲へ移す（空なら値を持ち、あれば件数に足す） |
| `Drop` | 外側に同じ種類の範囲が無い | 関数が登録済みなら次の呼び出しで渡す列へ、未登録なら持っておく列へ積む。件数は上限を超えた分に足す。関数は呼ばない |
| `record_returned` | 種類が合う範囲がある | 最も内側のその範囲へ写す。口へは流さない |
| `record_returned` | 種類なし・合う範囲なし・`DeviceLost` | 何もしない |
| `capture_unreturned` | 種類が合う範囲がある | 積んで `None` |
| `capture_unreturned` | 種類なし・合う範囲なし | `Some(error)` を返す |
| `capture_unreturned` | `DeviceLost` | 積まず `None` |

- 範囲ごとに持つ値は最初の 1 件だけで、2 件目以降は件数だけ数える

### 確かめ方

```sh
cargo test -p fandhe-silicon-core --lib error_scope
cargo test -p fandhe-silicon-core --doc error_scope
```

## 故障の差し込みの見本への配線と配送の順（3/5）

TASK-140 の 3/5。`crates/core/src/fault/stub.rs` の `FaultStub`（feature `fault-injection`）が部品 `ErrorRouter` を持ち、`ErrorScopes` と `UncapturedErrorNotify` を部品へ委ねて実装する。検証の口へ届いたかを知るため、`crates/core/src/validation.rs` の `ValidationReporter` に `try_report` を足した。

### `simulate_validation_report` の配送の順

| `Validation` の範囲（呼んだスレッド） | 検証の口 | 捕捉されなかったエラーの口 | 行き先 |
| ------------------------------------ | -------- | -------------------------- | ------ |
| あり | 問わない | 問わない | 範囲（`pop` で返る） |
| なし | 登録あり | 問わない | 検証の口 |
| なし | 登録なし | 登録あり | 捕捉されなかったエラーの口 |
| なし | 登録なし | 登録なし | 持っておく列 |

- 検証の口の関数の実行中は「登録なし」と同じに扱う（再入せず、次の口へ回る）
- 戻りは `Ok(())`。ロストには移さない
- 種類の合わない範囲（`OutOfMemory`・`Internal`）だけが開いているときは範囲なしと同じ

### 入口と `try_report`

- `FaultHooks` の 4 つの method（`simulate_device_lost`・`simulate_validation_report`・`arm_gate`・`open_gate`）は入口で `deliver_pending` を呼び、次の呼び出しで渡す列を関数へ渡す
- 模擬のロストの通知は範囲・捕捉されなかったエラーの口・持っておく列へ入らない
- `ValidationReporter::try_report`: 登録済みで実行中でなければ 1 回呼び `delivered_count` に数えて `Ok(())`。未登録か実行中なら呼ばず `Err(ValidationFailed(detail))` を返し、`undelivered_count` は増やさない

### 確かめ方

```sh
cargo test -p fandhe-silicon-core --features fault-injection --lib fault::stub
cargo test -p fandhe-silicon-core --all-features --test validation_intake --test fault_validation_report
```

## 共通の crate と契約の crate の項目ごとの試験（4/5）

TASK-140 の 4/5。公開のパスだけで、捕捉されなかったエラーの口・範囲・見本の配送の順を試験で確かめる。項目のポインタは試験のコメントにだけ置く。

### 共通の crate（`crates/core/tests/error_scope_rows.rs`）

| 試験 | 入力 | 期待 |
| ---- | ---- | ---- |
| `uncaptured_report_reaches_the_callback` | 範囲なし・検証の口なし・捕捉されなかったエラーの口あり | `ValidationFailed` が 1 回届く |
| `uncaptured_report_is_retained_without_callback` | 未登録で 67 件報告 | 先頭 64 件を古い順に読め、超えた 3 件は件数になる。2 回目の取り出しは空 |
| `validation_callback_takes_precedence_over_uncaptured` | 検証の口と捕捉されなかったエラーの口の両方を登録 | 検証の口だけへ届く |
| `open_scope_captures_before_both_callbacks` | `Validation` の範囲を開いて報告 | `pop` で返り、2 つの口へは届かない |
| `mismatched_scope_is_skipped` | `OutOfMemory`・`Internal` の範囲だけ | 範囲は捕捉せず口へ届く |
| `returned_error_is_copied_into_matching_scope` | `ErrorRouter` の `record_returned` | `pop` で返り、口・保持へは行かない |
| `pop_is_synchronous_and_returns_none_when_empty` | 空の範囲の `pop` | `Ok(None)` |
| `pop_out_of_order_is_rejected` | 最も内側でない `pop` | `InvalidArgument`。内側はその後も使える |
| `dropped_scope_moves_value_outward` | 内側を `pop` せず `drop` | 外側へ移る。外側なしは未登録なら保持、登録済みなら次の `FaultHooks` の呼び出しで届く |
| `scope_values_are_contract_errors` | 範囲が返す値 | `ContractError` として比べられる |
| `user_provider_reports_failure_as_device_unavailable` | 利用者の `DeviceProvider` の失敗 | `DeviceUnavailable` で受けられる |
| `scopes_are_per_thread` | 別スレッドで開いた範囲 | このスレッドの報告を捕捉しない（wasm32 では対象外） |
| `device_lost_is_not_routed` | `simulate_device_lost` | 範囲・口・保持のどれにも値が入らない |

### 契約の crate（`crates/contract/tests/error_scope_contract.rs`）

feature `fault-injection` の転送で、同じ公開のパスから 4 本を確かめる。

| 試験 | 期待 |
| ---- | ---- |
| `uncaptured_report_reaches_the_callback` | 口へ届く |
| `open_scope_captures_before_both_callbacks` | 範囲が先に捕捉する |
| `pop_out_of_order_is_rejected` | `InvalidArgument`。内側はその後も使える |
| `user_provider_reports_failure_as_device_unavailable` | `DeviceUnavailable` を受けられる |

### 確かめ方

```sh
cargo test -p fandhe-silicon-core --features fault-injection --test error_scope_rows
cargo test -p fandhe-silicon-contract --features fault-injection --test error_scope_contract
```

## 完了の条件の確かめ（5/5）

5/5（#7765）で、本リポで観測できる事実だけを記録した（ポインタ: `docs/spec/05-tasks.md` の TASK-140）。GPU の実機なしの Linux で実行し、件数は実測。コードと試験は変えていない。

| # | 確かめる項目 | 方法 | 結果 |
| - | ------------ | ---- | ---- |
| (1) | 型と部品が共通の crate に条件なしで公開されている | `grep -n 'pub mod error_scope' crates/core/src/lib.rs` と前後の行、`cargo check -p fandhe-silicon-core`（feature なし） | `lib.rs` の 122 行目。直前は空行で、その前の `graphics` の行の後に置かれ、自身に `#[cfg` は付かない。終了コード 0 |
| (2) | 捕捉されなかったエラーの口・保持・取り出し | `cargo test -p fandhe-silicon-core --features fault-injection --test error_scope_rows` の `uncaptured_report_reaches_the_callback`・`uncaptured_report_is_retained_without_callback`・`validation_callback_takes_precedence_over_uncaptured` | 3 本とも `ok` |
| (3) | 範囲の開始・終了・不整合・`Drop`・スレッドごと | 同上の `open_scope_captures_before_both_callbacks`・`mismatched_scope_is_skipped`・`returned_error_is_copied_into_matching_scope`・`pop_is_synchronous_and_returns_none_when_empty`・`pop_out_of_order_is_rejected`・`dropped_scope_moves_value_outward`・`scopes_are_per_thread` | 7 本とも `ok` |
| (4) | 範囲が運ぶ値と利用者の provider の失敗の値 | 同上の `scope_values_are_contract_errors`・`user_provider_reports_failure_as_device_unavailable` | 2 本とも `ok`（`--test error_scope_rows` 全体で 13 passed） |
| (5) | 契約の crate の側の試験 | `cargo test -p fandhe-silicon-contract --features fault-injection --test error_scope_contract` の `uncaptured_report_reaches_the_callback`・`open_scope_captures_before_both_callbacks`・`pop_out_of_order_is_rejected`・`user_provider_reports_failure_as_device_unavailable` | 4 本とも `ok`（4 passed） |
| (6) | 背後実装を変えていない | `git show --stat <sha> -- crates/contract/src crates/core/src/device.rs crates/core/src/error.rs crates/core/src/stub_device.rs`（`51652e0a`・`f2bbdc29`・`f66afa5c`・`fb82db82` のそれぞれ） | 4 コミットとも差分 0 |
| (7) | 依存 0・unsafe 0 | 4 コミットそれぞれで `git show --stat <sha> -- Cargo.lock deps-approved.toml`、`git show --stat <sha> -- crates/core/Cargo.toml crates/contract/Cargo.toml`、`grep -c unsafe crates/core/src/error_scope.rs`、`grep -n forbid crates/core/src/lib.rs` | `Cargo.lock`・`deps-approved.toml` は 4 コミットとも差分 0、`Cargo.toml` は `fb82db82` の 2 ファイル（各 4 行の追加）だけで残りの 3 コミットは差分 0、`unsafe` は 0 件、46 行目に `#![forbid(unsafe_code)]` |
| (8) | CI で流れる場所 | `make verify`（`cargo test --workspace --all-features`）の `error_scope_rows`・`error_scope_contract` の `test result:` の行、`make wasm-verify` | `make verify` は終了コード 0 で、13 passed と 4 passed。`make wasm-verify` の型検査の段に `crates/core tests, wasm32-unknown-unknown, all features` が含まれる（試験は実行せず型検査のみ）。この環境では `make wasm-verify` が終了コード 2（`wasm-parity-host` の `gemm_zero` の試験が `WriteFailed`） |

完了の条件の正は private spec 側の記録に従う（ポインタのみ。`docs/spec/05-tasks.md` の TASK-140）。確かめた base は `fb82db82035b57d3ccc71b645baec5300d4d91fd`。

追加で流したコマンド。

```text
cargo check -p fandhe-silicon-core
make verify
make wasm-verify
```

### 再実行の契機

`crates/core/src/error_scope.rs`・`crates/core/src/fault/stub.rs`・`crates/core/tests/error_scope_rows.rs`・`crates/contract/tests/error_scope_contract.rs` を変えたとき。
