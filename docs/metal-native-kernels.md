# Metal の N のカーネルと投入

Metal の背後実装が N・G のカーネルを走らせる口（`NativeKernelOps::run`。型は [native-kernel-port.md](native-kernel-port.md)）を実装する。
ここでは経路 `Native` の 4 操作（f16 の積和・u32 と f32 の subgroup の総和・f32 の atomic の加算）を扱う（TASK-933 のポインタ）。
feature `native-blocking-wait` のビルドにだけある。

## 所在

| 内容 | 場所 |
| ---- | ---- |
| MSL のソース（4 入口） | `crates/contract/src/backend_metal/native_kernels.metal` |
| device に触らない部品（入口名・起動の値・params・検査の順） | `crates/contract/src/backend_metal.rs` の `native_run` |
| `MetalDevice` の `Device::native_kernels`・`NativeKernelOps::run`・パイプラインの表 | 同ファイルの `mod imp` |
| 試験 | 同ファイルの `native_kernel_tests`（device に触らない）と、`mod imp` の `native_kernel_device_tests`（`#[ignore]` 付き。4 操作の境界長・計算結果・印を実機で確かめる） |

## 入口と束縛

| 操作 | 入口名 | 入力 | 出力 | 印 | params | threadgroup のメモリ |
| ---- | ------ | ---- | ---- | -- | ------ | -------------------- |
| f16 の積和 | `fandhe_native_f16_fma_n` | 0・1・2 | 3 | 4 | 5 | なし |
| u32 の総和 | `fandhe_native_subgroup_sum_u32_n` | 0 | 1 | 2 | 3 | 番号 0・1024 バイト |
| f32 の総和 | `fandhe_native_subgroup_sum_f32_n` | 0 | 1 | 2 | 3 | 番号 0・1024 バイト |
| f32 の atomic の加算 | `fandhe_native_atomic_add_f32_n` | 0 | 1 | 2 | 3 | なし |

- params は 32 バイト（`n`・`m`・`base_group` が u64、`phase` が u32、残り 0。little endian）。
- 1 threadgroup は 256 thread で、全体の番号 0 の thread 0 だけが印へ `0x4E` を 1 回書く。
- 総和は `simd_sum` の後に threadgroup のメモリで束ね、256 要素のブロックごとに出力 1 要素を書く。
- atomic の加算は同じ入口を 2 回投入する。phase 0 が出力の `m` 要素を 0 にし、phase 1 が `x[i]` を `out[i % m]` へ加える（印は phase 1 だけが書く）。float の atomic は MSL 3.0 以上のときだけ定義する。

## 動き

- パイプラインは数学モード `Safe` の `MslWithOptions` で、device ごとに 1 回作って表に持つ。作成の失敗はそのまま返す。
- 照らす順は、ロスト、値（`check_operands`）、別の device のバッファ、能力の問合せの値（S2〜S6 でなければ `Unsupported { op, backend: Metal }`）。経路 `GpuEmulated` は検査の後に `Unsupported`。
- `Unsupported` のとき投入せず、出力と印に触れない。
- 投入は `dispatch_ex`・`submit`・`wait_blocking` で、完了を待って戻る。threadgroup の数が `max_dispatch_dims[0]` を超えるときは分けて投入する。
- 製品のビルドでは投入の門で `Unsupported { op: "submit" }` になる。

## 確かめ方

```bash
cargo test -p fandhe-silicon-contract --features backend-metal,native-blocking-wait native_kernel_tests
make verify
```
