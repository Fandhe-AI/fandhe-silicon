# CUDA で同じカーネルを N 回記録して 1 回で投入する試験（TASK-639）の所在と本リポの現状

同じ記録先に同じカーネルの `dispatch_ex` を N 回記録して 1 回で `submit` する試験の、CUDA C のカーネル・入力・CPU の参照・判定・期待する記録の列の所在を置く。
spec の本文は転記しない（[spec-confidentiality](../.claude/rules/spec-confidentiality.md)）。

## 記録の所在

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-639。ポインタのみ）。

## 所在

| 項目 | 事実 | 確かめ方 |
| ---- | ---- | -------- |
| 流しの本体 | `crates/contract/src/dispatch_flow.rs` の `run_repeated`（単体試験のビルドの中だけ。背後実装に依らない） | `git grep -n "fn run_repeated" -- crates/contract/src/dispatch_flow.rs` |
| 純粋な部品と単体試験 | 背後実装によらない部品と単体試験は `crates/contract/src/multi_dispatch_test_shared.rs`（Metal の試験と共有）、CUDA C のカーネルと入口の単体試験は `crates/contract/src/cuda_multi_dispatch_device_tests.rs` | `git grep -n "fn " -- crates/contract/src/multi_dispatch_test_shared.rs crates/contract/src/cuda_multi_dispatch_device_tests.rs` |
| mod の条件 | `lib.rs` の `#[cfg(all(test, feature = "backend-cuda", feature = "native-blocking-wait", feature = "test-support", not(target_arch = "wasm32")))]` | `git grep -n -B8 "mod cuda_multi_dispatch_device_tests" -- crates/contract/src/lib.rs` |
| device の要る試験 | 同ファイルの `device` module（`#[ignore = "requires a CUDA device"]`） | `git grep -n "ignore = \"requires a CUDA device\"" -- crates/contract/src/cuda_multi_dispatch_device_tests.rs` |
| 関連 | [cuda-dispatch-record](cuda-dispatch-record.md)・[cuda-command-submit](cuda-command-submit.md)・[cuda-wait-blocking](cuda-wait-blocking.md)・[metal-multi-dispatch-submit](metal-multi-dispatch-submit.md) | 同左 |

## CUDA C のカーネルと CPU の参照（1/4）

- カーネル: `extern "C" __global__` の入口 1 つ（`add_one_f32`）。引数は slot 0 のバッファと slot 1 の要素数。添字が要素数未満のときだけ `x[i] += 1.0f`。ヘッダは読まない
- 入力: 要素数 64、`x[i] = i`。起動は block 1 つ・スレッド 64
- 参照: `count` 回の後の `x[i] = i + count`。`count` が 0 は `EmptyScale`、`2^24 - 64` を超える値は `SizeOverflow`
- 判定: `stage_verdict`（`compare_f32`・`T1`）で比べ、参照が作れなければ `Mismatch`
- 期待する記録の列: `count` 件の `ExpectedDispatch`（束縛 1・定数は slot 1 に要素数）。確保は 1 件で、使い回す数は `count - 1`
- 結果の行: `dispatch-count n=<N> outcome=<match|mismatch|failed:<種類>>`。`scan` は回数を順に流し、不一致、または N = 1・8 の失敗は `Mismatch`、それ以外の失敗の行を出したら以降は流さず `Match`、全部一致なら `Match`

### 単体試験

| 試験 | 断言 |
| ---- | ---- |
| `reference_adds_the_count_to_every_element` | N = 1・8 で各要素が `i + N` |
| `count_check_rejects_zero_and_oversized` | 0 と上限超えを断り、上限で最大要素が厳密 |
| `verdict_matches_only_the_reference` | 参照だけが `Match` |
| `expected_dispatches_pass_one_binding_and_one_constant_each` | 件数と中身、0 は `EmptyScale` |
| `one_buffer_is_shared_by_every_dispatch` | 使い回す数は `count - 1` |
| `launch_is_one_block_over_the_elements` | 配置・スレッド・グループ |
| `cuda_source_defines_one_entry_without_headers` | `__global__` が 1 つ・入口の宣言・`#include` なし |
| `counts_are_in_order_and_accepted` ほか | 回数の並び、結果の行の形、失敗の種類の分類、`scan` の判定、`observe_output` |

### 確かめ方

```bash
cargo test -p fandhe-silicon-contract --features backend-cuda,native-blocking-wait,test-support --lib cuda_multi_dispatch_device_tests
cargo clippy -p fandhe-silicon-contract --all-targets --features backend-cuda,native-blocking-wait,test-support -- -D warnings
```

## N=1 と N=8 の device の要る試験（2/4）

module `device` の `#[ignore = "requires a CUDA device"]` 付きの試験 2 本。feature の組は `backend-cuda,native-blocking-wait,test-support`。`CallProbe` で包んだ device に `run_repeated` を流し、判定は core の試験の枠（`judge_and_export`。宣言は `CudaNodeB`）で行う。device の部分は別のスレッドで流して 60 秒で打ち切り、1 回の投入の完了は 10 秒まで待つ。

| 試験 | N | 断言 |
| ---- | -- | ---- |
| `cuda_one_dispatch_in_one_submit_matches_reference` | 1 | 出力が参照 `i + N` と一致（`stage_verdict`）。`CallProbe::finish` が `Match`。投入がちょうど 1 回でなければ `Mismatch` |
| `cuda_eight_dispatches_in_one_submit_match_reference` | 8 | 同上 |

`CallProbe::finish` が照らすもの。

- dispatch が N 件で、各件の束縛は 1 つ・定数は slot 1 に要素数
- どの記録もその後に投入がある。記録と投入の間に確保が無い
- 確保は 1 件（使い回す数は N − 1）で、ほかに確保が無い

投入の数は `finish` の要約の行 `calls … submits=` に出る。投入が 1 回でないときは失敗の出力にその数が出て、`Mismatch` になる。失敗の出力は固定の語と種類だけで、値とハンドルの識別子を出さない。受ける環境変数は試験の枠の分だけ。

device に触れずに一覧だけ確かめる。

```bash
cargo test -p fandhe-silicon-contract --features backend-cuda,native-blocking-wait,test-support --lib cuda_multi_dispatch_device_tests -- --list
```

## N を増やす device の要る試験（3/4）

module `device` の `cuda_dispatch_count_grows_in_one_submit_until_first_failure`（`#[ignore = "requires a CUDA device"]` 付き）。feature の組は `backend-cuda,native-blocking-wait,test-support`。device を 1 つ作り、`COUNTS`（1・8・64・512・4,096・32,768・262,144）の順に `run_repeated` を流す。N ごとに作り直さない。1 回の投入の完了は 10 秒まで待つ。device の部分は別のスレッドで流して 600 秒で打ち切る（N=1・8 の試験の 60 秒とは別）。判定は core の試験の枠（`judge_and_export`。宣言は `CudaNodeB`）で行う。

N ごとに標準出力へ 1 行出す。`--nocapture` を付けたときだけ見える。

```text
dispatch-count n=<N> outcome=<match|mismatch|failed:<種類>>
```

判定は `scan` の規則に従う。

- 不一致の N があれば `Mismatch`
- 契約のエラーが返った N はその行を出し、以降の N を流さず `Match`
- N=1・8 の失敗は `Mismatch`
- `CONTRACT_KINDS` に無い語や、種類が取れない失敗は `Mismatch`
- 全部一致なら `Match`

出力は固定の語と種類だけで、値とハンドルの識別子を出さない。

device に触れない単体試験（`multi_dispatch_test_shared::pure_tests` と `cuda_multi_dispatch_device_tests::pure_tests`）との対応。以下の確かめの記録は、共通の module へ切り出す前の `71957d4a` の時点のもの。

| 試験 | 断言 |
| ---- | ---- |
| `counts_are_in_order_and_accepted` | `COUNTS` が順に並び、検査を通る |
| `count_lines_have_the_fixed_shape` | 行の形が固定 |
| `run_failure_kind_takes_the_trailing_kind`・`run_failure_kind_reads_the_real_display` | 失敗の表示の末尾から種類を取る |
| `flow_kinds_are_mismatch_and_contract_kinds_are_failed` | 流しの固定の語は不一致、契約のエラーの語は失敗 |
| `scan_stops_after_the_first_failure_and_matches` | 失敗の行を出したら以降を流さず `Match` |
| `scan_mismatch_fails_at_any_count` | どの N でも不一致なら `Mismatch` |
| `scan_requires_one_and_eight` | N=1・8 の失敗は `Mismatch` |
| `scan_all_match` | 全部一致なら `Match` |
| `observe_output_uses_the_reference` | 出力を参照と比べて観測にする |

device に触れずに一覧だけ確かめる。

```bash
cargo test -p fandhe-silicon-contract --features backend-cuda,native-blocking-wait,test-support --lib cuda_multi_dispatch_device_tests -- --list
```

## 完了の条件の確かめ（4/4）

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-639。ポインタのみ）。

時点のコミット: `71957d4a`。

| # | 確かめる項目 | 方法 | 結果 |
| - | ------------ | ---- | ---- |
| (1) | 試験の名前 | `71957d4a` の試験のファイルに `git grep -n` で 21 個の関数名を 1 つずつ当て、`#[ignore` と `#[test]` の行を数え、`lib.rs` の登録を引く | 出力 (1) |
| (2) | device に触れない試験 | `cargo test -p fandhe-silicon-contract --features backend-cuda,native-blocking-wait,test-support --lib cuda_multi_dispatch_device_tests` | 出力 (2) |
| (3) | 型検査 | `cargo clippy -p fandhe-silicon-contract --all-targets --features backend-cuda,native-blocking-wait,test-support -- -D warnings` の終了コード | 出力 (3) |
| (4) | 依存 | 1/4・2/4・3/4 の各 squash の差と `make deps-check` | 出力 (4) |
| (5) | unsafe | 3 つの squash それぞれの差で `unsafe` を含む追加・削除行の数と、`backend_cuda_unsafe_count` の試験 | 出力 (5) |
| (6) | CI | 3/4 の squash を祖先に持つ main の push の run | 出力 (6) |

1/4・2/4・3/4 の squash は `9aa43b05`・`cbb51cc6`・`bc574693`。(2)(3)(4)(5) の `cargo` と `make` は作業木で流した。device の要る試験は名前と `#[ignore` の数だけを数え、`--ignored` は付けていない。

出力 (1):

```text
$ git grep -n "fn cuda_one_dispatch_in_one_submit_matches_reference(" 71957d4a -- crates/contract/src/cuda_multi_dispatch_device_tests.rs
71957d4a:crates/contract/src/cuda_multi_dispatch_device_tests.rs:318:    fn cuda_one_dispatch_in_one_submit_matches_reference() {
$ git grep -n "fn cuda_eight_dispatches_in_one_submit_match_reference(" 71957d4a -- crates/contract/src/cuda_multi_dispatch_device_tests.rs
71957d4a:crates/contract/src/cuda_multi_dispatch_device_tests.rs:325:    fn cuda_eight_dispatches_in_one_submit_match_reference() {
$ git grep -n "fn cuda_dispatch_count_grows_in_one_submit_until_first_failure(" 71957d4a -- crates/contract/src/cuda_multi_dispatch_device_tests.rs
71957d4a:crates/contract/src/cuda_multi_dispatch_device_tests.rs:332:    fn cuda_dispatch_count_grows_in_one_submit_until_first_failure() {
$ git grep -n "fn contract_kinds_match_error_kind_outputs(" 71957d4a -- crates/contract/src/cuda_multi_dispatch_device_tests.rs
71957d4a:crates/contract/src/cuda_multi_dispatch_device_tests.rs:365:    fn contract_kinds_match_error_kind_outputs() {
$ git grep -n "fn reference_adds_the_count_to_every_element(" 71957d4a -- crates/contract/src/cuda_multi_dispatch_device_tests.rs
71957d4a:crates/contract/src/cuda_multi_dispatch_device_tests.rs:421:    fn reference_adds_the_count_to_every_element() {
$ git grep -n "fn count_check_rejects_zero_and_oversized(" 71957d4a -- crates/contract/src/cuda_multi_dispatch_device_tests.rs
71957d4a:crates/contract/src/cuda_multi_dispatch_device_tests.rs:433:    fn count_check_rejects_zero_and_oversized() {
$ git grep -n "fn verdict_matches_only_the_reference(" 71957d4a -- crates/contract/src/cuda_multi_dispatch_device_tests.rs
71957d4a:crates/contract/src/cuda_multi_dispatch_device_tests.rs:444:    fn verdict_matches_only_the_reference() {
$ git grep -n "fn expected_dispatches_pass_one_binding_and_one_constant_each(" 71957d4a -- crates/contract/src/cuda_multi_dispatch_device_tests.rs
71957d4a:crates/contract/src/cuda_multi_dispatch_device_tests.rs:455:    fn expected_dispatches_pass_one_binding_and_one_constant_each() {
$ git grep -n "fn one_buffer_is_shared_by_every_dispatch(" 71957d4a -- crates/contract/src/cuda_multi_dispatch_device_tests.rs
71957d4a:crates/contract/src/cuda_multi_dispatch_device_tests.rs:471:    fn one_buffer_is_shared_by_every_dispatch() {
$ git grep -n "fn launch_is_one_block_over_the_elements(" 71957d4a -- crates/contract/src/cuda_multi_dispatch_device_tests.rs
71957d4a:crates/contract/src/cuda_multi_dispatch_device_tests.rs:478:    fn launch_is_one_block_over_the_elements() {
$ git grep -n "fn cuda_source_defines_one_entry_without_headers(" 71957d4a -- crates/contract/src/cuda_multi_dispatch_device_tests.rs
71957d4a:crates/contract/src/cuda_multi_dispatch_device_tests.rs:486:    fn cuda_source_defines_one_entry_without_headers() {
$ git grep -n "fn counts_are_in_order_and_accepted(" 71957d4a -- crates/contract/src/cuda_multi_dispatch_device_tests.rs
71957d4a:crates/contract/src/cuda_multi_dispatch_device_tests.rs:493:    fn counts_are_in_order_and_accepted() {
$ git grep -n "fn count_lines_have_the_fixed_shape(" 71957d4a -- crates/contract/src/cuda_multi_dispatch_device_tests.rs
71957d4a:crates/contract/src/cuda_multi_dispatch_device_tests.rs:502:    fn count_lines_have_the_fixed_shape() {
$ git grep -n "fn run_failure_kind_takes_the_trailing_kind(" 71957d4a -- crates/contract/src/cuda_multi_dispatch_device_tests.rs
71957d4a:crates/contract/src/cuda_multi_dispatch_device_tests.rs:518:    fn run_failure_kind_takes_the_trailing_kind() {
$ git grep -n "fn run_failure_kind_reads_the_real_display(" 71957d4a -- crates/contract/src/cuda_multi_dispatch_device_tests.rs
71957d4a:crates/contract/src/cuda_multi_dispatch_device_tests.rs:527:    fn run_failure_kind_reads_the_real_display() {
$ git grep -n "fn flow_kinds_are_mismatch_and_contract_kinds_are_failed(" 71957d4a -- crates/contract/src/cuda_multi_dispatch_device_tests.rs
71957d4a:crates/contract/src/cuda_multi_dispatch_device_tests.rs:533:    fn flow_kinds_are_mismatch_and_contract_kinds_are_failed() {
$ git grep -n "fn scan_stops_after_the_first_failure_and_matches(" 71957d4a -- crates/contract/src/cuda_multi_dispatch_device_tests.rs
71957d4a:crates/contract/src/cuda_multi_dispatch_device_tests.rs:563:    fn scan_stops_after_the_first_failure_and_matches() {
$ git grep -n "fn scan_mismatch_fails_at_any_count(" 71957d4a -- crates/contract/src/cuda_multi_dispatch_device_tests.rs
71957d4a:crates/contract/src/cuda_multi_dispatch_device_tests.rs:581:    fn scan_mismatch_fails_at_any_count() {
$ git grep -n "fn scan_requires_one_and_eight(" 71957d4a -- crates/contract/src/cuda_multi_dispatch_device_tests.rs
71957d4a:crates/contract/src/cuda_multi_dispatch_device_tests.rs:590:    fn scan_requires_one_and_eight() {
$ git grep -n "fn scan_all_match(" 71957d4a -- crates/contract/src/cuda_multi_dispatch_device_tests.rs
71957d4a:crates/contract/src/cuda_multi_dispatch_device_tests.rs:598:    fn scan_all_match() {
$ git grep -n "fn observe_output_uses_the_reference(" 71957d4a -- crates/contract/src/cuda_multi_dispatch_device_tests.rs
71957d4a:crates/contract/src/cuda_multi_dispatch_device_tests.rs:606:    fn observe_output_uses_the_reference() {
$ git show 71957d4a:crates/contract/src/cuda_multi_dispatch_device_tests.rs | grep -cE '^\s*#\[ignore'
3
$ git show 71957d4a:crates/contract/src/cuda_multi_dispatch_device_tests.rs | grep -cE '^\s*#\[test\]'
21
$ git grep -n -F 'mod cuda_multi_dispatch_device_tests;' 71957d4a -- crates/contract/src/lib.rs
71957d4a:crates/contract/src/lib.rs:216:mod cuda_multi_dispatch_device_tests;
```

出力 (2):

```text
$ cargo test -p fandhe-silicon-contract --features backend-cuda,native-blocking-wait,test-support --lib cuda_multi_dispatch_device_tests 2>&1 | grep -E '^(running|test result:)|\.\.\. ignored, requires a CUDA device$'
running 21 tests
test cuda_multi_dispatch_device_tests::device::cuda_dispatch_count_grows_in_one_submit_until_first_failure ... ignored, requires a CUDA device
test cuda_multi_dispatch_device_tests::device::cuda_eight_dispatches_in_one_submit_match_reference ... ignored, requires a CUDA device
test cuda_multi_dispatch_device_tests::device::cuda_one_dispatch_in_one_submit_matches_reference ... ignored, requires a CUDA device
test result: ok. 18 passed; 0 failed; 3 ignored; 0 measured; 581 filtered out; finished in 0.01s
```

出力 (3):

```text
$ cargo clippy -p fandhe-silicon-contract --all-targets --features backend-cuda,native-blocking-wait,test-support -- -D warnings >/dev/null 2>&1; echo exit=$?
exit=0
```

出力 (4):

```text
$ git diff --stat 9aa43b05^ 9aa43b05 -- Cargo.lock deps-approved.toml crates/contract/Cargo.toml
$ git diff --stat cbb51cc6^ cbb51cc6 -- Cargo.lock deps-approved.toml crates/contract/Cargo.toml
$ git diff --stat bc574693^ bc574693 -- Cargo.lock deps-approved.toml crates/contract/Cargo.toml
$ make deps-check >/dev/null 2>&1; echo exit=$?
exit=0
```

出力 (5):

```text
$ git diff -U0 9aa43b05^ 9aa43b05 -- crates | grep '^[-+]' | grep -v -e '^--- ' -e '^+++ ' | grep -c unsafe
0
$ git diff -U0 cbb51cc6^ cbb51cc6 -- crates | grep '^[-+]' | grep -v -e '^--- ' -e '^+++ ' | grep -c unsafe
0
$ git diff -U0 bc574693^ bc574693 -- crates | grep '^[-+]' | grep -v -e '^--- ' -e '^+++ ' | grep -c unsafe
0
$ cargo test -p fandhe-silicon-contract --features backend-cuda --test backend_cuda_unsafe_count 2>&1 | grep -E '^(running|test result:)'
running 1 test
test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.09s
```

出力 (6):

```text
$ git merge-base --is-ancestor bc574693 71957d4a && echo ancestor=0
ancestor=0
$ gh run view 48571062926 --json conclusion,headSha,jobs --jq '.conclusion, .headSha, (.jobs[]|select(.name|test("^make (verify|deny)"))|"\(.name): \(.conclusion)")'
success
71957d4a492d431b8940342e273bd7fb9871ea9c
make verify (fmt + clippy + test): success
make deny (cargo-deny): success
make verify + build-profiles (macos-latest): success
```
