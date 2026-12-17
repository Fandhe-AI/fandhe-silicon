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

## 種類ごとの捕捉の試験（4/6）

- 所在: `crates/core/tests/error_scope_capture.rs`（feature `fault-injection` の裏）。公開のパスと、故障の差し込みの既存の部品だけを使う
- 示す動き（受け皿〔`record_returned`・`capture_unreturned`〕または見本の検証の報告へ渡した値が範囲に入る）:
    - 検証・メモリ不足・内部の各範囲は、自分の種類の値の最初の 1 件だけを持ち、2 件目以降は `suppressed_count` に数える
    - 値の種類が範囲の種類と合うときだけ範囲に入る。15 値・3 種類・2 つの受け皿の全 90 組を表で照らす
    - 範囲に入った検証の報告は、検証の関数にも捕捉されなかったエラーの関数にも保持の列にも届かない
    - `capture_unreturned` は、範囲に入った値と `DeviceLost` で `None`、ほかは値を返す
    - `Timeout` と `DeviceLost` はどの範囲にも入らない
    - 捕捉した値は、種類と `to_string()` が元の値のままである

確かめ方:

```sh
cargo test -p fandhe-silicon-core --features fault-injection --test error_scope_capture
```

## 入れ子と件数の試験（5/6）

- 所在: `crates/core/tests/error_scope_nesting.rs`（feature の条件なし）。公開のパスと `ErrorRouter` だけを使う
- 示す動き（受け皿 `record_returned` へ渡した値が範囲に入る）:
    - 値は、種類が合う最も内側の範囲 1 つだけに入る。外側 3 種類・内側 3 種類・15 値の全 135 組を表で照らす
    - 内側の範囲を `pop` で閉じると、その値も件数も外側へ移らない。閉じた後に渡した値は外側の範囲に入る
    - 内側の範囲を `pop` せずに落とすと、最初の値と件数が外側の同じ種類の範囲へ移る。外側が値を持っていれば、移った値も件数に数える
    - 外側に同じ種類の範囲が無いときに落とすと、件数は `take_uncaptured_errors` の件数に足される。最初の値は、関数が未登録なら `take_uncaptured_errors` で取り出せ、関数を登録してあれば次の `deliver_pending` で 1 回届く
    - 最も内側でない範囲の `pop` は `InvalidArgument` を返し、その範囲の値と件数は落としたときと同じく移る
    - `suppressed_count` は何度呼んでも同じ値を返し、最初の値を変えない。空の範囲では 0
    - 別のスレッドで開いた範囲の件数と値は、このスレッドで渡した値で変わらない

確かめ方:

```sh
cargo test -p fandhe-silicon-core --test error_scope_nesting
```
