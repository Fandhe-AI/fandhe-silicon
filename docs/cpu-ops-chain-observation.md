# GEMM から部分 Top-k へ渡す連鎖の観測の確かめ（TASK-998）

private spec 側の記録に従う（ポインタのみ）。`docs/spec/05-tasks.md` の TASK-998。親 Issue は #1386。

## 連鎖の入力と 2 通りのスコアの 3 指標の試験（1/4）

この節の試験は #14735（PR #21958）。

### 所在

| 項目 | 内容 |
| ---- | ---- |
| 試験のファイル | `crates/contract/tests/cpu_ops_chain_observation.rs`（`Cargo.toml` の `[[test]]` に `required-features = ["cpu-ops", "test-support"]`） |
| 呼ぶ口 | `fandhe_silicon_contract::cpu_ops` の `CpuOps::gemm_scalar`・`CpuOps::gemm_simd`・`CpuOps::topk_partial_scalar`。型は `DefaultCpuOps`。所在の頁は `docs/cpu-ops.md`（TASK-1351・TASK-1352 のポインタ） |
| 入力 | `SplitMix64::new(GEMM_INPUT_SEED)` を、`GemmGateRow::Odd37x41x53` の `b_offset() + b_len()`（143,398）まで `skip` する。その位置から `next_signed_unit_f32()` で query を 128 件、続けて matrix を 20,000 × 128 件（行優先）作る。`GemmGateRow` の所在は TASK-1005 のポインタ |
| 連鎖 | `gemm(matrix, query, 20_000, 128, 1)` の出力 20,000 件を、そのまま `topk_partial_scalar(.., 64, ..)` へ渡す |
| 4 レーンの参照 | 試験の中の `four_lane_scores`。各行で 4 レーンに `mul_add` で積み、`(l0 + l1) + (l2 + l3)` で足す。式は `docs/cpu-ops-gemm-neon-rules.md` の `Form::Lanes` と同じ |
| 比べ | `compare_f32`（`T1`）、`reference_topk_f32`・`compare_topk`（TASK-24 のポインタ） |
| 関連の頁 | `docs/cpu-ops-gemm-neon-rules.md`（TASK-2446）・`docs/cpu-ops-topk-order.md`（TASK-2450） |

### 補助の関数

- `three_indices`: 次の 3 つを返す。
    - (i) 位置ごとのスロットの一致の件数
    - (ii) スロットの集合の対称差の件数（`BTreeSet` の `symmetric_difference`）
    - (iii) スコアの `to_bits()` の位置ごとの一致の件数
- `max_abs_diff`: 2 つの列の差の絶対値の最大を返す。

### 試験

| 試験 | cfg | 期待 |
| ---- | --- | ---- |
| `chain_input_has_the_recorded_shape` | なし | query の長さが 128、matrix の長さが 2,560,000、全要素が有限、読み始めの位置が 143,398 |
| `four_lane_scores_differ_from_scalar_scores_by_rounding` | 本体の `cfg!` が 2 つ。`all(target_arch = "wasm32", target_feature = "simd128")` では `gemm_simd` のビット一致の確かめを流さずに終える。`all(target_arch = "aarch64", target_feature = "neon")` が `gemm_simd` の期待を選ぶ | scalar と 4 レーンを `compare_f32(.., T1)` で比べると `compared()` が 20,000 で `is_match()`。ビットの違う要素がある。差の最大が `5.722046e-6`。`gemm_simd` は、neon が有効な aarch64 では 4 レーンの参照とビットまで一致し、それ以外（wasm32 の simd128 を除く）では `gemm_scalar` とビットまで一致する |
| `chain_three_indices_at_k64` | なし | k=64 の 3 指標が `(64, 0, 11)`。2 つの結果は、どちらも同じスコア列に対する `reference_topk_f32` と `compare_topk` で一致する。scalar のスコアの 64 番目と 65 番目の差が、差の最大の 1000 倍より大きい |
| `three_indices_detect_a_swap_and_a_replacement` | なし | 自分自身との比べは `(64, 0, 64)`。先頭 2 件を入れ替えた写しとの比べは (i)・(ii) が `(62, 0)`。最後の 1 件のスロットを `u32::MAX` に替えた写しとの比べは (ii) が 2 |

### 値

| 値 | 中身 | 出どころの試験 |
| -- | ---- | -------------- |
| 2 つのスコア列の差の最大 | `5.722046e-6` | `four_lane_scores_differ_from_scalar_scores_by_rounding` |
| k=64 の 3 指標 | 位置ごとのスロットの一致 64/64・上位集合の差 0 件・スコアのビット列の一致 11/64 | `chain_three_indices_at_k64` |
| k=64 の境界の差 | 64 番目と 65 番目のスコアの差は、差の最大の 1000 倍（`5.722046e-3`）より大きい。試験が固定しているのはこの不等式だけ | `chain_three_indices_at_k64` |

## 境界の差を小さくした入力の試験（2/4）

この節の試験は #14736（PR #21962）。

### 補助の関数

この節の試験だけが使う。

- `top_k_of`: 上位の件数 `k` を受けて `topk_partial_scalar` を呼ぶ。
- `slot_order`: スロット番号を、スコアの降順（`total_cmp`）、同点はスロット番号の昇順に並べる。
- `sets_differ_at`: 2 つの列の先頭 `k` 件のスロットの集合が違う `k` を、昇順に集める。

### 試験

| 試験 | cfg | 期待 |
| ---- | --- | ---- |
| `boundary_gap_below_rounding_changes_the_top_set` | なし | 集合が変わる `k` の列が 11 件。k=2177 で `three_indices` が `(2176, 2, 403)`、scalar の側だけにあるスロットが 39、4 レーンの側だけにあるスロットが 15994。k=2177 の境界の差が `9.536743e-7` で、`1.0e-6` より小さく、差の最大より小さい。k=64 では (ii) が 0 |

### 値

| 値 | 中身 |
| -- | ---- |
| 集合が変わる `k` | `2177, 2286, 3196, 3399, 3745, 7106, 12740, 13794, 14864, 16123, 18945`（11 件。64 を含まない） |
| k=2177 | 集合の差 2（scalar の側だけにスロット 39、4 レーンの側だけにスロット 15994）・位置ごとのスロットの一致 2176・スコアのビット列の一致 403・境界の差 `9.536743e-7` |

## 確かめ方

```sh
cargo test -p fandhe-silicon-contract --features test-support --test cpu_ops_chain_observation
```
