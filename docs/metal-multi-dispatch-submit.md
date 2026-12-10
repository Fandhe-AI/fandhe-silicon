# Metal で同じカーネルを N 回記録して 1 回で投入する試験（TASK-637）の所在と本リポの現状

同じ記録先に同じカーネルの `dispatch_ex` を N 回記録して 1 回で `submit` する流しの本体と、CPU の参照・判定・期待する記録の列の所在を置く。
spec の本文は転記しない（[spec-confidentiality](../.claude/rules/spec-confidentiality.md)）。

## 記録の所在

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-637。ポインタのみ）。

## 所在

| 項目 | 事実 | 確かめ方 |
| ---- | ---- | -------- |
| 流しの本体 | `crates/contract/src/dispatch_flow.rs` の `run_repeated`（単体試験のビルドの中だけ） | `git grep -n "fn run_repeated" -- crates/contract/src/dispatch_flow.rs` |
| 純粋な部品と単体試験 | 背後実装によらない部品と単体試験は `crates/contract/src/multi_dispatch_test_shared.rs`（CUDA の試験と共有）、MSL と入口の単体試験は `crates/contract/src/metal_multi_dispatch_device_tests.rs` | `git grep -n "fn " -- crates/contract/src/multi_dispatch_test_shared.rs crates/contract/src/metal_multi_dispatch_device_tests.rs` |
| mod の条件 | `lib.rs` の `#[cfg(all(test, feature = "backend-metal", feature = "test-support"))]` | `git grep -n -B1 "mod metal_multi_dispatch_device_tests" -- crates/contract/src/lib.rs` |
| device の要る試験 | 同ファイルの module `device`（`#[cfg(all(target_os = "macos", feature = "native-blocking-wait"))]`） | `git grep -n -A1 "ignore = \"touches the Metal device" -- crates/contract/src/metal_multi_dispatch_device_tests.rs` |
| 共通の控えと照らし | [metal-dispatch-bindings](metal-dispatch-bindings.md) | 同左 |

## 流しの本体と CPU の参照（1/4）

### `run_repeated`

`run_repeated(device, kernel, initial, count)` は次の順で流す。失敗は固定の語の `RunError` で、確保したバッファは成否に関わらず解放する。

| 順 | 手順 | 失敗の語（step） |
| -- | ---- | ---------------- |
| 1 | `count` が 0 なら確保の前に断る（段 `repeat`） | `check` / `zero-count` |
| 2 | `compute()` を取る | `compute` / `no-compute` |
| 3 | `create_pipeline` を 1 回だけ呼ぶ | `pipeline` |
| 4 | バッファを 1 つ確保して `initial` を書き込む | `allocate`・`upload` |
| 5 | `dispatch_ex` を `count` 回記録する。束縛は slot 0 の 1 つ（`offset` 0）、定数・起動の形は毎回同じ | `dispatch` |
| 6 | `submit` を 1 回呼び、`wait_blocking` で待ち、`poll` が `Complete` を返すことを確かめる | `submit`・`wait`・`poll` / `not-complete` |
| 7 | バッファ全体を読み、長さを照らして返す | `download` / `length-mismatch` |

### カーネル・入力・参照・判定

- カーネル: `kernel` が 1 つの MSL。束縛 slot 0 は `device float*`、定数 slot 1 は要素数の `uint`。添字が要素数以上なら何もせず、それ以外は `x[i] += 1.0f`
- 入力: 要素数 64、`x[i] = i`。起動は threadgroup 1 つ・スレッド 64
- 参照: `count` 回の後の `x[i] = i + count`。`count` が 0 は `EmptyScale`、`2^24 - 64` を超える値は `SizeOverflow`
- 判定: `stage_verdict`（`compare_f32`・`T1`）で比べ、参照が作れなければ `Mismatch`
- 期待する記録の列: `count` 件の `ExpectedDispatch`（束縛 1・定数は slot 1 に要素数）。確保は 1 件で、使い回す数は `count - 1`

### 単体試験

| 試験 | 断言 |
| ---- | ---- |
| `dispatch_flow::pure_tests::the_same_kernel_is_recorded_n_times_in_one_submit` | N = 1・8 で出力が各要素 + N、`CallProbe::finish` が `Match`、解放していないバッファ 0・dispatch N・投入 1。2 回目のパイプラインの作成を失敗させても成功する |
| `dispatch_flow::pure_tests::the_repeated_run_rejects_zero_and_frees_on_every_failure` | 0 回は確保の前に断る。手順ごとの失敗で上の語が返り、解放していないバッファは 0 |
| `multi_dispatch_test_shared::pure_tests`・`metal_multi_dispatch_device_tests::pure_tests` | 参照・回数の検査・判定・期待する記録の列・使い回す数・起動の形（共通の module）と、MSL の入口が 1 つ（Metal の module） |

## N=1 と N=8 の device の要る試験（2/4）

module `device` の `#[ignore = "touches the Metal device; run only in a dedicated device session"]` 付きの試験 2 本。feature の組は `backend-metal,native-blocking-wait,test-support`。`CallProbe` で包んだ device に `run_repeated` を流し、判定は core の試験の枠（`judge_and_export`）で行う。組み合わせの環境変数が無いときも失敗になる。

| 試験 | N | 断言 |
| ---- | -- | ---- |
| `one_dispatch_in_one_submit_matches_reference` | 1 | 出力が参照 `i + N` と一致（`stage_verdict`）。`CallProbe::finish` が `Match` |
| `eight_dispatches_in_one_submit_match_reference` | 8 | 同上 |

`CallProbe::finish` が照らすもの。

- dispatch が N 件で、各件の束縛は 1 つ・定数は slot 1 に要素数
- どの記録もその後に投入がある。記録と投入の間に確保が無い
- 確保は 1 件（使い回す数は N − 1）で、ほかに確保が無い

投入の数は `finish` の要約の行 `calls … submits=` に出る。失敗の出力は固定の語と種類だけで、値とハンドルの識別子を出さない。受ける環境変数は試験の枠の分だけ（`FANDHE_SILICON_TEST_MACHINE_COMBINATION`・`FANDHE_SILICON_TEST_RECORD_DIR`）。

## N を増やす device の要る試験（3/4）

module `device` の `#[ignore = "touches the Metal device; run only in a dedicated device session"]` 付きの試験 `dispatch_count_grows_in_one_submit_until_first_failure`。feature の組は `backend-metal,native-blocking-wait,test-support`。device を 1 つ作り、定数 `COUNTS`（1・8・64・512・4,096・32,768・262,144）の順に `run_repeated` を流す。待ちの上限は `WAIT` のまま。判定は core の試験の枠（`judge_and_export`）で行う。

N ごとに標準出力へ 1 行出す。`--nocapture` を付けたときだけ見える。

```text
dispatch-count n=<N> outcome=<match|mismatch|failed:<kind>>
```

`<kind>` は契約のエラーの `error_kind` の種類の語。値とハンドルの識別子は出さない。判定の規則（部品 `scan`）は次のとおり。

- 出力が参照と一致しない N があれば `Mismatch`
- 契約のエラーが返った N は、その行を出して以降の N を流さず `Match` で終える
- N=1・8 は一致が必須で、失敗しても `Mismatch`
- 契約のエラーの語の一覧（`CONTRACT_KINDS`）に無い失敗（流しの本体が作る固定の語・空・未知の語）と、種類が取れない失敗は `Mismatch`
- 全部一致したら `Match`

device に触れない単体試験（`multi_dispatch_test_shared::pure_tests` と `metal_multi_dispatch_device_tests::pure_tests`）。

| 試験 | 断言 |
| ---- | ---- |
| `counts_are_in_order_and_accepted` | `COUNTS` が増える順で、すべて `check_count` を通る。`REQUIRED` は先頭の 2 つ |
| `count_lines_have_the_fixed_shape` | 結果の行の 3 つの形 |
| `run_failure_kind_takes_the_trailing_kind` / `run_failure_kind_reads_the_real_display` | `RunError` の表示の末尾から種類を取り出す |
| `flow_kinds_are_mismatch_and_contract_kinds_are_failed` | 固定の語は `Mismatch`、契約の種類は `Failed` |
| `scan_stops_after_the_first_failure_and_matches` | 失敗の N で止まり `Match`。流した回数と行の数が一致 |
| `scan_mismatch_fails_at_any_count` | 不一致で止まり `Mismatch` |
| `scan_requires_one_and_eight` | N=1・8 の失敗は `Mismatch` |
| `scan_all_match` | 全部一致で行が N の数だけ出て `Match` |
| `observe_output_uses_the_reference` | 参照との一致・不一致の写し |

## 確かめ方

Linux でも流れる、device に触れない試験。

```bash
cargo test -p fandhe-silicon-contract --features backend-metal,native-blocking-wait,test-support \
  --lib -- dispatch_flow multi_dispatch_test_shared::pure_tests metal_multi_dispatch_device_tests::pure_tests
```

macOS 向けの型検査。

```bash
cargo clippy -p fandhe-silicon-contract --target aarch64-apple-darwin \
  --features backend-metal,native-blocking-wait,test-support --lib --tests -- -D warnings
```

device の要る試験は macOS で、専用の device の回にだけ流す。

```bash
cargo test --release -p fandhe-silicon-contract --features backend-metal,native-blocking-wait,test-support \
  --lib metal_multi_dispatch_device_tests::device -- --ignored
```

N を増やす device の要る試験の標準出力の行を見るコマンド（device の要る試験の実行）。

```bash
cargo test --release -p fandhe-silicon-contract --features backend-metal,native-blocking-wait,test-support \
  --lib metal_multi_dispatch_device_tests::device::dispatch_count -- --ignored --nocapture
```

## 完了の条件の確かめ（4/4）

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-637。ポインタのみ）。

時点のコミット: `1928182c`

| # | 確かめ | コマンド | 結果 |
| - | ------ | -------- | ---- |
| 1 | device の要る試験の名前と宣言の数 | `git grep -n 'fn <名前>' 1928182c -- crates/contract/src/metal_multi_dispatch_device_tests.rs`、`grep -cE '^\s*#\[ignore' crates/contract/src/metal_multi_dispatch_device_tests.rs` | `one_dispatch_in_one_submit_matches_reference`・`eight_dispatches_in_one_submit_match_reference`・`dispatch_count_grows_in_one_submit_until_first_failure` の 3 本が引け、行頭の `#[ignore` は 3 件（`--ignored` は付けていない） |
| 2 | device に触れない試験 | `cargo test -p fandhe-silicon-contract --features backend-metal,native-blocking-wait,test-support --lib -- dispatch_flow multi_dispatch_test_shared::pure_tests metal_multi_dispatch_device_tests::pure_tests` | 48 passed; 0 failed、終了コード 0（`dispatch_flow` の `the_same_kernel_is_recorded_n_times_in_one_submit`・`the_repeated_run_rejects_zero_and_frees_on_every_failure` と `pure_tests` を含む） |
| 3 | 型検査と lint | `cargo clippy -p fandhe-silicon-contract --all-targets --all-features -- -D warnings`、`cargo clippy -p fandhe-silicon-contract --target aarch64-apple-darwin --features backend-metal,native-blocking-wait,test-support --lib --tests -- -D warnings` | 2 本とも終了コード 0 |
| 4 | 依存 | `make deps-check`、1/4・2/4・3/4 のマージの各 squash（`7624425e`・`c44ae915`・`b40f25f7`）で `git diff --stat <squash>^ <squash> -- Cargo.lock deps-approved.toml crates/contract/Cargo.toml` | 終了コード 0、3 つとも差分 0 行 |
| 5 | unsafe | 3 つの squash それぞれで `git diff -U0 <squash>^ <squash> -- crates` の追加・削除行のうち `unsafe` を含む行の数、`cargo test -p fandhe-silicon-contract --all-features --test backend_metal_unsafe_count` | 3 つとも 0 行、試験は 1 passed |
| 6 | CI | `gh run view 48006170465 --json conclusion,headSha`（3/4 のマージの後の main の push の run）、`git merge-base --is-ancestor b40f25f7 8dfdbf43` | conclusion `success`、headSha `8dfdbf43becb4967b47a23dfb89a11397b9f68cb`、3/4 の squash は祖先 |

(2) と (5) の試験の出力（`running` と `test result:` の行）。

```text
running 48 tests
test result: ok. 48 passed; 0 failed; 0 ignored; 0 measured; 446 filtered out; finished in 0.02s
running 1 test
test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.10s
```
