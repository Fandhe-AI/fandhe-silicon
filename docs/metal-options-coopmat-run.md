# Metal の協調行列の GEMM の MSL を `MslWithOptions`（`Safe`）の公開の口で流す試験（TASK-984）の所在と本リポの現状

TASK-984 の作業のうち、device に触らない部品と device の要る試験の所在と、本リポで観測できる事実を置く。
spec の本文は転記しない（[spec-confidentiality](../.claude/rules/spec-confidentiality.md)）。

## 記録の所在

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-984。ポインタのみ）。内容・理由・経緯は本書に置かない。

## 所在

| 項目 | 事実 | 確かめ方 |
| ---- | ---- | -------- |
| ファイル | `crates/contract/src/metal_options_coopmat_device_tests.rs`（契約の crate の単体試験のビルドの中の module） | ファイルの有無 |
| module の有効条件 | 単体試験のビルドの `backend-metal`・`test-support` の feature の組（`crates/contract/src/lib.rs`）。部品と `pure_tests` は OS を問わず流れる | `lib.rs` の `cfg` |
| device の部分 | `device` module は macOS で `native-blocking-wait` を有効にしたビルドだけ（`artifact-inspection` は要らない）。device に触れる試験は `#[ignore = "touches the Metal device; run only in a dedicated device session"]` 付き | 同ファイルの `#[ignore` |

## 純粋な部品（1/4）

device に触らない部品（`PartError`・`Launch` だけ `pub(crate)`、ほかは module の中に閉じる）:

| 部品 | 動き |
| ---- | ---- |
| `COOPMAT_ENTRY` | 入口名 `coopmat_gemm_f32` |
| `COOPMAT_GEMM_MSL` | 8×8 のタイルを 1 つの simdgroup が受け持ち、`k` を 8 ずつ進めて `simdgroup_multiply_accumulate` で積和する MSL。引数は A・B・C の buffer（0〜2）と `Dims { m, k, n }` の定数（buffer 3）。形は 8 の倍数に限る |
| `pad8` | 8 の倍数へ切り上げる。あふれたら `PartError::SizeOverflow` |
| `pad_matrix`・`unpad_matrix` | 行優先の行列を右と下を 0 で埋めた形へ写す／詰めた行列から先頭の `rows`×`cols` を取り出す。長さ違い・詰めた寸法が元より小さいときは `LengthMismatch`、積のあふれは `SizeOverflow` |
| `Launch`・`launch(m, k, n)` | グリッド `[pad8(n)/8, pad8(m)/8, 1]`、threadgroup `[32, 1, 1]`。`k` を含む各寸法のあふれは `SizeOverflow` |
| `declared(m, k, n)` | slot 0・1・2 は `F32`、shape `[m', k']`・`[k', n']`・`[m', n']`、stride `[列数, 1]`。slot 3 は `U32`・shape `[3]`・stride `[1]`。alignment はすべて 4。`layout` は slot の並び `[0, 1, 2, 3]` |
| `dims_bytes` | `[m', k', n']` の `u32` のネイティブエンディアンの 12 バイト |
| `Input`・`result_line`・`matched_line` | 入力の種類（`first`・`special`）と、出力の行の組み立て（行の形は次の節） |
| `PartError` の文言 | `size exceeds the supported range`・`sequence length does not match` |

device に触らない試験（`pure_tests`）:

| 試験 | 確かめる値 |
| ---- | ---------- |
| `pad8_rounds_up_to_multiples_of_eight` | 0→0・1→8・8→8・9→16・37→40・41→48・53→56。`usize::MAX` は `SizeOverflow` |
| `pad_then_unpad_restores_each_matrix_and_zero_fills_the_padding` | `GemmGateRow::ALL` の 5 行の A・B・C の形で、詰めた部分が 0 で、取り出すと元に戻る |
| `pad_and_unpad_reject_mismatched_lengths_and_inverted_extents` | 長さ違い・詰めた寸法が小さいときに `LengthMismatch` |
| `launch_covers_each_row_with_one_simdgroup_per_tile` | sq512 は `[64,64,1]`・sq2048 は `[256,256,1]`・sq4096 は `[512,512,1]`・rect4096x1024x4096 は `[128,512,1]`・odd37x41x53 は `[6,5,1]`。threadgroup は `[32,1,1]`。各寸法のあふれは `SizeOverflow` |
| `declared_uses_padded_extents_and_dims_bytes_carry_them` | 5 行で宣言の slot・dtype・shape・stride・alignment と、`dims_bytes` の 3 語が詰めた寸法。odd37x41x53 は A `[40,56]`・B `[56,48]`・C `[40,48]` |
| `msl_declares_the_entry_once_and_uses_the_matrix_multiply` | 入口の宣言が 1 回で、`simdgroup_multiply_accumulate` を含む |
| `lines_have_fixed_text` | 結果の行・一致の数の行・`PartError` の文言の固定の文字列 |
| `msl_matches_the_one_in_the_metallib_route_tests` | `backend_metal.rs` の `COOPMAT_GEMM_MSL` のリテラルから空白と継ぎ目を除いた文字列が、この module の定数と同じ |

## device の要る試験（2/4）

`device` module の各試験は、`MetalDeviceProvider::request`（`BackendKind::Metal`・`Profile::ComputeOnly`・`DeviceOwnership::ProductIndependent`）で device を 1 つ取る。
本体の上限は 900 秒（別スレッドで流し、超えたら失敗）、1 回の投入の完了の待ちは 120 秒。
`limits().max_buffer_bytes` が 4096×4096×4 バイト未満なら、`max_buffer_bytes=<数> required=<数>` を出して失敗する。

| 試験 | 行 | m・n・k | 詰めた m'・k'・n' | グリッド |
| ---- | -- | ------- | ----------------- | -------- |
| `coopmat_gemm_from_msl_with_safe_math_matches_the_cpu_reference_for_sq512` | sq512 | 512・512・512 | 512・512・512 | `[64,64,1]` |
| `coopmat_gemm_from_msl_with_safe_math_matches_the_cpu_reference_for_sq2048` | sq2048 | 2048・2048・2048 | 2048・2048・2048 | `[256,256,1]` |
| `coopmat_gemm_from_msl_with_safe_math_matches_the_cpu_reference_for_sq4096` | sq4096 | 4096・4096・4096 | 4096・4096・4096 | `[512,512,1]` |
| `coopmat_gemm_from_msl_with_safe_math_matches_the_cpu_reference_for_rect4096x1024x4096` | rect4096x1024x4096 | m 4096・n 1024・k 4096 | 4096・4096・1024 | `[128,512,1]` |
| `coopmat_gemm_from_msl_with_safe_math_matches_the_cpu_reference_for_odd37x41x53` | odd37x41x53 | m 37・n 41・k 53 | 40・56・48 | `[6,5,1]` |

各試験は 2 つの入力を流す。

| 入力 | 組み方 | 参照 |
| ---- | ------ | ---- |
| `first` | `generate_f32(row)` を `to_binary16` し、`widen_binary16_slice` で A・B にする | `reference_for(row, GemmInputDtype::F16Acc, ..)` |
| `special` | `first` の A の `r × k`（r は 0〜4）の位置に `NaN`・`+Inf`・`-Inf`・`+0.0`・`-0.0` を置く | `reference_gemm_f32`。参照に `Nan`・`PosInf`・`NegInf` の分類が 1 つ以上あることを確かめる |

1 入力の手順:

1. 宣言・起動の形・定数のバイト列を作る
2. `create_pipeline_checked`（`MslWithOptions { source: COOPMAT_GEMM_MSL, entry_point: COOPMAT_ENTRY, math_mode: MslMathMode::Safe }`・`BindingLayout::new([0, 1, 2, 3])`・宣言）
3. A・B を詰めて確保して `upload`、C を確保
4. `dispatch_checked`（束縛 slot 0〜2・定数 slot 3・宣言・グリッドと threadgroup・threadgroup メモリなし）、`submit`、`wait_blocking`、`poll` が `Complete`
5. `download_blocking` して詰め物を外し、`compare_f32_with_special_values(reference, actual, T1)` で比べる

確保したバッファは成否に関わらず `free` する。

出す行の形:

| 行 | 内容 |
| -- | ---- |
| `coopmat case=<行>/<first\|special> compared=<数> mismatch=<数> sha256=<64 桁>` | `mismatch` は閾値を超えた数と特殊値の食い違いの数の和。`sha256` は詰め物を外した出力の f32 のネイティブエンディアンのバイト列から |
| `coopmat case=<行>/<入力> first_mismatch=<位置> reference=<値> actual=<値>` | 外れた要素があるときだけ |
| `coopmat case=<行>/<入力> run failed: step=<手順> kind=<種類>` | 流せなかったとき。種類は契約のエラーを写した固定の文字列。このあと試験は失敗する |
| `cases matched=<数>/2` | 各試験の最後。2 入力とも外れた要素が 0 のときに通る |

出力のバイト列（16 進）は出さない。

## 既存の試験との当て先

17 ケースを同じ口で流す試験は次の 2 本で、本書の試験とは別のファイルにある。

| 試験 | ファイル | 備考 |
| ---- | -------- | ---- |
| `safe_msl_and_the_precompiled_library_give_identical_bits_via_create_pipeline_checked` | `crates/contract/src/metal_options_parity_device_tests.rs`（`device::precompiled`） | feature `artifact-inspection` を要る |
| `safe_msl_checked_runs_the_17_cases_with_zero_error` | 同ファイル（`device::checked`） | 同上 |

`crates/contract/src/backend_metal.rs` の `parity_coopmat` の MSL の定数は、`msl_matches_the_one_in_the_metallib_route_tests` が本書の定数と同じであることを照らす相手。

## 完了の条件の確かめ（4/4）

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-984。ポインタのみ）。

時点のコミット: `f68a48e0`。`ccb4f49b`・`51e1834a`・`f68a48e0` は 1/4・2/4・3/4 の squash のコミット（#21983・#21992・#21993）。`docs/spec` の gitlink は `c4ee3ed8`。

| # | 確かめる項目 | 受ける試験・ファイル | 方法 | 結果 |
| - | ------------ | -------------------- | ---- | ---- |
| (1) | 部品と試験の名前 | `crates/contract/src/metal_options_coopmat_device_tests.rs` | `git grep -n` を `f68a48e0` に当てて名前を引く | 出力 (1) |
| (2) | `mod` の行 | `crates/contract/src/lib.rs` | `git grep -n -F` | 出力 (2) |
| (3) | 行頭の `#[test]`・`#[ignore` の数と足した分の差 | 同ファイル | `git ls-tree`・`git show` と `grep -c` を 4 点のコミットに当てる | 出力 (3) |
| (4) | `#[ignore]` の文言 | 同ファイル | `grep -n` と `grep -c -F` | 出力 (4) |
| (5) | 17 ケースを同じ口で流す既存の 2 本 | `crates/contract/src/metal_options_parity_device_tests.rs` | `git grep -n` | 出力 (5) |
| (6) | device に触らない試験 | 同ファイルの `pure_tests` | `cargo test` の実行（作業木） | 出力 (6) |
| (7) | 各段の変更ファイルと依存・`unsafe` の差 | 1/4・2/4・3/4 の squash | `git diff` を各 squash 自身に当てる | 出力 (7) |
| (8) | CI | 3/4 の squash を head に持つ main の push の run | `git merge-base`・`gh run` | 出力 (8) |

出力 (1):

```text
$ git grep -n -E 'const (COOPMAT_ENTRY|COOPMAT_GEMM_MSL)|fn (pad8|pad_matrix|unpad_matrix|launch|declared|dims_bytes|result_line|matched_line|pad8_rounds_up_to_multiples_of_eight|pad_then_unpad_restores_each_matrix_and_zero_fills_the_padding|pad_and_unpad_reject_mismatched_lengths_and_inverted_extents|launch_covers_each_row_with_one_simdgroup_per_tile|declared_uses_padded_extents_and_dims_bytes_carry_them|msl_declares_the_entry_once_and_uses_the_matrix_multiply|lines_have_fixed_text|msl_matches_the_one_in_the_metallib_route_tests|coopmat_gemm_from_msl_with_safe_math_matches_the_cpu_reference_for_[a-z0-9]+)\(|(struct Launch|enum (PartError|Input))' f68a48e0 -- crates/contract/src/metal_options_coopmat_device_tests.rs
f68a48e0:crates/contract/src/metal_options_coopmat_device_tests.rs:13:const COOPMAT_ENTRY: &str = "coopmat_gemm_f32";
f68a48e0:crates/contract/src/metal_options_coopmat_device_tests.rs:16:const COOPMAT_GEMM_MSL: &str = "#include <metal_stdlib>\n\
f68a48e0:crates/contract/src/metal_options_coopmat_device_tests.rs:47:pub(crate) enum PartError {
f68a48e0:crates/contract/src/metal_options_coopmat_device_tests.rs:65:fn pad8(x: usize) -> Result<usize, PartError> {
f68a48e0:crates/contract/src/metal_options_coopmat_device_tests.rs:72:fn pad_matrix(
f68a48e0:crates/contract/src/metal_options_coopmat_device_tests.rs:95:fn unpad_matrix(
f68a48e0:crates/contract/src/metal_options_coopmat_device_tests.rs:115:pub(crate) struct Launch {
f68a48e0:crates/contract/src/metal_options_coopmat_device_tests.rs:133:fn launch(m: usize, k: usize, n: usize) -> Result<Launch, PartError> {
f68a48e0:crates/contract/src/metal_options_coopmat_device_tests.rs:192:fn declared(m: usize, k: usize, n: usize) -> Result<Declared, PartError> {
f68a48e0:crates/contract/src/metal_options_coopmat_device_tests.rs:205:fn dims_bytes(m: usize, k: usize, n: usize) -> Result<Vec<u8>, PartError> {
f68a48e0:crates/contract/src/metal_options_coopmat_device_tests.rs:212:enum Input {
f68a48e0:crates/contract/src/metal_options_coopmat_device_tests.rs:231:fn result_line(
f68a48e0:crates/contract/src/metal_options_coopmat_device_tests.rs:247:fn matched_line(matched: usize, total: usize) -> String {
f68a48e0:crates/contract/src/metal_options_coopmat_device_tests.rs:267:    fn pad8_rounds_up_to_multiples_of_eight() {
f68a48e0:crates/contract/src/metal_options_coopmat_device_tests.rs:284:    fn pad_then_unpad_restores_each_matrix_and_zero_fills_the_padding() {
f68a48e0:crates/contract/src/metal_options_coopmat_device_tests.rs:305:    fn pad_and_unpad_reject_mismatched_lengths_and_inverted_extents() {
f68a48e0:crates/contract/src/metal_options_coopmat_device_tests.rs:325:    fn launch_covers_each_row_with_one_simdgroup_per_tile() {
f68a48e0:crates/contract/src/metal_options_coopmat_device_tests.rs:341:    fn declared_uses_padded_extents_and_dims_bytes_carry_them() {
f68a48e0:crates/contract/src/metal_options_coopmat_device_tests.rs:386:    fn msl_declares_the_entry_once_and_uses_the_matrix_multiply() {
f68a48e0:crates/contract/src/metal_options_coopmat_device_tests.rs:394:    fn lines_have_fixed_text() {
f68a48e0:crates/contract/src/metal_options_coopmat_device_tests.rs:425:    fn msl_matches_the_one_in_the_metallib_route_tests() {
f68a48e0:crates/contract/src/metal_options_coopmat_device_tests.rs:811:    fn coopmat_gemm_from_msl_with_safe_math_matches_the_cpu_reference_for_sq512() {
f68a48e0:crates/contract/src/metal_options_coopmat_device_tests.rs:818:    fn coopmat_gemm_from_msl_with_safe_math_matches_the_cpu_reference_for_sq2048() {
f68a48e0:crates/contract/src/metal_options_coopmat_device_tests.rs:825:    fn coopmat_gemm_from_msl_with_safe_math_matches_the_cpu_reference_for_sq4096() {
f68a48e0:crates/contract/src/metal_options_coopmat_device_tests.rs:832:    fn coopmat_gemm_from_msl_with_safe_math_matches_the_cpu_reference_for_rect4096x1024x4096() {
f68a48e0:crates/contract/src/metal_options_coopmat_device_tests.rs:839:    fn coopmat_gemm_from_msl_with_safe_math_matches_the_cpu_reference_for_odd37x41x53() {
```

出力 (2):

```text
$ git grep -n -F 'mod metal_options_coopmat_device_tests;' f68a48e0 -- crates/contract/src/lib.rs
f68a48e0:crates/contract/src/lib.rs:107:mod metal_options_coopmat_device_tests;
```

出力 (3):

```text
$ git ls-tree ccb4f49b^ crates/contract/src/ | grep -c metal_options_coopmat_device_tests
0
$ git show ccb4f49b:crates/contract/src/metal_options_coopmat_device_tests.rs | grep -c '^[[:space:]]*#\[test\]'
8
$ git show ccb4f49b:crates/contract/src/metal_options_coopmat_device_tests.rs | grep -c '^[[:space:]]*#\[ignore'
0
$ git show 51e1834a:crates/contract/src/metal_options_coopmat_device_tests.rs | grep -c '^[[:space:]]*#\[test\]'
13
$ git show 51e1834a:crates/contract/src/metal_options_coopmat_device_tests.rs | grep -c '^[[:space:]]*#\[ignore'
5
$ git show f68a48e0:crates/contract/src/metal_options_coopmat_device_tests.rs | grep -c '^[[:space:]]*#\[test\]'
13
$ git show f68a48e0:crates/contract/src/metal_options_coopmat_device_tests.rs | grep -c '^[[:space:]]*#\[ignore'
5
```

`#[test]` は 0（ファイルなし）→ 8（1/4 の 8 本）→ 13（2/4 の 5 本）→ 13（3/4 は変えない）、`#[ignore` は 0 → 0 → 5 → 5。

出力 (4):

```text
$ git show f68a48e0:crates/contract/src/metal_options_coopmat_device_tests.rs | grep -n 'ignore = '
810:    #[ignore = "touches the Metal device; run only in a dedicated device session"]
817:    #[ignore = "touches the Metal device; run only in a dedicated device session"]
824:    #[ignore = "touches the Metal device; run only in a dedicated device session"]
831:    #[ignore = "touches the Metal device; run only in a dedicated device session"]
838:    #[ignore = "touches the Metal device; run only in a dedicated device session"]
$ git show f68a48e0:crates/contract/src/metal_options_coopmat_device_tests.rs | grep -c -F '#[ignore = "touches the Metal device; run only in a dedicated device session"]'
5
```

出力 (5):

```text
$ git grep -n -E 'fn (safe_msl_and_the_precompiled_library_give_identical_bits_via_create_pipeline_checked|safe_msl_checked_runs_the_17_cases_with_zero_error)\(|create_pipeline_checked\(' f68a48e0 -- crates/contract/src/metal_options_parity_device_tests.rs crates/contract/src/metal_options_coopmat_device_tests.rs
f68a48e0:crates/contract/src/metal_options_coopmat_device_tests.rs:661:            .create_pipeline_checked(
f68a48e0:crates/contract/src/metal_options_parity_device_tests.rs:1128:            Route::Checked => compute.create_pipeline_checked(input, &layout, &plan.specs()),
f68a48e0:crates/contract/src/metal_options_parity_device_tests.rs:1578:        fn safe_msl_and_the_precompiled_library_give_identical_bits_via_create_pipeline_checked() {
f68a48e0:crates/contract/src/metal_options_parity_device_tests.rs:1681:        fn safe_msl_checked_runs_the_17_cases_with_zero_error() {
```

出力 (6):

```text
$ cargo test -p fandhe-silicon-contract --features backend-metal,test-support --lib metal_options_coopmat_device_tests 2>&1 | grep -E '^(running|test result:)'
running 8 tests
test result: ok. 8 passed; 0 failed; 0 ignored; 0 measured; 540 filtered out; finished in 1.27s
```

出力 (7):

```text
$ git diff --name-only ccb4f49b^ ccb4f49b
crates/contract/src/lib.rs
crates/contract/src/metal_options_coopmat_device_tests.rs
$ git diff --name-only 51e1834a^ 51e1834a
crates/contract/src/metal_options_coopmat_device_tests.rs
$ git diff --name-only f68a48e0^ f68a48e0
CLAUDE.md
README.md
docs/metal-options-coopmat-run.md
$ git diff --stat <各 squash>^ <各 squash> -- Cargo.lock deps-approved.toml   （3 点とも出力なし）
$ git diff -U0 <各 squash>^ <各 squash> -- crates | grep '^+' | grep -v '^+++' | grep -c unsafe
0   （ccb4f49b）
0   （51e1834a）
0   （f68a48e0）
```

出力 (8):

```text
$ git merge-base --is-ancestor f68a48e0 f68a48e0cecc12c819c279a1784aa3eb11d2be8b; echo $?
0
$ gh run list --branch main --event push --commit f68a48e0cecc12c819c279a1784aa3eb11d2be8b --workflow ci.yml --json databaseId,number,headSha,conclusion
[{"conclusion":"success","databaseId":48411495470,"headSha":"f68a48e0cecc12c819c279a1784aa3eb11d2be8b","number":4543}]
$ gh run view 48411495470 --json conclusion,headSha,jobs --jq '.conclusion, .headSha, (.jobs[]|select(.name|test("^make (verify|deny)"))|"\(.name): \(.conclusion)")'
success
f68a48e0cecc12c819c279a1784aa3eb11d2be8b
make verify (fmt + clippy + test): success
make deny (cargo-deny): success
make verify + build-profiles (macos-latest): success
$ gh run view 48411495470 --job 148689980178 --log | grep -oE 'metal_options_coopmat_device_tests::[a-z_:0-9]+ \.\.\. (ok|ignored)' | sort -u
metal_options_coopmat_device_tests::pure_tests::declared_uses_padded_extents_and_dims_bytes_carry_them ... ok
metal_options_coopmat_device_tests::pure_tests::launch_covers_each_row_with_one_simdgroup_per_tile ... ok
metal_options_coopmat_device_tests::pure_tests::lines_have_fixed_text ... ok
metal_options_coopmat_device_tests::pure_tests::msl_declares_the_entry_once_and_uses_the_matrix_multiply ... ok
metal_options_coopmat_device_tests::pure_tests::msl_matches_the_one_in_the_metallib_route_tests ... ok
metal_options_coopmat_device_tests::pure_tests::pad8_rounds_up_to_multiples_of_eight ... ok
metal_options_coopmat_device_tests::pure_tests::pad_and_unpad_reject_mismatched_lengths_and_inverted_extents ... ok
metal_options_coopmat_device_tests::pure_tests::pad_then_unpad_restores_each_matrix_and_zero_fills_the_padding ... ok
$ gh run view 48411495470 --job 148690313491 --log | grep -oE 'metal_options_coopmat_device_tests::[a-z_:0-9]+ \.\.\. (ok|ignored)' | sort -u | wc -l
13
$ gh run view 48411495470 --job 148690313491 --log | grep -oE 'metal_options_coopmat_device_tests::[a-z_:0-9]+ \.\.\. ignored' | sort -u | wc -l
5
$ gh run view 48411495470 --job 148690313491 --log | grep -oE 'metal_options_(parity|coopmat)_device_tests::device::[a-z_:0-9]+ \.\.\. (ok|ignored)' | grep -E 'coopmat_gemm_from_msl|safe_msl_and_the_precompiled_library_give_identical_bits_via_create_pipeline_checked|safe_msl_checked_runs_the_17_cases_with_zero_error'
metal_options_coopmat_device_tests::device::coopmat_gemm_from_msl_with_safe_math_matches_the_cpu_reference_for_odd37x41x53 ... ignored
metal_options_coopmat_device_tests::device::coopmat_gemm_from_msl_with_safe_math_matches_the_cpu_reference_for_rect4096x1024x4096 ... ignored
metal_options_coopmat_device_tests::device::coopmat_gemm_from_msl_with_safe_math_matches_the_cpu_reference_for_sq2048 ... ignored
metal_options_coopmat_device_tests::device::coopmat_gemm_from_msl_with_safe_math_matches_the_cpu_reference_for_sq4096 ... ignored
metal_options_coopmat_device_tests::device::coopmat_gemm_from_msl_with_safe_math_matches_the_cpu_reference_for_sq512 ... ignored
metal_options_parity_device_tests::device::checked::safe_msl_checked_runs_the_17_cases_with_zero_error ... ignored
metal_options_parity_device_tests::device::precompiled::safe_msl_and_the_precompiled_library_give_identical_bits_via_create_pipeline_checked ... ignored
```

run 48411495470（run number 4543）は 3/4 の squash `f68a48e0` を head に持つ main の push の run。Linux の job には `device` module が入らず 8 本がすべて `ok`、macOS の job では 13 本のうち 5 本が `ignored`、17 ケースの 2 本も `ignored`。device の要る試験は流していない。

## 確かめ方

```text
$ cargo test -p fandhe-silicon-contract --features backend-metal,test-support --lib metal_options_coopmat_device_tests
running 8 tests
test result: ok. 8 passed; 0 failed; 0 ignored; 0 measured; 540 filtered out
```

上の本数は Linux で `pure_tests` を流した値。
device の要る試験は macOS で `native-blocking-wait` を有効にしたビルドに入り、`--ignored` を付けない限り流れない。
