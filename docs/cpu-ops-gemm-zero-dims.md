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
