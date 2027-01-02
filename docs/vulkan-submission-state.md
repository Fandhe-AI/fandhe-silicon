# Vulkan の背後実装の投入状態と資源の寿命（TASK-334）の所在と本リポの現状

TASK-334 の作業のうち、Vulkan の背後実装で、門で止めた投入に使ったバッファの解放の保留が待ちの `Timeout` の後も続くこと、門を開けた後に `poll` が `Complete` を返して保留が回収されること、`poll_ex` の間も保留が保たれること、`submit` せずに破棄した記録先が通し番号を消費せず開いている記録先を残さないことを照らす試験の所在と、本リポで観測できる事実を置く。
spec の本文は転記しない（[spec-confidentiality](../.claude/rules/spec-confidentiality.md)）。

## 記録の所在

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-334。ポインタのみ）。内容・理由・経緯は本書に置かない。

## 所在

| 項目 | 事実 | 確かめ方 |
| ---- | ---- | -------- |
| 実装のファイル | `crates/contract/src/backend_vulkan.rs` | 同左 |
| 解放の保留の数と門 | [vulkan-fault-gate](vulkan-fault-gate.md) | 同左 |
| `wait_blocking` | [vulkan-wait-blocking](vulkan-wait-blocking.md) | 同左 |
| `poll`・`poll_ex` | [vulkan-poll](vulkan-poll.md) | 同左 |
| 記録先の集合と投入 | [vulkan-command-submit](vulkan-command-submit.md) | 同左 |
| コピーの記録 | [vulkan-copy-clear](vulkan-copy-clear.md) | 同左 |

## 投入状態の試験の枠と Timeout の後の保留（1/6）

どの試験も Vulkan の device に触るので `#[ignore]` を付け、通常の確認では走らず `ignored` になる。どの試験も本体を別のスレッドで流し、30 秒以内に終わらなければ失敗とする。

統合の試験（公開の口の `Device::memory`・`Device::queue`・`Device::fault_hooks`）:

| 試験 | 呼ぶ口 | 照らす値 |
| ---- | ------ | -------- |
| `a_timeout_keeps_the_freed_source_of_a_gated_copy_held` | 門を仕込んでコピーを投入し、元を `free` してから、期限 100 ms の `wait_blocking` を呼ぶ | 作成直後と `free` の前の `pending_release_count` は `Some(0)`。`free` の後は `Some(1)`。`wait_blocking` は `Err(Timeout)` で、その後も `Some(1)` |

| 項目 | 値 |
| ---- | -- |
| ファイル | `crates/contract/tests/backend_vulkan_submission_state.rs` |
| ファイル先頭の `#![cfg]` | 非 wasm32 かつ `backend-vulkan`・`fault-injection`・`native-blocking-wait`。Apple の target では `backend-vulkan-portability` も要る（[vulkan-apple-build](vulkan-apple-build.md)） |
| `#[ignore]` | `requires a Vulkan device` |

## 門を開けた後の Complete と回収（2/6）

同じファイル・同じ `#![cfg]`・同じ `#[ignore]`。

| 試験 | 呼ぶ口 | 照らす値 |
| ---- | ------ | -------- |
| `the_gate_opening_completes_the_copy_and_the_count_drops_to_zero` | `upload` の後に門を仕込んでコピーを投入し、元を `free`、期限 100 ms の `wait_blocking`、`open_gate`、`poll` の繰り返し、`Complete` を見た後の `poll`、`download_blocking`、`dst` の `free` を呼ぶ | `free` の後と `Err(Timeout)` の後は `pending_release_count` が `Some(1)`。門を開けると `poll` が `Complete` になり、その後の `poll` も `Complete` で `Some(0)`。コピーの先は元の内容。`dst` の `free` の後も `Some(0)` |

## poll_ex の間の保全（3/6）

同じファイル・同じ `#![cfg]`・同じ `#[ignore]`。

| 試験 | 呼ぶ口 | 照らす値 |
| ---- | ------ | -------- |
| `poll_ex_keeps_sources_behind_a_gated_copy_held` | 2 つのコピーを 1 つの記録先に入れて門を仕込んで投入し、2 つの元を `free`、`poll_ex`、期限 100 ms の `wait_blocking`、`poll_ex`、`open_gate`、`poll_ex` の繰り返し、`Complete` を見た後の `poll_ex`、`download_blocking` を呼ぶ | 元の `free` の後は `pending_release_count` が `Some(2)`。`poll_ex` は `Pending`。`Err(Timeout)` の後の `poll_ex` も `Pending` で `Some(2)`。門を開けると `Complete` になり、その後の `poll_ex` も `Complete` で `Some(0)`。コピーの先はそれぞれの元の内容。先の `free` の後も `Some(0)` |

## submit しない記録先の破棄（4/6）

統合の試験は同じファイル・同じ `#![cfg]`・同じ `#[ignore]`。

| 試験 | 呼ぶ口 | 照らす値 |
| ---- | ------ | -------- |
| `an_encoder_dropped_without_submit_leaves_the_sequence_unchanged` | 空の記録先を投入し、コピーを記録した別の記録先を `submit` せずに破棄、その中だけで使った元を `free`、もう一度空の記録先を投入、`wait_blocking`、`dst` の `free` を呼ぶ | 破棄と `free` の後も `pending_release_count` は `Some(0)`。次の投入の `sequence` は前の値 + 1 で `generation` は同じ。`dst` の `free` の後も `Some(0)` |

lib の試験（開いている記録先の件数・払い出した番号・投入済みの表は非公開の欄なので、`crates/contract/src/backend_vulkan.rs` の `#[cfg(test)]` の `submit_device_tests` に置く。`#[ignore = "requires a Vulkan device"]`）:

| 試験 | 呼ぶ口 | 照らす値 |
| ---- | ------ | -------- |
| `an_unsubmitted_encoder_leaves_no_open_encoder` | 記録先を作り、コピーを記録して破棄し、バッファを `free` する | 作成後の開いている件数は 1、破棄の後は 0。払い出した番号の数と投入済みの表の件数は 0 |

## 確かめ方

```sh
cargo test -p fandhe-silicon-contract --features backend-vulkan,fault-injection,native-blocking-wait --test backend_vulkan_submission_state
```

4 件が `ignored` になる。

```sh
cargo test -p fandhe-silicon-contract --features backend-vulkan --lib backend_vulkan::submit_device_tests
```

3 件が `ignored` になる。

## 完了の条件の確かめ（6/6）

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-334。ポインタのみ）。

時点のコミット: `0b21d680`。`docs/spec` の gitlink は `3efc9694c7c7d8f5d664125fb1d52e9c4e6e94fc`。

| # | 確かめる項目 | 方法 | 結果 |
| - | ------------ | ---- | ---- |
| (1) | 試験の宣言 | `0b21d680` の統合の試験のファイルと `submit_device_tests` に `grep -c` を当てる | 出力 (1) |
| (2) | 試験の名前 | `git grep -n` で 5 つの関数名を 1 つずつ引く | 出力 (2) |
| (3) | 口の所在 | `git grep -n -F` で 4 つの字句を 1 つずつ引く | 出力 (3) |
| (4) | device に触らない試験 | `cargo test -p fandhe-silicon-contract` の 3 つの実行と `make deps-check` | 出力 (4) |
| (5) | 依存・unsafe・crates の差 | 4 つの squash それぞれの `$c^ $c` の差 | 出力 (5) |
| (6) | CI | `0b21d680` を含む main の push の run | 出力 (6) |

`2efd3078`・`03b77d84`・`3ca7aa36`・`0b21d680` は 1/6〜4/6 の squash。(4) の `cargo test` は作業木で流した（`--ignored` は付けていない）。

出力 (1):

```text
$ git show 0b21d680:crates/contract/tests/backend_vulkan_submission_state.rs | grep -c '^[[:space:]]*#\[test\]'
4
$ git show 0b21d680:crates/contract/tests/backend_vulkan_submission_state.rs | grep -c '^[[:space:]]*#\[ignore'
4
$ git show 0b21d680:crates/contract/src/backend_vulkan.rs | awk '/^mod submit_device_tests \{$/{f=1} f{print} f&&/^}$/{exit}' | grep -c '^[[:space:]]*#\[test\]'
3
$ git show 0b21d680:crates/contract/src/backend_vulkan.rs | awk '/^mod submit_device_tests \{$/{f=1} f{print} f&&/^}$/{exit}' | grep -c '^[[:space:]]*#\[ignore'
3
```

出力 (2):

```text
$ git grep -n "fn a_timeout_keeps_the_freed_source_of_a_gated_copy_held(" 0b21d680 -- crates/contract/tests/backend_vulkan_submission_state.rs
0b21d680:crates/contract/tests/backend_vulkan_submission_state.rs:127:fn a_timeout_keeps_the_freed_source_of_a_gated_copy_held() {
$ git grep -n "fn the_gate_opening_completes_the_copy_and_the_count_drops_to_zero(" 0b21d680 -- crates/contract/tests/backend_vulkan_submission_state.rs
0b21d680:crates/contract/tests/backend_vulkan_submission_state.rs:154:fn the_gate_opening_completes_the_copy_and_the_count_drops_to_zero() {
$ git grep -n "fn poll_ex_keeps_sources_behind_a_gated_copy_held(" 0b21d680 -- crates/contract/tests/backend_vulkan_submission_state.rs
0b21d680:crates/contract/tests/backend_vulkan_submission_state.rs:205:fn poll_ex_keeps_sources_behind_a_gated_copy_held() {
$ git grep -n "fn an_encoder_dropped_without_submit_leaves_the_sequence_unchanged(" 0b21d680 -- crates/contract/tests/backend_vulkan_submission_state.rs
0b21d680:crates/contract/tests/backend_vulkan_submission_state.rs:262:fn an_encoder_dropped_without_submit_leaves_the_sequence_unchanged() {
$ git grep -n "fn an_unsubmitted_encoder_leaves_no_open_encoder(" 0b21d680 -- crates/contract/src/backend_vulkan.rs
0b21d680:crates/contract/src/backend_vulkan.rs:6724:    fn an_unsubmitted_encoder_leaves_no_open_encoder() {
```

出力 (3):

```text
$ git grep -n -F "fn pending_release_count(" 0b21d680 -- crates/contract/src/backend_vulkan.rs
0b21d680:crates/contract/src/backend_vulkan.rs:3137:    fn pending_release_count(&self) -> Option<u64> {
$ git grep -n -F "fn open_len(" 0b21d680 -- crates/contract/src/backend_vulkan.rs
0b21d680:crates/contract/src/backend_vulkan.rs:6704:    fn open_len(device: &VulkanDevice) -> usize {
0b21d680:crates/contract/src/backend_vulkan.rs:7119:    fn open_len(device: &VulkanDevice) -> usize {
$ git grep -n -F "fn issued_count(" 0b21d680 -- crates/contract/src/backend_vulkan.rs
0b21d680:crates/contract/src/backend_vulkan.rs:6694:    fn issued_count(device: &VulkanDevice) -> u64 {
0b21d680:crates/contract/src/backend_vulkan.rs:7114:    fn issued_count(device: &VulkanDevice) -> u64 {
0b21d680:crates/contract/src/backend_vulkan.rs:7726:    fn issued_count(device: &VulkanDevice) -> u64 {
$ git grep -n -F "struct OpenEncoders" 0b21d680 -- crates/contract/src/backend_vulkan.rs
0b21d680:crates/contract/src/backend_vulkan.rs:2253:struct OpenEncoders {
```

出力 (4):

```text
$ cargo test -p fandhe-silicon-contract --features backend-vulkan,fault-injection,native-blocking-wait --test backend_vulkan_submission_state 2>&1 | grep -E '^(running|test result:)|\.\.\. ignored, requires a Vulkan device$'
running 4 tests
test a_timeout_keeps_the_freed_source_of_a_gated_copy_held ... ignored, requires a Vulkan device
test an_encoder_dropped_without_submit_leaves_the_sequence_unchanged ... ignored, requires a Vulkan device
test poll_ex_keeps_sources_behind_a_gated_copy_held ... ignored, requires a Vulkan device
test the_gate_opening_completes_the_copy_and_the_count_drops_to_zero ... ignored, requires a Vulkan device
test result: ok. 0 passed; 0 failed; 4 ignored; 0 measured; 0 filtered out; finished in 0.00s
$ cargo test -p fandhe-silicon-contract --features backend-vulkan --lib backend_vulkan::submit_device_tests 2>&1 | grep -E '^(running|test result:)|\.\.\. ignored, requires a Vulkan device$'
running 3 tests
test backend_vulkan::submit_device_tests::an_unsubmitted_encoder_leaves_no_open_encoder ... ignored, requires a Vulkan device
test backend_vulkan::submit_device_tests::dropping_an_encoder_closes_it_and_submits_nothing ... ignored, requires a Vulkan device
test backend_vulkan::submit_device_tests::rejected_submissions_do_not_change_the_submitted_count ... ignored, requires a Vulkan device
test result: ok. 0 passed; 0 failed; 3 ignored; 0 measured; 132 filtered out; finished in 0.00s
$ cargo test -p fandhe-silicon-contract --features backend-vulkan --test backend_vulkan_unsafe_count 2>&1 | grep -E '^(running|test result:)'
running 1 test
test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.05s
$ make deps-check > /dev/null 2>&1; echo $?
0
```

出力 (5):

```text
$ git diff --stat $c^ $c -- Cargo.lock deps-approved.toml Cargo.toml crates/core crates/contract/tests/backend_vulkan_unsafe_count.rs   # c = 2efd3078, 03b77d84, 3ca7aa36, 0b21d680 のそれぞれ
（4 つとも出力なし）
$ git diff -U0 2efd3078^ 2efd3078 -- crates/contract/Cargo.toml | grep '^[-+]' | grep -v -e '^+++ ' -e '^--- '
+[[test]]
+name = "backend_vulkan_submission_state"
+required-features = ["backend-vulkan", "fault-injection", "native-blocking-wait"]
+
$ git diff --name-only $c^ $c -- crates
2efd3078: crates/contract/Cargo.toml
2efd3078: crates/contract/tests/backend_vulkan_submission_state.rs
03b77d84: crates/contract/tests/backend_vulkan_submission_state.rs
3ca7aa36: crates/contract/tests/backend_vulkan_submission_state.rs
0b21d680: crates/contract/src/backend_vulkan.rs
0b21d680: crates/contract/tests/backend_vulkan_submission_state.rs
$ git diff -U0 $c^ $c -- crates | grep '^[-+]' | grep -v -e '^--- ' -e '^+++ ' | grep -c unsafe   # 4 つの c のそれぞれ
0
0
0
0
$ git show 2efd3078^:crates/contract/src/backend_vulkan.rs | grep -c unsafe
45
$ git show 0b21d680:crates/contract/src/backend_vulkan.rs | grep -c unsafe
45
$ git show 0b21d680:crates/contract/tests/backend_vulkan_unsafe_count.rs | grep -n 'block:'
16:            block: 44,
24:            block: 9,
```

出力 (6):

```text
$ gh run view 47546413151 --json conclusion,headSha,jobs --jq '.conclusion, .headSha, (.jobs[]|select(.name|test("^make (verify|deny)"))|"\(.name): \(.conclusion)")'
success
4d768737da26fb38308bfb0124fa6ade4f317c13
make verify (fmt + clippy + test): success
make deny (cargo-deny): success
make verify + build-profiles (macos-latest): success
$ git merge-base --is-ancestor 0b21d680f66e746dc1079b8f4ee64bb6eaef528f 4d768737da26fb38308bfb0124fa6ade4f317c13 && echo ancestor
ancestor
$ gh run view 47546413151 --job 145756033285 --log | grep -oE 'test [a-z_:]*(a_timeout_keeps_the_freed_source_of_a_gated_copy_held|the_gate_opening_completes_the_copy_and_the_count_drops_to_zero|poll_ex_keeps_sources_behind_a_gated_copy_held|an_encoder_dropped_without_submit_leaves_the_sequence_unchanged|an_unsubmitted_encoder_leaves_no_open_encoder) \.\.\. (ok|ignored, requires a Vulkan device)' | sort | uniq -c
      2 test a_timeout_keeps_the_freed_source_of_a_gated_copy_held ... ignored, requires a Vulkan device
      2 test an_encoder_dropped_without_submit_leaves_the_sequence_unchanged ... ignored, requires a Vulkan device
      7 test backend_vulkan::submit_device_tests::an_unsubmitted_encoder_leaves_no_open_encoder ... ignored, requires a Vulkan device
      2 test poll_ex_keeps_sources_behind_a_gated_copy_held ... ignored, requires a Vulkan device
      2 test the_gate_opening_completes_the_copy_and_the_count_drops_to_zero ... ignored, requires a Vulkan device
```

## 段

| 段 | 内容 | Issue |
| -- | ---- | ----- |
| 1/6 | 投入状態の試験の枠と Timeout の後の保留 | #4411 |
| 2/6 | 門を開けた後の Complete と回収 | #4412 |
| 3/6 | poll_ex の間の保全 | #4413 |
| 4/6 | submit しない記録先の破棄 | #4414 |
| 6/6 | 完了の条件の確かめ | #4416 |
