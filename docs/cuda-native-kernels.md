# CUDA の N・G のカーネルと投入

CUDA の背後実装が N・G のカーネルを走らせる口（`NativeKernelOps::run`。型は [native-kernel-port.md](native-kernel-port.md)）を実装する。
ここでは経路 `Native`（チップの命令）と `GpuEmulated`（命令を使わない再現）の 4 操作（f16 の積和・u32 と f32 の subgroup の総和・f32 の atomic の加算）を扱う（TASK-952 のポインタ）。
feature `native-blocking-wait` のビルドにだけある。

## 所在

| 内容 | 場所 |
| ---- | ---- |
| CUDA C のソース（N・G の 8 入口） | `crates/contract/src/backend_cuda/native_kernels.cu` |
| device に触らない部品（入口名・起動の値・params・検査の順） | `crates/contract/src/backend_cuda.rs` の `native_run` |
| `CudaDevice` の `Device::native_kernels`・`NativeKernelOps::run`・パイプラインの表 `native_pipelines` | 同ファイル |
| 試験 | 同ファイルの `native_kernel_tests`（device に触らない）と `native_kernel_device_tests`（`#[ignore]` 付き。境界の長さの出力の範囲・印（N は `0x4E`、G は `0x47`）、小さな整数の入力での出力の値と CPU の参照との一致（`both_routes_match_the_cpu_reference_values`。G・N の 4 操作、n は 1・256・257・1000）、能力の段階が低い device の拒否を device で確かめる） |

## 入口と束縛

| 操作 | 入口名 | 入力 | 出力 | 印 | params |
| ---- | ------ | ---- | ---- | -- | ------ |
| f16 の積和 | `fandhe_native_f16_fma_n` | 0・1・2 | 3 | 4 | 5 |
| u32 の総和 | `fandhe_native_subgroup_sum_u32_n` | 0 | 1 | 2 | 3 |
| f32 の総和 | `fandhe_native_subgroup_sum_f32_n` | 0 | 1 | 2 | 3 |
| f32 の atomic の加算 | `fandhe_native_atomic_add_f32_n` | 0 | 1 | 2 | 3 |

G の入口は末尾が `_g` の同じ 4 本（`fandhe_native_f16_fma_g`・`fandhe_native_subgroup_sum_u32_g`・`fandhe_native_subgroup_sum_f32_g`・`fandhe_native_atomic_add_f32_g`）で、束縛の slot は N と同じ。

- params は 32 バイト（`n`・`m`・`base_group` が u64、`phase` が u32、残り 0。little endian）。
- 1 block は 256 thread で、全体の番号 0 の thread 0 だけが印へ N は `0x4E`、G は `0x47` を 1 回書く。共有メモリは static の `__shared__` で、`dispatch_ex` の共有メモリの指定は空。
- ソースはヘッダを読まず（`#include` を持たない）、f16 の積和は inline PTX の `fma.rn.f16` で計算する。
- 総和は `__shfl_down_sync` で warp の中を束ね、8 つの warp の部分和を共有メモリで束ねて、256 要素のブロックごとに出力 1 要素を書く。
- atomic の加算は同じ入口を 2 回投入する。phase 0 が出力の `m` 要素を 0 にし、phase 1 が `x[i]` を `out[i % m]` へ `atomicAdd` で加える（印は phase 1 だけが書く）。

## G のカーネル

- f16 の積和は a・b・c を `cvt.f32.f16` で f32 にし、`fmaf` で計算して `cvt.rn.f16.f32` で f16 のビットへ丸める。
  積は f32 で正確だが、和を f32 に丸めてから f16 へ丸めるため、N の `fma.rn.f16`（1 回の丸め）とは二重丸めでまれに最終ビットが 1 つずれうる。値の試験は整数だけの入力でビット一致を確かめる。非整数の入力での N との比べは許容差で行う（この比べの試験はまだない）。
- 総和は共有メモリに 256 要素を置き、128 から 1 までの幅の木の和で束ねる。各段の `__syncthreads` は全 thread が通る位置に置く。
- atomic の加算は `unsigned int*` への `atomicCAS` を成功するまで繰り返して f32 の和を書く。phase の流れは N と同じ。
- G の入口は `__shfl` 系の命令と float の `atomicAdd` を使わない（ソースの走査で確かめる）。

## 動き

- パイプラインは `CudaC` の入力で、device ごとに（操作, 経路）ごとに 1 回作って表に持つ。作成の失敗はそのまま返す。
- 照らす順は、ロスト、値（`check_operands`）、別の device のバッファ、経路。`Native` は能力の問合せの値が S2〜S6 のときだけ通り、そうでなければ `Unsupported { op, backend: Cuda }`。`GpuEmulated` は能力の問合せを見ずに投入する。
- `Unsupported` のとき投入せず、出力と印に触れない。
- 投入は同じ記録先に `dispatch_ex` を積み、`submit` を 1 回呼んで `wait_blocking` で完了を待って戻る。block の数が `max_dispatch_dims[0]` を超えるときは分けて積む。
- 製品のビルドでは投入の門で `Unsupported { op: "submit" }` になる。

## 確かめ方

```bash
cargo test -p fandhe-silicon-contract --features backend-cuda,native-blocking-wait native_kernel_tests
make verify
```
