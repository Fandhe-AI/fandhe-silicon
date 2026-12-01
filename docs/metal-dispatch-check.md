# Metal の背後実装の dispatch の記録時の照らし（TASK-776）の所在と本リポの現状

TASK-776 の作業のうち、Metal の背後実装の `CommandQueue::dispatch_ex`（簡易版の `dispatch` と `dispatch_checked` から届く経路を含む）が記録の時点に `dispatch_dims` を照らす形と、記録の時点の拒否を確かめる試験の所在と、本リポで観測できる事実を置く。
spec の本文は転記しない（[spec-confidentiality](../.claude/rules/spec-confidentiality.md)）。

## 記録の所在

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-776。ポインタのみ）。内容・理由・経緯は本書に置かない。

## 所在

| 項目 | 事実 | 確かめ方 |
| ---- | ---- | -------- |
| 口 | `crates/contract/src/backend_metal.rs` の `impl CommandQueue for MetalDevice` の `dispatch_ex`。`dispatch` は上書きせず、共通の crate の既定の本体が `dispatch_ex` を呼ぶ。`dispatch_checked` も `dispatch_ex` を呼ぶ | `git grep -n -F -e "fn dispatch_ex(" -e "fn dispatch_checked(" -- crates/contract/src/backend_metal.rs` |
| `dispatch_dims` の照らし | 同じファイルの `check_dispatch_args`。`dispatch_ex` は上限に `limits().max_dispatch_dims` と同じ値を渡す | `git grep -n -F -e "fn check_dispatch_args(" -e "max_dispatch_dims: self.limits.max_dispatch_dims," -- crates/contract/src/backend_metal.rs` |
| 試験 | 同じファイルの `dispatch_check_tests` module。device に触らず、どの OS でも流れる | 下の「確かめ方」 |
| device の要る試験 | 同じファイルの `imp::dispatch_check_device_tests` module（macOS だけ。`#[ignore]` 付き） | 下の「device の要る試験（2/3）」 |

## dispatch_dims の 0 と上限の照らし（1/3）

`check_dispatch_args` は、`dispatch_dims` のどれかの軸が 0 のときと、どれかの軸が上限を超えるときに `InvalidArgument` を返す。

| 入力 | 返す値 | 試験 |
| ---- | ------ | ---- |
| 各軸が上限ちょうどまで | 通る | `dispatch_dims_pass_up_to_the_limit_on_each_axis` |
| どれかの軸が 0 | `dispatch_dims contains zero`。上限を超える軸があっても、この文を返す | `dispatch_dims_reject_a_zero_on_any_axis_before_the_limit` |
| どれかの軸が上限を超える | `dispatch_dims exceeds the limit` | `dispatch_dims_reject_one_more_than_the_limit_on_each_axis` |
| `dispatch_dims` の 0 または上限の超過と、`threads_per_threadgroup` の 0・配置にあって渡されない slot の組 | `dispatch_dims` の文 | `dispatch_dims_are_checked_before_the_threads_and_the_slots` |

試験が渡す上限は `[4, 4, 4]` と `[u32::MAX; 3]`。上限が `[u32::MAX; 3]` のときは、`u32` のどの値も上限を超えない（`[u32::MAX; 3]` が通ることを照らす）。

## 確かめ方

```sh
cargo test -p fandhe-silicon-contract --features backend-metal --lib backend_metal::dispatch_check_tests
```

4 件が通る。

## device の要る試験（2/3）

device に触る試験は `crates/contract/src/backend_metal.rs` の `imp::dispatch_check_device_tests` module（macOS だけ）にあり、どれも `#[ignore = "touches the Metal device; run only in a dedicated device session"]` を付けている。カーネルは試験が MSL で渡し（各スレッドが数え先に 1 を足す）、配置は slot 0 だけ。`dispatch_checked` には数え先 1 語（`u32`・形 `[1]`）の宣言を渡す。投入の後の待ちは `poll` の繰り返しで、10 秒以内に `Complete` にならなければ失敗とする。

記録先の試験のほかは、拒む呼び出しの前に同じ記録先へ通る dispatch を記録し、拒んだ後の記録先の記録の件数と、投入した後の数え先の値を照らす。記録先の試験は、別の記録先へ通る dispatch を記録して投入してから開いていない記録先を渡し、拒んだ後の別の device の記録先の記録の件数と、数え先の値を照らす。

下の表の右の列は、各試験が `assert` で照らす値を書く。

| 試験 | 呼ぶ口と入力 | 試験が照らす値 |
| ---- | ------------ | -------------- |
| `dispatch_entries_reject_a_forged_pipeline_before_recording` | 内部 id 999,999 の偽造したパイプラインを渡す `dispatch` と `dispatch_checked`、同じパイプラインに 0 を含む `dispatch_dims` を渡す `dispatch_ex` | 払い出したパイプラインの id が 999,999 と違うこと、3 つの呼び出しの理由の文が `pipeline handle is not in this device's table` であること、記録先の記録の件数が 1 であること、投入した後の数え先が 4 であることを照らす |
| `dispatch_entries_reject_a_pipeline_of_another_device_with_the_same_id` | 別の device で作った、自 device のパイプラインと同じ内部 id のパイプラインを渡す `dispatch`・`dispatch_ex`・`dispatch_checked` | 2 つのパイプラインの内部 id が等しく device の識別子が違うこと、3 つの呼び出しが `DeviceMismatch` を返すこと、記録先の記録の件数が 1 であること、投入した後の数え先が 4 であることを照らす |
| `dispatch_entries_reject_an_encoder_that_is_not_open` | 作っていない id の記録先・投入した記録先と同じ id の値・別の device の記録先を渡す `dispatch`・`dispatch_ex`・`dispatch_checked` | 9 つの呼び出しの理由の文が `encoder is not open on this device` であること、別の device の記録先の記録の件数が 0 であること、数え先が 4 であることを照らす |
| `dispatch_entries_reject_dispatch_dims_with_a_zero_before_recording` | x・y・z のどれかが 0 の `dispatch_dims` を渡す `dispatch`・`dispatch_ex`・`dispatch_checked`。表に無いバッファと 0、渡さない slot と 0 の組を渡す `dispatch_ex` | 0 の 9 つの呼び出しの理由の文が `dispatch_dims contains zero` であること、表に無いバッファとの組の文が `buffer handle is not in this device's table` であること、渡さない slot との組の文が `dispatch_dims contains zero` であること、記録先の記録の件数が 1 であること、投入した後の数え先が 4 であることを照らす |
| `dispatch_entries_record_the_limit_and_reject_one_more` | `max_dispatch_dims` を `[4, 4, 4]` にした device。`[4, 4, 4]` の `dispatch`・`dispatch_ex`・`dispatch_checked`（数え先は別々）。x・y・z のどれかが 5 の値の 3 つの口。渡さない slot と `[5, 1, 1]` の組の `dispatch_ex` | `limits().max_dispatch_dims` が `[4, 4, 4]` であること、`[4, 4, 4]` の 3 つの呼び出しが `Ok` を返すこと、上限を超える値と組の理由の文が `dispatch_dims exceeds the limit` であること、記録先の記録の件数が 3 であること、投入した後の 3 つの数え先がどれも 64 であることを照らす |

上限を `[4, 4, 4]` にした device は、試験が `LimitsTable` を直に渡して作る。

| 項目 | 値 |
| ---- | -- |
| module | `crates/contract/src/backend_metal.rs` の `imp::dispatch_check_device_tests` |
| feature | `backend-metal` |
| `#[ignore]` | `touches the Metal device; run only in a dedicated device session` |

確かめ:

```sh
cargo test -p fandhe-silicon-contract --features backend-metal --lib backend_metal::imp::dispatch_check_device_tests
```

macOS では 5 件が `ignored` と数えられる。macOS 以外では 0 件。macOS 以外の型検査は次のとおり。`aarch64-apple-darwin` の target が入っていること（`rustup target list --installed` に出ること）が前提で、`rust-toolchain.toml` の `targets` には入っていない。

```sh
cargo clippy -p fandhe-silicon-contract --target aarch64-apple-darwin --all-targets --features backend-metal -- -D warnings
```

## 完了の条件の確かめ（3/3）

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-776。ポインタのみ）。

時点のコミット: `97a15c73`。`docs/spec` の gitlink は `65e105d83a3d045f75ef0249555130d4ac13f27d`。

| # | 確かめる項目 | 方法 | 結果 |
| - | ------------ | ---- | ---- |
| (1) | 試験の宣言 | `97a15c73` の `backend_metal.rs` の `dispatch_check_tests` と `dispatch_check_device_tests` に `grep -c` を当てる | 出力 (1) |
| (2) | 受け手の試験の名前 | `git grep -n` で 9 個の関数名を 1 つずつ引く | 出力 (2) |
| (3) | 照らしの所在 | `git grep -n -F` で 4 つの字句を引く | 出力 (3) |
| (4) | device に触らない試験 | `cargo test -p fandhe-silicon-contract` の 2 つの実行 | 出力 (4) |
| (5) | macOS の型検査 | `--target aarch64-apple-darwin` の clippy の 5 組の終了コード | 出力 (5) |
| (6) | 依存 | 1/3 と 2/3 の squash の、それぞれの親との依存のファイルの差と `make deps-check` の終了コード | 出力 (6) |
| (7) | unsafe | `569cdbf8^` と `97a15c73` の `backend_metal.rs` の `grep -c unsafe` と個数の試験 | 出力 (7) |
| (8) | CI | 2/3 のマージの後の main の push の run の `verify`・`verify-macos`・`deny` の conclusion と、`verify-macos` のログの `dispatch_check_tests` の `ok` の行と `dispatch_check_device_tests` の `ignored` の行 | 出力 (8) |

`569cdbf8^` は 1/3 の squash `569cdbf8` の親。2/3 の squash は `97a15c73`。(4) の 2 つの `cargo test` と (5) の `cargo clippy` と (6) の `make deps-check` と (7) の個数の試験の `cargo test` は作業木で流した。(4) は出力の行を `sort` で並べる。

出力 (1):

```text
$ git show 97a15c73:crates/contract/src/backend_metal.rs | awk '/^mod dispatch_check_tests \{$/{f=1} f{print} f&&/^}$/{exit}' | grep -c '^[[:space:]]*#\[test\]'
4
$ git show 97a15c73:crates/contract/src/backend_metal.rs | awk '/^mod dispatch_check_tests \{$/{f=1} f{print} f&&/^}$/{exit}' | grep -c '^[[:space:]]*#\[ignore'
0
$ git show 97a15c73:crates/contract/src/backend_metal.rs | awk '/^    mod dispatch_check_device_tests \{$/{f=1} f{print} f&&/^    }$/{exit}' | grep -c '^[[:space:]]*#\[test\]'
5
$ git show 97a15c73:crates/contract/src/backend_metal.rs | awk '/^    mod dispatch_check_device_tests \{$/{f=1} f{print} f&&/^    }$/{exit}' | grep -c '^[[:space:]]*#\[ignore'
5
```

出力 (2):

```text
$ git grep -n "fn dispatch_dims_pass_up_to_the_limit_on_each_axis(" 97a15c73 -- crates/contract/src/backend_metal.rs
97a15c73:crates/contract/src/backend_metal.rs:18200:    fn dispatch_dims_pass_up_to_the_limit_on_each_axis() {
$ git grep -n "fn dispatch_dims_reject_a_zero_on_any_axis_before_the_limit(" 97a15c73 -- crates/contract/src/backend_metal.rs
97a15c73:crates/contract/src/backend_metal.rs:18210:    fn dispatch_dims_reject_a_zero_on_any_axis_before_the_limit() {
$ git grep -n "fn dispatch_dims_reject_one_more_than_the_limit_on_each_axis(" 97a15c73 -- crates/contract/src/backend_metal.rs
97a15c73:crates/contract/src/backend_metal.rs:18230:    fn dispatch_dims_reject_one_more_than_the_limit_on_each_axis() {
$ git grep -n "fn dispatch_dims_are_checked_before_the_threads_and_the_slots(" 97a15c73 -- crates/contract/src/backend_metal.rs
97a15c73:crates/contract/src/backend_metal.rs:18239:    fn dispatch_dims_are_checked_before_the_threads_and_the_slots() {
$ git grep -n "fn dispatch_entries_reject_a_forged_pipeline_before_recording(" 97a15c73 -- crates/contract/src/backend_metal.rs
97a15c73:crates/contract/src/backend_metal.rs:13403:        fn dispatch_entries_reject_a_forged_pipeline_before_recording() {
$ git grep -n "fn dispatch_entries_reject_a_pipeline_of_another_device_with_the_same_id(" 97a15c73 -- crates/contract/src/backend_metal.rs
97a15c73:crates/contract/src/backend_metal.rs:13429:        fn dispatch_entries_reject_a_pipeline_of_another_device_with_the_same_id() {
$ git grep -n "fn dispatch_entries_reject_an_encoder_that_is_not_open(" 97a15c73 -- crates/contract/src/backend_metal.rs
97a15c73:crates/contract/src/backend_metal.rs:13462:        fn dispatch_entries_reject_an_encoder_that_is_not_open() {
$ git grep -n "fn dispatch_entries_reject_dispatch_dims_with_a_zero_before_recording(" 97a15c73 -- crates/contract/src/backend_metal.rs
97a15c73:crates/contract/src/backend_metal.rs:13494:        fn dispatch_entries_reject_dispatch_dims_with_a_zero_before_recording() {
$ git grep -n "fn dispatch_entries_record_the_limit_and_reject_one_more(" 97a15c73 -- crates/contract/src/backend_metal.rs
97a15c73:crates/contract/src/backend_metal.rs:13532:        fn dispatch_entries_record_the_limit_and_reject_one_more() {
```

出力 (3):

```text
$ git grep -n -F -e "fn check_dispatch_args(" -e "max_dispatch_dims: self.limits.max_dispatch_dims," -e "fn dispatch_ex(" -e "fn dispatch_checked(" 97a15c73 -- crates/contract/src/backend_metal.rs
97a15c73:crates/contract/src/backend_metal.rs:468:fn check_dispatch_args(args: &DispatchArgs<'_>) -> Result<(), ContractError> {
97a15c73:crates/contract/src/backend_metal.rs:5880:        fn dispatch_ex(
97a15c73:crates/contract/src/backend_metal.rs:5955:                max_dispatch_dims: self.limits.max_dispatch_dims,
97a15c73:crates/contract/src/backend_metal.rs:5999:        fn dispatch_checked(
```

出力 (4):

```text
$ cargo test -p fandhe-silicon-contract --features backend-metal --lib backend_metal::dispatch_check_tests 2>&1 | grep -E '^(running|test result:)|backend_metal::dispatch_check_tests::(dispatch_dims_pass_up_to_the_limit_on_each_axis|dispatch_dims_reject_a_zero_on_any_axis_before_the_limit|dispatch_dims_reject_one_more_than_the_limit_on_each_axis|dispatch_dims_are_checked_before_the_threads_and_the_slots) \.\.\. ok$' | sort
running 4 tests
test backend_metal::dispatch_check_tests::dispatch_dims_are_checked_before_the_threads_and_the_slots ... ok
test backend_metal::dispatch_check_tests::dispatch_dims_pass_up_to_the_limit_on_each_axis ... ok
test backend_metal::dispatch_check_tests::dispatch_dims_reject_a_zero_on_any_axis_before_the_limit ... ok
test backend_metal::dispatch_check_tests::dispatch_dims_reject_one_more_than_the_limit_on_each_axis ... ok
test result: ok. 4 passed; 0 failed; 0 ignored; 0 measured; 212 filtered out; finished in 0.00s
$ cargo test -p fandhe-silicon-contract --features backend-metal --lib backend_metal::precheck_tests 2>&1 | grep -E '^(running|test result:)'
running 115 tests
test result: ok. 115 passed; 0 failed; 0 ignored; 0 measured; 101 filtered out; finished in 0.01s
```

出力 (5):

```text
$ cargo clippy -p fandhe-silicon-contract --target aarch64-apple-darwin --all-targets --features backend-metal -- -D warnings > /dev/null 2>&1; echo "exit=$?"
exit=0
$ cargo clippy -p fandhe-silicon-contract --target aarch64-apple-darwin --all-targets --features backend-metal,native-blocking-wait -- -D warnings > /dev/null 2>&1; echo "exit=$?"
exit=0
$ cargo clippy -p fandhe-silicon-contract --target aarch64-apple-darwin --all-targets --features backend-metal,fault-injection -- -D warnings > /dev/null 2>&1; echo "exit=$?"
exit=0
$ cargo clippy -p fandhe-silicon-contract --target aarch64-apple-darwin --all-targets --features backend-metal,fault-injection,native-blocking-wait -- -D warnings > /dev/null 2>&1; echo "exit=$?"
exit=0
$ cargo clippy -p fandhe-silicon-contract --target aarch64-apple-darwin --all-targets --features backend-metal,test-support,graphics -- -D warnings > /dev/null 2>&1; echo "exit=$?"
exit=0
```

出力 (6):

```text
$ git diff --stat 569cdbf8^ 569cdbf8 -- Cargo.lock deps-approved.toml Cargo.toml crates/contract/Cargo.toml crates/contract/tests/backend_metal_unsafe_count.rs
$ git diff --stat 97a15c73^ 97a15c73 -- Cargo.lock deps-approved.toml Cargo.toml crates/contract/Cargo.toml crates/contract/tests/backend_metal_unsafe_count.rs
$ make deps-check > /dev/null 2>&1; echo "exit=$?"
exit=0
```

出力 (7):

```text
$ git show 569cdbf8^:crates/contract/src/backend_metal.rs | grep -c unsafe
16
$ git show 97a15c73:crates/contract/src/backend_metal.rs | grep -c unsafe
16
$ cargo test -p fandhe-silicon-contract --features backend-metal --test backend_metal_unsafe_count 2>&1 | grep -E '^(running|test result:)'
running 1 test
test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.05s
```

出力 (8):

```text
$ gh run list --branch main --event push --commit 97a15c73b274ffa2e78ff0a3eadce2c7fb66d703 --workflow ci.yml --json databaseId --jq '.[].databaseId'
46707591060
$ gh run view 46707591060 --json conclusion,headSha --jq '.conclusion, .headSha'
success
97a15c73b274ffa2e78ff0a3eadce2c7fb66d703
$ gh run view 46707591060 --json jobs --jq '.jobs[] | select(.name=="make verify (fmt + clippy + test)" or .name=="make deny (cargo-deny)" or .name=="make verify + build-profiles (macos-latest)") | [.name, .conclusion] | @tsv'
make deny (cargo-deny)	success
make verify (fmt + clippy + test)	success
make verify + build-profiles (macos-latest)	success
$ gh run view 46707591060 --job 142858145606 --log | grep -oE 'backend_metal::(dispatch_check_tests|imp::dispatch_check_device_tests)::[a-z_]+ \.\.\. (ok|ignored, touches the Metal device; run only in a dedicated device session)' | sort | uniq -c
      8 backend_metal::dispatch_check_tests::dispatch_dims_are_checked_before_the_threads_and_the_slots ... ok
      8 backend_metal::dispatch_check_tests::dispatch_dims_pass_up_to_the_limit_on_each_axis ... ok
      8 backend_metal::dispatch_check_tests::dispatch_dims_reject_a_zero_on_any_axis_before_the_limit ... ok
      8 backend_metal::dispatch_check_tests::dispatch_dims_reject_one_more_than_the_limit_on_each_axis ... ok
      8 backend_metal::imp::dispatch_check_device_tests::dispatch_entries_record_the_limit_and_reject_one_more ... ignored, touches the Metal device; run only in a dedicated device session
      8 backend_metal::imp::dispatch_check_device_tests::dispatch_entries_reject_a_forged_pipeline_before_recording ... ignored, touches the Metal device; run only in a dedicated device session
      8 backend_metal::imp::dispatch_check_device_tests::dispatch_entries_reject_a_pipeline_of_another_device_with_the_same_id ... ignored, touches the Metal device; run only in a dedicated device session
      8 backend_metal::imp::dispatch_check_device_tests::dispatch_entries_reject_an_encoder_that_is_not_open ... ignored, touches the Metal device; run only in a dedicated device session
      8 backend_metal::imp::dispatch_check_device_tests::dispatch_entries_reject_dispatch_dims_with_a_zero_before_recording ... ignored, touches the Metal device; run only in a dedicated device session
```

## 段

| 段 | 内容 | Issue |
| -- | ---- | ----- |
| 1/3 | dispatch_dims の 0 と上限の照らしを device に触らずに試す | #14517 |
| 2/3 | dispatch の記録時の拒否の device の要る試験を足す | #14518 |
| 3/3 | 完了の条件の確かめ | #14520 |
