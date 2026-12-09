# 行列積の m・k・n に 0 を含む入力の確かめ（TASK-2449）

## 0 を含む入力の試験（1/4）

private spec 側の記録に従う（ポインタのみ）。`docs/spec/05-tasks.md` の TASK-2449。親 Issue は #2344、この節（1/4）は #19768。

### 所在

| 項目 | 内容 |
| ---- | ---- |
| 試験のファイル | `crates/contract/tests/cpu_ops_gemm_zero_dims.rs`（`Cargo.toml` の `[[test]]` に `required-features = ["cpu-ops", "test-support"]`） |
| 呼ぶ口 | `fandhe_silicon_contract::cpu_ops` の `CpuOps::gemm_scalar`・`CpuOps::gemm_simd`。型は `DefaultCpuOps`・`ReferenceCpuOps`。所在の頁は `docs/cpu-ops.md`（TASK-1351 のポインタ） |
| 入力の生成 | ケースごとに `SplitMix64::new(GEMM_INPUT_SEED)` を作り、`a`・`b` の順に `next_signed_unit_f32` で取る（語数 0 のものは空） |
| 期待 | 試験の中の字面。出力が空、または全語が `0x0000_0000` |
| 比べ | 語ごとの `to_bits()`（`+0.0` と `-0.0` を区別） |
| 番兵 | 出力を `0x7fc0_beef` のビットの値で埋めてから呼ぶ |
| 関連の頁 | `docs/cpu-ops-gemm-scalar-rules.md`（TASK-2445 のポインタ）・`docs/cpu-ops-gemm-neon-rules.md`（TASK-2446 のポインタ）・`docs/cpu-ops-gemm-wasm-rules.md`（TASK-2447 のポインタ） |

### 入力

| 名前 | (m, k, n) | 出力の語数 |
| ---- | --------- | ---------- |
| `m0` | (0, 3, 2) | 0 |
| `n0` | (2, 3, 0) | 0 |
| `k0` | (2, 0, 3) | 6 |
| `m0-k0` | (0, 0, 2) | 0 |
| `k0-n0` | (2, 0, 0) | 0 |
| `m0-n0` | (0, 3, 0) | 0 |
| `m0-k0-n0` | (0, 0, 0) | 0 |
| `k0-wide` | (5, 0, 7) | 35 |

### 試験

| 試験 | `cfg` | 期待 |
| ---- | ----- | ---- |
| `zero_dim_inputs_have_the_expected_shapes` | なし | 8 入力で `a`・`b` の長さが m×k・k×n、m・k・n の少なくとも 1 つが 0、出力の語数が m×n、名前が互いに違う |
| `gemm_scalar_zero_dims_match_the_expected_bits` | なし | `DefaultCpuOps` の `gemm_scalar` が `Ok` で、出力が期待とビットまで同じ（番兵・`-0.0` が残らない） |
| `gemm_simd_zero_dims_match_the_expected_bits` | なし | 同じ入力と期待を `DefaultCpuOps` の `gemm_simd` に当てる |
| `reference_cpu_ops_zero_dims_match_the_expected_bits` | なし | 同じ入力と期待を `ReferenceCpuOps` の 2 つの口に当てる |
| `gemm_scalar_and_gemm_simd_are_bit_identical_on_zero_dims` | なし | `DefaultCpuOps` の 2 つの口の出力が語ごとのビットまで同じ |
| `neon_gemm_simd_zero_dims_match_the_expected_bits` | `all(target_arch = "aarch64", target_feature = "neon")` | neon 版の `gemm_simd` が期待とビットまで同じ |

### 確かめ方

```sh
cargo test -p fandhe-silicon-contract --features test-support --test cpu_ops_gemm_zero_dims
```

x86_64 のビルドで観測した結果は `5 passed; 0 failed; 0 ignored`（`cfg` を持つ 1 本はコンパイルされない）。

## Node での照合の種類（2/4）

private spec 側の記録に従う（ポインタのみ）。`docs/spec/05-tasks.md` の TASK-2449。親 Issue は #2344、この節（2/4）は #21953。

### 所在

| 項目 | 内容 |
| ---- | ---- |
| 照合のスクリプト | `scripts/wasm-node-check.sh`（`KINDS` の種類 `gemm-zero` と、各種類の欄 `zero_dims`。関数 `dims_ok`） |
| 回帰テスト | `scripts/test-wasm-node-check.sh` の項目 141〜150（合成のケース `zero-gemm-<名前>`。入力の名前は上の表の 8 通り）と、項目 22 の合成の入力 `zero-rows.json` |
| 関連の頁 | `docs/wasm32-native-parity.md` |

### 種類 `gemm-zero`

| 項目 | 値 |
| ---- | -- |
| manifest の鍵 | `name`・`kind`・`m`・`k`・`n`・`a_file`・`b_file`・`native_scalar_file`・`a_sha256`・`b_sha256`・`native_scalar_sha256`（`gemm` と同じ） |
| ファイル | `a`（m×k 語）・`b`（k×n 語）・`native-scalar`（m×n 語）。1 語 4 バイト。語数 0 のファイルは長さ 0 で、sha256 は空の列の値を照らす |
| 任意の組 | `native_neon_file`・`native_neon_sha256`（m×n 語。`gemm` と同じ） |
| export | `gemm_scalar`・`gemm_simd` |
| 閾値の比べ・CPU 参照の比べ・欄 `bits` | なし。どの (export, build) の組も `native-scalar` と語ごとのビットの完全一致で比べる |
| 寸法の規則（欄 `zero_dims`） | 真。寸法は 0 以上の整数で、少なくとも 1 つが 0 |

ほかの 6 つの種類は欄 `zero_dims` が偽で、寸法は正の整数だけを受ける。どの種類でも寸法は整数で、真偽値は受けない。規則は manifest の読み込みと期待のケース（`--expect-cases`）の読み込みの両方で `dims_ok` が判定し、外れた入力は `manifest case dimension is invalid`・`an expected case dimension is invalid` で終了コード 2 になる。

語数 0 の出力の行は、`count: <行> mismatches=0 n=0` を出して比べた行に数え、`match` になる。出力の語数が 0 でなければ `mismatch (length expected 0 got <語数>)`。保存の形の数え直しは語数 0 の行を `recount:` の行（`n=0`）として出し、`recount-summary:` の `zero` に数える（`uncompared` には入れない）。

この節の差分は照合側だけで、`wasm-parity-host gen` は種類 `gemm-zero` の manifest を出力せず、`wasm/node/cases.json` にこの種類の行は無い。回帰テストは合成の manifest で流す。

### 回帰テスト

| 項目 | 入力 | 期待 |
| ---- | ---- | ---- |
| 141 | m・n が 0 のケースと k が 0 のケース（5 ケース × 4 組）の出力が参照の写し | 20 行とも `match`。`count:` は m・n が 0 なら `n=0`、k が 0 なら `n=6`・`n=35`。空の列の sha256 の行を出し、`t1:`・`cpu-count:`・`bits-count:` の行は無い。`recount-summary: rows=20 zero=20 nonzero=0 uncompared=0` |
| 142 | 141 の保存の形を `--recount` と `--recount --expect-cases` で数え直す | 長さ 0 のファイルが保存され、どちらも終了コード 0 で `recount-uncompared:` の行は無い |
| 143 | k が 0 のケースの出力の 1 語を `-0.0`・番兵・非 0 に替える（simd128 の `gemm_simd` の行。scalar の `gemm_scalar` の行も `-0.0` で） | 終了コード 1、`mismatch (mismatches 1/6)`、数え直しで `nonzero=1` |
| 144 | m が 0 のケースの出力を 1 語にする | `mismatch (length expected 0 got 1)` |
| 145 | 寸法が全部正の `gemm-zero` の manifest と期待のケース | どちらも終了コード 2。Node の本体を起動しない |
| 146 | `gemm-zero` の寸法に負の値・文字列・`true`・`false` | manifest・期待のどちらも終了コード 2 |
| 147 | 既存の `gemm`・`topk`・`elementwise` の manifest の寸法 0、`gemm`・`topk` の期待の寸法 0 | どれも終了コード 2（規則は変わらない） |
| 148 | ファイルの長さが寸法と合わない・sha256 が合わない | 終了コード 2（`manifest file length mismatch`・`manifest sha256 mismatch`） |
| 149 | `native-neon` の行（組のファイルあり・なし）、`topk_scalar` の行、`gemm-zero` の期待に付けた `simd_sum_order_differs` | あり `match`、なし `not-run (reference-unavailable)`、export の違いと印は終了コード 2 |
| 150 | 本物の node で、出力を 0 で埋めて 0 を返す偽の glue に m が 0 と k が 0 のケースを当てる | m が 0 は長さ 0 の `.bin`、k が 0 は全語 0 の `.bin`。glue が受けた `a`・`b` の長さが寸法どおり |

### 確かめ方

```sh
make test-wasm-node-check
```

観測した結果は `passed: 768, failed: 0`（この節の前は 732）。実物の glue に空の配列を渡す実行は、実物の入力に `gemm-zero` の行が入る節で確かめる。

## 0 次元のケースと行（3/4）

private spec 側の記録に従う（ポインタのみ）。`docs/spec/05-tasks.md` の TASK-2449。親 Issue は #2344、この節（3/4）は #21954。

### 所在

| 項目 | 内容 |
| ---- | ---- |
| 書き出し | `wasm/crates/parity-host/src/lib.rs` の `GEMM_ZERO_CASES`・`build_gemm_zero_cases`・`check_gemm_zero_output`。`generate` が manifest に種類 `gemm-zero` で載せる |
| 照合の入力 | `wasm/node/cases.json` の `rows` と `cases`（`zero-gemm-*`） |
| 試験 | `wasm/crates/parity-host/tests/gemm_zero.rs`・`tests/gen.rs`・`tests/recount_expected.rs` |

### ケース

ケース名は `zero-gemm-<名前>`。入力は新しい `SplitMix64::new(GEMM_INPUT_SEED)` から `a`、続けて `b` を取る（語数 0 なら空）。

| ケース | (m, k, n) | `.native-scalar.bin` |
| ------ | --------- | -------------------- |
| `zero-gemm-m0` | (0, 3, 2) | 長さ 0 |
| `zero-gemm-n0` | (2, 3, 0) | 長さ 0 |
| `zero-gemm-k0` | (2, 0, 3) | 24 バイト（全語 `+0.0`） |
| `zero-gemm-m0-k0` | (0, 0, 2) | 長さ 0 |
| `zero-gemm-k0-n0` | (2, 0, 0) | 長さ 0 |
| `zero-gemm-m0-n0` | (0, 3, 0) | 長さ 0 |
| `zero-gemm-m0-k0-n0` | (0, 0, 0) | 長さ 0 |
| `zero-gemm-k0-wide` | (5, 0, 7) | 140 バイト（全語 `+0.0`） |

各ケースは `.a.bin`・`.b.bin`・`.native-scalar.bin` を書く（語数 0 なら長さ 0）。aarch64 で `neon` が有効なビルドは `gemm_simd` の出力の `.native-neon.bin` も書き、manifest に `native_neon_file`・`native_neon_sha256` を足す。

参照は、出力を `0x7fc0_beef` で埋めてから呼んだ `gemm_scalar` の出力。書く前に、長さが m×n で全語が `0x0000_0000` であることを字面の期待で照らし、違えば `GenError::ZeroDimsOutputMismatch`（`error: zero-dimension gemm output is not all +0.0`）で止まる。neon のビルドでは `gemm_simd` の出力も同じ期待に照らす。

### 行の数え方

8 ケース × (scalar・simd128 のビルド) × (`gemm_scalar`・`gemm_simd`) = 8 × 4 = 32 行を `rows` に足した。`reference_source` は `native-scalar`。`rows` の `"id"` は 154 から 186 になり、`cases` は 8 要素増えた。`gemm_` で始まる export の生成の行は 25 ケース × 4 組の 100 行と、和の順の 9 行。

### 確かめ方

```sh
cargo test --manifest-path wasm/Cargo.toml -p wasm-parity-host --test gemm_zero
make wasm-verify
make test-wasm-node-check
```

観測した結果: `gemm_zero` は 7 本通過（neon でないビルド）、`gen` は 72 本・`recount_expected` は 6 本通過、`make wasm-verify` は終了コード 0、`make test-wasm-node-check` は `passed: 768, failed: 0`。neon の cfg 付きの試験は aarch64 のビルドでだけ流れる（型検査と clippy は `--target aarch64-unknown-linux-gnu` で通した）。実物の glue での照合の行は CI の `wasm-arm64` ジョブが流す。

## 完了の条件の確かめ（4/4）

private spec 側の記録に従う（ポインタのみ）。`docs/spec/05-tasks.md` の TASK-2449。親 Issue は #2344、この節（4/4）は #19769。

時点のコミットは `1c026b2afc49cc43f9dd2b1dd4dba040c45ab9f3`（3/4 の squash のコミット）。`docs/spec` の gitlink は次のとおり。

```console
$ git ls-tree "1c026b2afc49cc43f9dd2b1dd4dba040c45ab9f3" docs/spec
160000 commit c4ee3ed818c59c8c453ffd15c8642bbc4910c2cb	docs/spec
```

| # | 確かめる項目 | 方法 | 結果 |
| - | ------------ | ---- | ---- |
| (1) | 試験の宣言 | `#[test]`・`cfg`・`#[ignore` の行数。下のコードブロック (1) | `6`・`1`・`0` |
| (2) | 試験の名前 | 6 本の `fn` の所在。下のコードブロック (2) | `136`・`155`・`161`・`167`・`174`・`185` 行目 |
| (3) | 入力と版ごとの試験・行 | 8 入力 × 3 版の対応。下の表 | 全 8 入力が 3 版に当たる |
| (4) | 手元の件数 | `cargo test` の段。下のコードブロック (4) | `5 passed; 0 failed; 0 ignored`（x86_64） |
| (5) | CI（ubuntu） | push の run のログ。下のコードブロック (5) | 5 本の `ok`・`5 passed; 0 failed; 0 ignored` |
| (6) | CI（macOS arm64） | push の run のログ。下のコードブロック (6) | 6 本の `ok`・`6 passed; 0 failed; 0 ignored`・`Image: macos-26-arm64` |
| (7) | CI（wasm32 の Node での照合） | push の run のログ。下のコードブロック (7) | `zero-gemm-` の 32 行が `match`・`mismatches=0` |
| (8) | 依存の差 | 3 段の squash ごとの `git diff --stat` と `make deps-check` の段。下のコードブロック (8) | 差は空・`[deps-check.sh] ok` の 1 行 |
| (9) | `unsafe` の差 | 3 段の squash ごとの追加行・削除行の `unsafe` の語の数。下のコードブロック (9) | `0`・`0`・`0` |

(3) 入力ごとの試験と行。scalar 版と neon 版は 1/4 の試験が 8 入力すべてを回す。simd128 版の行は `zero-gemm-<名前>-simd128-gemm-<口>`（口は `scalar`・`simd`）。scalar のビルドの行（`-scalar-gemm-<口>`）も同じ数だけある。`n=` は `count:` の行の出力の語数。

| 入力 | (m, k, n) | scalar 版（`gemm_scalar_zero_dims_match_the_expected_bits`・`reference_cpu_ops_zero_dims_match_the_expected_bits`） | neon 版（`neon_gemm_simd_zero_dims_match_the_expected_bits`。`verify-macos`） | simd128 版（`wasm-arm64` の行） | `n=` |
| ---- | --------- | ---------------- | ---------------- | ---------------- | ---- |
| `m0` | (0, 3, 2) | 入力に含む | 入力に含む | `zero-gemm-m0-simd128-gemm-scalar`・`-gemm-simd` | 0 |
| `n0` | (2, 3, 0) | 入力に含む | 入力に含む | `zero-gemm-n0-simd128-gemm-scalar`・`-gemm-simd` | 0 |
| `k0` | (2, 0, 3) | 入力に含む | 入力に含む | `zero-gemm-k0-simd128-gemm-scalar`・`-gemm-simd` | 6 |
| `m0-k0` | (0, 0, 2) | 入力に含む | 入力に含む | `zero-gemm-m0-k0-simd128-gemm-scalar`・`-gemm-simd` | 0 |
| `k0-n0` | (2, 0, 0) | 入力に含む | 入力に含む | `zero-gemm-k0-n0-simd128-gemm-scalar`・`-gemm-simd` | 0 |
| `m0-n0` | (0, 3, 0) | 入力に含む | 入力に含む | `zero-gemm-m0-n0-simd128-gemm-scalar`・`-gemm-simd` | 0 |
| `m0-k0-n0` | (0, 0, 0) | 入力に含む | 入力に含む | `zero-gemm-m0-k0-n0-simd128-gemm-scalar`・`-gemm-simd` | 0 |
| `k0-wide` | (5, 0, 7) | 入力に含む | 入力に含む | `zero-gemm-k0-wide-simd128-gemm-scalar`・`-gemm-simd` | 35 |

(1)

```console
$ git show "1c026b2afc49cc43f9dd2b1dd4dba040c45ab9f3":crates/contract/tests/cpu_ops_gemm_zero_dims.rs | grep -c '^[[:space:]]*#\[test\]'
6
$ git show "1c026b2afc49cc43f9dd2b1dd4dba040c45ab9f3":crates/contract/tests/cpu_ops_gemm_zero_dims.rs | grep -c '^#\[cfg(all(target_arch = "aarch64", target_feature = "neon"))\]$'
1
$ git show "1c026b2afc49cc43f9dd2b1dd4dba040c45ab9f3":crates/contract/tests/cpu_ops_gemm_zero_dims.rs | grep -c '#\[ignore'
0
```

(2)

```console
$ git grep -n "fn zero_dim_inputs_have_the_expected_shapes" "1c026b2afc49cc43f9dd2b1dd4dba040c45ab9f3" -- crates
1c026b2afc49cc43f9dd2b1dd4dba040c45ab9f3:crates/contract/tests/cpu_ops_gemm_zero_dims.rs:136:fn zero_dim_inputs_have_the_expected_shapes() {
$ git grep -n "fn gemm_scalar_zero_dims_match_the_expected_bits" "1c026b2afc49cc43f9dd2b1dd4dba040c45ab9f3" -- crates
1c026b2afc49cc43f9dd2b1dd4dba040c45ab9f3:crates/contract/tests/cpu_ops_gemm_zero_dims.rs:155:fn gemm_scalar_zero_dims_match_the_expected_bits() {
$ git grep -n "fn gemm_simd_zero_dims_match_the_expected_bits" "1c026b2afc49cc43f9dd2b1dd4dba040c45ab9f3" -- crates
1c026b2afc49cc43f9dd2b1dd4dba040c45ab9f3:crates/contract/tests/cpu_ops_gemm_zero_dims.rs:161:fn gemm_simd_zero_dims_match_the_expected_bits() {
$ git grep -n "fn reference_cpu_ops_zero_dims_match_the_expected_bits" "1c026b2afc49cc43f9dd2b1dd4dba040c45ab9f3" -- crates
1c026b2afc49cc43f9dd2b1dd4dba040c45ab9f3:crates/contract/tests/cpu_ops_gemm_zero_dims.rs:167:fn reference_cpu_ops_zero_dims_match_the_expected_bits() {
$ git grep -n "fn gemm_scalar_and_gemm_simd_are_bit_identical_on_zero_dims" "1c026b2afc49cc43f9dd2b1dd4dba040c45ab9f3" -- crates
1c026b2afc49cc43f9dd2b1dd4dba040c45ab9f3:crates/contract/tests/cpu_ops_gemm_zero_dims.rs:174:fn gemm_scalar_and_gemm_simd_are_bit_identical_on_zero_dims() {
$ git grep -n "fn neon_gemm_simd_zero_dims_match_the_expected_bits" "1c026b2afc49cc43f9dd2b1dd4dba040c45ab9f3" -- crates
1c026b2afc49cc43f9dd2b1dd4dba040c45ab9f3:crates/contract/tests/cpu_ops_gemm_zero_dims.rs:185:fn neon_gemm_simd_zero_dims_match_the_expected_bits() {
```

(4)

```console
$ cargo test -p fandhe-silicon-contract --features test-support --test cpu_ops_gemm_zero_dims 2>&1 | grep -E '^(running|test result)'
running 5 tests
test result: ok. 5 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s
```

(5)

```console
$ gh run list --branch main --event push --commit 1c026b2afc49cc43f9dd2b1dd4dba040c45ab9f3 --workflow ci.yml --json databaseId --jq '.[].databaseId'
48383955765
$ gh run view 48383955765 --json conclusion,headSha,jobs --jq '.conclusion, .headSha, (.jobs[]|select(.name|test("^(make verify|make deny|wasm32 build)"))|"\(.name): \(.conclusion)")'
success
1c026b2afc49cc43f9dd2b1dd4dba040c45ab9f3
make verify (fmt + clippy + test): success
wasm32 build + size + node (ubuntu-24.04-arm): success
make deny (cargo-deny): success
make verify + build-profiles (macos-latest): success
$ gh run view 48383955765 --job 148593892014 --log | awk -F'\t' '$2=="make verify"' | grep -oE 'test (zero_dim_inputs_have_the_expected_shapes|gemm_scalar_zero_dims_match_the_expected_bits|gemm_simd_zero_dims_match_the_expected_bits|reference_cpu_ops_zero_dims_match_the_expected_bits|gemm_scalar_and_gemm_simd_are_bit_identical_on_zero_dims) \.\.\. ok' | sort | uniq -c
      1 test gemm_scalar_and_gemm_simd_are_bit_identical_on_zero_dims ... ok
      1 test gemm_scalar_zero_dims_match_the_expected_bits ... ok
      1 test gemm_simd_zero_dims_match_the_expected_bits ... ok
      1 test reference_cpu_ops_zero_dims_match_the_expected_bits ... ok
      1 test zero_dim_inputs_have_the_expected_shapes ... ok
$ gh run view 48383955765 --job 148593892014 --log | awk -F'\t' '$2=="make verify"' | cut -f3 | sed -E 's/^[^ ]+ //' | grep -A8 'Running tests/cpu_ops_gemm_zero_dims.rs' | grep 'test result'
test result: ok. 5 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s
```

(6)

```console
$ gh run view 48383955765 --job 148594229907 --log | awk -F'\t' '$2=="make verify"' | grep -oE 'test (zero_dim_inputs_have_the_expected_shapes|gemm_scalar_zero_dims_match_the_expected_bits|gemm_simd_zero_dims_match_the_expected_bits|reference_cpu_ops_zero_dims_match_the_expected_bits|gemm_scalar_and_gemm_simd_are_bit_identical_on_zero_dims|neon_gemm_simd_zero_dims_match_the_expected_bits) \.\.\. ok' | sort | uniq -c
      1 test gemm_scalar_and_gemm_simd_are_bit_identical_on_zero_dims ... ok
      1 test gemm_scalar_zero_dims_match_the_expected_bits ... ok
      1 test gemm_simd_zero_dims_match_the_expected_bits ... ok
      1 test neon_gemm_simd_zero_dims_match_the_expected_bits ... ok
      1 test reference_cpu_ops_zero_dims_match_the_expected_bits ... ok
      1 test zero_dim_inputs_have_the_expected_shapes ... ok
$ gh run view 48383955765 --job 148594229907 --log | awk -F'\t' '$2=="make verify"' | cut -f3 | sed -E 's/^[^ ]+ //' | grep -A9 'Running tests/cpu_ops_gemm_zero_dims.rs' | grep 'test result'
test result: ok. 6 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s
$ gh run view 48383955765 --job 148594229907 --log | awk -F'\t' '$2=="Set up job"' | cut -f3 | sed -E 's/^[^ ]+ //' | grep -E '^Image:'
Image: macos-26-arm64
```

(7)

```console
$ gh run view 48383955765 --job 148593892591 --log | awk -F'\t' '$2=="make wasm-node-check"' | cut -f3 | sed -E 's/^[^ ]+ //' > wasm-node-check.txt
$ grep '^row: zero-gemm-' wasm-node-check.txt | awk '{print $NF}' | sort | uniq -c | sed -E 's/^ +//'
32 match
$ grep '^row: zero-gemm-m0-' wasm-node-check.txt | head -4
row: zero-gemm-m0-scalar-gemm-scalar match
row: zero-gemm-m0-scalar-gemm-simd match
row: zero-gemm-m0-simd128-gemm-scalar match
row: zero-gemm-m0-simd128-gemm-simd match
$ grep '^count: zero-gemm-' wasm-node-check.txt | grep -oE 'n=[0-9]+$' | sort | uniq -c | sed -E 's/^ +//'
24 n=0
4 n=35
4 n=6
$ grep -c '^count: zero-gemm-.* mismatches=0 ' wasm-node-check.txt
32
$ grep -c '^recount: zero-gemm-' wasm-node-check.txt
32
$ grep -E '^(summary|recount-summary):' wasm-node-check.txt
recount-summary: rows=171 zero=171 nonzero=0 uncompared=0
summary: rows=233 match=233 mismatch=0 not-run=0
```

(8)

```console
$ git diff --stat "838878978bf18cbcaf4fbc95f235bfc3a87a64e3^" "838878978bf18cbcaf4fbc95f235bfc3a87a64e3" -- Cargo.lock deps-approved.toml wasm/Cargo.lock measure/Cargo.lock baseline-wgpu/Cargo.lock
$ git diff --stat "2c500fb220180ebd5ea1c1feba8672521fdf5086^" "2c500fb220180ebd5ea1c1feba8672521fdf5086" -- Cargo.lock deps-approved.toml wasm/Cargo.lock measure/Cargo.lock baseline-wgpu/Cargo.lock
$ git diff --stat "1c026b2afc49cc43f9dd2b1dd4dba040c45ab9f3^" "1c026b2afc49cc43f9dd2b1dd4dba040c45ab9f3" -- Cargo.lock deps-approved.toml wasm/Cargo.lock measure/Cargo.lock baseline-wgpu/Cargo.lock
$ gh run view 48383955765 --job 148593892716 --log | awk -F'\t' '$2=="make deps-check"' | cut -f3 | sed -E 's/^[^ ]+ //' | grep -oE '\[deps-check\.sh\] ok: .*'
[deps-check.sh] ok: all dependency requirements are pinned to =x.y.z and match deps-approved.toml
```

(9)

```console
$ git diff -U0 "838878978bf18cbcaf4fbc95f235bfc3a87a64e3^" "838878978bf18cbcaf4fbc95f235bfc3a87a64e3" -- crates wasm scripts | grep '^[-+]' | grep -v -e '^--- ' -e '^+++ ' | grep -c unsafe
0
$ git diff -U0 "2c500fb220180ebd5ea1c1feba8672521fdf5086^" "2c500fb220180ebd5ea1c1feba8672521fdf5086" -- crates wasm scripts | grep '^[-+]' | grep -v -e '^--- ' -e '^+++ ' | grep -c unsafe
0
$ git diff -U0 "1c026b2afc49cc43f9dd2b1dd4dba040c45ab9f3^" "1c026b2afc49cc43f9dd2b1dd4dba040c45ab9f3" -- crates wasm scripts | grep '^[-+]' | grep -v -e '^--- ' -e '^+++ ' | grep -c unsafe
0
```

## 段

| 段 | 内容 | Issue |
| -- | ---- | ----- |
| 1/4 | 0 を含む入力の試験 | #19768 |
| 2/4 | Node での照合の種類 | #21953 |
| 3/4 | 0 次元のケースと行 | #21954 |
| 4/4 | 完了の条件の確かめ | #19769 |
