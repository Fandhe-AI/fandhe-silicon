# Metal の背後実装の試験用の門と遅延解放の試験（TASK-319）の所在と本リポの現状

TASK-319 の作業のうち、所在と本リポで観測できる事実を置く。
spec の本文は転記しない（[spec-confidentiality](../.claude/rules/spec-confidentiality.md)）。

## 記録の所在

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-319。ポインタのみ）。内容・理由・経緯は本書に置かない。

## 所在

| 項目 | 事実 | 確かめ方 |
| ---- | ---- | -------- |
| 門の値の状態 | `crates/contract/src/backend_metal.rs` の `GateValues`・`GATE_EXPIRY`（どの OS でもビルドされる） | `grep -n 'struct GateValues\|const GATE_EXPIRY' crates/contract/src/backend_metal.rs` |
| 門の実装 | 同ファイルの `imp` の `GateInner`・`encode_gate_wait`・`spawn_gate_expiry`・`open_gates`・`expire_gate`・`MetalDevice::open_all_gates`・`impl FaultHooks for MetalDevice` の `arm_gate`・`open_gate`（macOS のビルドだけ） | `grep -n 'fn arm_gate\|fn open_gate\|fn encode_gate_wait\|fn spawn_gate_expiry' crates/contract/src/backend_metal.rs` |
| 試験 | 同ファイルの `gate_tests` | 下の「確かめ方」 |
| ソースの文字列の守り | `crates/contract/tests/backend_metal_no_recording.rs` の `the_gate_wait_is_the_only_event_wait_and_sits_in_the_fault_injection_gate` | 下の「確かめ方」 |

## 門の仕込みと開け（1/4）

| 操作 | 置き場 | 動き |
| ---- | ------ | ---- |
| `arm_gate` | `impl FaultHooks for MetalDevice` | 門を仕込む。仕込み済みなら何もしない。最初の呼び出しで共有の event を作り、作れなければ状態を変えずに `BackendFailure`（`op` は `arm_gate`）を返す。それ以外は `Ok(())` |
| `open_gate` | 同上 | 仕込みを外し、積んだ門を全部開ける。何度呼んでも `Ok(())` |
| 投入 | `commit_records`（`submit`・`submit_many`） | 仕込みがあれば、コマンドバッファの先頭（どの encoder よりも前）に event の値の待ちを積み、上限の見張りのスレッドを始めてから確定する。仕込みは確定の後に外す。確定の前に拒んだ・失敗した投入は仕込みを残す。値が尽きた・見張りのスレッドを始められないときは `BackendFailure`（`op` は `submit`）で、確定しない |
| 門の待ちの上限 | `GATE_EXPIRY` | 500 ms。積んでから過ぎると、門が閉じたままでも見張りのスレッドが門を開け、投入が先へ進む |
| 見張りのスレッド | `spawn_gate_expiry` | 門の錠と event だけに触る。バッファ・投入済みの表・callback には触らない |
| `Drop`・`Device::destroy` | `MetalDevice` | 投入済みの列を待つ前に門を全部開ける |

門は、値 `n` の門が event の値 `n` 以上で開く形で、開けた値は下げない。錠の順は、投入済みの表の錠、門の錠、`commit_hold`（試験のビルドだけ）の順。

feature `fault-injection` が無いビルドには、門の欄も門を積む処理もない。`impl FaultHooks for MetalDevice` と `fault_hooks()` もそのビルドには無い。`fault-injection` は `objc2-metal` の header の feature `MTLEvent` を有効にする（`crates/contract/Cargo.toml` の `[features]`）。

device に触らない試験 `gate_tests` の 8 本が、門の値の状態を照らす。

| 試験 | 照らす値 |
| ---- | -------- |
| `arming_gives_the_next_wait_value` | 仕込みが無ければ積む値が無く、仕込むと 1、2 回仕込んでも 1 |
| `reading_the_wait_value_keeps_the_arming` | 積む値を読んでも仕込みは外れない |
| `issuing_consumes_the_arming` | 積むと仕込みが外れ、次の仕込みは 2 |
| `opening_all_raises_to_the_highest_issued_value_once` | 積んだ 2 つを開ける値は 2 で、仕込みも外れ、2 回目は何も開けない |
| `opening_without_an_issued_gate_only_disarms` | 積んだ門が無ければ何も開けず、仕込みだけが外れる |
| `expiry_opens_up_to_its_value_and_never_lowers` | 上限の過ぎた門はその値まで開け、開けた値を下げない |
| `an_exhausted_value_is_an_error_and_keeps_the_state` | 値が尽きていたら `Err` で、状態は変わらない |
| `the_gate_expiry_is_500_ms` | 上限は 500 ms |

`backend_metal_no_recording.rs` の `backend_metal_code_has_no_words_beyond_compute_dispatch` は、門の待ちを積む 1 行（`buffer.encodeWaitForEvent_value(event, value);`）だけを照らしの外にする。`the_gate_wait_is_the_only_event_wait_and_sits_in_the_fault_injection_gate` が、その行がコード本体にちょうど 1 つで、`#[cfg(feature = "fault-injection")]` の付いた `encode_gate_wait` の中にあることを照らす。

## 確かめ方

```bash
cargo test -p fandhe-silicon-contract --features backend-metal,fault-injection --lib backend_metal::gate_tests
cargo test -p fandhe-silicon-contract --test backend_metal_unsafe_count --test backend_metal_no_recording
```

## device の要る試験（2/4）

device に触る試験で、どれも `#[ignore]` を付けてあり、既定では流れない（実行の結果の `ignored` の件数に数えられる）。待ちはどれも上限（`wait_blocking` の 5 秒、門の 500 ms）を持つ。

lib の `backend_metal::imp::gate_device_tests`:

| 試験 | 呼ぶ口 | 照らす値 |
| ---- | ------ | -------- |
| `a_gated_submission_stays_pending_until_the_gate_opens` | 門を仕込んでバッファ間のコピーを投入し、`poll`・`download_blocking`・`open_gate` を呼ぶ | 開けるまで `Pending` で、書き先の読み戻しは `InvalidArgument`。2 回開けても `Ok(())`、開けると完了し、書き先が元と一致する |
| `a_closed_gate_opens_after_the_expiry` | 門を仕込んで空の投入をし、開けない | `wait_blocking` が `Ok(())` で、かかった時間は上限の 500 ms 以上、5 秒未満 |
| `opening_before_the_submit_leaves_it_ungated` | 門を仕込んで開けてから空の投入をする | 上限の半分より早く完了する |
| `a_rejected_submit_keeps_the_arming` | 門を仕込み、解放したバッファを記録した投入を拒ませてから空の投入をする | 拒んだ投入は `InvalidArgument`、次の投入が `Pending` で、開けると完了する |
| `dropping_the_device_opens_the_gate_first` | 閉じた門を積んだまま `drop` する | 上限の半分より早く戻る |
| `destroying_the_device_opens_the_gate_first` | 閉じた門を積んだまま `destroy` する | 上限の半分より早く戻る |

| 項目 | 値 |
| ---- | -- |
| module | `gate_device_tests`（`crates/contract/src/backend_metal.rs` の `imp` の中） |
| `cfg` | `#[cfg(all(test, feature = "native-blocking-wait", feature = "fault-injection"))]` |
| `#[ignore]` | `touches the Metal device; run only in a dedicated device session` |

```bash
cargo test -p fandhe-silicon-contract --features backend-metal,native-blocking-wait,fault-injection --lib backend_metal::imp::gate_device_tests
```

実行の結果の `ignored` の件数を見る（macOS 以外では 0 件）。

## 遅延解放の device の要る試験（3/4）

device に触る試験で、どれも `#[ignore]` を付けてあり、既定では流れない（実行の結果の `ignored` の件数に数えられる）。待ちはどれも上限（`wait_blocking` の 5 秒、門の 500 ms）を持つ。投入は、門を仕込んでからのバッファ間のコピー 1 つ（書き元を `free` する）。

lib の `backend_metal::imp::pending_release_device_tests`:

| 試験 | 呼ぶ口 | 照らす値 |
| ---- | ------ | -------- |
| `freeing_a_buffer_of_a_gated_copy_defers_its_release_until_reclaim` | 門で止めたコピーの書き元を `free` し、同じ長さを確保し、門を開けて `wait_blocking` を呼ぶ | 門が閉じている間は、遅延解放の件数が 1、再利用の一覧の件数が変わらず、新しい確保は書き元の slot を使わず、`poll` は `Pending`。`wait_blocking` の後は件数が 0、再利用の一覧が 1 増え、書き先が CPU の参照と一致し、次の同じ長さの確保が書き元の slot を全バイト 0 で返す |
| `the_pending_list_decides_when_a_freed_buffer_returns_to_the_pool` | 門で止めたコピーの書き元を `free` し、門を開け、投入のコマンドバッファの状態が完了になるまで（上限 5 秒）見てから `poll` を呼ぶ | コマンドバッファが完了しても、`poll` の前は遅延解放の件数が 1 で、再利用の一覧の件数が変わらない。`poll` が `Complete` を返した後は件数が 0 で、再利用の一覧が 1 増え、書き先が CPU の参照と一致する |

| 項目 | 値 |
| ---- | -- |
| module | `pending_release_device_tests`（`crates/contract/src/backend_metal.rs` の `imp` の中） |
| `cfg` | `#[cfg(all(test, feature = "native-blocking-wait", feature = "fault-injection"))]` |
| `#[ignore]` | `touches the Metal device; run only in a dedicated device session` |

```bash
cargo test -p fandhe-silicon-contract --features backend-metal,native-blocking-wait,fault-injection --lib backend_metal::imp::pending_release_device_tests
```

実行の結果の `ignored` の件数を見る（macOS 以外では 0 件）。

## 完了の条件の確かめ（4/4）

（注: 2026-11-30 に `wasm-macos`〔macos-latest〕は `wasm-arm64`〔ubuntu-24.04-arm〕に置き換えた。以下の記録の check 名 `wasm32 build + size + node (macos-latest)` は当時のジョブ名）

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-319。ポインタのみ）。

時点のコミット: `ff4aff4c`。`docs/spec` の gitlink は `ac56f928301ffca0c15d857b56302916a3cce0fb`。

| # | 確かめる項目 | 方法 | 結果 |
| - | ------------ | ---- | ---- |
| (1) | 試験の宣言 | `ff4aff4c` の `crates/contract/src/backend_metal.rs` の 3 つの module の所在と、行頭の `#[ignore` の数 | 出力 (1) |
| (2) | 受け手の試験の名前 | `git grep -n` で 8 つの関数名を 1 つずつ引く | 出力 (2) |
| (3) | 門の所在 | `git grep -n -F` で 4 つの字句を引く | 出力 (3) |
| (4) | device に触らない試験 | `cargo test -p fandhe-silicon-contract` の 2 つの実行 | 出力 (4) |
| (5) | 依存と crates の差 | `3e316ff2^` からの差 | 出力 (5) |
| (6) | CI | 3/4 のマージの後の main の push の run | 出力 (6) |

`3e316ff2` は 1/4 の squash のコミットで、`3e316ff2^` はその親。(4) の `cargo test` は作業木で流した。

出力 (1):

```text
$ git grep -n -F 'mod gate_tests {' ff4aff4c -- crates/contract/src/backend_metal.rs
ff4aff4c:crates/contract/src/backend_metal.rs:14493:mod gate_tests {
$ git grep -n -F 'mod gate_device_tests {' ff4aff4c -- crates/contract/src/backend_metal.rs
ff4aff4c:crates/contract/src/backend_metal.rs:10567:    mod gate_device_tests {
$ git grep -n -F 'mod pending_release_device_tests {' ff4aff4c -- crates/contract/src/backend_metal.rs
ff4aff4c:crates/contract/src/backend_metal.rs:10737:    mod pending_release_device_tests {
$ git show ff4aff4c:crates/contract/src/backend_metal.rs | grep -c '^[[:space:]]*#\[ignore'
119
```

出力 (2):

```text
$ git grep -n "fn a_gated_submission_stays_pending_until_the_gate_opens(" ff4aff4c -- crates/contract/src/backend_metal.rs
ff4aff4c:crates/contract/src/backend_metal.rs:10631:        fn a_gated_submission_stays_pending_until_the_gate_opens() {
$ git grep -n "fn a_closed_gate_opens_after_the_expiry(" ff4aff4c -- crates/contract/src/backend_metal.rs
ff4aff4c:crates/contract/src/backend_metal.rs:10658:        fn a_closed_gate_opens_after_the_expiry() {
$ git grep -n "fn opening_before_the_submit_leaves_it_ungated(" ff4aff4c -- crates/contract/src/backend_metal.rs
ff4aff4c:crates/contract/src/backend_metal.rs:10672:        fn opening_before_the_submit_leaves_it_ungated() {
$ git grep -n "fn a_rejected_submit_keeps_the_arming(" ff4aff4c -- crates/contract/src/backend_metal.rs
ff4aff4c:crates/contract/src/backend_metal.rs:10685:        fn a_rejected_submit_keeps_the_arming() {
$ git grep -n "fn dropping_the_device_opens_the_gate_first(" ff4aff4c -- crates/contract/src/backend_metal.rs
ff4aff4c:crates/contract/src/backend_metal.rs:10710:        fn dropping_the_device_opens_the_gate_first() {
$ git grep -n "fn destroying_the_device_opens_the_gate_first(" ff4aff4c -- crates/contract/src/backend_metal.rs
ff4aff4c:crates/contract/src/backend_metal.rs:10723:        fn destroying_the_device_opens_the_gate_first() {
$ git grep -n "fn freeing_a_buffer_of_a_gated_copy_defers_its_release_until_reclaim(" ff4aff4c -- crates/contract/src/backend_metal.rs
ff4aff4c:crates/contract/src/backend_metal.rs:10796:        fn freeing_a_buffer_of_a_gated_copy_defers_its_release_until_reclaim() {
$ git grep -n "fn the_pending_list_decides_when_a_freed_buffer_returns_to_the_pool(" ff4aff4c -- crates/contract/src/backend_metal.rs
ff4aff4c:crates/contract/src/backend_metal.rs:10833:        fn the_pending_list_decides_when_a_freed_buffer_returns_to_the_pool() {
```

出力 (3):

```text
$ git grep -n -F 'fn arm_gate(&self) -> Result<(), ContractError> {' ff4aff4c -- crates/contract/src/backend_metal.rs
ff4aff4c:crates/contract/src/backend_metal.rs:4541:        fn arm_gate(&self) -> Result<(), ContractError> {
$ git grep -n -F 'fn open_gate(&self) -> Result<(), ContractError> {' ff4aff4c -- crates/contract/src/backend_metal.rs
ff4aff4c:crates/contract/src/backend_metal.rs:4559:        fn open_gate(&self) -> Result<(), ContractError> {
$ git grep -n -F 'buffer.encodeWaitForEvent_value(event, value);' ff4aff4c -- crates/contract/src/backend_metal.rs
ff4aff4c:crates/contract/src/backend_metal.rs:3575:        buffer.encodeWaitForEvent_value(event, value);
$ git grep -n -F 'const GATE_EXPIRY: std::time::Duration = std::time::Duration::from_millis(500);' ff4aff4c -- crates/contract/src/backend_metal.rs
ff4aff4c:crates/contract/src/backend_metal.rs:1132:const GATE_EXPIRY: std::time::Duration = std::time::Duration::from_millis(500);
```

出力 (4):

```text
$ cargo test -p fandhe-silicon-contract --features backend-metal,fault-injection --lib backend_metal::gate_tests 2>&1 | grep -E '^(running|test result:)'
running 8 tests
test result: ok. 8 passed; 0 failed; 0 ignored; 0 measured; 211 filtered out; finished in 0.00s
$ cargo test -p fandhe-silicon-contract --test backend_metal_unsafe_count --test backend_metal_no_recording 2>&1 | grep -E '^(running|test result:)'
running 9 tests
test result: ok. 9 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.02s
running 1 test
test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.04s
```

出力 (5):

```text
$ git diff --stat 3e316ff2^ ff4aff4c -- Cargo.lock deps-approved.toml Cargo.toml crates/contract/tests/backend_metal_unsafe_count.rs
$ git diff -U0 3e316ff2^ 3e316ff2 -- crates/contract/Cargo.toml | grep '^[-+]' | grep -v -e '^+++ ' -e '^--- '
-# fault-injection は core の同名 feature（故障の差し込み口）へ転送する（説明は docs/contract-fault-injection.md）。
-fault-injection = ["fandhe-silicon-core/fault-injection"]
+# fault-injection は core の同名 feature（故障の差し込み口）へ転送し、Metal の背後実装の試験用の門のために objc2-metal の 1 つの header の feature を有効にする（説明は docs/contract-fault-injection.md・docs/metal-fault-gate.md）。
+fault-injection = ["fandhe-silicon-core/fault-injection", "objc2-metal?/MTLEvent"]
```

出力 (6):

```text
$ gh run list --branch main --event push --commit ff4aff4c357f5a52adae450ed4f6c98ac160d42a --workflow ci.yml --json databaseId --jq '.[].databaseId'
44941538060
$ gh run view 44941538060 --json conclusion,headSha,jobs --jq '.conclusion, .headSha, (.jobs[]|select(.name|test("^make (verify|deny)"))|"\(.name): \(.conclusion)")'
success
ff4aff4c357f5a52adae450ed4f6c98ac160d42a
make verify (fmt + clippy + test): success
make verify + build-profiles (macos-latest): success
make deny (cargo-deny): success
$ gh run view 44941538060 --json jobs --jq '.jobs[]|select(.name|test("macos"))|"\(.databaseId) \(.name)"'
136959600020 hook script tests (macos-latest)
136959600054 wasm32 build + size + node (macos-latest)
136959600114 make verify + build-profiles (macos-latest)
$ gh run view 44941538060 --job 136959600114 --log | grep -oE '(gate_device_tests|pending_release_device_tests)::[a-z_]+ \.\.\. (ok|ignored, touches the Metal device; run only in a dedicated device session)' | sort | uniq -c
      2 gate_device_tests::a_closed_gate_opens_after_the_expiry ... ignored, touches the Metal device; run only in a dedicated device session
      2 gate_device_tests::a_gated_submission_stays_pending_until_the_gate_opens ... ignored, touches the Metal device; run only in a dedicated device session
      2 gate_device_tests::a_rejected_submit_keeps_the_arming ... ignored, touches the Metal device; run only in a dedicated device session
      2 gate_device_tests::destroying_the_device_opens_the_gate_first ... ignored, touches the Metal device; run only in a dedicated device session
      2 gate_device_tests::dropping_the_device_opens_the_gate_first ... ignored, touches the Metal device; run only in a dedicated device session
      2 gate_device_tests::opening_before_the_submit_leaves_it_ungated ... ignored, touches the Metal device; run only in a dedicated device session
      2 pending_release_device_tests::freeing_a_buffer_of_a_gated_copy_defers_its_release_until_reclaim ... ignored, touches the Metal device; run only in a dedicated device session
      2 pending_release_device_tests::the_pending_list_decides_when_a_freed_buffer_returns_to_the_pool ... ignored, touches the Metal device; run only in a dedicated device session
$ gh run view 44941538060 --json jobs --jq '.jobs[]|select(.name=="make verify (fmt + clippy + test)")|"\(.databaseId) \(.name)"'
136959599916 make verify (fmt + clippy + test)
$ gh run view 44941538060 --job 136959599916 --log | grep -oE 'backend_metal::gate_tests::[a-z_0-9]+ \.\.\. ok' | sort | uniq -c
      3 backend_metal::gate_tests::an_exhausted_value_is_an_error_and_keeps_the_state ... ok
      3 backend_metal::gate_tests::arming_gives_the_next_wait_value ... ok
      3 backend_metal::gate_tests::expiry_opens_up_to_its_value_and_never_lowers ... ok
      3 backend_metal::gate_tests::issuing_consumes_the_arming ... ok
      3 backend_metal::gate_tests::opening_all_raises_to_the_highest_issued_value_once ... ok
      3 backend_metal::gate_tests::opening_without_an_issued_gate_only_disarms ... ok
      3 backend_metal::gate_tests::reading_the_wait_value_keeps_the_arming ... ok
      3 backend_metal::gate_tests::the_gate_expiry_is_500_ms ... ok
```

## 今の値の補い（base 6e269d6b）

記録時点の表と既存の節は書き換えない。「device の要る試験（2/4）」と「遅延解放の device の要る試験（3/4）」の「待ちはどれも上限（`wait_blocking` の 5 秒、門の 500 ms）を持つ。」は、今のコードでは 5 秒の期限を持つ待ち、決まった時間だけ眠るもの（50 ms の眠りと門の見張り）、期限を持たない待ちに分かれる。

| 待ち | 置き場 | 期限 |
| ---- | ------ | ---- |
| `wait_blocking(token, Some(WAIT_LIMIT))` | 2 つの module の試験（`WAIT_LIMIT` は 5 秒） | 持つ。周回ごとに先に `poll` を確かめ、`Pending` 以外なら `wait_result` で変えて返す（`Complete` は `Ok(())`、`Lost` は `Err(ContractError::BackendFailure { .. })`）。`Pending` のまま経過が上限に達していれば `Err(ContractError::Timeout)` を返し、達していなければ残りの時間と 1 ms の短い方だけ眠って次の周回へ進む |
| `Pending` を確かめる前の眠り | `gate_device_tests` の 1 本（50 ms） | 期限ではない。決まった 50 ms だけ眠ってから状態を確かめる |
| 門の見張り | `spawn_gate_expiry`（`GATE_EXPIRY`） | 見張りのスレッドが 500 ms 眠った後、門の錠を取ってその値まで門を開ける。500 ms は眠る時間で、開けるまでの時間の上限ではない（スレッドの割り当てと錠の取得の分だけ遅れうる）。期限を渡す待ちとは別のもの |
| コマンドバッファの状態の見張り | `the_pending_list_decides_when_a_freed_buffer_returns_to_the_pool` | 持つ。周回ごとに先に全部のコマンドバッファが `Completed` かを見て、そうなら周回を抜ける。未完了が残るときだけ、期限（周回の前に決めた 5 秒後の時刻）を過ぎていれば落とし、過ぎていなければ 1 ms 眠って次の周回へ進む |
| `Drop for MetalDevice` の完了待ち | `finish_all` → `wait_pending` | 持たない。投入済みの列のコマンドバッファごとに `waitUntilCompleted` を呼び、終わるまで戻らない（`Drop` の rustdoc にも書いてある） |
| `Device::destroy` の完了待ち | `destroy_in_order` の `wait` → `wait_pending` | 持たない。`Drop` と同じく `waitUntilCompleted` を呼ぶ |

- `Drop` と `Device::destroy` は、どちらも完了待ちの前に `open_all_gates` で積んだ門を全部開ける（試験のビルドでは、続けて溜めた確定も流す）。門の見張りのスレッドが起きて門を開けるのを待たずに自分で門を開け、その後にコマンドバッファの完了を待つ。
- `dropping_the_device_opens_the_gate_first`・`destroying_the_device_opens_the_gate_first` は、破棄の呼び出しに期限を渡さない。戻った後に、かかった時間が `GATE_EXPIRY` の半分未満であることを照らす。
- どの試験も、終わりに device を落とすときに `Drop` の同じ完了待ちを通る。
- 確かめ方: `grep -n 'waitUntilCompleted\|fn open_all_gates\|fn wait_pending\|const WAIT_LIMIT' crates/contract/src/backend_metal.rs`
