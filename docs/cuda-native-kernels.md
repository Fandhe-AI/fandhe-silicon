# CUDA の N・G のカーネルと投入

CUDA の背後実装が N・G のカーネルを走らせる口（`NativeKernelOps::run`。型は [native-kernel-port.md](native-kernel-port.md)）を実装する。
ここでは経路 `Native`（チップの命令）と `GpuEmulated`（命令を使わない再現）の 4 操作（f16 の積和・u32 と f32 の subgroup の総和・f32 の atomic の加算）を扱う（TASK-952 のポインタ）。
feature `native-blocking-wait` のビルドにだけある。
カーネルを足す・変えるときにレビューで照らす点は [bundled-kernel-review.md](bundled-kernel-review.md)。

## 所在

| 内容 | 場所 |
| ---- | ---- |
| CUDA C のソース（N・G の 8 入口） | `crates/contract/src/backend_cuda/native_kernels.cu` |
| device に触らない部品（入口名・起動の値・params・検査の順） | `crates/contract/src/backend_cuda.rs` の `native_run` |
| `CudaDevice` の `Device::native_kernels`・`NativeKernelOps::run`・パイプラインの表 `native_pipelines` | 同ファイル |
| 試験 | 同ファイルの `native_kernel_tests`（device に触らない）と `native_kernel_device_tests`（`#[ignore]` 付き。境界の長さの出力の範囲・印（N は `0x4E`、G は `0x47`）、小さな整数の入力での出力の値と CPU の参照との一致（`both_routes_match_the_cpu_reference_values`。G・N の 4 操作、n は 1・256・257・1000）、能力の段階が低い device の拒否を device で確かめる） |
| 出力の形の試験 | `crates/contract/src/cuda_native_kernel_device_tests.rs`（純粋な部品の試験 `pure_tests` と、`#[ignore]` 付きの device の要る試験 `device`） |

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

- f16 の積和は a・b・c の 16 ビットのビットを、ソース先頭の補助の関数 `fandhe_native_bits16_to_f32`・`fandhe_native_f32_to_bits16` で f32 との間で変換し、`fmaf` で計算する。
  補助の関数は整数のビット操作だけで、偶数への丸め・非正規化数・無限大・NaN・オーバーフローとアンダーフローを扱う。
  積は f32 で正確だが、和を f32 に丸めてから f16 へ丸めるため、N の `fma.rn.f16`（1 回の丸め）とは二重丸めでまれに最終ビットが 1 つずれうる。値の試験は整数だけの入力でビット一致を確かめ、境界の入力（全 65536 通りの f16・中間点・非正規化数・オーバーフロー・符号付きゼロ）は device の要る試験 `emulated_f16_fma_matches_the_exact_reference_on_boundaries` が、実際の補助関数を通して f32 の積和を f16 へ丸めた厳密な参照と比べる。
- 総和は共有メモリに 256 要素を置き、128 から 1 までの幅の木の和で束ねる。各段の `__syncthreads` は全 thread が通る位置に置く。
- atomic の加算は `unsigned int*` への `atomicCAS` を成功するまで繰り返して f32 の和を書く。phase の流れは N と同じ。
  最初の値は 0 を 0 に替える `atomicCAS` で読み、外れたら `atomicCAS` が返した値に替える。出力の要素を普通の読み取りで読まない（`native_kernel_tests` の `cuda_source_emulated_atomic_add_touches_the_output_only_through_atomic_cas` が、ソースの走査で確かめる）。
- G の入口は `__shfl` 系の命令と float の `atomicAdd` を使わない（ソースの走査で確かめる）。
- G の入口の本文は inline PTX（`asm`）と `cvt`・`f16`・`half` の字句を持たず、ソース先頭から最初の入口までにも `asm` が無い（`native_kernel_tests` の `cuda_source_emulated_entries_carry_no_inline_ptx_or_sixteen_bit_float_words` と `cuda_source_helpers_before_the_first_entry_carry_no_inline_ptx` が、ソースの走査で確かめる）。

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

## 出力の形の試験（3/4）

`cuda_native_kernel_device_tests.rs` は、8 つのカーネルの出力の形と、拒まれた要求が出力と印を変えないことを確かめる。値は比べない。単体試験のビルドの中にだけある（投入の門が開くため）。

- 長さの表 13 通り（`FALLBACK_LENGTHS`）と、atomic の加算の出力の要素数の表 3 通り（`ATOMIC_ADD_OUTPUT_COUNTS`）を使う。
- 出力の長さは、f16 の積和が n、総和が 256 要素ごとのブロックの数、atomic の加算が m。共通の crate の `output_len` とは独立に書き、試験で一致を確かめる。
- 出力のバッファは、出力の範囲と後ろの 64 バイトの余白を `0xA5` で埋めて渡し、印は 0 で渡す。判定は次の 4 点。
    - バッファの長さが変わらない
    - 出力の範囲の全要素が番兵から変わる
    - 余白は番兵のまま
    - 印が経路の値（N は `0x4E`、G は `0x47`）になる
- 経路 `Native` が `Unsupported` を返す device では、能力の段階が S2 未満であることを確かめ、出力と印が元のままであることを確かめる。
- 形を判定する試験は、確保したバッファを判定の前に解放する。
- device に触らない試験は `pure_tests`。device の要る試験は `device` にあり、f16 の積和・u32 の総和・f32 の総和は N・G の 6 本、atomic の加算は N・G × m の 6 本で、1 本が 13 通りの長さを流す。ほかに、拒まれる要求の 1 本がある。すべて `#[ignore = "requires a CUDA device"]` 付き。

```bash
cargo test -p fandhe-silicon-contract --features backend-cuda,native-blocking-wait,test-support cuda_native_kernel_device_tests
cargo test -p fandhe-silicon-contract --features backend-cuda,native-blocking-wait,test-support cuda_native_kernel_device_tests -- --ignored
```

## 完了の条件の確かめ（4/4）

### 時点

- 時点のコミットは `8c0e075c`（`8c0e075c4842f4d13bfe6a9b990f613ea7d5ee8f`）。3/4 の `9b51895c` を祖先に持つ（`git merge-base --is-ancestor 9b51895c 8c0e075c` が終了コード 0）。
- main の push の CI（`ci.yml`）の run `48936616360` の結論は `success`（headSha は上の 40 桁）。
- `9b51895c` と `8c0e075c` の間の差は、CUDA の N・G のカーネルと試験のどのファイルにも及ばない。
- 1/4〜3/4 の squash（`ec07416e`・`0ede70bf`・`9b51895c`）のそれぞれの差に、`Cargo.lock`・`deps-approved.toml`・`Cargo.toml`・`crates/contract/Cargo.toml` は無い。

### 確かめ方（device に触れない）

```bash
cargo test -p fandhe-silicon-contract --features backend-cuda,native-blocking-wait --lib backend_cuda::native_kernel_tests
cargo test -p fandhe-silicon-contract --features backend-cuda,native-blocking-wait,test-support --lib cuda_native_kernel_device_tests::pure_tests
cargo test -p fandhe-silicon-contract --features backend-cuda --test backend_cuda_unsafe_count
make verify
```

### 出力の見方

- 各コマンドの結果の行が `test result: ok.` で、`0 failed` であること。
- device の要る試験は `--ignored` を付けない限り流れず、`... ignored, requires a CUDA device` の行で出る。
- CI のログは `gh run view --job <job の ID> --log | grep native_kernel` で絞れる。Linux の `make verify` の job と macOS の `make verify + build-profiles` の job のどちらでも、CUDA の純粋な試験は `... ok`、device の要る試験は `... ignored, requires a CUDA device` で出る（run `48936616360` のログで確かめた形）。

### device の要る試験の名前と流し方

`backend_cuda::native_kernel_device_tests`

- `emulated_route_changes_the_output_range_and_writes_the_marker`
- `native_route_changes_the_output_range_and_writes_the_marker`
- `both_routes_match_the_cpu_reference_values`
- `native_route_below_the_capability_level_leaves_the_buffers_unchanged`

`cuda_native_kernel_device_tests::device`

- `f16_fma_native_output_shape`・`f16_fma_gpu_emulated_output_shape`
- `subgroup_sum_u32_native_output_shape`・`subgroup_sum_u32_gpu_emulated_output_shape`
- `subgroup_sum_f32_native_output_shape`・`subgroup_sum_f32_gpu_emulated_output_shape`
- `atomic_add_native_m1_output_shape`・`atomic_add_native_m64_output_shape`・`atomic_add_native_m4096_output_shape`
- `atomic_add_gpu_emulated_m1_output_shape`・`atomic_add_gpu_emulated_m64_output_shape`・`atomic_add_gpu_emulated_m4096_output_shape`

CUDA の device のある Linux で、`--ignored` を付けてパスの前方一致で絞って流す。

```bash
cargo test -p fandhe-silicon-contract --features backend-cuda,native-blocking-wait,test-support --lib -- --ignored cuda_native_kernel_device_tests::device
cargo test -p fandhe-silicon-contract --features backend-cuda,native-blocking-wait --lib -- --ignored backend_cuda::native_kernel_device_tests
```

## 照らした結果（8 入口）

[bundled-kernel-review.md](bundled-kernel-review.md) の 4 つの点に、入口ごとに照らした結果（TASK-2970 のポインタ）。`g` は `base_group + block の番号`、`i` は `g * 256 + thread の番号` で、どちらも 64 ビットの符号なし整数。

| 入口 | 範囲 | 終わること | 要る機能 |
| ---- | ---- | ---------- | -------- |
| `fandhe_native_f16_fma_n` | `a`・`b`・`c`・`out` の `[i]` は `i < n` の中 | 繰り返しなし | `SHADER_F16`（inline PTX の `fma.rn.f16`） |
| `fandhe_native_f16_fma_g` | 同上 | 補助の関数 `fandhe_native_bits16_to_f32` の繰り返しは 10 回以下（下の説明） | なし（整数のビット操作と f32 の `fmaf` だけ） |
| `fandhe_native_subgroup_sum_u32_n`・`fandhe_native_subgroup_sum_f32_n` | `x[i]` は `i < n` の中。`out[g]` の `g` は `n` を 256 で切り上げた数より小さい。`partials` の添字は、書く側が `thread の番号 / 32`、読む側が `k < 8` で、どちらも 8 より小さい | warp の中の束ねは 5 回、`partials` の束ねは 8 回。バリアは全 thread が 1 回通る | `SUBGROUP`（`__shfl_down_sync`） |
| `fandhe_native_subgroup_sum_u32_g`・`fandhe_native_subgroup_sum_f32_g` | `x[i]` と `out[g]` は同上。`buf` の添字は `t` と `t + s`（`t` は thread の番号で `t < s`、`s <= 128`）で 256 より小さい | 幅 `s` が 128 から 1 までの 8 回。バリアは全 thread が 9 回通る | なし（共有メモリとバリアだけ） |
| `fandhe_native_atomic_add_f32_n` | phase 0 の `out[i]` は `i < m` の中。phase 1 の `x[i]` は `i < n` の中、`out[i % m]` は `m` より小さい | 繰り返しなし | `SHADER_FLOAT32_ATOMIC`（f32 の `atomicAdd`） |
| `fandhe_native_atomic_add_f32_g` | 同上 | 比較交換が失敗したときだけやり直す（下の 3 点） | なし（32 ビットの整数の `atomicCAS` だけ） |

どの入口にも共通すること:

- 印は `marker[0]` だけで、全体の番号 0 の thread 0 が書く（atomic の加算は phase 1 だけ）。印のバッファは 4 バイト以上。
- block の数は、ホストの `native_launch_plan` が、`n`（atomic の加算の phase 0 は `m`）を 256 で切り上げて決める。余りの thread は、上の `i < n` か `i < m` の条件で、渡したバッファの要素を読み書きしない。
- 1 つの block は、ホストの定数 `NATIVE_THREADS_PER_BLOCK`（256）で起動し、カーネルの `FANDHE_NATIVE_BLOCK` と同じ値。thread の番号は 256 より小さく、warp は 32 thread が全部そろう。共有メモリの添字の上限と warp の中の束ねは、この値に依る。
- 総和の入口の余りの thread は、`x` を読まずに 0 として総和に加わる。N では、warp の中の束ねに 0 を出し、番号が 32 の倍数の thread は `partials` へ書く。G では、`buf` の自分の要素に 0 を書き、番号が `s` より小さい段で `buf` を読み書きする。
- 添字の計算は 64 ビットで、`n`・`m` と要素のバイト数の積は、ホストの `check_operands` があふれと `max_buffer_bytes` の超過を拒むので、あふれない。
- 剰余の右辺の `m` は、`check_operands` と `precheck_native_run` が 0 を拒む。
- 共有メモリは総和だけが使い、N は 32 バイト（8 × 4）、G は 1024 バイト（256 × 4）。大きさはソースの宣言で決まり、`dispatch_ex` の共有メモリの指定は空。
- 束縛は、入力 0..k（`const` のポインタ）・出力 k・印 k+1・定数 k+2。カーネルの引数の並びと同じ。
- 定数の `Params` の欄の順と幅は、`native_kernels.cu` の構造体（`n`・`m`・`base_group` が 64 ビット、`phase`・`pad` が 32 ビット）と、ホストの `native_params_bytes` が組む 32 バイト（`pad` に当たる末尾の 4 バイトは 0）で同じ。ホストのバイト列は `backend_cuda::native_kernel_tests` の `params_bytes_follow_the_declared_layout` が固定する。
- 出力と印は、ほかの引数と同じバッファを `check_operands` が拒む。同じ要素を複数の thread が触る所は、atomic の加算の phase 1 の `out` だけで、`atomicAdd`（N）か `atomicCAS`（G）を使う。phase 0 の `out[i]` は普通の書き込みで、1 つの要素に 1 つの thread だけが書き、phase 1 とは別の dispatch になる（1 つの記録に phase 0、phase 1 の順に入れ、`submit` が記録の順に 1 つの stream へ積む）。共有メモリは段ごとにバリアで分け、1 つの段の中では、ほかの thread が書く要素を読まない。
- 経路 `Native` は、鍵の答えが S2〜S6 でなければ、投入の前に `Unsupported` を返す。

`fandhe_native_bits16_to_f32` の繰り返しは、f16 の非正規化数（仮数の 10 ビットが 0 でない）のときだけ通る。1 回ごとに仮数を 1 ビット左へずらし、ビット 10 が立つと止まるので、どの入力でも 10 回以下で終わる。1 つの thread が呼ぶのは `a`・`b`・`c` の 3 回。

`fandhe_native_atomic_add_f32_g` のやり直し:

1. やり直しは同じ `out[j]` の比較交換だけで、ほかの thread の特定の書き込みを待たない。
2. `atomicCAS` は呼ぶ前の値を返す。失敗したときはその値を `old` に入れ、次に比べる値にする。比べるのは整数のビットなので、NaN でも条件は外れる。
3. 1 つの thread が行う加算は `i < n` のときの 1 回で、`n` は検査を通した値。

引数の境目の試験（どの入口も同じ検査を通る）:

- `backend_cuda::native_kernel_tests` の `precheck_holds_the_argument_bounds_of_every_entry`（0・上限ちょうど・上限を 1 つ超える・1 バイト足りないバッファ・入力の本数）、`precheck_rejects_an_output_or_marker_shared_with_another_operand`、`cuda_entries_declare_the_slots_the_host_binds`、`precheck_follows_the_capability_table`。
- `cuda_native_kernel_device_tests::device` の `rejected_requests_leave_the_output_and_the_marker_untouched`（`#[ignore]` 付き。拒まれた後の出力と印が元のまま）。
