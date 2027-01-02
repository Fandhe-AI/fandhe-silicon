# Metal の背後実装の `simulate_runtime_error`（TASK-280）の所在と、本リポの現状の事実

feature `fault-injection` のビルドで、Metal の device が次に確定する投入 1 件を、説明つきの失敗にする仕込みの所在と、本リポで観測できる事実を置く。
spec の本文は転記しない（[spec-confidentiality](../.claude/rules/spec-confidentiality.md)）。

## 記録の所在

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-280。ポインタのみ）。内容・理由・経緯は本書に置かない。

## 所在

確かめ方は `git grep -n "<名前>" -- crates/contract/src/backend_metal.rs`。

| 項目 | 事実 | 名前 |
| ---- | ---- | ---- |
| 仕込み | device の口と、投入済みの表の欄 | `FaultHooks::simulate_runtime_error`・`Submissions::arm_failure` |
| 確定 | 確定する投入が仕込みを取る | `commit_records`・`attach_armed_failure` |
| 失敗の記録 | 未回収の投入の説明の表と、回収の後の説明を持つ失敗の記録、完了を失敗に寄せる分類 | `armed`・`FailedSet`・`forced` |
| 待ちの戻り | 説明を `BackendFailure` に載せる | `wait_result`・`failure_detail_of` |
| 単体試験 | device に触らない | `an_armed_failure_is_pending_until_its_group_ends_then_fails` ほか |

## 現状の形

device に触らない単体試験で確かめている範囲（投入済みの表の遷移と `wait_result` の戻り）だけを書く。

- 仕込みは 1 件で、仕込み済みなら最初の説明を保つ。常に `Ok` を返す。
- 取った投入は、群が終わるまで `Pending`、終わったら失敗になる。
- `wait_result` は、説明のある投入に `BackendFailure`（`op` は `wait_blocking`、説明は渡した文字列）を返す。
- 説明は回収のときに `failed` の側の記録（`FailedSet`）へ移り、回収の後も `wait_blocking` が読める。記憶は失敗の件数と同じ範囲に収まる。
- ほかの投入の状態は変わらない。実際に `Error` で終わった投入の説明は `the submission ended with an error` のまま。

`wait_blocking`・`poll`・`poll_ex` の戻りは、節「device の要る試験（2/3）」の 3 本が Metal の device の上で照らす。`gpu_timing` の戻りは、節「失敗にした投入の `gpu_timing`（TASK-596）」の試験が照らす。確定の前に拒んだ投入が仕込みを取らないこと・`on_complete` への結線は、本書の約束にしない。

## device の要る試験（2/3）

| 試験 | 照らす値 |
| ---- | -------- |
| `an_armed_runtime_error_fails_the_next_submission_with_its_description` | 仕込みの後の投入は、`wait_blocking` が上限なし・ありのどちらでも `BackendFailure`（`op` は `wait_blocking`、`backend` は Metal、説明は `injected`）で、`failure_class()` は `Runtime`。`poll` は `Lost`、`poll_ex` は `RuntimeError`。別の投入で回収を進めた後も、`poll` は `Lost`、`poll_ex` は `RuntimeError`、`wait_blocking` は同じ `BackendFailure` |
| `the_device_keeps_working_after_the_injected_failure` | 失敗の後も世代は変わらない。確保・書き込み・読み戻しの往復は値を保つ。新しい投入は `wait_blocking` が `Ok(())`、`poll` と `poll_ex` は `Complete` |
| `only_the_armed_submission_fails_among_three` | 投入 A・仕込み・投入 B・投入 C の順で、B だけが `BackendFailure`。A と C は `Ok(())` と `Complete` で、B の失敗の後も `Complete` のまま。B の `poll_ex` は `RuntimeError` |

- 失敗にした投入がロストの通知先を呼ばないことは、`crates/contract/src/backend_metal.rs` の単体試験 `an_injected_runtime_error_does_not_notify_a_loss`（device に触る）が照らす。待ち・問い合わせ・次の投入による回収の後も呼ばれず、同じ通知先は模擬のロストで 1 回呼ばれる

- ファイル: `crates/contract/tests/backend_metal_runtime_error.rs`
- `required-features`: `backend-metal`・`fault-injection`・`native-blocking-wait`
- cfg: `target_os = "macos"`
- ignore の属性の理由: `touches the Metal device; run only in a dedicated device session`
- 本体の上限: 30 秒

## 回収の前後の値と失敗の記録（TASK-562）

失敗にした投入が複数あるときに、回収の前後で投入ごとの `poll`・`poll_ex`・`wait_blocking` の値が変わらず、説明が入れ替わらないことを照らす。

| 観点 | 試験 | ファイル |
| ---- | ---- | -------- |
| 回収の前後で `poll`・`poll_ex`・`wait_blocking` が同じ値 | `a_failed_group_is_lost_and_moves_to_the_failed_set`・`an_armed_failure_is_pending_until_its_group_ends_then_fails`・`poll_ex_of_a_reclaimed_group_is_complete_and_of_a_reclaimed_failure_is_runtime_error`・`an_armed_runtime_error_fails_the_next_submission_with_its_description` | `crates/contract/src/backend_metal.rs`・`crates/contract/tests/backend_metal_runtime_error.rs` |
| 失敗した投入の通し番号と説明が回収の後も残る | `the_detail_stays_readable_after_the_failure_is_reclaimed`・`a_reclaimed_failure_keeps_its_sequence_when_later_submissions_are_added` | `crates/contract/src/backend_metal.rs` |
| 複数の失敗でも投入ごとに説明が残り入れ替わらない | `two_armed_failures_keep_their_own_description_across_reclaims`・`only_the_armed_sequence_fails_among_three`・`each_failed_submission_keeps_its_own_description_after_reclaim`・`only_the_armed_submission_fails_among_three` | `crates/contract/src/backend_metal.rs`・`crates/contract/tests/backend_metal_runtime_error.rs` |

各名前は `git grep -n "fn <名前>"` で引ける。差し込みで失敗にした投入は、群が完了しても `armed` の表で失敗に寄せるので、実際に `Error` で終わった投入の動きを照らすものではない。

## 失敗にした投入の `gpu_timing`（TASK-596）

device の要る試験 `gpu_timing_of_an_armed_failure_is_unavailable_and_the_next_submission_is_timed`（ファイル・`required-features`・cfg・ignore の理由・本体の上限は、節「device の要る試験（2/3）」と同じ）が照らす値。

| 順 | 呼ぶ口 | 照らす値 |
| -- | ------ | -------- |
| 1 | 仕込みの後の空の投入に、`Pending` でなくなるまで `gpu_timing` を呼ぶ | `Unavailable` |
| 2 | `wait_blocking(token, None)` の後の `gpu_timing` | `wait_blocking` は `BackendFailure`、`gpu_timing` は `Unavailable` |
| 3 | 次の空の投入を `wait_blocking(token, None)` で待った後の `gpu_timing` | `Available` で終了が開始以上 |
| 4 | 次の投入の `poll_ex` の後に、失敗の投入をもう一度待った後の 2 つの投入の `gpu_timing` | 失敗の投入は `Unavailable`、次の投入は 3 と同じ値 |

- 時刻の大きさは固定しない。
- device に触らない試験は `no_time_is_recorded_for_an_armed_failure`（`crates/contract/src/backend_metal.rs`）。

## 確かめ方

```text
cargo test -p fandhe-silicon-contract --features backend-metal,fault-injection,native-blocking-wait --lib armed
cargo test -p fandhe-silicon-contract --features backend-metal,fault-injection,native-blocking-wait --lib two_armed_failures_keep_their_own_description_across_reclaims
cargo test -p fandhe-silicon-contract --features backend-metal,fault-injection,native-blocking-wait --lib a_reclaimed_failure_keeps_its_sequence_when_later_submissions_are_added
cargo test -p fandhe-silicon-contract --features backend-metal,fault-injection,native-blocking-wait --lib no_time_is_recorded_for_an_armed_failure
cargo test -p fandhe-silicon-contract --features backend-metal,fault-injection,native-blocking-wait --test backend_metal_runtime_error
```

macOS で device の無い流しでは 5 件が ignored と数えられ、macOS 以外では 0 件になる。

## 段

| 段 | 内容 | Issue |
| -- | ---- | ----- |
| 1/3 | 仕込みと、失敗の説明を `wait_blocking` に載せる実装・単体試験 | #4096 |
| 2/3 | 差し込みで失敗にした投入の wait_blocking・poll・poll_ex の device の要る試験 | #4100 |
| 3/3 | 完了の条件の確かめ | #4099 |

## 完了の条件の確かめ（3/3）

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-280。ポインタのみ）。以下は時点のコミットに ref を付けて流したコマンドと出力。

### 時点のコミット

```text
f414e77eab3509def4d23f34969543c99c11bd2a
```

### 試験の名前

device の要る試験 3 本。

```sh
git grep -n -E "fn (an_armed_runtime_error_fails_the_next_submission_with_its_description|the_device_keeps_working_after_the_injected_failure|only_the_armed_submission_fails_among_three)\(" f414e77e -- crates/contract/tests/backend_metal_runtime_error.rs
```

```text
f414e77e:crates/contract/tests/backend_metal_runtime_error.rs:95:fn an_armed_runtime_error_fails_the_next_submission_with_its_description() {
f414e77e:crates/contract/tests/backend_metal_runtime_error.rs:127:fn the_device_keeps_working_after_the_injected_failure() {
f414e77e:crates/contract/tests/backend_metal_runtime_error.rs:161:fn only_the_armed_submission_fails_among_three() {
```

device に触らない単体試験。

```sh
git grep -n -E "fn (an_armed_failure_is_pending_until_its_group_ends_then_fails|an_armed_failure_wait_carries_its_detail_and_a_plain_one_keeps_the_default|only_the_armed_sequence_fails_among_three|the_arm_is_taken_once_and_a_second_arm_keeps_the_first_detail|no_time_is_recorded_for_an_armed_failure|the_hooks_are_present_and_only_the_validation_report_keeps_the_default)\(" f414e77e -- crates/contract/src/backend_metal.rs
```

```text
f414e77e:crates/contract/src/backend_metal.rs:14558:            fn the_hooks_are_present_and_only_the_validation_report_keeps_the_default() {
f414e77e:crates/contract/src/backend_metal.rs:21819:    fn an_armed_failure_is_pending_until_its_group_ends_then_fails() {
f414e77e:crates/contract/src/backend_metal.rs:21842:    fn an_armed_failure_wait_carries_its_detail_and_a_plain_one_keeps_the_default() {
f414e77e:crates/contract/src/backend_metal.rs:21858:    fn only_the_armed_sequence_fails_among_three() {
f414e77e:crates/contract/src/backend_metal.rs:21874:    fn the_arm_is_taken_once_and_a_second_arm_keeps_the_first_detail() {
f414e77e:crates/contract/src/backend_metal.rs:21885:    fn no_time_is_recorded_for_an_armed_failure() {
```

### ignore の数

```sh
git grep -c '#\[ignore' f414e77e -- crates/contract/tests/backend_metal_runtime_error.rs
```

```text
f414e77e:crates/contract/tests/backend_metal_runtime_error.rs:3
```

device の無い macOS の CI（main の push の run `47637065431` の `make verify + build-profiles (macos-latest)`）のログでは、この試験のバイナリが次の行で数えられた。

```text
running 3 tests
test an_armed_runtime_error_fails_the_next_submission_with_its_description ... ignored, touches the Metal device; run only in a dedicated device session
test only_the_armed_submission_fails_among_three ... ignored, touches the Metal device; run only in a dedicated device session
test the_device_keeps_working_after_the_injected_failure ... ignored, touches the Metal device; run only in a dedicated device session

test result: ok. 0 passed; 0 failed; 3 ignored; 0 measured; 0 filtered out; finished in 0.00s
```

### 個数の試験と依存の記録の差

個数の試験のファイルと依存の記録に、この段の前（`fc309f1e`）から 2/3 のマージまでの差は無い。

```sh
git diff --stat fc309f1e f414e77e -- ':(glob)crates/contract/tests/backend_metal_*_count.rs' Cargo.lock deps-approved.toml
```

出力は空。変更ファイルはコミットごとに次のとおり。

```sh
git diff --name-only d9098ad0^ d9098ad0
```

```text
CLAUDE.md
README.md
crates/contract/src/backend_metal.rs
docs/contract-fault-injection.md
docs/metal-runtime-error.md
```

```sh
git diff --name-only f414e77e^ f414e77e
```

```text
CLAUDE.md
README.md
crates/contract/Cargo.toml
crates/contract/tests/backend_metal_runtime_error.rs
docs/metal-runtime-error.md
```

### CI の run

```sh
gh run view 47637065431 --json conclusion,headSha
```

```json
{"conclusion":"success","headSha":"f414e77eab3509def4d23f34969543c99c11bd2a"}
```

## 完了の条件の確かめ（TASK-562 の 2/2）

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-562。ポインタのみ）。以下は時点のコミットに ref を付けて流したコマンドと出力。

### 時点のコミット

```text
5b4554e59e7acc87d061e5bc441ea5ec60ce0fda
```

### 試験の名前

単体試験 2 本と device の要る試験 1 本。

```sh
git grep -n -E "fn (two_armed_failures_keep_their_own_description_across_reclaims|a_reclaimed_failure_keeps_its_sequence_when_later_submissions_are_added|each_failed_submission_keeps_its_own_description_after_reclaim)\(" 5b4554e5 -- crates/contract/src/backend_metal.rs crates/contract/tests/backend_metal_runtime_error.rs
```

```text
5b4554e5:crates/contract/src/backend_metal.rs:35233:    fn two_armed_failures_keep_their_own_description_across_reclaims() {
5b4554e5:crates/contract/src/backend_metal.rs:35281:    fn a_reclaimed_failure_keeps_its_sequence_when_later_submissions_are_added() {
5b4554e5:crates/contract/tests/backend_metal_runtime_error.rs:197:fn each_failed_submission_keeps_its_own_description_after_reclaim() {
```

### ignore の数

```sh
git grep -c '#\[ignore' 5b4554e5 -- crates/contract/tests/backend_metal_runtime_error.rs
```

```text
5b4554e5:crates/contract/tests/backend_metal_runtime_error.rs:4
```

### 個数の試験と依存の記録の差

1/2 の squash（`2bc57494`）そのものの差。

```sh
git diff --stat 2bc57494^ 2bc57494 -- ':(glob)crates/contract/tests/backend_metal_*_count.rs' Cargo.lock deps-approved.toml
```

出力は空。変更ファイルは次のとおり。

```sh
git diff --name-only 2bc57494^ 2bc57494
```

```text
CLAUDE.md
README.md
crates/contract/src/backend_metal.rs
crates/contract/tests/backend_metal_runtime_error.rs
docs/metal-runtime-error.md
```

### CI の run

1/2 のマージ（`2bc57494`）を祖先に持つ main の push の run。

```sh
gh run view 48399238299 --json conclusion,headSha
```

```json
{"conclusion":"success","headSha":"5b4554e59e7acc87d061e5bc441ea5ec60ce0fda"}
```
