# CUDA の背後実装の `CudaC` の入力のフローの投入（TASK-525）の所在と本リポの現状

TASK-525 の作業のうち、`PipelineInput::CudaC` で作った 5 つのパイプラインで GEMM→加算→Relu とバッチの積和→部分 Top-k を流し、CPU の参照と比べる試験の所在と、本リポで観測できる事実を置く。
spec の本文は転記しない（[spec-confidentiality](../.claude/rules/spec-confidentiality.md)）。

## 記録の所在

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-525。ポインタのみ）。内容・理由・経緯は本書に置かない。

## 所在

| 項目 | 事実 | 確かめ方 |
| ---- | ---- | -------- |
| `CudaC` の入力のパイプラインの生成 | [cuda-create-pipeline](cuda-create-pipeline.md) | 同左 |
| dispatch の記録と投入 | [cuda-dispatch-record](cuda-dispatch-record.md) | 同左 |
| GEMM の入力と参照 | [gemm-test-inputs](gemm-test-inputs.md) | 同左 |
| 試験 | `crates/contract/src/cuda_cudac_flow_device_tests.rs`（契約の crate の単体試験のビルドの中の module） | 下の「試験（1/2）」 |

## 試験（1/2）

module は `crates/contract/src/lib.rs` で、単体試験のビルドの `backend-cuda`・`native-blocking-wait`・`test-support` の feature の組で有効になる。カーネルは module の中の CUDA C の文字列の定数 5 つ（入口 `gemm_tiled`・`ew_add_f32`・`ew_relu_f32`・`batch_scores`・`batch_topk_partial`。どれもヘッダを読まない）。

device に触らない試験（`pure_tests`）:

| 試験 | 照らす値 |
| ---- | -------- |
| `flow_rows_have_their_input_and_addend_lengths` | GEMM の 3 つの形状（37×41×53・512³・2048³）の入力の長さと、加算の第 2 項の長さ・先頭の値・再現性 |
| `gemm_launch_covers_columns_and_rows_with_16x16_blocks` | GEMM の block は 16×16×1 で、block の数は列と行を覆う最小の数（37×41 は `[3, 3, 1]`・512² は `[32, 32, 1]`・2048² は `[128, 128, 1]`）。`u32` に収まらない大きさは `SizeOverflow` |
| `elementwise_launch_uses_256_threads_and_rejects_zero` | 加算と Relu の block は 256 スレッドで、長さ 1517 は `[6, 1, 1]`。長さ 0 は `LengthMismatch`、`u32` に収まらない長さは `SizeOverflow` |
| `batch_launch_shapes_and_scale_checks` | 積和の block は 16×16×1 で、文書 20000・クエリ 64 は `[1250, 4, 1]`、文書 100000 は `[6250, 4, 1]`。部分 Top-k はクエリ 1 本に 256 スレッドの block 1 つ。`k` が 0 または 16 を超えると `InvalidK`、次元の 0 は `EmptyScale` |
| `each_dispatch_takes_one_constant_of_packed_u32` | 1 回の dispatch の定数は 1 個で、`u32` を並べたバイト列（GEMM は `m`・`n`・`k` の 12 バイト、積和は文書の数・次元・クエリの数、部分 Top-k は文書の数・`k`） |
| `flow_reference_is_ascending_mul_add_then_add_then_relu` | GEMM の参照は `k` の昇順の `mul_add`、加算は和、Relu は正の値をそのまま・それ以外（NaN・`-0.0` を含む）を `+0.0` にする。長さが合わなければ `LengthMismatch` |
| `scores_reference_and_inputs_are_deterministic` | 積和の参照は次元の昇順の `mul_add` で、クエリと文書の入力は同じ seed から同じ値になる。長さが合わなければ `LengthMismatch` |
| `merge_candidates_drops_sentinels_and_orders_by_total_order_then_index` | 部分 Top-k の候補の併合は、有限でない得点と番号 `0xffffffff` の枠を外し、全順序の降順・同点は番号の昇順に `k` 件を返す。長さが合わなければ `LengthMismatch` |
| `byte_conversions_and_the_output_line` | f32 と u32 のバイト列の変換はビット列を保ち、4 の倍数でない長さは `InvalidBytes`。出力の行は `output <タグ> len=<要素数> bytes=<バイト数> sha256=<64 桁>` で、バイト列は要素ごとの little endian の 4 バイト |
| `kernel_sources_declare_their_entries_without_headers` | 5 つのソースはそれぞれ自分の入口の `extern "C" __global__ void` の宣言を 1 つ持ち、`#include` を持たない |

device の要る試験（`device`）。どれも入力と CPU の参照を作ってから、device の部分を別のスレッドで流して 60 秒で打ち切り、1 回の投入の完了を 10 秒まで待つ。試験の枠（`judge_and_export`）で判定し、ラベルが OK でなければ失敗にする:

| 試験 | 呼ぶ口 | 照らす値 |
| ---- | ------ | -------- |
| `cudac_gemm_add_relu_odd_matches_reference`・`cudac_gemm_add_relu_sq512_matches_reference`・`cudac_gemm_add_relu_sq2048_matches_reference` | `Device::compute` の `create_pipeline`（`CudaC`）を 3 回・`Device::queue` の `dispatch_ex` を 1 つの記録先に 3 回・`submit` を 1 回・`wait_blocking`・`poll`・`Device::memory` の `download_blocking` | 37×41×53・512³・2048³ の GEMM・加算・Relu の 3 段の出力が、どれも閾値 `t-1` で CPU の参照と一致する。段ごとに `output flow=a shape=<形状> stage=<段>` の出力の行を標準出力に出す |
| `cudac_scores_and_topk_small_match_reference`・`cudac_scores_and_topk_large_match_reference` | `create_pipeline`（`CudaC`）を 2 回・`dispatch_ex` を 1 つの記録先に 2 回・`submit` を 1 回・`wait_blocking`・`poll`・`download_blocking` | 文書 20000・100000（次元 128・クエリ 64）の得点が閾値 `t-1` で CPU の参照と一致し、候補の併合が 64 本のクエリのすべてで同じ得点の全量からの Top-k（`k` は 10）とビット列で一致する（`t-2`）。得点・候補の番号・候補の得点の `output flow=b scale=<規模> kind=<種類>` の出力の行を標準出力に出す |

| 項目 | 値 |
| ---- | -- |
| ファイル | `crates/contract/src/cuda_cudac_flow_device_tests.rs` |
| feature | `backend-cuda`・`native-blocking-wait`・`test-support` |
| `#[ignore]` | `requires a CUDA device` |

## 確かめ方

```bash
cargo test -p fandhe-silicon-contract --features backend-cuda,native-blocking-wait,test-support --lib cuda_cudac_flow_device_tests
```

10 件が通り、5 件が `ignored` と数えられる。

## 段

| 段 | 内容 | Issue |
| -- | ---- | ----- |
| 1/2 | CUDA C の入力のフローの device の要る試験を ignore 付きで足す | #5007 |
