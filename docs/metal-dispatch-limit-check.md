# Metal の `dispatch_checked` の上限ちょうどの束縛と上限超過の拒否の試験（TASK-495）の所在と本リポの現状

TASK-495 の作業のうち、Metal の背後実装の `dispatch_checked` に、上限ちょうどの長さのバッファを束縛した入力と、上限を 1 バイト超える宣言の入力を渡す device の要る試験の所在と、本リポで観測できる事実を置く。
spec の本文は転記しない（[spec-confidentiality](../.claude/rules/spec-confidentiality.md)）。

## 記録の所在

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-495。ポインタのみ）。内容・理由・経緯は本書に置かない。

## 所在

| 項目 | 事実 | 確かめ方 |
| ---- | ---- | -------- |
| 口 | `crates/contract/src/backend_metal.rs` の `impl CommandQueue for MetalDevice` の `dispatch_checked`。宣言の照らしに `self.limits.max_buffer_bytes` を渡す | `git grep -n -F -e "fn dispatch_checked(" -e "self.limits.max_buffer_bytes," -- crates/contract/src/backend_metal.rs` |
| 宣言の照らし | 同じファイルの `check_declared_operands` | `git grep -n -F "fn check_declared_operands(" -- crates/contract/src/backend_metal.rs` |
| C8 の拒否 | 共通の crate の `validate_dispatch_operands`。必要バイト数が上限を超える宣言を拒む | `git grep -n -F -e "pub fn validate_dispatch_operands" -e "exceed max_buffer_bytes" -- crates/core/src/execution/dispatch_check.rs` |
| 試験 | 同じファイルの `imp::device_tests::dispatch` module（macOS だけ。`#[cfg(test)]`。`#[ignore]` 付き） | 下の「確かめ方」 |

## device の要る試験（1/2）

device に触る試験で、`#[ignore = "touches the Metal device; run only in a dedicated device session"]` を付ける。device の `max_buffer_bytes` は 1 MiB で、バッファは上限ちょうどの長さで確保する。カーネルは `group_mark` で、slot 0 のバッファの先頭に 1 を書く。

| 試験 | 入力 | 照らす値 |
| ---- | ---- | -------- |
| `dispatch_checked_accepts_a_bound_buffer_of_exactly_the_limit` | 上限ちょうどの長さのバッファを slot 0 に束縛し、`U32` で必要バイト数が上限ちょうどの宣言で `dispatch_checked` を呼ぶ | `Ok(())`。記録は 1 件。投入した後、バッファの先頭の 1 語が 1 |
| `dispatch_checked_rejects_one_byte_over_the_limit_with_a_bound_buffer` | 同じバッファを束縛し、`Bool` で必要バイト数が上限 + 1 の宣言で `dispatch_checked` を呼ぶ。続けて同じ記録先に、必要バイト数が上限ちょうどの宣言を渡す | 1 回目は `InvalidArgument` で、文は `C8: slot 0:` で始まり、必要バイト数と上限の 10 進を括弧付きで含む。記録は 0 件。2 回目は `Ok(())` で記録は 1 件 |

同じ口の近い入力を照らす既存の試験:

| 試験 | 置き場 | 照らす値 |
| ---- | ------ | -------- |
| `dispatch_checked_rejects_one_byte_over_the_limit_and_runs_at_the_limit` | `crates/contract/src/backend_metal.rs` の `imp::device_tests::dispatch` | バッファを束縛しない宣言だけの入力で、上限 + 1 は `C8:` で拒み、上限ちょうどは `Ok(())` |
| `declaration_one_byte_over_the_limit_is_rejected_and_the_limit_passes` | 同じファイルの `dispatch_checked_tests` | `check_declared_operands` を直に呼び、上限 + 1 は拒み、上限ちょうどは通る |
| `c8_exceeds_max_buffer_bytes_is_rejected_without_allocating`・`c8_within_max_buffer_bytes_is_accepted` | `crates/core/tests/execution_dispatch_check.rs` | 共通の crate の検査で、上限を超える宣言は拒み、上限内は通る |
| `dispatch_checked_through_the_public_device_rejects_one_byte_over_the_limit` | `crates/contract/tests/backend_metal_device.rs` | 公開の device の口から、上限 + 1 の宣言を拒む |

## 確かめ方

```sh
cargo test -p fandhe-silicon-contract --features backend-metal --lib dispatch_checked_
cargo clippy -p fandhe-silicon-contract --all-targets --features backend-metal -- -D warnings
```

device のある環境では `-- --ignored` を付けて流す。

## 完了の条件の確かめ（2/2）

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-495。ポインタのみ）。

時点のコミット: `0b5ee30b`。1/2 の squash は `c7dc3cc9`（`0b5ee30b` の祖先）。

| # | 確かめる項目 | 方法 | 結果 |
| - | ------------ | ---- | ---- |
| (1) | 試験の宣言 | `0b5ee30b` の `backend_metal.rs` で、新しい 2 本の `fn` が `#[ignore = "touches the Metal device; run only in a dedicated device session"]` の直後に在ることを `grep -n -A2` で引く | 出力 (1) |
| (2) | 照らしの所在 | `git grep -n -F` で `dispatch_checked` の上書き・`check_declared_operands(` の呼び出し・`self.limits.max_buffer_bytes,` の字句と、共通の crate の `exceed max_buffer_bytes` の字句を引く | 出力 (2) |
| (3) | macOS の型検査 | `--target aarch64-apple-darwin` の clippy の 4 組の終了コード | 出力 (3) |
| (4) | 依存 | 1/2 の squash の親との依存のファイルの差と `make deps-check` の終了コード | 出力 (4) |
| (5) | unsafe | 1/2 の squash の親と squash の `backend_metal.rs` の `grep -c unsafe` と個数の試験の終了コード | 出力 (5) |
| (6) | 変えたファイル | 1/2 の squash の親との差のファイル名 | 出力 (6) |
| (7) | CI | `c7dc3cc9` を祖先に持つ main の push の run の conclusion と、`verify-macos` のログの新しい 2 本の `ignored` の行 | 出力 (7) |

(3) の `cargo clippy` と (4) の `make deps-check` と (5) の個数の試験の `cargo test` は作業木で流した。`c7dc3cc9` 自身の push の run は後の push で打ち切られたので、(7) は `c7dc3cc9` を祖先に持つ後の main の run を引く。

出力 (1):

```text
$ git show 0b5ee30b:crates/contract/src/backend_metal.rs | grep -n -A2 -F '#[ignore = "touches the Metal device; run only in a dedicated device session"]' | grep -E 'fn dispatch_checked_(accepts_a_bound_buffer_of_exactly_the_limit|rejects_one_byte_over_the_limit_with_a_bound_buffer)\('
15818-            fn dispatch_checked_accepts_a_bound_buffer_of_exactly_the_limit() {
15846-            fn dispatch_checked_rejects_one_byte_over_the_limit_with_a_bound_buffer() {
```

出力 (2):

```text
$ git grep -n -F -e "fn dispatch_checked(" -e "check_declared_operands(" -e "self.limits.max_buffer_bytes," 0b5ee30b -- crates/contract/src/backend_metal.rs
0b5ee30b:crates/contract/src/backend_metal.rs:2640:fn check_declared_operands(
0b5ee30b:crates/contract/src/backend_metal.rs:10877:        fn dispatch_checked(
0b5ee30b:crates/contract/src/backend_metal.rs:10918:            check_declared_operands(
0b5ee30b:crates/contract/src/backend_metal.rs:10923:                self.limits.max_buffer_bytes,
0b5ee30b:crates/contract/src/backend_metal.rs:27512:        let result = check_declared_operands(
0b5ee30b:crates/contract/src/backend_metal.rs:27531:        let result = check_declared_operands(&declared, &[binding(0)], &[], |_| Ok(16), 1 << 20);
0b5ee30b:crates/contract/src/backend_metal.rs:27542:            check_declared_operands(&[spec(0, DType::Bool, &over)], &[], &[], |_| Ok(0), limit);
0b5ee30b:crates/contract/src/backend_metal.rs:27545:            check_declared_operands(&[spec(0, DType::Bool, &exact)], &[], &[], |_| Ok(0), limit);
0b5ee30b:crates/contract/src/backend_metal.rs:27553:        let result = check_declared_operands(
0b5ee30b:crates/contract/src/backend_metal.rs:27562:        let result = check_declared_operands(
0b5ee30b:crates/contract/src/backend_metal.rs:27577:        let result = check_declared_operands(
0b5ee30b:crates/contract/src/backend_metal.rs:27619:        let result = check_declared_operands(
$ git grep -n -F "exceed max_buffer_bytes" 0b5ee30b -- crates/core/src/execution/dispatch_check.rs
0b5ee30b:crates/core/src/execution/dispatch_check.rs:90:                "C8: slot {slot}: required bytes ({req}) exceed max_buffer_bytes ({max_buffer_bytes})"
```

出力 (3):

```text
$ cargo clippy -p fandhe-silicon-contract --target aarch64-apple-darwin --all-targets --features backend-metal -- -D warnings > /dev/null 2>&1; echo "exit=$?"
exit=0
$ cargo clippy -p fandhe-silicon-contract --target aarch64-apple-darwin --all-targets --features backend-metal,native-blocking-wait -- -D warnings > /dev/null 2>&1; echo "exit=$?"
exit=0
$ cargo clippy -p fandhe-silicon-contract --target aarch64-apple-darwin --all-targets --features backend-metal,test-support -- -D warnings > /dev/null 2>&1; echo "exit=$?"
exit=0
$ cargo clippy -p fandhe-silicon-contract --target aarch64-apple-darwin --all-targets --features backend-metal,native-blocking-wait,test-support -- -D warnings > /dev/null 2>&1; echo "exit=$?"
exit=0
```

出力 (4):

```text
$ git diff --stat c7dc3cc9^ c7dc3cc9 -- Cargo.toml Cargo.lock deps-approved.toml crates/contract/Cargo.toml
$ make deps-check > /dev/null 2>&1; echo "exit=$?"
exit=0
```

出力 (5):

```text
$ git show c7dc3cc9^:crates/contract/src/backend_metal.rs | grep -c unsafe
25
$ git show c7dc3cc9:crates/contract/src/backend_metal.rs | grep -c unsafe
25
$ cargo test -p fandhe-silicon-contract --features backend-metal --test backend_metal_unsafe_count > /dev/null 2>&1; echo "exit=$?"
exit=0
```

出力 (6):

```text
$ git diff --name-only c7dc3cc9^ c7dc3cc9
CLAUDE.md
README.md
crates/contract/src/backend_metal.rs
docs/metal-dispatch-limit-check.md
```

出力 (7):

```text
$ git merge-base --is-ancestor c7dc3cc9 0b5ee30b; echo "exit=$?"
exit=0
$ gh run view 47943204949 --json conclusion,headSha --jq '.conclusion, .headSha'
success
0b5ee30be01c88643471565fd45eb814847a0c50
$ gh run view 47943204949 --json jobs --jq '.jobs[] | select(.name=="make verify (fmt + clippy + test)" or .name=="make deny (cargo-deny)" or .name=="make verify + build-profiles (macos-latest)") | [.name, .conclusion] | @tsv'
make deny (cargo-deny)	success
make verify (fmt + clippy + test)	success
make verify + build-profiles (macos-latest)	success
$ gh run view 47943204949 --job 147062250927 --log | grep -oE 'backend_metal::imp::device_tests::dispatch::dispatch_checked_(accepts_a_bound_buffer_of_exactly_the_limit|rejects_one_byte_over_the_limit_with_a_bound_buffer) \.\.\. ignored, touches the Metal device; run only in a dedicated device session' | sort | uniq -c
      8 backend_metal::imp::device_tests::dispatch::dispatch_checked_accepts_a_bound_buffer_of_exactly_the_limit ... ignored, touches the Metal device; run only in a dedicated device session
      8 backend_metal::imp::device_tests::dispatch::dispatch_checked_rejects_one_byte_over_the_limit_with_a_bound_buffer ... ignored, touches the Metal device; run only in a dedicated device session
```

## 段

| 段 | Issue | 内容 |
| -- | ----- | ---- |
| 1/2 | #4945 | 試験 2 本と本書 |
| 2/2 | #4946 | 完了の条件の確かめ |
