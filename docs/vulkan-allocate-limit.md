# Vulkan の背後実装の確保の上限と模擬の OOM の後の継続の試験（TASK-328）の所在と本リポの現状

TASK-328 の作業のうち、Vulkan の背後実装の確保の上限の device の要る試験と、模擬の OOM の後の継続の device の要る試験の所在と、本リポで観測できる事実を置く。
spec の本文は転記しない（[spec-confidentiality](../.claude/rules/spec-confidentiality.md)）。

## 記録の所在

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-328。ポインタのみ）。内容・理由・経緯は本書に置かない。

## 所在

| 項目 | 事実 | 確かめ方 |
| ---- | ---- | -------- |
| 実装のファイル | `crates/contract/src/backend_vulkan.rs` | 同左 |
| 確保の上限の検査 | `allocate` が共通の `validate_allocation_size` を呼ぶ。上限の捕捉と確保の部品は [vulkan-buffer-pool](vulkan-buffer-pool.md) | `git grep -n -F "validate_allocation_size(byte_len, self.limits.max_buffer_bytes)?;" -- crates/contract/src/backend_vulkan.rs` |
| 確保の回数 | `VulkanDevice` の欄 `native_allocation_calls` と、試験専用の口 `test_native_allocation_calls`（どちらも `#[cfg(test)]`。製品のビルドには無い）。試験が照らすのは、上限で拒んだ `allocate` では増えず、新しいバッファを作った `allocate` で 1 増えること | `git grep -n "native_allocation_calls" -- crates/contract/src/backend_vulkan.rs` |
| 試験 | 同じファイルの `allocate_limit_device_tests` | 下の「確かめ方」 |

## 上限の確保の device の要る試験（1/3）

device に触る試験で、どれも `#[ignore = "requires a Vulkan device"]` を付ける。device は `open_device` で作った具体型で、`max_buffer_bytes` を 1 MiB（1,048,576 バイト）に下げる。捕捉した上限が 1 MiB より小さい device では、上限を書き換えずに失敗する。

| 試験 | 呼ぶ口 | 照らす値 |
| ---- | ------ | -------- |
| `one_byte_over_the_limit_is_rejected_without_the_native_call` | 上限 + 1 バイトの `allocate` | `CommandQueue::max_buffer_bytes` は 1,048,576。`allocate` は共通の `validate_allocation_size` の拒否の値（`InvalidArgument`）。確保の回数は 0。バッファの表・再利用の一覧・解放の保留は 0 件 |
| `a_rejected_allocation_leaves_the_next_one_at_the_limit_working` | 上限 + 1 バイトの `allocate` を 2 回と、上限ちょうどの `allocate` を 1 回 | 上限 + 1 バイトの 2 回は上の `InvalidArgument` で、確保の回数は 0。上限ちょうどの確保は `Ok` で、`size()` は 1,048,576、確保の回数は 1、バッファの表は 1 件・再利用の一覧と解放の保留は 0 件 |

| 項目 | 値 |
| ---- | -- |
| module | `allocate_limit_device_tests`（`crates/contract/src/backend_vulkan.rs`） |
| `cfg` | `#[cfg(test)]` |

## 確かめ方

```sh
cargo test -p fandhe-silicon-contract --features backend-vulkan --lib backend_vulkan::allocate_limit_device_tests
```

2 件が `ignored` と数えられる。

## 模擬の OOM の後の継続の device の要る試験（2/3）

デコレータの層で失敗を差し込む試験で、device の確保の失敗の経路は通らない（`AllocationFails` のデコレータは内側の device を呼ばずに `AllocationFailed` を返す）。

device に触る試験で、`#[ignore = "requires a Vulkan device"]` を付ける。device は `open_device` で作った具体型で、故障の差し込みのデコレータ `FaultInjecting` を 2 つかぶせる（筋書きが `PassThrough` のものと `AllocationFails` のもの）。確保はどれも 16 バイトで、デコレータの `allocate_with` 越しに呼ぶ。投入は `PassThrough` の `submit_with` 越しに呼ぶ。`wait_blocking` は 5 秒の上限つきで呼ぶ。

`oom_device_tests` の `the_third_allocation_fails_and_the_device_keeps_working`。表の「4 つの数」は (解放の保留の件数, 再利用の一覧から取り出した回数, 再利用の一覧の件数, 確保の回数)。

| 順 | 呼ぶ口 | 照らす値 |
| -- | ------ | -------- |
| 1 | `PassThrough` 越しに 1 回目の確保をする | 4 つの数は (0, 0, 0, 1) |
| 2 | 1 回目のバッファを `free` する | 4 つの数は (0, 0, 1, 1) |
| 3 | `PassThrough` 越しに 2 回目の確保をする | 4 つの数は (0, 1, 0, 1) |
| 4 | `AllocationFails` 越しに 3 回目の確保をする | `AllocationFailed { requested_bytes: 16 }`（デコレータが内側の device を呼ばずに返す）。4 つの数は 3 と同じ |
| 5 | `PassThrough` 越しに 4 回目の確保をする | `Ok` で、`size()` は 16。4 つの数は (0, 1, 0, 2) |
| 6 | 2 回目のバッファに 0 から 15 の並びを `upload` し、2 回目から 4 回目へのコピーを 1 つ持つ投入をして、`wait_blocking`・`poll`・`download_blocking` を呼ぶ | `wait_blocking` は `Ok(())`、`poll` は `Complete`、4 回目のバッファの読み戻しは 0 から 15 の並びと一致する。`PassThrough` の `submit_call_count()` は 1、`AllocationFails` の `submit_call_count()` は 0 |

| 項目 | 値 |
| ---- | -- |
| module | `oom_device_tests`（`crates/contract/src/backend_vulkan.rs`） |
| `cfg` | `#[cfg(all(test, feature = "native-blocking-wait", feature = "fault-injection"))]` |

```sh
cargo test -p fandhe-silicon-contract --features backend-vulkan,fault-injection,native-blocking-wait --lib backend_vulkan::oom_device_tests
```

1 件が `ignored` と数えられる。

## 完了の条件の確かめ（3/3）

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-328。ポインタのみ）。

時点のコミット: `a0115d38`。`docs/spec` の gitlink は `65e105d83a3d045f75ef0249555130d4ac13f27d`。

| # | 確かめる項目 | 方法 | 結果 |
| - | ------------ | ---- | ---- |
| (1) | 試験の宣言 | `allocate_limit_device_tests`・`oom_device_tests` の module の中の行頭の `#[test]`・`#[ignore` を `grep -c` で数える | 下の出力 (1) |
| (2) | 試験の名前 | `git grep -n` で 3 つの試験の関数を 1 つずつ引く | 下の出力 (2) |
| (3) | 確保の回数と上限の検査の所在 | `git grep -n -F` で `self.native_allocation_calls.fetch_add(1, Ordering::SeqCst);`・`fn test_native_allocation_calls(&self) -> u64 {`・`validate_allocation_size(byte_len, self.limits.max_buffer_bytes)?;` を 1 つずつ引く | 下の出力 (3) |
| (4) | 試験の実行（device の要る試験の `ignored` の数） | `--lib backend_vulkan::allocate_limit_device_tests`・`--lib backend_vulkan::oom_device_tests`・`--test backend_vulkan_unsafe_count` を流す | 下の出力 (4) |
| (5) | 依存 0 | 1/3・2/3 の squash ごとに、その親との `Cargo.lock`・`deps-approved.toml`・`Cargo.toml`・`crates/contract/Cargo.toml`・`crates/core` の差分、`make deps-check` | 下の出力 (5) |
| (6) | unsafe の数 | 1/3・2/3 の squash ごとに、その親と squash の `backend_vulkan.rs` の `unsafe` の行数、HEAD の `backend_vulkan_unsafe_count.rs` の `block` | 下の出力 (6) |
| (7) | CI | 時点のコミットの main の push の run のジョブの conclusion と headSha、`verify` のログの 3 本の `ignored` の行 | 下の出力 (7) |

(5)・(6) の 1/3・2/3 の squash は、`git log --grep` で件名から引いたコミット。

出力 (1):

```text
$ git show HEAD:crates/contract/src/backend_vulkan.rs | awk '/^mod allocate_limit_device_tests \{$/{f=1} f{print} f&&/^}$/{exit}' | grep -c '^[[:space:]]*#\[test\]'
2
$ git show HEAD:crates/contract/src/backend_vulkan.rs | awk '/^mod allocate_limit_device_tests \{$/{f=1} f{print} f&&/^}$/{exit}' | grep -c '^[[:space:]]*#\[ignore'
2
$ git show HEAD:crates/contract/src/backend_vulkan.rs | awk '/^mod oom_device_tests \{$/{f=1} f{print} f&&/^}$/{exit}' | grep -c '^[[:space:]]*#\[test\]'
1
$ git show HEAD:crates/contract/src/backend_vulkan.rs | awk '/^mod oom_device_tests \{$/{f=1} f{print} f&&/^}$/{exit}' | grep -c '^[[:space:]]*#\[ignore'
1
```

出力 (2):

```text
$ git grep -n "fn one_byte_over_the_limit_is_rejected_without_the_native_call(" -- crates/contract/src/backend_vulkan.rs
crates/contract/src/backend_vulkan.rs:6173:    fn one_byte_over_the_limit_is_rejected_without_the_native_call() {
$ git grep -n "fn a_rejected_allocation_leaves_the_next_one_at_the_limit_working(" -- crates/contract/src/backend_vulkan.rs
crates/contract/src/backend_vulkan.rs:6186:    fn a_rejected_allocation_leaves_the_next_one_at_the_limit_working() {
$ git grep -n "fn the_third_allocation_fails_and_the_device_keeps_working(" -- crates/contract/src/backend_vulkan.rs
crates/contract/src/backend_vulkan.rs:6254:    fn the_third_allocation_fails_and_the_device_keeps_working() {
```

出力 (3):

```text
$ git grep -n -F "self.native_allocation_calls.fetch_add(1, Ordering::SeqCst);" -- crates/contract/src/backend_vulkan.rs
crates/contract/src/backend_vulkan.rs:2835:                self.native_allocation_calls.fetch_add(1, Ordering::SeqCst);
$ git grep -n -F "fn test_native_allocation_calls(&self) -> u64 {" -- crates/contract/src/backend_vulkan.rs
crates/contract/src/backend_vulkan.rs:3408:    fn test_native_allocation_calls(&self) -> u64 {
$ git grep -n -F "validate_allocation_size(byte_len, self.limits.max_buffer_bytes)?;" -- crates/contract/src/backend_vulkan.rs
crates/contract/src/backend_vulkan.rs:2806:        validate_allocation_size(byte_len, self.limits.max_buffer_bytes)?;
```

出力 (4):

```text
$ cargo test -p fandhe-silicon-contract --features backend-vulkan --lib backend_vulkan::allocate_limit_device_tests
test result: ok. 0 passed; 0 failed; 2 ignored; 0 measured; 104 filtered out; finished
$ cargo test -p fandhe-silicon-contract --features backend-vulkan,fault-injection,native-blocking-wait --lib backend_vulkan::oom_device_tests
test result: ok. 0 passed; 0 failed; 1 ignored; 0 measured; 140 filtered out; finished
$ cargo test -p fandhe-silicon-contract --features backend-vulkan --test backend_vulkan_unsafe_count
test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished
```

出力 (5):

```text
$ P1=$(git log --format=%H --grep='TASK-328 の 1/3' HEAD)
$ P2=$(git log --format=%H --grep='TASK-328 の 2/3' HEAD)
$ git log --format=%H --grep='TASK-328 の 1/3' HEAD | wc -l
1
$ git log --format=%H --grep='TASK-328 の 2/3' HEAD | wc -l
1
$ git diff --stat "$P1^" "$P1" -- Cargo.lock deps-approved.toml Cargo.toml crates/contract/Cargo.toml crates/core
$ git diff --stat "$P2^" "$P2" -- Cargo.lock deps-approved.toml Cargo.toml crates/contract/Cargo.toml crates/core
$ make deps-check
終了コード 0
```

出力 (6):

```text
$ git show "$P1^":crates/contract/src/backend_vulkan.rs | grep -c unsafe
45
$ git show "$P1":crates/contract/src/backend_vulkan.rs | grep -c unsafe
45
$ git show "$P2^":crates/contract/src/backend_vulkan.rs | grep -c unsafe
45
$ git show "$P2":crates/contract/src/backend_vulkan.rs | grep -c unsafe
45
$ git show HEAD:crates/contract/tests/backend_vulkan_unsafe_count.rs | grep 'block:'
            block: 44,
```

出力 (7):

```text
$ gh run view 46689158719 --json conclusion,headSha,jobs --jq '"\(.conclusion) \(.headSha)", (.jobs[]|select(.name=="make verify (fmt + clippy + test)" or .name=="make verify + build-profiles (macos-latest)" or .name=="make deny (cargo-deny)")|"\(.name) \(.conclusion)")'
success a0115d38e66b6543ec2a421471b659310a15a6df
make deny (cargo-deny) success
make verify (fmt + clippy + test) success
make verify + build-profiles (macos-latest) success
$ gh run view 46689158719 --job 142791422590 --log | grep -oE '(allocate_limit_device_tests|oom_device_tests)::[a-z_]+ \.\.\. ignored, requires a Vulkan device' | sort | uniq -c
      7 allocate_limit_device_tests::a_rejected_allocation_leaves_the_next_one_at_the_limit_working ... ignored, requires a Vulkan device
      7 allocate_limit_device_tests::one_byte_over_the_limit_is_rejected_without_the_native_call ... ignored, requires a Vulkan device
      2 oom_device_tests::the_third_allocation_fails_and_the_device_keeps_working ... ignored, requires a Vulkan device
```

## 段

| 段 | 内容 | Issue |
| -- | ---- | ----- |
| 1/3 | 上限の確保の device の要る試験を ignore 付きで足す | #14465 |
| 2/3 | 模擬の OOM の後の継続の device の要る試験を ignore 付きで足す | #14466 |
| 3/3 | 完了の条件の確かめ | #14467 |
