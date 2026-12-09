# 部分 Top-k の番兵の確かめ（TASK-2453）

## 番兵が現れる入力の試験（1/2）

private spec 側の記録に従う（ポインタのみ）。`docs/spec/05-tasks.md` の TASK-2453。親 Issue は #2345、この節（1/2）は #19770。

### 所在

| 項目 | 内容 |
| ---- | ---- |
| 試験のファイル | `crates/contract/tests/cpu_ops_topk_reference.rs`（`Cargo.toml` の `[[test]]` に `required-features = ["cpu-ops", "test-support"]`。既にある設定） |
| 呼ぶ口 | `fandhe_silicon_contract::cpu_ops` の `CpuOps::topk_partial_scalar`・`CpuOps::topk_partial_simd`。型は `DefaultCpuOps`・`ReferenceCpuOps`。所在の頁は `docs/cpu-ops.md`（TASK-1352 のポインタ） |
| 入力 | 各試験の中の（名前、スコアの列、k、`out` の長さ）の表。大きい列は同じファイルの `batch_input`・`ties_input`・`non_finite_input`。並びの規則の試験の頁は `docs/cpu-ops-topk-order.md`（TASK-2450 のポインタ）、バイトの列の比べの頁は `docs/cpu-ops-topk-simd-bytes.md`（TASK-2452 のポインタ） |

### 試験

| 試験 | 確かめる値 |
| ---- | ---------- |
| `topk_sentinel_when_finite_fewer_than_k` | 有限のスコアが k 件に満たない 6 通りの入力（有限 0 件・1 件・k-1 件・同点と非有限の混在・k が 1・`out` が k より長い）。先頭の件が期待と一致し、n 件目以降が番兵 `(u32::MAX, f32::NEG_INFINITY)`。`ReferenceCpuOps::SENTINEL` が番兵の値と等しい |
| `topk_short_out_writes_out_len_entries` | `out` が k より短い 8 通りの入力。書く件数が `out` の長さと有限の件数の小さい方で、`out` の長さが 0 でも `Ok` |
| `topk_empty_scores_and_zero_k_fill_sentinel` | スコア列が空・k が 0 の 7 通りの入力。候補を書く件数が 0 で、`out` の全件が番兵 |
| `topk_sentinel_expectation_detects_divergence` | 期待を作る関数の出力について、自分自身との比べが 0、番兵の位置を別の組に替えた写しとの比べと最後の候補と最初の番兵を入れ替えた写しとの比べが 0 より大きい値、最後の候補のスコアのビットの最下位を反転した写しとの比べが 1、最後の 1 件を落とした写しとの比べが `None` |

どの入力も、2 型のそれぞれで scalar 版と SIMD 版を `out` の前詰めの値を別々にして呼ぶ。渡す範囲の後ろに置いた見張りの値が呼んだ後も変わらないこと、2 つのメソッドの出力のバイトの列が一致することも確かめる。

補助の関数は次のとおり。

- `expected_partial`: 有限のスコアだけを、スコアの全順序の降順・同点はスロット番号の昇順に並べ、先頭 n 件の後ろを番兵にした期待と、n を返す。CPU 参照も製品の関数も呼ばない。
- `check_sentinel_case`: 1 件の入力を 2 型 × 2 メソッドに流して上の項目を確かめ、型ごとに片側の出力のバイト数を足して返す。

### 確かめ方

```sh
cargo test -p fandhe-silicon-contract --features test-support --test cpu_ops_topk_reference
```
