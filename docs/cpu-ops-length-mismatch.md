# 行列積と要素ごとの演算の長さの合わない入力の確かめ（TASK-2460）

private spec 側の記録に従う（ポインタのみ）。`docs/spec/05-tasks.md` の TASK-2460。

## 長さの合わない入力の試験（4/6）

### 所在

| 項目 | 内容 |
| ---- | ---- |
| 試験のファイル | `crates/contract/tests/cpu_ops_length_mismatch.rs`（`Cargo.toml` の `[[test]]` に `required-features = ["cpu-ops"]`） |
| 呼ぶ口 | `fandhe_silicon_contract::cpu_ops` の `CpuOps` の `gemm_scalar`・`gemm_simd`・`elementwise_scalar`・`elementwise_simd`。型は `DefaultCpuOps`・`ReferenceCpuOps`。所在の頁は `docs/cpu-ops.md`（TASK-1351 のポインタ） |
| 番兵 | 出力を `0x7fc0_dead` のビットの値で埋めてから呼ぶ |
| 期待 | 長さが合わない入力では、2 つの型 × 2 つの口の戻り値が同じ `ContractError::InvalidArgument` で、出力の全語が番兵のまま。長さが合う入力では 4 つとも `Ok` |

`DefaultCpuOps` の `*_simd` は、neon の有効な aarch64 では NEON の版、それ以外のネイティブでは scalar と同じ計算を通る。`ReferenceCpuOps` は、どちらの口も参照の計算を通る。

### 試験

| 試験 | 入力 |
| ---- | ---- |
| `gemm_accepts_only_the_exact_lengths` | m・k・n を 0・1・3・4・5・9 の全部の組にし、`a`・`b`・`out` のそれぞれを、合う長さ・空・1 と 4 だけ短い・1 と 4 だけ長いの全部の組にする |
| `gemm_rejects_overflowing_dimensions` | m×k・k×n・m×n のどれかが `usize` に収まらない 7 組。一周した積が渡した長さと同じになる入力を含む |
| `elementwise_accepts_only_equal_lengths` | `a` と `out` の長さを 0〜17 の全部の組にし、`Relu`・`AddScalar(2.0)`・`AddScalar(NaN)` を当てる |
| `a_rejected_call_does_not_affect_the_next_call` | 断られた呼び出しの直後に、同じ `a` で長さの合う呼び出しをする |

### 確かめ方

```sh
cargo test -p fandhe-silicon-contract --features cpu-ops --test cpu_ops_length_mismatch
cargo test --release -p fandhe-silicon-contract --features cpu-ops --test cpu_ops_length_mismatch
```
