# CUDA の背後実装の `Ptx` の入力のパイプラインの投入（TASK-524）の所在と本リポの現状

TASK-524 の作業のうち、NVRTC で作った PTX のテキストを `PipelineInput::Ptx` で渡して作ったパイプラインに 17 ケースの入力を流し、CPU の参照と比べる試験の所在と、本リポで観測できる事実を置く。
spec の本文は転記しない（[spec-confidentiality](../.claude/rules/spec-confidentiality.md)）。

## 記録の所在

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-524。ポインタのみ）。内容・理由・経緯は本書に置かない。

## 所在

| 項目 | 事実 | 確かめ方 |
| ---- | ---- | -------- |
| `Ptx` の入力のパイプラインの生成 | [cuda-create-pipeline-ptx](cuda-create-pipeline-ptx.md) | 同左 |
| dispatch の記録と投入 | [cuda-dispatch-record](cuda-dispatch-record.md) | 同左 |
| 17 ケースの入力と参照 | [parity-case-inputs](parity-case-inputs.md) | 同左 |
| 試験 | `crates/contract/src/cuda_ptx_device_tests.rs`（契約の crate の単体試験のビルドの中の module） | 下の「試験（1/2）」 |

## 試験（1/2）

module は `crates/contract/src/lib.rs` で、単体試験のビルドの `backend-cuda`・`native-blocking-wait`・`test-support` の feature の組で有効になる。カーネルは module の中の CUDA C の文字列の定数 3 つ（入口 `gemm_main`・`elementwise_relu_main`・`topk_partial_main`）で、試験が NVRTC にオプション `--gpu-architecture=compute_121`・`--frandom-seed=0x5eed` を渡して PTX のテキストにする。

device に触らない試験（`pure_tests`）:

| 試験 | 照らす値 |
| ---- | -------- |
| `the_17_cases_are_14_gemm_1_relu_and_2_topk_with_3096_outputs` | 17 ケースは GEMM 14・Relu 1・部分 Top-k 2 で、出力の要素数の合計は 3096 |
| `gemm_launch_covers_each_case_with_8x8_blocks` | GEMM の block は 8×8×1 で、block の数は列と行を覆う最小の数。14 ケースのうち 12 が `[1, 1, 1]`、2 が `[6, 5, 1]` |
| `relu_and_topk_launch_shapes` | Relu は block 64 スレッドで長さ 37 は `[1, 1, 1]`・65 は `[2, 1, 1]`、部分 Top-k は 1 block・1 スレッド。`u32` に収まらない長さは `SizeOverflow` |
| `byte_conversions_round_trip_and_reject_a_partial_word` | f32 と u32 のバイト列の変換はビット列を保ち、4 の倍数でない長さは `InvalidBytes` |
| `topk_entries_take_the_head_and_require_the_sentinel_after_it` | 部分 Top-k の出力の枠の先頭の件数を取り出し、残りの枠のスロットが `0xffffffff` でなければ `MissingSentinel`、長さが合わなければ `LengthMismatch` |
| `nvrtc_release_reads_the_version_of_the_toolkit_line` | PTX の見出しの `// Cuda compilation tools, release ` の行から版（最初の `,` の前まで）を取り出し、行が無ければ `None` |
| `output_line_writes_little_endian_bytes_and_their_sha256` | 出力の行は `output case=<名前> len=<要素数> sha256=<64 桁> bytes=<16 進>`。f32 は要素ごとの little endian の 4 バイト、部分 Top-k は 1 件ごとにスロットとスコアのビット列の little endian の 4 バイトずつ |
| `kernel_sources_declare_the_three_entries_and_the_options_are_fixed` | 3 つのソースはそれぞれ自分の入口の `extern "C" __global__ void` の宣言を 1 つ持ち、オプションは上の 2 つ |

device の要る試験（`device`）。どちらも本体を別のスレッドで流して 30 秒で打ち切り、1 回の投入の完了を 10 秒まで待つ。試験の枠（`judge_and_export`）で閾値 `t-1`・`t-2` を宣言して判定し、ラベルが OK でなければ失敗にする:

| 試験 | 呼ぶ口 | 照らす値 |
| ---- | ------ | -------- |
| `ptx_pipelines_run_the_17_cases_and_match_the_reference` | ケースごとに `Device::compute` の `create_pipeline`（`Ptx`）・`Device::queue` の `dispatch_ex`・`submit`・`wait_blocking`・`poll`・`Device::memory` の `download_blocking` | 17 ケースのすべてで作成と投入が通り、GEMM・Relu は T-1 と NaN・±Inf・±0 の規則（`compare_f32_with_special_values`）、部分 Top-k はスロットとスコアのビット列（`compare_topk`）で CPU の参照と一致する |
| `nvrtc_ptx_text_runs_the_17_cases_and_prints_the_outputs` | 上と同じ口 | 3 つの PTX のテキストの版の行の版が `13.0` で、17 ケースが上と同じ比べ方で一致する。渡したテキストごとに `ptx entry=<入口> release=<版> sha256=<64 桁>` の行を、ケースごとに上の出力の行を、標準出力に出す |

| 項目 | 値 |
| ---- | -- |
| ファイル | `crates/contract/src/cuda_ptx_device_tests.rs` |
| feature | `backend-cuda`・`native-blocking-wait`・`test-support` |
| `#[ignore]` | `requires a CUDA device` |

## 確かめ方

```bash
cargo test -p fandhe-silicon-contract --features backend-cuda,native-blocking-wait,test-support --lib cuda_ptx_device_tests
```

8 件が通り、2 件が `ignored` と数えられる。

## 段

| 段 | 内容 | Issue |
| -- | ---- | ----- |
| 1/2 | PTX の入力のパイプラインの投入の device の要る試験を ignore 付きで足す | #5001 |
