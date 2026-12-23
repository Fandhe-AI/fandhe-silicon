# N・G のカーネルを走らせる口の型

N・G のカーネルを走らせる口の型・`Device` の読み出し・試験用の device の答えの所在と動きをまとめる（TASK-933 のポインタ）。
カーネルを足す・変えるときにレビューで照らす点は [bundled-kernel-review.md](bundled-kernel-review.md)。

## 所在

| 内容 | 場所 |
| ---- | ---- |
| 型と trait と検査の純粋関数 | `crates/core/src/native_kernel.rs`（feature `native-blocking-wait` のビルドにだけある） |
| `Device::native_kernels`（既定は `None`） | `crates/core/src/device.rs` |
| 試験用の device の答え | `crates/core/src/stub_device.rs` |
| `Device` を包む `CallProbe` の転送 | `crates/contract/src/dispatch_call_probe.rs` |
| 試験 | `crates/core/tests/native_kernel_stub.rs`・`crates/core/tests/native_kernel_device_default.rs` |
| CUDA の実装 | `crates/contract/src/backend_cuda.rs`（説明は [cuda-native-kernels.md](cuda-native-kernels.md)） |

## 型の動き

- `NativeKernelOp`（`F16Fma`・`SubgroupSumU32`・`SubgroupSumF32`・`AtomicAdd`）と `NativeKernelRoute`（`Native`・`GpuEmulated`）は `#[non_exhaustive]`。
- `NativeKernelOp` は `name`（`Unsupported` の `op` に載せる名前）・`feature`（能力の問合せの鍵）・`input_count`（f16 の積和が 3、ほかは 1）を返す。
- `NativeKernelRoute::marker` は `Native` が `0x4E`、`GpuEmulated` が `0x47`。
- `NativeKernelRequest` は操作・経路・`n`・`m` を持つ。`m` は `AtomicAdd` のときだけ `Some`。
- `output_len` は f16 の積和が `n`、総和が `n` を 256 で切り上げた数、atomic の加算が `m`。
- `check_operands` は device に触らず、`m` の有無、`n == 0`、`m == Some(0)`、バイト数のあふれ、`max_buffer_bytes` の超過、入力の本数、入力・出力・印の大きさの不足、出力か印がほかの引数と同じバッファ、の順に `InvalidArgument` で拒む。印の大きさは `MARKER_BYTES`（4）。
- 同じバッファかは、ハンドルの世代・識別子・device の識別子の 3 つで照らす（大きさと用途は見ない）。入力どうしが同じバッファなのは通す。
- `NativeKernelOps::run` はメソッド 1 つ。印のバッファは呼び出し側が確保して 0 で埋めて渡す。

## 試験用の device の答え

- `native_kernels()` は `CpuOnly` が `None`、`ComputeOnly`・`Graphics` が `Some`。
- `run` はロストの `DeviceLost`、値の `InvalidArgument`、別の device のバッファの `DeviceMismatch`、経路 `Native` の `Unsupported` の順に照らす。能力の問合せが対応する段階を返さない鍵なので、`Native` は常に `Unsupported`。
- 通った要求は投入せず記録に積む（`native_kernel_requests`）。バッファの中身には触れない。
- `simulate_native_kernels_lost` はこの口の答えだけをロストにする。

## 確かめ方

```bash
cargo test -p fandhe-silicon-core --features test-support,native-blocking-wait --test native_kernel_stub --test native_kernel_device_default
cargo test -p fandhe-silicon-core --features native-blocking-wait --doc
make verify
```

### 出力の見方

- 1 本目の `native_kernel_device_default` は `ok. 2 passed; 0 failed`、`native_kernel_stub` は `ok. 7 passed; 0 failed`。
- doctest の行は `failed 0`。`native_kernel` の `compile_fail` の例（`NativeKernelOp`・`NativeKernelRoute`）は `... compile fail ... ok` で出る。
- 時点のコミットと CI の run は [docs/metal-native-kernels.md](metal-native-kernels.md) の「完了の条件の確かめ（5/5）」に書く。
