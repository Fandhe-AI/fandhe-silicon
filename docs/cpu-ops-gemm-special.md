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

## 段

| # | 内容 | 子 |
| - | ---- | -- |
| 1/2 | NaN・±Inf・±0 の入力を当てる試験 | #19762 |
