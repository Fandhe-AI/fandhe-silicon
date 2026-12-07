# Metal の `create_pipeline_checked` の経路の 17 ケースと -0.0 の追加入力（TASK-978）の所在と本リポの現状

TASK-978 の作業のうち、確保のバイト数の合計と誤差を数える純粋な部品と device の要る試験の所在と、本リポで観測できる事実を置く。
spec の本文は転記しない（[spec-confidentiality](../.claude/rules/spec-confidentiality.md)）。

## 記録の所在

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-978。ポインタのみ）。内容・理由・経緯は本書に置かない。

## 所在

| 項目 | 事実 | 確かめ方 |
| ---- | ---- | -------- |
| ファイル | `crates/contract/src/metal_options_parity_device_tests.rs`（契約の crate の単体試験のビルドの中の module） | ファイルの有無 |
| module の有効条件 | 単体試験のビルドの `backend-metal`・`test-support` の feature の組（`crates/contract/src/lib.rs`）。純粋な部品と `pure_tests` は OS を問わず流れる | `lib.rs` の `cfg` |
| device の部分 | `device` module は macOS で `native-blocking-wait` を有効にしたビルドだけ。device に触れる試験は `#[ignore = "touches the Metal device; run only in a dedicated device session"]` 付き | 同ファイルの `#[ignore` |

## 純粋な部品（1/3）

device に触らない部品（すべて `pub(crate)`）:

| 部品 | 動き |
| ---- | ---- |
| `ELEMENT_BYTES` | 宣言のバッファ 1 要素のバイト数。4 |
| `declared_buffer_bytes` | `plan` の宣言のうち定数の slot を除く各宣言の（shape の積）×`ELEMENT_BYTES` の和。積・乗算・加算があふれたら `PartError::SizeOverflow` |
| `ErrorStats` | 比べた組の数・ビットの食い違いの数・有限どうしの最大絶対誤差・最大相対誤差 |
| `error_stats` | 同じ型の 2 つの出力を組ごとに比べる。f32 は両方 NaN なら payload を問わず食い違いに数えない。Top-k はスロットとスコアのビット列で比べる。長さまたは型が違えば `LengthMismatch`。相対誤差は参照が 0 で絶対誤差が正なら無限大 |
| `additional_case_input` | 追加の Top-k の入力を、-0.0 のビットを保ったまま `CaseInput::TopK` へ写す |
| `errors_line`・`alloc_line`・`max_alloc_line` | `errors case=… compared=… bit_mismatch=… max_abs=… max_rel=…`・`alloc case=… bytes=…`・`alloc max_bytes=…` の行 |

device に触らない試験（`pure_tests`）:

| 試験 | 確かめる値 |
| ---- | ---------- |
| `declared_buffer_bytes_match_the_input_and_peak_at_22604` | 17 ケースの合計が入力から別に数えた値と同じ。`g-10` は 12、`g-01` は 36、`e-2` は 296、`e-3` は 192、`e-4` は 132、`g-12` と `e-1` は 22604。最大は 22604。追加入力 4 件は 28・52・32・52 |
| `declared_buffer_bytes_reports_overflow` | 積・乗算・加算のあふれが `SizeOverflow` |
| `error_stats_count_bit_mismatches_and_finite_errors` | 同じ出力は食い違い 0・誤差 0。+0.0 と -0.0 は食い違い 1・絶対誤差 0。payload の違う NaN は f32 では食い違いなし。参照 1.0・実測 1.5 は絶対 0.5・相対 0.5。参照 0.0・実測 1.0 は絶対 1・相対無限大。長さ違い・型違いは `LengthMismatch`。Top-k はスロット違い・スコアのビット違いが食い違い |
| `additional_case_input_keeps_scores_k_and_signed_zero` | 4 入力の名前と並び、スコアのビット列と k が元と同じ、-0.0 が -0.0 のまま、`plan` が `Kernel::Topk` で通る |
| `errors_and_alloc_lines_have_fixed_shapes` | 3 種の行の固定の文字列（0 は `0e0`） |

## device の要る試験（2/3）

`device::checked` module は macOS で `native-blocking-wait` と `artifact-inspection` を有効にしたビルドだけに入る。
試験は `#[ignore = "touches the Metal device; run only in a dedicated device session"]` 付きで、本体の上限は 600 秒、1 回の投入の完了の待ちは 60 秒。

| 試験 | 呼ぶ口 | 出す行の形 | `Match` の条件 |
| ---- | ------ | ---------- | -------------- |
| `safe_msl_checked_runs_the_17_cases_with_zero_error` | `create_pipeline_checked`（`MslWithOptions`・`Safe`）・`dispatch_checked`・`submit`・`wait_blocking`・`poll`・`download_blocking` | `output case=<名前> len=<数> sha256=<64 桁> bytes=<16 進>`・`errors case=<名前> compared=<数> bit_mismatch=<数> max_abs=<数> max_rel=<数>`・`alloc case=<名前> bytes=<数>`・`alloc max_bytes=<数>`・`cases matched=<数>/<数>`。失敗したケースは `case=<名前> <エラー>` | 17 ケースすべてで CPU の参照との `compare` が一致し、誤差の 3 つの値（`bit_mismatch`・`max_abs`・`max_rel`）がすべて 0 |
| `safe_msl_checked_orders_signed_zero_topk_inputs` | 同上 | `output case=<名前> …`・`cases matched=<数>/<数>`。失敗した入力は `case=<名前> <エラー>` | 追加の Top-k の入力 4 件すべてで、期待の並びとの `compare` が一致し、出力のバイト列が期待と同じ |

17 ケースを流す関数 `run_17_strict(device, route)` は `Verdict` を返す。
ケースごとに、出力の行・誤差の行・確保の行の順に出し、全ケースの後に確保の最大の行と一致した数の行を出す。
流せなかったケース・参照が作れなかったケース・誤差を数えられなかったケースは、エラーの行を出して一致に数えない。

## 完了の条件の確かめ（3/3）

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-978。ポインタのみ）。

時点のコミット: `70e0edd8`。`c205da94`・`70e0edd8` は 1/3・2/3 の squash のコミット。

| # | 確かめる項目 | 受ける試験・ファイル | 方法 | 結果 |
| - | ------------ | -------------------- | ---- | ---- |
| (1) | 部品と試験の名前 | `crates/contract/src/metal_options_parity_device_tests.rs` | `git grep -n` を `70e0edd8` に当てて名前を引く | 出力 (1) |
| (2) | `mod` の行 | `crates/contract/src/lib.rs` | `git grep -n -F` | 出力 (2) |
| (3) | 行頭の `#[test]`・`#[ignore` の数と足した分の差 | 同ファイル | `git show` と `grep -c` を 3 点のコミットに当てる | 出力 (3) |
| (4) | `#[ignore]` の文言 | 同ファイル | `grep -n` と `grep -c -F` | 出力 (4) |
| (5) | device に触らない試験 | 同ファイルの `pure_tests` | `cargo test` の実行（作業木） | 出力 (5) |
| (6) | CI | 2/3 のマージのコミットを祖先に持つ main の push の run | `gh run` | 出力 (6) |

出力 (1):

```text
$ git grep -n -E 'const ELEMENT_BYTES|fn (declared_buffer_bytes|error_stats|additional_case_input|errors_line|alloc_line|max_alloc_line|run_17_strict|safe_msl_checked_runs_the_17_cases_with_zero_error|safe_msl_checked_orders_signed_zero_topk_inputs)\(|struct ErrorStats' 70e0edd8 -- crates/contract/src/metal_options_parity_device_tests.rs
70e0edd8:crates/contract/src/metal_options_parity_device_tests.rs:402:pub(crate) const ELEMENT_BYTES: u64 = 4;
70e0edd8:crates/contract/src/metal_options_parity_device_tests.rs:405:pub(crate) fn declared_buffer_bytes(plan: &Plan) -> Result<u64, PartError> {
70e0edd8:crates/contract/src/metal_options_parity_device_tests.rs:423:pub(crate) struct ErrorStats {
70e0edd8:crates/contract/src/metal_options_parity_device_tests.rs:454:pub(crate) fn error_stats(
70e0edd8:crates/contract/src/metal_options_parity_device_tests.rs:497:pub(crate) fn additional_case_input(
70e0edd8:crates/contract/src/metal_options_parity_device_tests.rs:507:pub(crate) fn errors_line(case: &str, stats: &ErrorStats) -> String {
70e0edd8:crates/contract/src/metal_options_parity_device_tests.rs:515:pub(crate) fn alloc_line(case: &str, bytes: u64) -> String {
70e0edd8:crates/contract/src/metal_options_parity_device_tests.rs:520:pub(crate) fn max_alloc_line(bytes: u64) -> String {
70e0edd8:crates/contract/src/metal_options_parity_device_tests.rs:1603:        pub(super) fn run_17_strict(device: &dyn Device, route: &Route) -> Verdict {
70e0edd8:crates/contract/src/metal_options_parity_device_tests.rs:1658:        fn safe_msl_checked_runs_the_17_cases_with_zero_error() {
70e0edd8:crates/contract/src/metal_options_parity_device_tests.rs:1681:        fn safe_msl_checked_orders_signed_zero_topk_inputs() {
```

出力 (2):

```text
$ git grep -n -F 'mod metal_options_parity_device_tests;' 70e0edd8 -- crates/contract/src/lib.rs
70e0edd8:crates/contract/src/lib.rs:98:mod metal_options_parity_device_tests;
```

出力 (3):

```text
$ git show c205da94^:crates/contract/src/metal_options_parity_device_tests.rs | grep -c '^[[:space:]]*#\[test\]'
13
$ git show c205da94^:crates/contract/src/metal_options_parity_device_tests.rs | grep -c '^[[:space:]]*#\[ignore'
3
$ git show c205da94:crates/contract/src/metal_options_parity_device_tests.rs | grep -c '^[[:space:]]*#\[test\]'
18
$ git show c205da94:crates/contract/src/metal_options_parity_device_tests.rs | grep -c '^[[:space:]]*#\[ignore'
3
$ git show 70e0edd8:crates/contract/src/metal_options_parity_device_tests.rs | grep -c '^[[:space:]]*#\[test\]'
20
$ git show 70e0edd8:crates/contract/src/metal_options_parity_device_tests.rs | grep -c '^[[:space:]]*#\[ignore'
5
```

`#[test]` は 13 → 18（1/3 の 5 本）→ 20（2/3 の 2 本）、`#[ignore` は 3 → 3 → 5。

出力 (4):

```text
$ git show 70e0edd8:crates/contract/src/metal_options_parity_device_tests.rs | grep -n 'ignore = '
1362:    #[ignore = "touches the Metal device; run only in a dedicated device session"]
1564:        #[ignore = "touches the Metal device; run only in a dedicated device session"]
1576:        #[ignore = "touches the Metal device; run only in a dedicated device session"]
1657:        #[ignore = "touches the Metal device; run only in a dedicated device session"]
1680:        #[ignore = "touches the Metal device; run only in a dedicated device session"]
$ git show 70e0edd8:crates/contract/src/metal_options_parity_device_tests.rs | grep -c -F '#[ignore = "touches the Metal device; run only in a dedicated device session"]'
5
```

出力 (5):

```text
$ cargo test -p fandhe-silicon-contract --features backend-metal,test-support --lib metal_options_parity_device_tests 2>&1 | grep -E '^(running|test result:)'
running 15 tests
test result: ok. 15 passed; 0 failed; 0 ignored; 0 measured; 401 filtered out; finished in 0.00s
```

出力 (6):

```text
$ git merge-base --is-ancestor 70e0edd8 9020f5da20d709a984a3a3d46b370deb5df08235; echo $?
0
$ gh run list --branch main --event push --commit 9020f5da20d709a984a3a3d46b370deb5df08235 --workflow ci.yml --json databaseId --jq '.[].databaseId'
47808316062
$ gh run view 47808316062 --json conclusion,headSha,jobs --jq '.conclusion, .headSha, (.jobs[]|select(.name|test("^make (verify|deny)"))|"\(.name): \(.conclusion)")'
success
9020f5da20d709a984a3a3d46b370deb5df08235
make verify (fmt + clippy + test): success
make deny (cargo-deny): success
make verify + build-profiles (macos-latest): success
$ gh run view 47808316062 --job 146592327642 --log | grep -oE 'metal_options_parity_device_tests::[a-z_:0-9]+ \.\.\. (ok|ignored)' | sort -u | wc -l
20
$ gh run view 47808316062 --job 146592327642 --log | grep -oE 'metal_options_parity_device_tests::[a-z_:0-9]+ \.\.\. ignored' | sort -u | wc -l
5
$ gh run view 47808316062 --job 146592327642 --log | grep -oE 'metal_options_parity_device_tests::[a-z_:0-9:]*(declared_buffer_bytes_match_the_input_and_peak_at_22604|declared_buffer_bytes_reports_overflow|error_stats_count_bit_mismatches_and_finite_errors|additional_case_input_keeps_scores_k_and_signed_zero|errors_and_alloc_lines_have_fixed_shapes|safe_msl_checked_runs_the_17_cases_with_zero_error|safe_msl_checked_orders_signed_zero_topk_inputs) \.\.\. (ok|ignored)' | sort -u
metal_options_parity_device_tests::device::checked::safe_msl_checked_orders_signed_zero_topk_inputs ... ignored
metal_options_parity_device_tests::device::checked::safe_msl_checked_runs_the_17_cases_with_zero_error ... ignored
metal_options_parity_device_tests::pure_tests::additional_case_input_keeps_scores_k_and_signed_zero ... ok
metal_options_parity_device_tests::pure_tests::declared_buffer_bytes_match_the_input_and_peak_at_22604 ... ok
metal_options_parity_device_tests::pure_tests::declared_buffer_bytes_reports_overflow ... ok
metal_options_parity_device_tests::pure_tests::error_stats_count_bit_mismatches_and_finite_errors ... ok
metal_options_parity_device_tests::pure_tests::errors_and_alloc_lines_have_fixed_shapes ... ok
$ gh run view 47808316062 --job 146591985808 --log | grep -oE 'metal_options_parity_device_tests::[a-z_:0-9]+ \.\.\. (ok|ignored)' | sort -u | wc -l
15
```

run 47808316062 は 2/3 の squash `70e0edd8` を祖先に持つ main の push の run。macOS の job の `ignored` の 5 本のうち 2 本が 2/3 の device の要る試験で、Linux の job には `device` module が入らず 15 本がすべて `ok`。device の要る試験は流していない。

## 確かめ方

```text
$ cargo test -p fandhe-silicon-contract --features backend-metal,test-support --lib metal_options_parity_device_tests
test result: ok. 15 passed; 0 failed; 0 ignored; 0 measured
```
