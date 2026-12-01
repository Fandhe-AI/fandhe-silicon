# CUDA の背後実装のカーネルの仮引数の位置と大きさの取り出し（TASK-532）の所在と本リポの現状

TASK-532 の作業のうち、CUDA の背後実装がカーネルの仮引数の数と、仮引数ごとの位置と大きさを取り出す部分の所在と、本リポで観測できる事実を置く。
spec の本文は転記しない（[spec-confidentiality](../.claude/rules/spec-confidentiality.md)）。

## 記録の所在

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-532。ポインタのみ）。内容・理由・経緯は本書に置かない。

## 所在

| 項目 | 事実 | 確かめ方 |
| ---- | ---- | -------- |
| 値の型 | `crates/contract/src/backend_cuda.rs` の非公開の `KernelParam`。欄は `offset` と `size` の 2 つ（どちらもバイト数） | 同左 |
| 1 つの番号の問合せ | 非公開の関数 `kernel_param_info`。`cuFuncGetParamInfo` を呼ぶ。`kernel_param_size` は、この関数の値から大きさだけを返す | 同左 |
| 版の照らし | 非公開の関数 `kernel_param_info_gate` | 同左 |
| 並びの組み立て | 非公開の関数 `collect_kernel_params`。device にも CUDA の API にも触らない | 同左 |
| device の口 | `CudaDevice` の非公開のメソッド `kernel_params`。関数を受け、保持した driver の版を `kernel_param_info_gate` に照らし、仮引数の並びを返す | 同左 |
| device に触らない試験 | `backend_cuda.rs` の `kernel_param_tests` module の 5 本 | 下の「確かめ方」 |
| device の要る試験 | `backend_cuda.rs` の `kernel_param_device_tests` module の 4 本 | 下の「device の要る試験（2/3）」 |

## 仮引数の位置と大きさの取り出し（1/3）

### 版の照らし

`kernel_param_info_gate` は、保持した driver の版（`cuDriverGetVersion` の値）を次の値に写す。

| 保持した driver の版 | 返す値 |
| -------------------- | ------ |
| 12040 より小さい（0 と負の値を含む） | `Unsupported`（`op` は `kernel_params`） |
| 12040 以上 | `Ok(())` |

### 並びの組み立て

- `collect_kernel_params` は、番号 0 から順に問合せの閉包を呼び、最初に `None` を返した番号で止めて、それより前の値を番号の順に並べて返す。閉包を呼ぶのは、仮引数の数に 1 を足した回数。
- 閉包が失敗を返したら、その番号で止めて失敗をそのまま返す。
- 番号 0 から 32764 までの 32765 回を問うても `None` が返らなければ、`BackendFailure`（`op` は `cuFuncGetParamInfo`、`detail` は `the kernel reports more than 32764 parameters`）。
- 並べる値は `offset` と `size` だけで、仮引数の型は持たない。

### device に触らない試験

| 試験 | 照らす値 |
| ---- | -------- |
| `kernel_param_tests::the_device_entry_takes_a_function_and_returns_the_params` | `kernel_params` が `fn(&CudaDevice, &CudaFunction) -> Result<Vec<KernelParam>, ContractError>` に当てはまる |
| `kernel_param_tests::the_gate_passes_from_driver_12040` | 12039・0・-1 が `op` が `kernel_params` の `Unsupported`、12040・13000 が `Ok(())` |
| `kernel_param_tests::params_are_collected_up_to_the_first_missing_index` | 6 つの値の後に `None` を返す閉包で 6 つの並びを返し、問うた番号が 0〜6。最初に `None` を返す閉包で空の並びを返し、問うた番号が 0 だけ |
| `kernel_param_tests::a_query_failure_stops_and_is_returned_as_is` | 番号 1 で失敗を返す閉包で、その失敗を返し、問うた番号が 0 と 1 |
| `kernel_param_tests::a_kernel_past_the_query_limit_is_a_backend_failure` | 常に値を返す閉包で上の `BackendFailure` を返し、閉包を 32765 回呼ぶ。番号 32764 で `None` を返す閉包で 32764 個の並びを返す |

### 確かめ方

```bash
cargo test -p fandhe-silicon-contract --features backend-cuda --lib backend_cuda::kernel_param_tests
cargo test -p fandhe-silicon-contract --features backend-cuda --test backend_cuda_unsafe_count
```

1 本目は `5 passed; 0 failed; 0 ignored` になる。

## device の要る試験（2/3）

どれも `#[ignore = "requires a CUDA device"]` が付き、本体を別のスレッドで流して 30 秒で打ち切る。
`CudaC` の入力で、slot を 0 から仮引数の数だけ並べた配置のパイプラインを `create_pipeline` で作り、パイプラインの表に置いた関数を `kernel_params` に渡す。

| 試験 | 入口名 | 照らす並び（`offset`・`size`） |
| ---- | ------ | ------------------------------ |
| `kernel_param_device_tests::gemm_params_are_three_buffers_and_three_u32` | `gemm_main` | (0, 8)・(8, 8)・(16, 8)・(24, 4)・(28, 4)・(32, 4) |
| `kernel_param_device_tests::relu_params_are_two_buffers_and_one_u32` | `elementwise_relu_main` | (0, 8)・(8, 8)・(16, 4) |
| `kernel_param_device_tests::topk_params_are_three_buffers_and_two_u32` | `topk_partial_main` | (0, 8)・(8, 8)・(16, 8)・(24, 4)・(28, 4) |

`kernel_param_device_tests::an_old_driver_version_is_unsupported` は、`elementwise_relu_main` の関数を作った後に、開いた device の保持した driver の版を 12039 にし、`kernel_params` が `Unsupported`（`op` は `kernel_params`）を返すことを照らす。

```bash
cargo test -p fandhe-silicon-contract --features backend-cuda --lib backend_cuda::kernel_param_device_tests
```

`0 passed; 0 failed; 4 ignored` になる。

## 段

| 段 | 内容 | Issue |
| -- | ---- | ----- |
| 1/3 | カーネルの仮引数の位置と大きさの取り出しを実装する | #13472 |
| 2/3 | 仮引数の位置と大きさの device の要る試験を足す | #13473 |
