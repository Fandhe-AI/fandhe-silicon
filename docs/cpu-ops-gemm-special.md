# 行列積の simd 版に NaN・±Inf・±0 の入力を当てる確かめ（TASK-2448）

## NaN・±Inf・±0 の入力を当てる試験（1/2）

private spec 側の記録に従う（ポインタのみ）。`docs/spec/05-tasks.md` の TASK-2448。親 Issue は #2343、この節（1/2）は #19762。

### 所在

| 項目 | 内容 |
| ---- | ---- |
| 試験のファイル | `crates/contract/tests/cpu_ops_gemm_special.rs`（`Cargo.toml` の `[[test]]` に `required-features = ["cpu-ops", "test-support"]`） |
| 呼ぶ口 | `fandhe_silicon_contract::cpu_ops` の `CpuOps::gemm_simd`・`CpuOps::gemm_scalar`。型は `DefaultCpuOps`。所在の頁は `docs/cpu-ops.md`（TASK-1351 のポインタ） |
| 入力 | `CaseId::G01`〜`G13` と `CaseId::E1` の 14 ケース（TASK-977 のポインタ）。(m, k, n) は `G01`〜`G09`・`G11`・`G13` が `(1, 4, 1)`、`G10` が `(1, 1, 1)`、`G12`・`E1` が `(37, 53, 41)` |
| 比べ | `compare_f32_with_special_values(.., T1)`（TASK-25 のポインタ） |
| 番兵 | 出力を `0x7fc0_beef` のビットの値で埋めてから呼ぶ |
| 関連の頁 | `docs/cpu-ops-gemm-scalar-rules.md`（TASK-2445 のポインタ）・`docs/cpu-ops-gemm-neon-rules.md`（TASK-2446 のポインタ）・`docs/cpu-ops-gemm-wasm-rules.md`（TASK-2447 のポインタ）・`docs/wasm32-native-parity.md`（TASK-999 のポインタ） |

### 試験

| 試験 | 入力 | 期待 |
| ---- | ---- | ---- |
| `special_gemm_inputs_have_the_expected_shapes` | 14 ケース | (m, k, n) が上の表のとおり。`a`・`b` の長さが m×k・k×n、`design()` の長さが m×n |
| `gemm_simd_output_classes_match_design` | 14 ケース | `gemm_simd` の出力の長さが m×n で、番兵のビットが残らず、各要素の `classify` が `design()` と同じ |
| `gemm_simd_matches_scalar_by_rule` | 14 ケース | `gemm_simd` が `gemm_scalar` と `compare_f32_with_special_values(.., T1)` で `compared()` が m×n・`exceeded()` が 0・`non_finite_mismatch()` が 0・`is_match()` |
| `gemm_simd_matches_case_reference_by_rule` | 14 ケース | `gemm_simd` が `CaseId::reference()` の f32 と同じ比べで一致 |
| `rule_detects_replaced_simd_output` | `G05` の 0 番を `0.0`、`G02` の 0 番を `-Inf`、`G12` の 0 番を `0.0` に置き換えた出力 | `non_finite_mismatch()` が 1 で `is_match()` が偽。置き換えた要素の `classify` が `design()` の区分と違う |

どの試験にも `cfg` を置かない。aarch64 の `neon` が有効なビルドでは NEON 版を、ほかのビルドでは `gemm_scalar` と同じ計算を通る。

### 確かめ方

```sh
cargo test -p fandhe-silicon-contract --features test-support --test cpu_ops_gemm_special
```

x86_64 のビルドで観測した結果は `5 passed; 0 failed; 0 ignored`。

## 完了の条件の確かめ（2/2）

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-2448。ポインタのみ）。この節（2/2）は #19763。

時点のコミットは `0912c426467b481f1d8ed369d41d05446f21523a`（1/2 の squash のコミット）。`docs/spec` の gitlink は次のとおり。

```console
$ git ls-tree "0912c426467b481f1d8ed369d41d05446f21523a" docs/spec
160000 commit c4ee3ed818c59c8c453ffd15c8642bbc4910c2cb	docs/spec
```

時点のコミットの push の run は次のとおり中断で終わっている。続けて、時点のコミットを祖先に持つ main の push の run `48364298783` を使う。

```console
$ gh run list --commit 0912c426467b481f1d8ed369d41d05446f21523a --workflow ci.yml --json databaseId,conclusion --jq '.[]|"\(.databaseId) \(.conclusion)"'
48353115184 cancelled
$ git merge-base 0912c426467b481f1d8ed369d41d05446f21523a d36f8f8980bd6538eaec811329aa44c323c5db70
0912c426467b481f1d8ed369d41d05446f21523a
$ gh run view 48364298783 --json status,conclusion,headSha --jq '.status, .conclusion, .headSha'
completed
success
d36f8f8980bd6538eaec811329aa44c323c5db70
```

| # | 確かめる項目 | 方法 | 結果 |
| - | ------------ | ---- | ---- |
| (1) | 試験の宣言 | `#[test]`・`#[cfg`・`#[ignore` の行数。下のコードブロック (1) | `5`・`0`・`0` |
| (2) | 受け手の試験の名前 | 5 本の `fn` の所在と試験のファイルの所在。下のコードブロック (2) | `53`・`65`・`79`・`94`・`110` 行目と `crates/contract/tests/cpu_ops_gemm_special.rs` |
| (3) | SIMD 版の口の所在 | `git grep -n -F` の 2 本。下のコードブロック (3) | `cpu_ops.rs` の 113 行目（`neon::gemm`）と 100 行目（`simd128::gemm`） |
| (4) | CI（ubuntu） | run のログの `make verify` の段。下のコードブロック (4) | 5 本の `ok` と `5 passed; 0 failed; 0 ignored` |
| (5) | CI（macOS arm64） | run のログの `make verify` の段と `Set up job` の段。下のコードブロック (5) | 5 本の `ok` と `5 passed; 0 failed; 0 ignored`・`Image: macos-26-arm64` |
| (6) | wasm32 の simd128 版の 14 行 | run のログの `make wasm-node-check` の段と、14 ケースの名前の組。下のコードブロック (6) | `row:` が 14 行・`count:` が 14 行（`mismatches=0`）・`rows=154 match=154 mismatch=0 not-run=0`・2 本の一覧が同じ 14 件 |
| (7) | wasm32 の lint | run のログの `make wasm-verify` の段。下のコードブロック (7) | `simd128`・`scalar` の 2 行 |
| (8) | 依存の差と `[[test]]` の 1 節 | `git diff` と `make deps-check` の段。下のコードブロック (8) | 差は空・`[[test]]` の 4 行・`[deps-check.sh] ok` の 1 行 |
| (9) | `unsafe` の語と数 | `git diff` と `make verify` の段。下のコードブロック (9) | `0`・`ok` の 1 行 |

(1)

```console
$ git show "0912c426467b481f1d8ed369d41d05446f21523a":crates/contract/tests/cpu_ops_gemm_special.rs | grep -c '^[[:space:]]*#\[test\]'
5
$ git show "0912c426467b481f1d8ed369d41d05446f21523a":crates/contract/tests/cpu_ops_gemm_special.rs | grep -c '^[[:space:]]*#\[cfg'
0
$ git show "0912c426467b481f1d8ed369d41d05446f21523a":crates/contract/tests/cpu_ops_gemm_special.rs | grep -c '^[[:space:]]*#\[ignore'
0
```

(2)

```console
$ git grep -n "fn special_gemm_inputs_have_the_expected_shapes" "0912c426467b481f1d8ed369d41d05446f21523a" -- crates
0912c426467b481f1d8ed369d41d05446f21523a:crates/contract/tests/cpu_ops_gemm_special.rs:53:fn special_gemm_inputs_have_the_expected_shapes() {
$ git grep -n "fn gemm_simd_output_classes_match_design" "0912c426467b481f1d8ed369d41d05446f21523a" -- crates
0912c426467b481f1d8ed369d41d05446f21523a:crates/contract/tests/cpu_ops_gemm_special.rs:65:fn gemm_simd_output_classes_match_design() {
$ git grep -n "fn gemm_simd_matches_scalar_by_rule" "0912c426467b481f1d8ed369d41d05446f21523a" -- crates
0912c426467b481f1d8ed369d41d05446f21523a:crates/contract/tests/cpu_ops_gemm_special.rs:79:fn gemm_simd_matches_scalar_by_rule() {
$ git grep -n "fn gemm_simd_matches_case_reference_by_rule" "0912c426467b481f1d8ed369d41d05446f21523a" -- crates
0912c426467b481f1d8ed369d41d05446f21523a:crates/contract/tests/cpu_ops_gemm_special.rs:94:fn gemm_simd_matches_case_reference_by_rule() {
$ git grep -n "fn rule_detects_replaced_simd_output" "0912c426467b481f1d8ed369d41d05446f21523a" -- crates
0912c426467b481f1d8ed369d41d05446f21523a:crates/contract/tests/cpu_ops_gemm_special.rs:110:fn rule_detects_replaced_simd_output() {
$ git ls-tree -r --name-only "0912c426467b481f1d8ed369d41d05446f21523a" -- crates/contract/tests/cpu_ops_gemm_special.rs
crates/contract/tests/cpu_ops_gemm_special.rs
```

(3)

```console
$ git grep -n -F 'neon::gemm(a, b, m, k, n, out)' "0912c426467b481f1d8ed369d41d05446f21523a" -- crates/contract/src/cpu_ops.rs
0912c426467b481f1d8ed369d41d05446f21523a:crates/contract/src/cpu_ops.rs:113:    neon::gemm(a, b, m, k, n, out)
$ git grep -n -F 'simd128::gemm(a, b, m, k, n, out)' "0912c426467b481f1d8ed369d41d05446f21523a" -- crates/contract/src/cpu_ops.rs
0912c426467b481f1d8ed369d41d05446f21523a:crates/contract/src/cpu_ops.rs:100:    simd128::gemm(a, b, m, k, n, out)
```

(4)

```console
$ gh run view 48364298783 --json jobs --jq '.jobs[]|select(.name=="make verify (fmt + clippy + test)")|.databaseId'
148525637334
$ gh run view 48364298783 --job 148525637334 --log | awk -F'\t' '$2=="make verify"' | grep -oE 'test (special_gemm_inputs_have_the_expected_shapes|gemm_simd_output_classes_match_design|gemm_simd_matches_scalar_by_rule|gemm_simd_matches_case_reference_by_rule|rule_detects_replaced_simd_output) \.\.\. ok' | sort | uniq -c
      1 test gemm_simd_matches_case_reference_by_rule ... ok
      1 test gemm_simd_matches_scalar_by_rule ... ok
      1 test gemm_simd_output_classes_match_design ... ok
      1 test rule_detects_replaced_simd_output ... ok
      1 test special_gemm_inputs_have_the_expected_shapes ... ok
$ gh run view 48364298783 --job 148525637334 --log | awk -F'\t' '$2=="make verify"' | awk '/test special_gemm_inputs_have_the_expected_shapes \.\.\. ok/{k=1} k&&/test result:/{print;exit}' | grep -oE 'test result: [^;]+; [0-9]+ failed; [0-9]+ ignored'
test result: ok. 5 passed; 0 failed; 0 ignored
```

(5)

```console
$ gh run view 48364298783 --json jobs --jq '.jobs[]|select(.name=="make verify + build-profiles (macos-latest)")|.databaseId'
148525991004
$ gh run view 48364298783 --job 148525991004 --log | awk -F'\t' '$2=="make verify"' | grep -oE 'test (special_gemm_inputs_have_the_expected_shapes|gemm_simd_output_classes_match_design|gemm_simd_matches_scalar_by_rule|gemm_simd_matches_case_reference_by_rule|rule_detects_replaced_simd_output) \.\.\. ok' | sort | uniq -c
      1 test gemm_simd_matches_case_reference_by_rule ... ok
      1 test gemm_simd_matches_scalar_by_rule ... ok
      1 test gemm_simd_output_classes_match_design ... ok
      1 test rule_detects_replaced_simd_output ... ok
      1 test special_gemm_inputs_have_the_expected_shapes ... ok
$ gh run view 48364298783 --job 148525991004 --log | awk -F'\t' '$2=="make verify"' | awk '/test special_gemm_inputs_have_the_expected_shapes \.\.\. ok/{k=1} k&&/test result:/{print;exit}' | grep -oE 'test result: [^;]+; [0-9]+ failed; [0-9]+ ignored'
test result: ok. 5 passed; 0 failed; 0 ignored
$ gh run view 48364298783 --job 148525991004 --log | awk -F'\t' '$2=="Set up job"' | grep -oE 'Image: [a-z0-9-]+'
Image: macos-26-arm64
```

(6)

```console
$ gh run view 48364298783 --json jobs --jq '.jobs[]|select(.name=="wasm32 build + size + node (ubuntu-24.04-arm)")|.databaseId'
148525637808
$ gh run view 48364298783 --job 148525637808 --log | awk -F'\t' '$2=="make wasm-node-check"' | grep -oE 'row: special-gemm-(g-(0[1-9]|1[0-3])|e-1)-simd128-gemm-simd match'
row: special-gemm-g-01-simd128-gemm-simd match
row: special-gemm-g-02-simd128-gemm-simd match
row: special-gemm-g-03-simd128-gemm-simd match
row: special-gemm-g-04-simd128-gemm-simd match
row: special-gemm-g-05-simd128-gemm-simd match
row: special-gemm-g-06-simd128-gemm-simd match
row: special-gemm-g-07-simd128-gemm-simd match
row: special-gemm-g-08-simd128-gemm-simd match
row: special-gemm-g-09-simd128-gemm-simd match
row: special-gemm-g-10-simd128-gemm-simd match
row: special-gemm-g-11-simd128-gemm-simd match
row: special-gemm-g-12-simd128-gemm-simd match
row: special-gemm-g-13-simd128-gemm-simd match
row: special-gemm-e-1-simd128-gemm-simd match
$ gh run view 48364298783 --job 148525637808 --log | awk -F'\t' '$2=="make wasm-node-check"' | grep -oE ' count: special-gemm-(g-(0[1-9]|1[0-3])|e-1)-simd128-gemm-simd mismatches=0' | cut -c2-
count: special-gemm-g-01-simd128-gemm-simd mismatches=0
count: special-gemm-g-02-simd128-gemm-simd mismatches=0
count: special-gemm-g-03-simd128-gemm-simd mismatches=0
count: special-gemm-g-04-simd128-gemm-simd mismatches=0
count: special-gemm-g-05-simd128-gemm-simd mismatches=0
count: special-gemm-g-06-simd128-gemm-simd mismatches=0
count: special-gemm-g-07-simd128-gemm-simd mismatches=0
count: special-gemm-g-08-simd128-gemm-simd mismatches=0
count: special-gemm-g-09-simd128-gemm-simd mismatches=0
count: special-gemm-g-10-simd128-gemm-simd mismatches=0
count: special-gemm-g-11-simd128-gemm-simd mismatches=0
count: special-gemm-g-12-simd128-gemm-simd mismatches=0
count: special-gemm-g-13-simd128-gemm-simd mismatches=0
count: special-gemm-e-1-simd128-gemm-simd mismatches=0
$ gh run view 48364298783 --job 148525637808 --log | awk -F'\t' '$2=="make wasm-node-check"' | grep -oE 'Z summary: rows=[0-9]+ match=[0-9]+ mismatch=0 not-run=0'
Z summary: rows=154 match=154 mismatch=0 not-run=0
$ git show "0912c426467b481f1d8ed369d41d05446f21523a":wasm/node/cases.json | jq -r '.rows[]|select(.id|startswith("special-gemm-") and endswith("-simd128-gemm-simd"))|.case' | grep -oE '[eg]-[0-9]+$' | tr -d '-' | tr 'eg' 'EG' | sort
E1
G01
G02
G03
G04
G05
G06
G07
G08
G09
G10
G11
G12
G13
$ git show "0912c426467b481f1d8ed369d41d05446f21523a":crates/contract/tests/cpu_ops_gemm_special.rs | grep -oE '^    \(CaseId::[A-Z0-9]+' | grep -oE '[A-Z][0-9]+$' | sort
E1
G01
G02
G03
G04
G05
G06
G07
G08
G09
G10
G11
G12
G13
```

(7)

```console
$ gh run view 48364298783 --job 148525637808 --log | awk -F'\t' '$2=="make wasm-verify"' | grep -oE '\[wasm-verify\.sh\] cargo clippy \(crates/contract tests, wasm32-unknown-unknown, (simd128|scalar)\) -D warnings'
[wasm-verify.sh] cargo clippy (crates/contract tests, wasm32-unknown-unknown, simd128) -D warnings
[wasm-verify.sh] cargo clippy (crates/contract tests, wasm32-unknown-unknown, scalar) -D warnings
```

(8)

```console
$ git diff --stat "678b8740f9f172e3a44e2002a8c326a0ca6c09a5" "0912c426467b481f1d8ed369d41d05446f21523a" -- Cargo.lock deps-approved.toml wasm measure baseline-wgpu crates/core crates/contract/src
$ git diff -U0 "678b8740f9f172e3a44e2002a8c326a0ca6c09a5" "0912c426467b481f1d8ed369d41d05446f21523a" -- crates/contract/Cargo.toml | grep '^[-+]' | grep -v -e '^+++ ' -e '^--- '
+[[test]]
+name = "cpu_ops_gemm_special"
+required-features = ["cpu-ops", "test-support"]
+
$ gh run view 48364298783 --json jobs --jq '.jobs[]|select(.name=="make deny (cargo-deny)")|.databaseId'
148525638127
$ gh run view 48364298783 --job 148525638127 --log | awk -F'\t' '$2=="make deps-check"' | grep -oE '\[deps-check\.sh\] ok: .*'
[deps-check.sh] ok: all dependency requirements are pinned to =x.y.z and match deps-approved.toml
```

(9)

```console
$ git diff "678b8740f9f172e3a44e2002a8c326a0ca6c09a5" "0912c426467b481f1d8ed369d41d05446f21523a" -- crates | grep -c '^[-+].*unsafe'
0
$ gh run view 48364298783 --job 148525637334 --log | awk -F'\t' '$2=="make verify"' | grep -oE 'test cpu_ops_neon_unsafe_count_matches_expected \.\.\. ok' | sort | uniq -c
      1 test cpu_ops_neon_unsafe_count_matches_expected ... ok
```

## 段

| # | 内容 | 子 |
| - | ---- | -- |
| 1/2 | NaN・±Inf・±0 の入力を当てる試験 | #19762 |
| 2/2 | 完了の条件の確かめ | #19763 |
