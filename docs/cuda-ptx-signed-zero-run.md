# CUDA の `Ptx` の経路の -0.0 の追加入力（TASK-981）の所在と本リポの現状

TASK-981 の作業のうち、`Ptx` の経路で部分 Top-k の -0.0 を含む追加入力 4 件を流す試験の所在と、本リポで観測できる事実を置く。
spec の本文は転記しない（[spec-confidentiality](../.claude/rules/spec-confidentiality.md)）。

## 記録の所在

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-981。ポインタのみ）。内容・理由・経緯は本書に置かない。

## 所在

| 項目 | 事実 | 確かめ方 |
| ---- | ---- | -------- |
| `Ptx` の経路の試験の土台 | [cuda-ptx-run](cuda-ptx-run.md) | 同左 |
| 追加入力 4 件 | `fandhe_silicon_core::parity::case_inputs::additional_topk_inputs` | 下の「試験（1/2）」 |
| 試験 | `crates/contract/src/cuda_ptx_device_tests.rs` | 下の「試験（1/2）」 |

| 項目 | 値 |
| ---- | -- |
| ファイル | `crates/contract/src/cuda_ptx_device_tests.rs` |
| feature | `backend-cuda`・`native-blocking-wait`・`test-support` |
| `#[ignore]` | `requires a CUDA device` |

## 試験（1/2）

追加入力 1 件を `CaseInput::TopK` に写す関数 `additional_case_input` は、スコアをビット列のまま写すので -0.0 の符号を保ち、`k` も元と同じにする。

device に触らない試験（`pure_tests`）:

| 試験 | 照らす値 |
| ---- | -------- |
| `additional_case_inputs_keep_the_four_signed_zero_inputs` | 4 件の名前が順に `signed_zero_adjacent`・`signed_zero_separated`・`signed_zero_cut_at_k`・`signed_zero_repeated`。写した後のスコアのビット列と `k` が元と同じで、`k` は 1 以上スコアの長さ以下。-0.0 の要素は符号が負のまま |

device の要る試験（`device`）。本体を別のスレッドで流して 30 秒で打ち切り、1 回の投入の完了を 10 秒まで待つ:

| 試験 | 呼ぶ口 | 出す行 | 一致の条件 |
| ---- | ------ | ------ | ---------- |
| `ptx_pipelines_order_signed_zero_topk_inputs` | `Device::compute` の `create_pipeline`（`Ptx`）・`Device::queue` の `dispatch_ex`・`submit`・`wait_blocking`・`poll`・`Device::memory` の `download_blocking` | 入力ごとに `output case=<名前> len=<要素数> sha256=<64 桁> bytes=<16 進>`、流せなかった入力は `case=<名前> run failed: step=… kind=…`、最後に `cases matched=<n>/4` | 入力ごとに、手で計算した期待の並びと `compare_topk` で一致し、出力のバイト列も期待と同じ。4 件そろったときだけ一致 |

## 確かめ方

```bash
cargo test -p fandhe-silicon-contract --features backend-cuda,native-blocking-wait,test-support --lib cuda_ptx_device_tests::pure_tests
```
