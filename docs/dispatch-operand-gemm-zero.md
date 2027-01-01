# GEMM の 2 番目の次元が 0 の宣言の拒否の試験

`validate_dispatch_operands` は、長さ 0 の次元を持つ宣言を、次元の位置によらず `C8` で拒む。
宣言は並び順（`slot` の番号順ではない）に 1 件ずつ調べる。
0 を持つ最初の宣言より前の宣言が、必要バイト数の `u64` のあふれも `max_buffer_bytes` の超過も起こさないとき、
文言は `C8: slot {slot}: shape contains a zero-length dimension` で、`slot` はその最初の宣言のもの。
対応は TASK-477（private spec 側の記録に従う。ポインタのみ）。

## 試験

`crates/core/tests/execution_dispatch_check.rs` にある。GEMM の宣言は A=`[M, K]`（slot 0）・B=`[K, N]`（slot 1）・C=`[M, N]`（slot 2）の F32。

| 試験 | 形 | 結果 |
| ---- | -- | ---- |
| `c8_gemm_zero_n_names_the_first_zero_slot` | M=3・K=4・N=0 | slot 1 の `C8` |
| `c8_gemm_zero_k_names_the_first_zero_slot` | M=3・K=0・N=2 | slot 0 の `C8` |
| `c8_zero_second_dimension_is_rejected` | `[3, 0]` の宣言 1 件（slot 0） | slot 0 の `C8` |
| `c8_gemm_without_zero_dimension_is_accepted` | M=3・K=4・N=2 | `Ok(())` |

## 生成した入力の試験

`crates/contract/src/backend_metal.rs` の `prechecked_record_tests` にある次の 2 本。説明は [metal-checked-bindings](metal-checked-bindings.md)。

- `generated_operands_get_the_same_result_from_every_check`
- `generated_operands_cover_repeats_offsets_and_alignments`

## 関連

- [dispatch-operand-check](dispatch-operand-check.md)

## 確かめ方

どちらも device は要らない。

```bash
cargo test -p fandhe-silicon-core --test execution_dispatch_check
cargo test -p fandhe-silicon-contract --features backend-metal --lib -- prechecked_record_tests
```
