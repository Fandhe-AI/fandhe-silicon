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
