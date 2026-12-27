# Metal の背後実装の `wait_blocking`（TASK-594）の所在と本リポの現状

TASK-594 の作業のうち、所在と本リポで観測できる事実を置く。
spec の本文は転記しない（[spec-confidentiality](../.claude/rules/spec-confidentiality.md)）。

## 記録の所在

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-594。ポインタのみ）。内容・理由・経緯は本書に置かない。

## 所在

| 項目 | 事実 | 確かめ方 |
| ---- | ---- | -------- |
| 本体 | `crates/contract/src/backend_metal.rs` の `impl CommandQueue for MetalDevice` の `wait_blocking`（feature `native-blocking-wait`） | `grep -n 'fn wait_blocking(' crates/contract/src/backend_metal.rs` |
| 返していない番号の判定 | 同じファイルの `Submissions::unissued_last`。0 と、次に払い出す番号以上に、最後に返した番号を返す。表は変えない | `grep -n 'fn unissued_last' crates/contract/src/backend_metal.rs` |
| 返していない番号の値 | 同じファイルの `unissued_wait_error`。`InvalidArgument` で、文字列は要求した番号と最後に返した番号を載せる | `grep -n 'fn unissued_wait_error' crates/contract/src/backend_metal.rs` |
| 待った後の値 | 同じファイルの `wait_result`。`Complete` は `Ok(())`、`Lost` と `Pending` は `BackendFailure`（`op` は `wait_blocking`） | `grep -n 'fn wait_result' crates/contract/src/backend_metal.rs` |

## 待つ前の照らしと返す値（1/3）

`wait_blocking(token, timeout)` は上の行から順に照らし、最初に当たった行の値を返す。

| 入力 | 返す値 |
| ---- | ------ |
| ロスト済みの device | `Err(DeviceLost { generation })`（呼んだ時点の世代） |
| 別の device の印 | `Err(DeviceMismatch)` |
| 同じ device で世代の違う印 | `Err(DeviceLost { generation })`（印の世代） |
| この device の `submit` が返していない番号（0 を含む） | `Err(InvalidArgument(..))`。`timeout` によらず待たずに返し、投入済みの表を変えない |
| `timeout` が `None` | コマンドバッファの完了を待ち、その後の `poll` の値を `wait_result` で写す |
| `timeout` が `Some(d)` | 1 ms 以下の間隔で `poll` を確かめ、`Pending` でなくなればその値を `wait_result` で写す。`Pending` のまま経過が `d` に達すれば `Err(Timeout)` |

単体試験（device に触らない。どの OS でも流れる）は `crates/contract/src/backend_metal.rs` の `precheck_tests` にある。

| 試験 | 照らすこと |
| ---- | ---------- |
| `unissued_numbers_are_zero_and_numbers_from_the_next_sequence` | 何も返していない表では 0・1・`u64::MAX` が最後の番号 0 を返す。次に払い出す番号が 4 の表では 0・4・5・`u64::MAX` が 3 を返し、1・2・3 は `None`。表の次の番号と投入済みの一覧は変わらない |
| `the_unissued_wait_error_names_the_requested_and_last_numbers` | 要求した番号 9・最後の番号 3 の値が、2 つの番号を載せた英語の文字列の `InvalidArgument` と一致する |

## 確かめ方

- `cargo test -p fandhe-silicon-contract --features backend-metal,native-blocking-wait --lib backend_metal::precheck_tests`
- `grep -n 'fn unissued_last\|fn unissued_wait_error\|fn wait_blocking(' crates/contract/src/backend_metal.rs`

## device の要る試験（2/3）

`crates/contract/src/backend_metal.rs` の `wait_device_tests`（feature `native-blocking-wait` と `fault-injection` の単体試験のビルド）。device に触る試験で、どれも `#[ignore]` を付けてあり、既定では流れない（実行の結果の `ignored` の件数に数えられる）。門は `fault_hooks` の口から仕込み、投入は 64 バイトのバッファ間のコピー 1 つ。期限を渡す待ちの期限は 100 ms・0・5 秒・`Duration::MAX`。

| 試験 | 入力 | 照らすこと |
| ---- | ---- | ---------- |
| `a_gated_copy_times_out_and_completes_after_the_gate_opens` | 門で止めたコピーに `Some(100 ms)` で待ち、門を開ける | `Err(Timeout)`、`poll` は `Pending`、ここまでの経過は門の上限の半分未満。門を開けると `poll` が 5 秒以内に `Complete` になり、書き先が書き元と一致する。待ちの経過は標準出力に出すだけで照らさない |
| `a_wait_without_a_limit_returns_after_the_gate_expires` | 門で止めたコピーに `None` で待つ | `Ok(())`、`poll` は `Complete`、書き先が書き元と一致する |
| `a_limit_too_large_to_add_waits_until_completion` | 門で止めたコピーに `Some(Duration::MAX)` で待つ | `Ok(())`、`poll` は `Complete` |
| `a_completed_copy_waits_ok_with_and_without_a_limit` | 門の無いコピーに `None`、続けて `Some(0)` で待つ | どちらも `Ok(())`、`poll` は `Complete` |
| `unissued_sequences_are_rejected_without_waiting` | 門で止めたコピーの後に、0・最後の番号 + 1・`u64::MAX` の印を `None`・`Some(0)`・`Some(5 秒)` で待つ | どれも `Err(InvalidArgument(..))`（要求した番号と最後の番号を載せた値）で 1 秒未満で戻る。表の次の番号と投入済みの件数は変わらず、門で止めたコピーは `Pending` のまま |
| `the_pre_wait_checks_come_before_the_unissued_check` | 2 つの device。1 つ目の完了した印と返していない番号の印を 2 つ目で待ち、1 つ目を模擬のロストにしてから返していない番号の印を待つ | 2 つ目ではどちらも `Err(DeviceMismatch)`。ロストの後は `None`・`Some(0)` とも呼んだ時点の世代の `Err(DeviceLost { generation })` |

- 確かめ方: `cargo test -p fandhe-silicon-contract --features backend-metal,native-blocking-wait,fault-injection --lib backend_metal::imp::wait_device_tests`（macOS 以外では 0 件。macOS では `ignored` と数えられる）

## 完了の条件の確かめ（3/3）

時点のコミットは `522cb6de`（`docs/spec` の gitlink は `65e105d83a3d045f75ef0249555130d4ac13f27d`）。device の要る試験は `ignored` と数えられた。

| 項目 | コマンド | 出力 |
| ---- | -------- | ---- |
| (1) 単体試験 | `cargo test -p fandhe-silicon-contract --features backend-metal,native-blocking-wait --lib backend_metal::precheck_tests` | `test result: ok. 112 passed; 0 failed; 0 ignored; 0 measured; 93 filtered out; finished in 0.01s` |
| (3) unsafe の個数の試験の期待 | `git diff --stat 1f31a933 522cb6de -- crates/contract/tests/backend_metal_unsafe_count.rs` | 空 |
| (4) CI | `gh run view 46590820407 --json conclusion,headSha,jobs` ほか | run 全体と 3 つのジョブが `success`、headSha は `522cb6de401e50c1c0a1c50ccb89d4276d93ae46`。macOS の job の `wait_device_tests::` の 6 試験が `ignored` |

- (2) 名前の位置:

    ```text
    $ grep -n -e 'fn unissued_last' -e 'fn unissued_wait_error' -e 'fn wait_blocking(' -e 'mod wait_device_tests' crates/contract/src/backend_metal.rs
    1363:    fn unissued_last(&self, sequence: u64) -> Option<u64> {
    1964:fn unissued_wait_error(requested: u64, last: u64) -> ContractError {
    5638:        fn wait_blocking(
    12046:    mod wait_device_tests {
    ```

- (4) の CI の詳細:

    ```text
    $ gh run list --branch main --event push --commit 522cb6de401e50c1c0a1c50ccb89d4276d93ae46 --workflow ci.yml --json databaseId --jq '.[].databaseId'
    46590820407
    $ gh run view 46590820407 --json conclusion,headSha,jobs --jq '{conclusion,headSha,jobs:[.jobs[]|select(.name|test("make verify|make deny"))|{name,conclusion}]}'
    {"conclusion":"success","headSha":"522cb6de401e50c1c0a1c50ccb89d4276d93ae46","jobs":[{"conclusion":"success","name":"make deny (cargo-deny)"},{"conclusion":"success","name":"make verify (fmt + clippy + test)"},{"conclusion":"success","name":"make verify + build-profiles (macos-latest)"}]}
    ```

    macOS の job のログ（job 142448255700）:

    ```text
    $ grep -oE 'wait_device_tests::[a-z_]+ \.\.\. (ok|ignored, touches the Metal device; run only in a dedicated device session)' | sort | uniq -c
          2 wait_device_tests::a_completed_copy_waits_ok_with_and_without_a_limit ... ignored, touches the Metal device; run only in a dedicated device session
          2 wait_device_tests::a_gated_copy_times_out_and_completes_after_the_gate_opens ... ignored, touches the Metal device; run only in a dedicated device session
          2 wait_device_tests::a_limit_too_large_to_add_waits_until_completion ... ignored, touches the Metal device; run only in a dedicated device session
          2 wait_device_tests::a_wait_without_a_limit_returns_after_the_gate_expires ... ignored, touches the Metal device; run only in a dedicated device session
          2 wait_device_tests::the_pre_wait_checks_come_before_the_unissued_check ... ignored, touches the Metal device; run only in a dedicated device session
          2 wait_device_tests::unissued_sequences_are_rejected_without_waiting ... ignored, touches the Metal device; run only in a dedicated device session
    ```

## 段

| 段 | Issue | PR |
| -- | ----- | -- |
| 1/3 | #13261 | #13304 |
| 2/3 | #13262 | #13371 |
| 3/3 | #13263 | #13374 |

## 今の値の補い（base 3ae802a0）

記録時点の表と既存の節は書き換えない。

- 「所在」の表の `wait_result` の行の「`Lost` と `Pending` は `BackendFailure`」は、`wait_result` の値としては今も同じ。今の `wait_blocking` は、先頭の `check_not_lost` で実際のロストを見つけたとき、待たずに、移した後の世代の `Err(DeviceLost { generation })` を返す。値の表と試験は [metal-device-loss-detection](metal-device-loss-detection.md)
- 確かめ方: `grep -n 'fn wait_blocking(' crates/contract/src/backend_metal.rs`

## device 全体の完了の確かめと待ち（TASK-1890）

`impl Device for MetalDevice`（`crates/contract/src/backend_metal.rs`）が `poll_device` と、feature `native-blocking-wait` のビルドで `wait_device` を上書きする。`Shared` で返す値は、中の device へ渡す。値の集め方と待つ順は共通の `fold_device_poll`・`wait_each`（`crates/core/src/execution/device_wide.rs`）。

対象は、呼んだ時点で投入済みの表に残る番号（`Submissions::unfinished_sequences`）。錠を持つのは番号を写す間だけで、写した後の投入は入らない。

| 状態 | `poll_device` | `wait_device` |
| ---- | ------------- | ------------- |
| ロスト済み | `Lost` | 呼んだ時点の世代の `DeviceLost`（待たない） |
| 対象が無い | `Complete` | `Ok` |
| 未完了がある | `Pending` | 完了まで待つ。期限を過ぎれば `Timeout`（`Duration::ZERO` でも 1 回は確かめる） |
| 失敗で終わって回収されていない投入がある | 未完了が無ければ `RuntimeError` | 残りを待った後に、番号の最も小さい失敗の `BackendFailure` |
| 失敗が先に回収されている | 値に出ない（`poll_ex(token)` では `RuntimeError`） | 値に出ない |

- 対象が無いときも、登録済みの完了の callback を 1 回駆動する。ほかの操作が先に回収した投入の callback はここで呼ばれる
- 印ごとの確かめと待ちは、値・callback の駆動・時刻の記録が `poll_ex`・`wait_blocking` と同じ
- 解決を含む投入でも、`poll_device`・`wait_device` は解決先を確かめた状態にしない。`wait_device` が `Ok` を返した後も、その投入の印で `poll`・`poll_ex` の `Complete` か `wait_blocking` の `Ok` を受けるまで、解決先は拒まれる。回収の済んだ投入でも、後から呼べば確かめた状態になる（試験は `metal_query_set_device_tests` の `device_wide_calls_leave_the_destination_unconfirmed`。`#[ignore]`）

| 試験 | 置き場 | `#[ignore]` |
| ---- | ------ | ----------- |
| `unfinished_sequences_lists_the_unreclaimed_numbers_in_order` | `crates/contract/src/backend_metal.rs` | なし |
| `device_wide_device_tests` の 7 本 | 同上 | あり |
| `device_wide_operations_on_one_shared_device_see_the_submissions_of_the_other` | `crates/contract/tests/backend_metal_shared.rs` | あり |

```sh
cargo test -p fandhe-silicon-contract --features backend-metal --lib unfinished_sequences
cargo test -p fandhe-silicon-contract --features backend-metal,native-blocking-wait,fault-injection --lib device_wide_device_tests -- --ignored
cargo test -p fandhe-silicon-contract --features backend-metal,native-blocking-wait,fault-injection --test backend_metal_shared device_wide -- --ignored
```

## device 全体の完了の確かめと待ちの確かめ（TASK-1890 の 2/2）

TASK-1890 の 1/2 が足したものを引いた出力を置く。時点のコミット（`git rev-parse origin/main`）は `eaa334f0cff0bcdf97b1288188d6bb98e60e3142` で、1/2 の squash（`9659df02`）を祖先に持つ。記録の正は private spec 側の記録に従う（ポインタのみ）。

### 宣言の所在

```sh
git grep -n -E 'fn (poll_device|wait_device|unfinished_sequences|unfinished_tokens)\(' eaa334f0 -- crates/contract/src/backend_metal.rs
```

```text
eaa334f0:crates/contract/src/backend_metal.rs:2300:    fn unfinished_sequences(&self) -> Vec<u64> {
eaa334f0:crates/contract/src/backend_metal.rs:21877:        fn poll_device(&self) -> CompletionStateEx {
eaa334f0:crates/contract/src/backend_metal.rs:21882:        fn wait_device(&self, timeout: Option<std::time::Duration>) -> Result<(), ContractError> {
eaa334f0:crates/contract/src/backend_metal.rs:25321:        fn unfinished_tokens(&self) -> Vec<SubmitToken> {
eaa334f0:crates/contract/src/backend_metal.rs:26245:        fn poll_device(&self) -> CompletionStateEx {
eaa334f0:crates/contract/src/backend_metal.rs:26267:        fn wait_device(&self, timeout: Option<std::time::Duration>) -> Result<(), ContractError> {
```

`device_wide_device_tests` は macOS のビルドだけにある。

```sh
git grep -n 'mod device_wide_device_tests' eaa334f0 -- crates/contract/src/backend_metal.rs
```

```text
eaa334f0:crates/contract/src/backend_metal.rs:44715:    mod device_wide_device_tests {
```

### 試験の結果

Linux で流した。

```sh
cargo test -p fandhe-silicon-contract --no-default-features --features backend-metal,native-blocking-wait,fault-injection --lib unfinished_sequences
```

```text
test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 567 filtered out; finished in 0.01s
```

### 1/2 の差の範囲

```sh
git diff --name-only 9659df02^ 9659df02
```

```text
README.md
crates/contract/src/backend_metal.rs
crates/contract/tests/backend_metal_shared.rs
docs/metal-wait-blocking.md
docs/repo-structure/docs-metal-cuda.md
```

### CI の run

main への push の run `51880916359`。head は 1/2 の squash そのもの。

```sh
gh run view 51880916359 --json conclusion,headSha
```

```text
{"conclusion":"success","headSha":"9659df022c6d2fc65ae57c252f4d6d1bad81a84f"}
```

### 流していない試験

`#[ignore]` の 8 本（`device_wide_device_tests` の 7 本と `device_wide_operations_on_one_shared_device_see_the_submissions_of_the_other`）は、この節では流していない。
