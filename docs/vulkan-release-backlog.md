# Vulkan の背後実装の解放の保留の数・投入済みの表の件数・回収の点（TASK-333）の所在と本リポの現状

TASK-333 の作業のうち、Vulkan の背後実装の解放の保留の数（`pending_release_count`）・投入済みの表の件数と、保留したバッファを回収する呼び出しを照らす試験の所在と、本リポで観測できる事実を置く。
spec の本文は転記しない（[spec-confidentiality](../.claude/rules/spec-confidentiality.md)）。

## 記録の所在

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-333。ポインタのみ）。内容・理由・経緯は本書に置かない。

## 所在

| 項目 | 事実 | 確かめ方 |
| ---- | ---- | -------- |
| `pending_release_count` | `crates/contract/src/backend_vulkan.rs` の `impl MemoryOps for VulkanDevice` の `pending_release_count` | `git grep -n "fn pending_release_count" -- crates/contract/src/backend_vulkan.rs` |
| 解放の保留と門 | [vulkan-fault-gate](vulkan-fault-gate.md) | 同左 |
| コピーとクリアの記録 | [vulkan-copy-clear](vulkan-copy-clear.md) | 同左 |
| 試験 | `crates/contract/src/backend_vulkan.rs` の `release_backlog_device_tests` | 下の「device の要る試験（1/3）」 |
| 門で止めた投入の試験 | `crates/contract/src/backend_vulkan.rs` の `release_backlog_device_tests` の feature `fault-injection` のビルドだけにある 1 本 | 下の「門で止めた投入の device の要る試験（4/4）」 |

## device の要る試験（1/3）

`crates/contract/src/backend_vulkan.rs` の module `release_backlog_device_tests`（`#[cfg(test)]`）。crate の中の投入済みの表の件数も読む。試験は本体を別のスレッドで流し、上限の時間で打ち切る。

| 試験 | 呼ぶ口 | 照らす値 |
| ---- | ------ | -------- |
| `the_backlog_stays_within_nine_over_ten_thousand_rounds_and_ends_at_zero` | 確保・0 埋めの記録と投入・`free` を 10,000 回くり返す。各回の初めに、待っていない印が 8 つあれば、いちばん古い印を `poll` で `Complete` まで待つ。くり返しの後に残りの印を同じく待ち、最後の印にもう 1 回 `poll` を呼ぶ | 各回の後の `pending_release_count` は `Some` で 9 以下、投入済みの表の件数は 9 以下。最後の `poll` は `Complete` で、その後の `pending_release_count` は `Some(0)`、投入済みの表の件数は 0。2 つの数の最大を `max_pending_release_count=`・`max_submissions=` の 1 行で標準出力に出し、投入済みの表の件数の最大は 1 以上。各回の初めの経過は 120 秒未満で、本体は 130 秒で打ち切る |

| 項目 | 値 |
| ---- | -- |
| module | `release_backlog_device_tests` |
| `#[ignore]` | `requires a Vulkan device` |

## 確かめ方

```bash
cargo test -p fandhe-silicon-contract --features backend-vulkan --lib release_backlog_device_tests
```

1 件が `ignored` と数えられる。

## device の要る試験（2/3）

`VulkanDeviceProvider::request` で取った device の公開の口（`Device::memory`・`Device::queue`・`Device::fault_hooks`）を呼ぶ統合の試験。どの試験も本体を別のスレッドで流し、30 秒で打ち切る。

| 試験 | 呼ぶ口 | 照らす値 |
| ---- | ------ | -------- |
| `more_than_nine_unfinished_submissions_are_held_without_waiting` | 32 個のバッファを確保してから、バッファごとに門を仕込んで 0 埋めを記録して投入し、`free` する。全部の印に `poll` を呼び、門を開けて全部の印を `poll` で `Complete` まで待ち、最後の印にもう 1 回 `poll` を呼ぶ | 門を仕込む前は `Some(0)`。32 回の門の仕込みと投入と `free` は 250 ms より早く終わり、どの門の仕込みと投入も成功する。その後は `Some(32)` で、どの印の `poll` も `Pending`、その後も `Some(32)` で、最初の門の仕込みからここまでは 250 ms より早く終わる。最後の `poll` は `Complete` で、その後は `Some(0)` |
| `held_buffers_are_released_by_each_of_the_five_calls` | `submit`・`poll`・`poll_ex`・`wait_blocking`（上限 10 秒）・`allocate` の 5 通りに、門を仕込んでコピーを投入し、コピーの元を `free` して門を開け、コピーの先の `download_blocking` が通るまで繰り返して 50 ms 待ってから、その 1 つを呼ぶ | `free` の後は `Some(1)`。コピーの先の `download_blocking` は、通るまで `InvalidArgument("buffer is in use by an unfinished submission")`。通って 50 ms の後も `Some(1)`。`submit` は `Ok`、`poll` は `Complete`、`poll_ex` は `Complete`、`wait_blocking` は `Ok(())`、`allocate` は `Ok`。呼んだ後は 5 通りとも `Some(0)` |

| 項目 | 値 |
| ---- | -- |
| ファイル | `crates/contract/tests/backend_vulkan_release_backlog.rs` |
| `required-features` | `backend-vulkan`・`fault-injection`・`native-blocking-wait`（`crates/contract/Cargo.toml` の `[[test]]`） |
| `#[ignore]` | `requires a Vulkan device` |

```bash
cargo test -p fandhe-silicon-contract --features backend-vulkan,fault-injection,native-blocking-wait --test backend_vulkan_release_backlog
```

2 件が `ignored` と数えられる。

## 完了の条件の確かめ（3/3）

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-333。ポインタのみ）。

時点のコミット: `01576cb5`。`docs/spec` の gitlink は `ef7ea9443e48c08d5aa63cd8ea72496d9ecee902`。

| # | 確かめる項目 | 方法 | 結果 |
| - | ------------ | ---- | ---- |
| (1) | 試験の宣言 | `release_backlog_device_tests` の module の中と `crates/contract/tests/backend_vulkan_release_backlog.rs` の行頭の `#[test]`・`#[ignore` を `grep -c` で数える | 下の出力 (1) |
| (2) | 試験の名前 | `git grep -n` で 3 本の試験の関数を 1 つずつ引く | 下の出力 (2) |
| (3) | 数の口と回収を呼ぶ所 | `git grep -n -F` で `fn pending_release_count(`・`self.release_finished();`・`self.retire_finished(&mut buffers, &state);` を 1 つずつ引く | 下の出力 (3) |
| (4) | 試験の実行（device の要る試験の `ignored` の数） | `--lib backend_vulkan::release_backlog_device_tests`・`--test backend_vulkan_release_backlog`・`--test backend_vulkan_unsafe_count` を流す | 下の出力 (4) |
| (5) | 依存 0 と `[[test]]` の 1 節 | 1/3・2/3 の squash ごとに、その親との `Cargo.lock`・`deps-approved.toml`・`Cargo.toml`・`crates/core` の差分、2/3 の `crates/contract/Cargo.toml` の足した行、`make deps-check` | 下の出力 (5) |
| (6) | unsafe の数と本体の差 | 1/3・2/3 の squash ごとに、その親と squash の `backend_vulkan.rs` の `unsafe` の行数、1/3 の `backend_vulkan.rs` の差の hunk の見出し、HEAD の `backend_vulkan_unsafe_count.rs` の `block` | 下の出力 (6) |
| (7) | CI | 時点のコミットの main の push の run のジョブの conclusion と headSha、`verify` のログの 3 本の `ignored` の行 | 下の出力 (7) |

(5)・(6) の 1/3・2/3 の squash は、`git log --grep` で件名から引いたコミット。

出力 (1):

```text
$ git show HEAD:crates/contract/src/backend_vulkan.rs | awk '/^mod release_backlog_device_tests \{$/{f=1} f{print} f&&/^}$/{exit}' | grep -c '^[[:space:]]*#\[test\]'
1
$ git show HEAD:crates/contract/src/backend_vulkan.rs | awk '/^mod release_backlog_device_tests \{$/{f=1} f{print} f&&/^}$/{exit}' | grep -c '^[[:space:]]*#\[ignore'
1
$ git show HEAD:crates/contract/tests/backend_vulkan_release_backlog.rs | grep -c '^#\[test\]'
2
$ git show HEAD:crates/contract/tests/backend_vulkan_release_backlog.rs | grep -c '^#\[ignore'
2
```

出力 (2):

```text
$ git grep -n "fn the_backlog_stays_within_nine_over_ten_thousand_rounds_and_ends_at_zero(" -- crates/contract/src/backend_vulkan.rs crates/contract/tests/backend_vulkan_release_backlog.rs
crates/contract/src/backend_vulkan.rs:7838:    fn the_backlog_stays_within_nine_over_ten_thousand_rounds_and_ends_at_zero() {
$ git grep -n "fn more_than_nine_unfinished_submissions_are_held_without_waiting(" -- crates/contract/src/backend_vulkan.rs crates/contract/tests/backend_vulkan_release_backlog.rs
crates/contract/tests/backend_vulkan_release_backlog.rs:167:fn more_than_nine_unfinished_submissions_are_held_without_waiting() {
$ git grep -n "fn held_buffers_are_released_by_each_of_the_five_calls(" -- crates/contract/src/backend_vulkan.rs crates/contract/tests/backend_vulkan_release_backlog.rs
crates/contract/tests/backend_vulkan_release_backlog.rs:213:fn held_buffers_are_released_by_each_of_the_five_calls() {
```

出力 (3):

```text
$ git grep -n -F 'fn pending_release_count(' -- crates/contract/src/backend_vulkan.rs
crates/contract/src/backend_vulkan.rs:3032:    fn pending_release_count(&self) -> Option<u64> {
$ git grep -n -F 'self.release_finished();' -- crates/contract/src/backend_vulkan.rs
crates/contract/src/backend_vulkan.rs:2877:        self.release_finished();
crates/contract/src/backend_vulkan.rs:3661:        self.release_finished();
crates/contract/src/backend_vulkan.rs:3701:        self.release_finished();
$ git grep -n -F 'self.retire_finished(&mut buffers, &state);' -- crates/contract/src/backend_vulkan.rs
crates/contract/src/backend_vulkan.rs:3208:        self.retire_finished(&mut buffers, &state);
crates/contract/src/backend_vulkan.rs:3543:        self.retire_finished(&mut buffers, &state);
```

出力 (4):

```text
$ cargo test -p fandhe-silicon-contract --features backend-vulkan --lib backend_vulkan::release_backlog_device_tests 2>&1 | grep '^test result:' | sed 's/finished in .*/finished/'
test result: ok. 0 passed; 0 failed; 1 ignored; 0 measured; 113 filtered out; finished
$ cargo test -p fandhe-silicon-contract --features backend-vulkan,fault-injection,native-blocking-wait --test backend_vulkan_release_backlog 2>&1 | grep '^test result:' | sed 's/finished in .*/finished/'
test result: ok. 0 passed; 0 failed; 2 ignored; 0 measured; 0 filtered out; finished
$ cargo test -p fandhe-silicon-contract --features backend-vulkan --test backend_vulkan_unsafe_count 2>&1 | grep '^test result:' | sed 's/finished in .*/finished/'
test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished
```

出力 (5):

```text
$ git diff --stat 4f7ce5ec^ 4f7ce5ec -- Cargo.lock deps-approved.toml Cargo.toml crates/contract/Cargo.toml crates/core
$ git diff --stat 13b6c777^ 13b6c777 -- Cargo.lock deps-approved.toml Cargo.toml crates/core
$ git diff -U0 13b6c777^ 13b6c777 -- crates/contract/Cargo.toml | grep '^+' | grep -v '^+++ '
+[[test]]
+name = "backend_vulkan_release_backlog"
+required-features = ["backend-vulkan", "fault-injection", "native-blocking-wait"]
+
$ make deps-check >/dev/null 2>&1; echo $?
0
```

出力 (6):

```text
$ git show 4f7ce5ec^:crates/contract/src/backend_vulkan.rs | grep -c unsafe
45
$ git show 4f7ce5ec:crates/contract/src/backend_vulkan.rs | grep -c unsafe
45
$ git show 13b6c777^:crates/contract/src/backend_vulkan.rs | grep -c unsafe
45
$ git show 13b6c777:crates/contract/src/backend_vulkan.rs | grep -c unsafe
45
$ git diff -U0 4f7ce5ec^ 4f7ce5ec -- crates/contract/src/backend_vulkan.rs | grep '^@@'
@@ -7728,0 +7729,157 @@ mod loss_detection_device_tests {
$ git show HEAD:crates/contract/tests/backend_vulkan_unsafe_count.rs | grep 'block:'
            block: 44,
```

出力 (7):

```text
$ gh run view 46833218560 --json conclusion,headSha,jobs --jq '"\(.conclusion) \(.headSha)", (.jobs[]|select(.name=="make verify (fmt + clippy + test)" or .name=="make verify + build-profiles (macos-latest)" or .name=="make deny (cargo-deny)")|"\(.name) \(.conclusion)")'
success 01576cb5e461f183faa6b36011abb18ec4701ca6
make deny (cargo-deny) success
make verify (fmt + clippy + test) success
make verify + build-profiles (macos-latest) success
$ gh run view 46833218560 --job 143295388811 --log | grep -oE 'backend_vulkan::release_backlog_device_tests::[a-z_]+ \.\.\. ignored, requires a Vulkan device' | sort | uniq -c
      7 backend_vulkan::release_backlog_device_tests::the_backlog_stays_within_nine_over_ten_thousand_rounds_and_ends_at_zero ... ignored, requires a Vulkan device
$ gh run view 46833218560 --job 143295388811 --log | awk '/Running tests\/backend_vulkan_release_backlog\.rs/{f=1;next} /Running /{f=0} f' | grep -oE 'test [a-z_]+ \.\.\. ignored, requires a Vulkan device' | sort | uniq -c
      2 test held_buffers_are_released_by_each_of_the_five_calls ... ignored, requires a Vulkan device
      2 test more_than_nine_unfinished_submissions_are_held_without_waiting ... ignored, requires a Vulkan device
```

## 門で止めた投入の device の要る試験（4/4）

`crates/contract/src/backend_vulkan.rs` の module `release_backlog_device_tests` に、feature `fault-injection` のビルドだけにある試験を 1 本置く。門は `FaultHooks` の `arm_gate`・`open_gate`（[vulkan-fault-gate](vulkan-fault-gate.md)）。crate の中の投入済みの表の件数も読む。本体は別のスレッドで流し、130 秒で打ち切る。

| 試験 | 呼ぶ口 | 照らす値 |
| ---- | ------ | -------- |
| `the_backlog_reaches_eight_under_the_gate_over_ten_thousand_rounds_and_ends_at_zero` | 確保・門の仕込み・0 埋めの記録と投入・`free` を 10,000 回くり返す。印が 8 つたまるごとに門を開け、全部の印を `poll` で `Complete` まで待ち、最後の印にもう 1 回 `poll` を呼ぶ。8 つの印の窓の始まりどうしの間は 25 ms 以上あける | どの門の仕込みも `Ok(())`。各回の後の `pending_release_count` は `Some` で 9 以下、投入済みの表の件数は 9 以下。印が 8 つたまった回の後はどちらも 8 で、その窓の始まりからそこまでは 250 ms より早い。門を開けるのは `Ok(())`、最後の `poll` は `Complete` で、その後の `pending_release_count` は `Some(0)`、投入済みの表の件数は 0。2 つの数の最大を `max_pending_release_count=`・`max_submissions=` の 1 行で標準出力に出し、どちらも 8。各回の初めの経過は 120 秒未満 |

| 項目 | 値 |
| ---- | -- |
| module | `release_backlog_device_tests` |
| feature | `backend-vulkan`・`fault-injection` |
| `#[ignore]` | `requires a Vulkan device` |

```bash
cargo test -p fandhe-silicon-contract --features backend-vulkan,fault-injection --lib backend_vulkan::release_backlog_device_tests
```

2 件（1/3 の 1 本とこの 1 本）が `ignored` と数えられる。`--features backend-vulkan` だけのビルドには、この 1 本は無い。

## 段

| 段 | 内容 | Issue |
| -- | ---- | ----- |
| 1/3 | 解放の保留の数と投入済みの表の件数の device の要る試験を ignore 付きで足す | #17154 |
| 2/3 | 上限を超える負荷と回収の点の device の要る試験を ignore 付きで足す | #17156 |
| 3/3 | 完了の条件の確かめ | #17157 |
| 4/4 | 門で止めた投入の解放の保留の数と投入済みの表の件数の device の要る試験を ignore 付きで足す | #19174 |
