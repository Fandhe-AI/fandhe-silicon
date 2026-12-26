# エラーの範囲の捕捉（TASK-1450）

エラーの範囲の捕捉の作業（TASK-1450）の所在と、本リポの現状の事実を置く頁。
private spec 側の記録に従う（ポインタのみ）。

## 種類を引く関数（2/6）

- 所在: `crates/core/src/error_scope.rs`。公開のパスは `fandhe_silicon_core::error_scope::ErrorFilter::of`（feature の条件なし）
- 署名: `ErrorFilter::of(&ContractError) -> Option<ErrorFilter>`。状態を持たず、値の中身では種類を変えない
- 値と種類の対応:

| `ContractError` の値 | 返す値 |
| -------------------- | ------ |
| `ValidationFailed`・`InvalidArgument`・`DeviceMismatch`・`InvalidCombination`・`ArtifactRejected`・`PipelineCacheRejected`・`Unsupported`・`CapabilityInsufficient`・`LimitInsufficient`・`DeviceIdentityMismatch`・`UnsupportedExtensionDefault` | `Some(Validation)` |
| `AllocationFailed` | `Some(OutOfMemory)` |
| `BackendFailure`・`CapacityExceeded` | `Some(Internal)` |
| `PropagatedFailure` | `Some(Internal)` |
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
    - 値の種類が範囲の種類と合うときだけ範囲に入る。18 値・3 種類・2 つの受け皿の全 108 組を表で照らす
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
    - 値は、種類が合う最も内側の範囲 1 つだけに入る。外側 3 種類・内側 3 種類・18 値の全 162 組を表で照らす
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

## 完了の条件の確かめ（6/6）

TASK-1450 の 2/6〜5/6 が足した関数と試験を、base `1fbcd29eaf7da18c7db4d0bbd51bb35aebb2f5c0` で 1 つずつ引いた出力と、流したコマンドの結果を置く。記録の正は private spec 側の記録に従う（ポインタのみ）。

### 値・試験の所在

宣言は `git grep -nE '^ *(pub )?fn <名前>\b' <base> -- <ファイル>` で引いた。出力は `パス:行:宣言` の形で、先頭の `<base>:` は落とした。試験の補助の関数は載せていない。

#### 2/6（`3cb236e4`）

```text
crates/core/src/error_scope.rs:42:    pub fn of(error: &ContractError) -> Option<Self> {
crates/core/src/error_scope.rs:898:    fn every_contract_error_value_maps_to_the_expected_filter() {
```

#### 3/6（`b3b94aaa`）

```text
crates/core/src/error_scope.rs:427:    pub fn suppressed_count(&self) -> u64 {
crates/core/src/error_scope.rs:983:    fn suppressed_count_saturates_at_max() {
crates/core/src/error_scope.rs:997:    fn suppressed_count_reads_a_non_innermost_scope() {
```

#### 4/6（`9c499ea8`）

```text
crates/core/tests/error_scope_capture.rs:139:fn validation_scope_captures_report_and_returned_error() {
crates/core/tests/error_scope_capture.rs:161:fn out_of_memory_scope_captures_allocation_failure() {
crates/core/tests/error_scope_capture.rs:175:fn internal_scope_captures_backend_failure() {
crates/core/tests/error_scope_capture.rs:208:fn validation_scope_keeps_the_first_matching_error() {
crates/core/tests/error_scope_capture.rs:214:fn out_of_memory_scope_keeps_the_first_matching_error() {
crates/core/tests/error_scope_capture.rs:220:fn internal_scope_keeps_the_first_matching_error() {
crates/core/tests/error_scope_capture.rs:231:fn every_error_enters_only_the_scope_of_its_kind() {
crates/core/tests/error_scope_capture.rs:265:fn capture_unreturned_returns_only_what_no_scope_took() {
crates/core/tests/error_scope_capture.rs:298:fn timeout_and_device_lost_enter_no_scope() {
crates/core/tests/error_scope_capture.rs:321:fn captured_reports_reach_no_callback() {
crates/core/tests/error_scope_capture.rs:346:fn captured_value_keeps_its_kind_and_message() {
```

#### 5/6（`1fbcd29e`）

```text
crates/core/tests/error_scope_nesting.rs:92:fn empty_scopes_pop_none_with_zero_count() {
crates/core/tests/error_scope_nesting.rs:103:fn nested_kinds_route_to_the_innermost_match() {
crates/core/tests/error_scope_nesting.rs:142:fn popped_inner_scope_leaves_the_outer_empty() {
crates/core/tests/error_scope_nesting.rs:155:fn outer_scope_captures_after_the_inner_is_popped() {
crates/core/tests/error_scope_nesting.rs:168:fn dropped_scope_moves_value_and_count_to_an_empty_outer() {
crates/core/tests/error_scope_nesting.rs:181:fn dropped_scope_adds_to_the_count_of_an_outer_with_a_value() {
crates/core/tests/error_scope_nesting.rs:195:fn dropped_outermost_scope_is_retained_without_callback() {
crates/core/tests/error_scope_nesting.rs:205:fn dropped_outermost_scope_waits_for_the_next_delivery_with_callback() {
crates/core/tests/error_scope_nesting.rs:224:fn popping_a_non_innermost_scope_moves_its_value_and_count_outward() {
crates/core/tests/error_scope_nesting.rs:242:fn reading_the_count_changes_nothing() {
crates/core/tests/error_scope_nesting.rs:254:fn count_and_value_are_per_thread() {
```

### 試験の件数

base の作業木で流した結果。

| コマンド | passed | failed | ignored |
| -------- | ------ | ------ | ------- |
| `cargo test -p fandhe-silicon-core --features fault-injection --test error_scope_capture` | 11 | 0 | 0 |
| `cargo test -p fandhe-silicon-core --test error_scope_nesting` | 11 | 0 | 0 |
| `cargo test -p fandhe-silicon-core --lib error_scope` | 29 | 0 | 0 |

3 つ目は feature を付けず、名前に `error_scope` を含む `--lib` の試験の件数。

### `#[ignore]` の数

行頭の属性の行だけを数える。コマンドは `git show <base>:<ファイル> | grep -cE '^[[:space:]]*#\[ignore'`。

| ファイル | 数 |
| -------- | -- |
| `crates/core/src/error_scope.rs` | 0 |
| `crates/core/tests/error_scope_capture.rs` | 0 |
| `crates/core/tests/error_scope_nesting.rs` | 0 |

### 依存と unsafe の差

各段の squash そのものの差で測る。依存の差は `git show --format= <sha> -- Cargo.lock deps-approved.toml Cargo.toml | wc -l`、`crates/core/Cargo.toml` の差は `git show --format= <sha> -- crates/core/Cargo.toml | wc -l`、unsafe の差は `git show --format= -U0 <sha> -- crates` の変更行（`---`・`+++` を除く）のうち `unsafe` を含む行の数、`#[ignore]` の増減は `git show --format= -U0 <sha>` の変更行のうち行頭の `#[ignore` の属性の行の数。

| 段 | squash | 依存の差（行） | `crates/core/Cargo.toml` の差（行） | unsafe の差（行） | `#[ignore]` の増減（行） |
| -- | ------ | -------------- | ------------------------------------ | ----------------- | ------------------------ |
| 2/6 | `3cb236e4` | 0 | 0 | 0 | 0 |
| 3/6 | `b3b94aaa` | 0 | 0 | 0 | 0 |
| 4/6 | `9c499ea8` | 0 | 15 | 0 | 0 |
| 5/6 | `1fbcd29e` | 0 | 0 | 0 | 0 |

4/6 の `crates/core/Cargo.toml` の差は `[[test]]` の項目 `error_scope_capture` だけで、依存の行は無い。

### CI の run

5/6 のマージを含む main の push の run は `49994924184`（head は `1fbcd29eaf7da18c7db4d0bbd51bb35aebb2f5c0`）で、結論は success。
