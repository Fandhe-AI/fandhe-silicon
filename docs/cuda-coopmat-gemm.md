# CUDA の協調行列の GEMM の試験（TASK-88）の所在と本リポの現状

TASK-88 の作業のうち、協調行列の GEMM の入力と CPU の参照を作る純粋な部品の所在と、本リポで観測できる事実を置く。
spec の本文は転記しない（[spec-confidentiality](../.claude/rules/spec-confidentiality.md)）。

## 記録の所在

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-88。ポインタのみ）。内容・理由・経緯は本書に置かない。

## 所在

| 項目 | 事実 | 確かめ方 |
| ---- | ---- | -------- |
| 部品と試験 | `crates/contract/src/cuda_coopmat_device_tests.rs`（契約の crate の単体試験のビルドの中の module） | 下の「確かめ方」 |
| 使う共通の部品 | core の `parity` の GEMM の入力・binary16・CPU の参照、`hash` の SHA-256 | [gemm-test-inputs](gemm-test-inputs.md)・[sha256-hash](sha256-hash.md) |

module は `crates/contract/src/lib.rs` で、単体試験のビルドの `backend-cuda`・`native-blocking-wait`・`test-support` の feature の組で有効になる。device にも cudarc にも触れない。

## 入力と参照（1/5）

| 部品 | 振る舞い |
| ---- | -------- |
| 形 | 5 つ（`sq512`・`sq2048`・`sq4096`・`rect4096x1024x4096`・`odd37x41x53`）。番号は並びの位置 0〜4 |
| seed | `GEMM_INPUT_SEED ^ ((形の番号 × 2 + 行列 + 1) << 40)`。行列は A が 0、B が 1 |
| 値 | A（M×K）と B（K×N）を別々の流れから `next_signed_unit_f32` で行優先に取る |
| f16 | 最近接偶数で丸める。f32 の写しは f16 を正確に広げた値 |
| v2 | A だけに特殊値を置く。(0,0) は NaN `0x7e00`、(1,1) は +Inf `0x7c00`、(2,2) は −Inf `0xfc00`、行 3 は全要素 −0 `0x8000`、行 4 は全要素 +0 `0x0000`。f32 の写しは置いた後の f16 を広げ直す。B は v1 と同じ。行が 5 未満か列が 3 未満なら拒否 |
| 詰め物 | 行と列を 16 の倍数へ切り上げ、増えた所を `0x0000` で埋める。A は M'×K'、B は K'×N' |
| 取り除き | M'×N' の出力から左上の M×N を取り出す |
| 参照 | v1 は `reference_gemm_f32`。v2 は A の行 0〜4 を 5×K×N の GEMM で計算し直して、v1 の参照の先頭 5 行と差し替える |
| 起動の形 | groups は `[N'/16, M'/16, 1]`、threads は `[32, 1, 1]`。寸法だけで求める |
| バイト列 | f32・u16 とも little endian。4 の倍数でない長さは拒否 |
| 行の書式 | `input shape=<形> kind=<v1\|v2> name=<a_f32\|b_f32\|a_f16\|b_f16> len=<要素数> sha256=<64 桁>`、`output shape=<形> kind=<v1\|v2> entry=<入口名> len=<要素数> sha256=<64 桁>` |

積・切り上げ・`u32` への変換は checked で行う。入力・参照・詰め物・語の列の組み立ての確保は `try_reserve_exact` で行い、失敗は値を含まない固定の文言のエラーで返す。バイト列への変換と行の文字列の組み立ての確保は通常の確保で、失敗を返さない。

device に触らない試験（`pure_tests`）:

| 試験 | 照らす値 |
| ---- | -------- |
| `shapes_are_the_five_gate_rows_in_order` | 5 つの形の名前と寸法 |
| `operand_seeds_xor_the_shape_and_operand_number_shifted_by_40` | seed の式と 10 個がすべて異なること、あふれの拒否 |
| `values_are_drawn_row_major_from_one_stream_per_operand` | 長さ、先頭と末尾の値が同じ seed の流れと一致、A と B が別の流れ |
| `f16_rounding_and_f32_copy_round_trip_exactly` | f16 の丸めと f32 の写しの往復 |
| `v2_places_nan_infinities_and_signed_zero_rows_on_a_only` | 特殊値の位置とビット列、B と他の要素が v1 と同じ |
| `v2_rejects_a_shape_with_fewer_than_5_rows_or_3_columns` | 形が小さい・長さ違いの拒否 |
| `padding_rounds_up_to_16_and_fills_zero` | 切り上げ、元の位置の保持、0 埋め、あふれ・長さ違いの拒否 |
| `unpadding_takes_the_top_left_m_by_n` | 左上の取り出しと長さ違いの拒否 |
| `v2_reference_replaces_rows_0_to_4_and_matches_a_full_recompute` | v2 の参照が全体の計算し直しとビットで一致、行 5 以降は v1 と一致 |
| `launch_covers_the_padded_output_with_one_warp_per_16x16_tile` | 形ごとの groups と threads、あふれの拒否 |
| `byte_conversions_are_little_endian_and_reject_a_partial_word` | little endian の並びと往復、端数の拒否 |
| `input_and_output_lines_carry_the_shape_kind_name_len_and_sha256` | 行の欄の並びと 64 桁の小文字の 16 進の sha256 |

## 確かめ方

```bash
cargo test -p fandhe-silicon-contract --features backend-cuda,native-blocking-wait,test-support --lib cuda_coopmat_device_tests
```

12 件が通り、`ignored` は 0 件。
