# 下-2 の device の buffer の CPU の経路の所在（TASK-260）

下-2（`crates/exec`）の入口に device の buffer を渡し、経路が `Route::Cpu` に決まったときの本体の所在と動きをまとめる。
決定の記録は private spec 側の記録に従う（ポインタのみ）。`docs/spec/05-tasks.md` の TASK-260（親の Issue は #475）。
host の列の CPU の経路は [exec-cpu-route.md](exec-cpu-route.md)、層をまたぐ受け渡しの試験は [cross-layer-types.md](cross-layer-types.md)。

## device の buffer の `f16_fma`（3/4）

### 所在

| 項目 | 内容 |
| ---- | ---- |
| 本体 | `crates/exec/src/device_cpu.rs`（`pub(crate)`。feature `native-blocking-wait` のビルドだけ） |
| 入口 | `crates/exec/src/entry.rs` の `Exec::f16_fma` の `F16FmaOperands::Device` の腕 |
| 計算 | host の形と同じ `crates/exec/src/cpu.rs` の `f16_fma` |
| 試験 | `crates/exec/tests/device_cpu_f16_fma.rs`。試験用の device は `crates/exec/tests/common/memory_probe.rs` |
| 公開の型・関数 | 増減なし |

### 経路ごとの返り値

| 経路 | `F16FmaOperands::Device` の返り値 | 下-1 の `memory()` |
| ---- | --------------------------------- | ------------------ |
| なし（既定の印では CPU を許さない） | `Ok(Outcome::Unavailable { report })` | 呼ばない |
| `Route::Cpu` | 計算して書き戻し、`Ok(Outcome::Ran { report })` | 1 回呼ぶ |
| `Route::Native`・`Route::GpuEmulated`（device が `native_kernels()` を持つ） | device のカーネルで計算し、`Ok(Outcome::Ran { report })`（[exec-gpu-route.md](exec-gpu-route.md)） | 1 回呼ぶ |
| `Route::Native`・`Route::GpuEmulated`（持たない） | `Err(ContractError::Unsupported { op: "f16_fma", .. })` | 呼ばない |

`report` は `Exec::query_route` の報告と等しい。CPU の経路は `queue()` と buffer の確保・解放を呼ばない。
能力の段階が `S2`〜`S6` の device では、`allow_cpu` を付けた呼び出しも `Route::Native` に決まり、`native_kernels()` を持たない device の `f16_fma`・`subgroup_sum_u32` は入口の名前の `Err(ContractError::Unsupported { .. })` を返す。CPU では計算せず、出力は変わらない。
`subgroup_sum_u32`・`subgroup_sum_f32`・`atomic_add` の device の形は 4/4 の節。

### 計算の順

| 段 | 内容 | 失敗したときの返り値 |
| -- | ---- | -------------------- |
| 1 | `n` の検査（0・`n` × 2 のあふれ・`max_buffer_bytes`）と経路の選び方。host の形と同じ | `Err(ContractError::InvalidArgument(..))` ほか |
| 2 | `a`・`b`・`c` の順に、先頭 `n` × 2 バイトを `download_blocking` で読む | 下-1 の `Err` の値のまま |
| 3 | 読んだバイト列の長さが頼んだ長さと同じかを照らす | `Err(ContractError::BackendFailure { op: "download_blocking", .. })` |
| 4 | リトルエンディアンの 2 バイトを 1 要素として host の列にし、計算する | host の列を確保できなければ `Err(ContractError::AllocationFailed { .. })` |
| 5 | `out` の先頭 `n` × 2 バイトへ、リトルエンディアンで `upload` を 1 回呼ぶ | 下-1 の `Err` の値のまま |

- `out` に触れるのは段 5 の 1 回だけで、段 4 までのどこで失敗しても `out` の中身は変わらない。段 5 の `upload` が `Err` を返したときの `out` の中身は、下-1 の `upload` に従う（下-2 は書き直しも読み直しもしない）。失敗した呼び出しの後は、ほかの呼び出しも流し直しもしない
- host の列を確保するのは、その buffer の読み出しが範囲の検査を通った後
- 下-2 はハンドルの `size()`・`usage()` を読まない。持ち主・用途・範囲と、使用中の buffer を受けるかは下-1 が決める
- `n` 要素より大きい buffer の残りのバイトは、読まず書かない
- `n` が奇数だと、`n` × 2 バイトは 4 の倍数にならない。CUDA の背後実装と試験用の device の `download_blocking` と `upload` は 4 の倍数でない長さを断るので、どちらでも最初の読み出しの `InvalidArgument` がそのまま返る（[cuda-upload-download.md](./cuda-upload-download.md)・[stub-device.md](./stub-device.md)）。host の列を渡す形は、下-1 の転送を使わないので変わらない
- 4 つの欄は排他の借用で、同じ buffer を 2 欄に渡すコードはコンパイルできない（`F16FmaOperands::Device` の `compile_fail` の doctest）。借用は入口が戻るまで続く

### 試験

`MemoryProbe` は `StubDevice` を包み、`MemoryOps` の呼び出し（操作・buffer の識別子・offset・長さ）を記録する。
用途は core の `validate_usage_for_role` で照らし、k 番目の呼び出しの失敗と、読み出しの長さの違いを差し込める。

| 試験 | 入力 | 期待 |
| ---- | ---- | ---- |
| `output_matches_the_host_form` | core の入力の組の S と、`FALLBACK_LENGTHS` の長さの R。要素数が奇数の組は、先頭の要素を末尾に足して偶数にする。印は `Exec::new` と呼び出しごとの上書き | 出力のバイト列が host の形の出力のリトルエンディアンと同じ。入力は不変。報告は `query_route` と等しい。呼び出しの列は `a`・`b`・`c` の読み出しと `out` の書き込みの 4 つで、`queue` は 0 回 |
| `an_odd_length_is_rejected_by_the_lower_layer` | S と、`FALLBACK_LENGTHS` の奇数の長さ。buffer はちょうどと、1 要素ぶん大きいもの | 下-1 を直に呼んだときと同じ 4 の倍数の `InvalidArgument` で、最初の読み出しで止まり、4 つの buffer が不変 |
| `elements_are_little_endian_and_start_at_the_first_byte` | 手で書いたバイト列の 2 要素と、4 要素ぶんの buffer | 手で書いた出力のバイト列と同じで、3・4 要素目は不変 |
| `every_failure_is_returned_as_is_and_leaves_the_output` | 4 つの呼び出しのそれぞれに、`InvalidArgument`・`DeviceMismatch`・`DeviceLost`・`AllocationFailed`・`BackendFailure` を差し込む | 同じ値が返り、失敗した呼び出しで止まり、4 つの buffer が不変（差し込みは写しの前に返る。写しの途中の失敗は照らさない） |
| `short_buffer_is_rejected_by_the_lower_layer` | 4 つの buffer のどれか 1 つが 1 バイト足りない | 下-1 を直に呼んだときと同じ `InvalidArgument` で、4 つの buffer が不変 |
| `missing_usage_is_rejected_by_the_lower_layer` | 入力に `DOWNLOAD` が無い、または `out` に `UPLOAD` が無い | 足りない用途の名前が載った `InvalidArgument` で、4 つの buffer が不変 |
| `buffer_of_another_device_is_a_device_mismatch` | 4 つの buffer のどれか 1 つが別の device のもの | `DeviceMismatch` で、失敗した呼び出しで止まり、`out` が不変 |
| `readback_of_another_length_is_an_error` | 読み出しが頼んだ長さと違うバイト列を返す | `BackendFailure` で、最初の読み出しで止まり、`out` が不変 |
| `other_routes_and_rejected_lengths_do_not_touch_memory` | CPU を許さない印、`GpuEmulated` に決まる印、`n` が 0 と上限を超える値 | 順に `Unavailable`・`Unsupported`・`InvalidArgument` で、下-1 の呼び出しは 0 件 |
| `device_cpu::tests::host_allocation_failure_is_an_error` | 確保できない長さ | `AllocationFailed` |

上の層の buffer（`Buffer::handle_mut()`）を渡す試験は、`crates/upper/tests/cross_layer_types.rs` の `cpu_route_writes_results_into_upper_buffers`（4/4 で分けた）と、`crates/upper/tests/upper_exec_same_device.rs` の `exec_cpu_route_writes_upper_buffer_between_upper_calls`。

### 確かめ方

```text
cargo test -p fandhe-silicon-exec --features native-blocking-wait --test device_cpu_f16_fma --test device_operands
cargo test -p fandhe-silicon-exec --features native-blocking-wait --doc
cargo test -p fandhe-silicon-upper --features native-blocking-wait --test cross_layer_types --test upper_exec_same_device
make doctest-error-code-check
make exec-surface-check
make exec-deps-check
```

3/4 のコミットで流した件数（GPU なしの Linux。0 failed・0 ignored）。

| 流し方 | 件数 |
| ------ | ---- |
| `cargo test -p fandhe-silicon-exec` | 123 passed |
| `cargo test -p fandhe-silicon-exec --features native-blocking-wait` | 143 passed |
| `cargo test -p fandhe-silicon-exec --features fault-injection` | 158 passed |
| `cargo test -p fandhe-silicon-exec --all-features` | 178 passed |
| `make exec-surface-check`・`make exec-deps-check` の `rs_files` | 31 |

## device の buffer の `subgroup_sum_u32`・`subgroup_sum_f32`・`atomic_add`（4/4）

3/4 の節の形を、残りの 3 つの入口に当てる。失敗したときの返り値・`out` に触れる回数・バイト順・下-1 に任せる点は 3/4 と同じ。

### 所在

| 項目 | 内容 |
| ---- | ---- |
| 本体 | `crates/exec/src/device_cpu.rs` の `subgroup_sum_u32`・`subgroup_sum_f32`・`atomic_add`（`pub(crate)`。feature `native-blocking-wait` のビルドだけ） |
| 入口 | `crates/exec/src/entry.rs` の同じ名前の 3 つの入口の `Device` の腕 |
| 計算 | host の形と同じ `crates/exec/src/cpu.rs` の同じ名前の関数 |
| 試験 | `crates/exec/tests/device_cpu_sums.rs` と `crates/exec/src/denormal_tests.rs` の `device_operands` |
| 公開の型・関数 | 増減なし |

### 読むバイト数と書くバイト数

| 入口 | `x` から読む | `out` に書く |
| ---- | ------------ | ------------ |
| `subgroup_sum_u32`・`subgroup_sum_f32` | 先頭 `n` × 4 バイト | 先頭から、`n` を 256 で割って切り上げた数 × 4 バイト |
| `atomic_add` | 先頭 `n` × 4 バイト | 先頭 `m` × 4 バイト |

- 下-1 の呼び出しは、`x` の `download_blocking` 1 回と `out` の `upload` 1 回
- `atomic_add` は `out` の元の値を読まず、+0.0 から足した値で置き換える（host の形と同じ）
- `out` の容量は先に照らさない。足りないことは `upload` の `Err` で分かり、その前に `x` の読み出しと、`max_buffer_bytes` までの host の列の確保が起きる
- 3 つの入口とも、経路なしと、`native_kernels()` を持たない device の `Route::Native`・`Route::GpuEmulated` は buffer に触れない。持つ device の 2 経路は [exec-gpu-route.md](exec-gpu-route.md)

### f32 の非正規化数の判定

`subgroup_sum_f32`・`atomic_add` の経路の選び方は、非正規化数の判定を求める。device の形でも host の形と同じ順で、判定が終わって経路が決まった後に、はじめて buffer を読む。

| 判定 | 返り値 | 下-1 の `memory()` |
| ---- | ------ | ------------------ |
| `Route::Cpu` で保つ・0 に流す | `Ok(Outcome::Ran { report })`。`report` は host の形の報告と等しい | 1 回呼ぶ |
| `Route::Cpu` で判定できない | `Ok(Outcome::Unavailable { report })` | 呼ばない |
| 判定が `Err` | その `Err` の値のまま | 呼ばない |

### 試験

`device_cpu_sums.rs` は 3 つの入口に同じ照らしを当てる。試験用の device は 3/4 と同じ `MemoryProbe`。

| 試験 | 入力 | 期待 |
| ---- | ---- | ---- |
| `output_and_report_match_the_host_form` | core の入力の組（u32 の U、f32 の FX・FG・FS、`atomic_add` の AX・AG・AS）の `FALLBACK_LENGTHS` の長さと、`atomic_add` は `ATOMIC_ADD_OUTPUT_COUNTS` の出力の数。印は `Exec::new` と呼び出しごとの上書き。feature `fault-injection` のビルドでは `force_unsupported` と `inject_denormal` も | 出力のバイト列と報告が host の形と同じ。入力は不変。呼び出しの列は `x` の読み出しと `out` の書き込みの 2 つで、`queue` は 0 回 |
| `elements_are_little_endian_and_start_at_the_first_byte` | 手で書いたバイト列の 3 要素と、それより大きい buffer | 手で書いた出力のバイト列と同じで、残りのバイトは不変 |
| `every_failure_is_returned_as_is_and_leaves_the_output` | 2 つの呼び出しのそれぞれに、3/4 と同じ 5 つの値を差し込む | 同じ値が返り、失敗した呼び出しで止まり、2 つの buffer が不変（差し込みは写しの前に返る。写しの途中の失敗は照らさない） |
| `short_buffer_is_rejected_by_the_lower_layer` | `x` か `out` が 1 バイト足りない | 下-1 を直に呼んだときと同じ `InvalidArgument` で、2 つの buffer が不変 |
| `missing_usage_is_rejected_by_the_lower_layer` | `x` に `DOWNLOAD` が無い、または `out` に `UPLOAD` が無い | 足りない用途の名前が載った `InvalidArgument` で、2 つの buffer が不変 |
| `buffer_of_another_device_is_a_device_mismatch` | `x` か `out` が別の device のもの | `DeviceMismatch` で、失敗した呼び出しで止まり、`out` が不変 |
| `readback_of_another_length_is_an_error` | 読み出しが頼んだ長さと違うバイト列を返す | `BackendFailure` で、最初の読み出しで止まり、2 つの buffer が不変 |
| `other_routes_and_rejected_lengths_do_not_touch_memory` | CPU を許さない印、`GpuEmulated` に届く印、`n`・`m` が 0 と上限を超える値 | 順に `Unavailable`・入口の名前の `Unsupported`・`InvalidArgument` で、下-1 の呼び出しは 0 件 |
| `denormal_tests::device_operands::failed_judgment_does_not_touch_buffers` | `Route::Cpu` の判定が `DeviceLost` を返す模擬の試しの実行 | 同じ値が返り、`memory()` は 0 回で、`out` が不変 |
| `denormal_tests::device_operands::unknown_judgment_does_not_touch_buffers` | `Route::Cpu` を判定できない模擬の試しの実行 | `Unavailable` で、`memory()` は 0 回で、`out` が不変 |
| `denormal_tests::device_operands::judgment_precedes_the_first_read` | 判定のときに `memory()` の数えを控える模擬の試しの実行 | 判定のときは 0 回、戻った後は 1 回で、出力は和 |

`SubgroupSumU32Operands`・`SubgroupSumF32Operands`・`AtomicAddOperands` の `Device` にも、通る例と、同じ buffer を 2 欄に渡す `compile_fail` の doctest を置く。
`device_operands.rs` の subgroup の総和と `atomic_add` の 2 本は、`Ran` と、出力の buffer だけが変わることを照らす。

### 確かめ方

```text
cargo test -p fandhe-silicon-exec --features native-blocking-wait --test device_cpu_sums --test device_operands
cargo test -p fandhe-silicon-exec --features native-blocking-wait --lib denormal_tests::device_operands
cargo test -p fandhe-silicon-exec --features native-blocking-wait --doc
cargo test -p fandhe-silicon-upper --features native-blocking-wait --test cross_layer_types
make doctest-error-code-check
```

## 完了の条件の確かめ（4/4）

本リポで観測できる事実だけを記録する。4/4 のコミットで、GPU の無い Linux で流した。

| # | 確かめる項目 | 方法 | 結果 |
| - | ------------ | ---- | ---- |
| (1) | 4 つの入口の device の形が、経路 `Route::Cpu` で計算して書き戻す | `cargo test -p fandhe-silicon-exec --features native-blocking-wait --test device_cpu_f16_fma --test device_cpu_sums --test device_operands` | 8 passed・8 passed・4 passed |
| (2) | f32 の判定が終わるまで buffer に触れない | `cargo test -p fandhe-silicon-exec --features native-blocking-wait --lib denormal_tests::device_operands` | 3 passed |
| (3) | 同じ buffer を 2 欄に渡すコードがコンパイルできない | `cargo test -p fandhe-silicon-exec --features native-blocking-wait --doc`、`make doctest-error-code-check` | 8 passed（4 つの型の、通る例と `compile_fail,E0499`）。エラーコードの照合は終了コード 0 |
| (4) | 上の層の buffer を 4 つの入口に渡す | `cargo test -p fandhe-silicon-upper --features native-blocking-wait --test cross_layer_types --test upper_exec_same_device` | 5 passed・3 passed |
| (5) | 下-2 の依存の向きと公開の面 | `make exec-deps-check`、`make exec-surface-check` | どちらも終了コード 0。`rs_files=32`、`items_default=454 items_all=506`（3/4 と同じ） |
| (6) | 依存・unsafe・feature の増減 | 4/4 のコミットの `Cargo.lock`・`deps-approved.toml`・`[features]`・`[dependencies]` の差分、`crates/exec/src/lib.rs` の `#![forbid(unsafe_code)]` | 増減なし。`crates/exec/Cargo.toml` の差分は `[[test]]` の 1 項目 |

crate ごとの件数（0 failed・0 ignored）。

| 流し方 | 3/4 | 4/4 |
| ------ | --- | --- |
| `cargo test -p fandhe-silicon-exec` | 123 passed | 123 passed |
| `cargo test -p fandhe-silicon-exec --features native-blocking-wait` | 143 passed | 160 passed |
| `cargo test -p fandhe-silicon-exec --features fault-injection` | 158 passed | 158 passed |
| `cargo test -p fandhe-silicon-exec --all-features` | 178 passed | 195 passed |

`crates/exec` の試験の device は `StubDevice` とそれを包んだもの。Metal の device の buffer を渡す試験は、下の節の `measure/` の crate に置く。
完了の条件の正は private spec 側の記録に従う（ポインタのみ。`docs/spec/05-tasks.md` の TASK-260）。

## Metal の device の buffer を渡す試験

下-2 の crate は契約の crate に依存できないので、`measure/crates/exec-metal-buffers`（crate `measure-exec-metal-buffers`。依存は全部 macOS 向けの `[dev-dependencies]`）に置く。
下-2 の feature `native-blocking-wait`・`fault-injection` を使い、契約の crate には `fault-injection` を付けない。
device の要る試験は `tests/metal_buffers.rs`（macOS だけで組み込まれ、`#[ignore]`）。GPU への投入はしない。
上の層のコピーを投入してから下-2 に渡す試験 `tests/upper_flow.rs` は [upper-exec-same-device](upper-exec-same-device.md) に書く。

| 試験 | 入力 | 期待 |
| ---- | ---- | ---- |
| `output_of_the_cpu_route_matches_the_host_form` | core の入力の組（`f16_fma` は S と R、ほかは上の節と同じ組）の `FALLBACK_LENGTHS` の長さ。`force_unsupported` で `Native` を外し、CPU だけを許す印 | 出力のバイト列と報告が同じ `Exec` の host の形と同じで、経路は `Route::Cpu`。入力と、出力の書く範囲の外は不変 |
| `native_route_is_unsupported_and_leaves_every_buffer` | `Native` を外さず、CPU を許す印。f32 の 2 つの入口は `inject_denormal` で `Native` の判定を差し込み、判定の試しの実行を流さない | 経路は `Route::Native` で、製品のビルドが投入を断る `Unsupported`（`op` は `submit`）。どの buffer も不変 |
| `buffer_of_another_device_is_a_device_mismatch` | buffer のどれか 1 つが別の Metal の device のもの | `DeviceMismatch` で、どの buffer も不変 |

照らしの関数（`src/lib.rs`）は device に触らず、1 バイトの違いと範囲の外の書き換えで失敗することを、どの OS でも単体試験で確かめる（`make measure-verify`）。
Metal の転送は奇数の要素数の `f16_fma` の長さ（4 の倍数でないバイト数）を受けるので、長さはそのまま使う。

device の要る試験は macOS で次のコマンドで流す。

```text
cargo test --manifest-path measure/Cargo.toml -p measure-exec-metal-buffers --locked -- --ignored --test-threads=1
```

## 段の表

1/4・2/4 に当たる段は [cross-layer-types.md](cross-layer-types.md) の段の表の 1/2・2/2。

| 段 | Issue | 題 |
| -- | ----- | -- |
| 3/4 | 親 #475 | feat(exec): TASK-260 の 3/4 device の buffer の f16_fma を CPU の経路で計算する |
| 4/4 | 親 #475 | feat(exec): TASK-260 の 4/4 device の buffer の総和と atomic の加算を CPU の経路で計算する |
