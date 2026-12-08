# Metal の N・G のカーネルと投入

Metal の背後実装が N・G のカーネルを走らせる口（`NativeKernelOps::run`。型は [native-kernel-port.md](native-kernel-port.md)）を実装する。
ここでは経路 `Native`（チップの命令）と `GpuEmulated`（別の命令での再現）の 4 操作（f16 の積和・u32 と f32 の subgroup の総和・f32 の atomic の加算）を扱う（TASK-933 のポインタ）。
feature `native-blocking-wait` のビルドにだけある。

## 所在

| 内容 | 場所 |
| ---- | ---- |
| MSL のソース（N・G の 8 入口） | `crates/contract/src/backend_metal/native_kernels.metal` |
| device に触らない部品（入口名・起動の値・params・検査の順） | `crates/contract/src/backend_metal.rs` の `native_run` |
| `MetalDevice` の `Device::native_kernels`・`NativeKernelOps::run`・パイプラインの表 | 同ファイルの `mod imp` |
| 試験 | 同ファイルの `native_kernel_tests`（device に触らない）と、`mod imp` の `native_kernel_device_tests`（`#[ignore]` 付き。4 操作の境界長・計算結果・印を device で確かめる）。出力の形の試験は `crates/contract/src/metal_native_kernel_device_tests.rs` |

## 入口と束縛

| 操作 | 入口名 | 入力 | 出力 | 印 | params | threadgroup のメモリ |
| ---- | ------ | ---- | ---- | -- | ------ | -------------------- |
| f16 の積和 | `fandhe_native_f16_fma_n` | 0・1・2 | 3 | 4 | 5 | なし |
| u32 の総和 | `fandhe_native_subgroup_sum_u32_n` | 0 | 1 | 2 | 3 | 番号 0・1024 バイト |
| f32 の総和 | `fandhe_native_subgroup_sum_f32_n` | 0 | 1 | 2 | 3 | 番号 0・1024 バイト |
| f32 の atomic の加算 | `fandhe_native_atomic_add_f32_n` | 0 | 1 | 2 | 3 | なし |
| f16 の積和（G） | `fandhe_native_f16_fma_g` | 0・1・2 | 3 | 4 | 5 | なし |
| u32 の総和（G） | `fandhe_native_subgroup_sum_u32_g` | 0 | 1 | 2 | 3 | 番号 0・1024 バイト |
| f32 の総和（G） | `fandhe_native_subgroup_sum_f32_g` | 0 | 1 | 2 | 3 | 番号 0・1024 バイト |
| f32 の atomic の加算（G） | `fandhe_native_atomic_add_f32_g` | 0 | 1 | 2 | 3 | なし |

- params は 32 バイト（`n`・`m`・`base_group` が u64、`phase` が u32、残り 0。little endian）。
- 1 threadgroup は 256 thread で、全体の番号 0 の thread 0 だけが印へ N は `0x4E`、G は `0x47` を 1 回書く。
- 総和は `simd_sum` の後に threadgroup のメモリで束ね、256 要素のブロックごとに出力 1 要素を書く。
- atomic の加算は同じ入口を 2 回投入する。phase 0 が出力の `m` 要素を 0 にし、phase 1 が `x[i]` を `out[i % m]` へ加える（印は phase 1 だけが書く）。float の atomic は MSL 3.0 以上のときだけ定義する。

## G のカーネル

- f16 の積和は f32 の `fma` で計算し、half へ変換して格納する。
- 総和は `simd_sum` を使わず、threadgroup のメモリへ 256 要素を置いて、128 から 1 までの幅の木の和で束ねる。各段の `threadgroup_barrier` は全 thread が通る位置に置く。
- atomic の加算は `atomic_uint` の `atomic_compare_exchange_weak_explicit` を、成功するまで繰り返して f32 の和を書く。float の atomic の命令は使わない。phase 0 が出力を 0 にする流れは N と同じ。
- G の入口は MSL の版の条件の外に置く。

## 動き

- パイプラインは数学モード `Safe` の `MslWithOptions` で、device ごとに 1 回作って表に持つ。作成の失敗はそのまま返す。
- 照らす順は、ロスト、値（`check_operands`）、別の device のバッファ、経路 `Native` は能力の問合せの値（S2〜S6 でなければ `Unsupported { op, backend: Metal }`）。経路 `GpuEmulated` は能力の問合せを見ずに投入する。
- `Unsupported` のとき投入せず、出力と印に触れない。
- 投入は `dispatch_ex`・`submit`・`wait_blocking` で、完了を待って戻る。threadgroup の数が `max_dispatch_dims[0]` を超えるときは分けて投入する。
- 製品のビルドでは投入の門で `Unsupported { op: "submit" }` になる。

## 確かめ方

```bash
cargo test -p fandhe-silicon-contract --features backend-metal,native-blocking-wait native_kernel_tests
make verify
```

## 出力の形の試験（4/5）

`crates/contract/src/metal_native_kernel_device_tests.rs` は、値を比べず出力の形だけを確かめる。単体試験のビルドにだけ置く。

- 純粋な試験（どの OS でも流れる）:
    - 長さの表（13 通り）と m の表（3 通り）。
    - 出力の長さ（総和は 256 要素ごとのブロック、atomic の加算は m）と、ブロックの区切り・atomic の入力の割り振り。
    - 番兵（`0xA5`）と印の初期値。
    - 形の判定の関数が、正しい形を通し、番兵のまま・余白の書き換え・印の違い・長さの不足を拒むこと。
- device の要る試験（macOS。`#[ignore = "requires a Metal device"]`）: 操作 × 経路ごとに、13 通りの長さ（atomic の加算は m ごとにも）で `run` を呼ぶ。
    - 出力の範囲の全要素が番兵から変わり、余白は `0xA5` のまま、印が経路の値（`0x4E`・`0x47`）になる。
    - 経路 `Native` が `Unsupported` を返す device では、能力の段階が S2〜S6 でないことを確かめ、出力と印が元のままであることを確かめる。

```bash
cargo test -p fandhe-silicon-contract --features backend-metal,test-support,native-blocking-wait metal_native_kernel_device_tests
```
