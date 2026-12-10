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
| `pop` | 最も内側でない | `Err(InvalidArgument)`。`self` は消費され、`pop` せずに落とした場合と同じく範囲を外して値と件数を退避する |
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
