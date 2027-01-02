# Metal の N・G のカーネルと投入

Metal の背後実装が N・G のカーネルを走らせる口（`NativeKernelOps::run`。型は [native-kernel-port.md](native-kernel-port.md)）を実装する。
ここでは経路 `Native`（チップの命令）と `GpuEmulated`（別の命令での再現）の 4 操作（f16 の積和・u32 と f32 の subgroup の総和・f32 の atomic の加算）を扱う（TASK-933 のポインタ）。
feature `native-blocking-wait` のビルドにだけある。
カーネルを足す・変えるときにレビューで照らす点は [bundled-kernel-review.md](bundled-kernel-review.md)。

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
同じファイルには、読み戻した値を経路の突き合わせの道具で照らす試験もある（[route-evidence.md](route-evidence.md)）。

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

## 完了の条件の確かめ（5/5）

### 時点

- 時点のコミット: `d5b4faf0`（4/5 の `89f63814` を祖先に持つ。`git merge-base --is-ancestor 89f63814 d5b4faf0` が終了コード 0）。
- main の push の CI（`ci.yml`）の run `47977151879` が `success`（headSha は `d5b4faf0f357be70d358642e91eca5766ff85596`）。
- `89f63814` と `d5b4faf0` の間の差分は、N・G のカーネルの口・Metal の入口・試験のどのファイルにも及ばない。

### 確かめ方（device に触れない）

```bash
cargo test -p fandhe-silicon-contract --features backend-metal,native-blocking-wait --lib backend_metal::native_kernel_tests
cargo test -p fandhe-silicon-contract --features backend-metal,test-support,native-blocking-wait --lib metal_native_kernel_device_tests
cargo test -p fandhe-silicon-contract --features backend-metal --test backend_metal_unsafe_count
make verify
```

### 出力の見方

- 1 本目は `test result: ok. 10 passed; 0 failed`（`backend_metal::native_kernel_tests` の 10 本）。
- 2 本目は `ok. 10 passed; 0 failed`（`metal_native_kernel_device_tests::pure_tests` の 10 本）。Linux では device の要る試験はコンパイルされず、件数に入らない。
- 3 本目は `ok. 1 passed; 0 failed`。
- macOS のビルドでは、device の要る試験が `ignored, <理由>` の行で出る（`--ignored` を付けない限り流れない）。
    - `backend_metal::imp::native_kernel_device_tests` の 4 本（`ignored, touches the Metal device; run only in a dedicated device session` が 3 本、`ignored, requires a Metal device` が 1 本）。
    - `metal_native_kernel_device_tests::device` の 12 本（すべて `ignored, requires a Metal device`）。

### device の要る試験の名前と流し方

`backend_metal::imp::native_kernel_device_tests`:
`f16_fma_computes_every_element_and_writes_the_marker`・`subgroup_sums_match_the_per_block_totals_and_write_the_marker`・`atomic_add_clears_the_output_then_accumulates_and_writes_the_marker`・`gpu_emulated_route_runs_every_op_and_writes_the_g_marker`。

`metal_native_kernel_device_tests::device`:
`f16_fma_native_output_shape`・`f16_fma_gpu_emulated_output_shape`・`subgroup_sum_u32_native_output_shape`・`subgroup_sum_u32_gpu_emulated_output_shape`・`subgroup_sum_f32_native_output_shape`・`subgroup_sum_f32_gpu_emulated_output_shape`・`atomic_add_native_m1_output_shape`・`atomic_add_native_m64_output_shape`・`atomic_add_native_m4096_output_shape`・`atomic_add_gpu_emulated_m1_output_shape`・`atomic_add_gpu_emulated_m64_output_shape`・`atomic_add_gpu_emulated_m4096_output_shape`。

流すときは macOS で `--ignored` を付け、名前の前方一致で絞る。

```bash
cargo test -p fandhe-silicon-contract --features backend-metal,test-support,native-blocking-wait --lib -- --ignored metal_native_kernel_device_tests::device
cargo test -p fandhe-silicon-contract --features backend-metal,native-blocking-wait --lib -- --ignored backend_metal::imp::native_kernel_device_tests
```

### CI のログで確かめる

```bash
gh run view --job <job の ID> --log | grep native_kernel
```

- Linux の `make verify` の job には、上の 20 本が `... ok` で出て、device の要る試験の行は出ない。
- macOS の `make verify + build-profiles` の job には、純粋な 20 本が `... ok`、device の要る 16 本が `... ignored, <理由>` で出る。

## 照らした結果（8 入口）

[bundled-kernel-review.md](bundled-kernel-review.md) の 4 つの点に、入口ごとに照らした結果（TASK-2968 のポインタ）。`i` は `(base_group + threadgroup の番号) * 256 + thread の番号`、`g` は `base_group + threadgroup の番号` で、どちらも `ulong`。

| 入口 | 範囲 | 終わること | 要る機能 |
| ---- | ---- | ---------- | -------- |
| `fandhe_native_f16_fma_n` | `a`・`b`・`c`・`out` の `[i]` は `i < n` の中 | 繰り返しなし | `SHADER_F16` |
| `fandhe_native_f16_fma_g` | 同上 | 繰り返しなし | なし（`half` と `float` の `fma` だけ） |
| `fandhe_native_subgroup_sum_u32_n`・`fandhe_native_subgroup_sum_f32_n` | `x[i]` は `i < n` の中。`out[g]` の `g` は `n` を 256 で切り上げた数より小さい。`partials` の添字は simdgroup の番号で 256 より小さい | 束ねる繰り返しは simdgroup の数（256 以下）。バリアは全 thread が 1 回通る | `SUBGROUP` |
| `fandhe_native_subgroup_sum_u32_g`・`fandhe_native_subgroup_sum_f32_g` | `x[i]` と `out[g]` は同上。`buf` の添字は `tid` と `tid + s`（`tid < s`、`s <= 128`）で 256 より小さい | 幅 `s` が 128 から 1 までの 8 回。バリアは全 thread が 9 回通る | なし（threadgroup のメモリとバリアだけ） |
| `fandhe_native_atomic_add_f32_n` | phase 0 の `out[i]` は `i < m` の中。phase 1 の `x[i]` は `i < n` の中、`out[i % m]` は `m` より小さい | 繰り返しなし | `SHADER_FLOAT32_ATOMIC`（MSL 3.0 以上のときだけ定義する） |
| `fandhe_native_atomic_add_f32_g` | 同上 | 比較交換が失敗したときだけやり直す（下の 3 点） | なし（`atomic_uint` の比較交換だけ） |

どの入口にも共通すること:

- 印は `marker[0]` だけで、全体の番号 0 の thread 0 が書く。印のバッファは 4 バイト以上。
- threadgroup の数は、ホストの `native_launch_plan` が、`n`（atomic の加算の phase 0 は `m`）を 256 で切り上げて決める。余りの thread は、上の `if` か `i < n` の条件で、渡したバッファの要素を読み書きしない（総和の入口では、入力の値を 0 として総和に加わり、threadgroup のメモリも読み書きする）。
- 添字の計算は `ulong` で、`n`・`m` と要素のバイト数の積はホストの `check_operands` があふれと `max_buffer_bytes` の超過を拒むので、あふれない。
- 剰余の右辺の `m` は、`check_operands` が 0 を拒む。
- 総和の threadgroup のメモリは 1024 バイト（256 × 4）。
- 束縛は、入力 0..k（`device const`）・出力 k・印 k+1・定数 k+2。
- 出力と印は、ほかの引数と同じバッファを `check_operands` が拒む。同じ要素を複数の thread が触る所は、atomic の加算の `out` だけで、`atomic_store_explicit`・`atomic_load_explicit`・比較交換・`atomic_fetch_add_explicit` を使う。threadgroup のメモリは、段ごとにバリアで分ける。
- 経路 `Native` は、鍵の答えが S2〜S6 でなければ、投入の前に `Unsupported` を返す。

`fandhe_native_atomic_add_f32_g` のやり直し:

1. やり直しは同じ `out[j]` の比較交換だけで、ほかの thread の特定の書き込みを待たない。
2. 失敗した比較交換が `old` に今の値を入れるので、次に比べる値は読み直した値になる。
3. 1 つの thread が行う加算は `i < n` のときの 1 回で、`n` は検査を通した値。

引数の境目の試験（どの入口も同じ検査を通る）:

- `backend_metal::native_kernel_tests` の `precheck_holds_the_argument_bounds_of_every_entry`（0・上限ちょうど・上限を 1 つ超える・1 バイト足りないバッファ・入力の本数）、`precheck_rejects_an_output_or_marker_shared_with_another_operand`、`msl_entries_declare_the_slots_the_host_binds`、`precheck_follows_the_capability_table`。
- `metal_native_kernel_device_tests::device` の `rejected_requests_leave_the_output_and_the_marker_untouched`（`#[ignore]` 付き。拒まれた後の出力と印が元のまま）。
