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
| `Route::Native`・`Route::GpuEmulated` | `Err(ContractError::Unsupported { op: "f16_fma", .. })` | 呼ばない |

`report` は `Exec::query_route` の報告と等しい。`queue()` と buffer の確保・解放は、どの経路でも呼ばない。
`subgroup_sum_u32`・`subgroup_sum_f32`・`atomic_add` の device の形は、経路が `Route::Cpu` でも `Err(ContractError::Unsupported { .. })` を返し、buffer に触れない。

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
- 4 つの欄は排他の借用で、同じ buffer を 2 欄に渡すコードはコンパイルできない（`F16FmaOperands::Device` の `compile_fail` の doctest）。借用は入口が戻るまで続く

### 試験

`MemoryProbe` は `StubDevice` を包み、`MemoryOps` の呼び出し（操作・buffer の識別子・offset・長さ）を記録する。
用途は core の `validate_usage_for_role` で照らし、k 番目の呼び出しの失敗と、読み出しの長さの違いを差し込める。

| 試験 | 入力 | 期待 |
| ---- | ---- | ---- |
| `output_matches_the_host_form` | core の入力の組の S と、`FALLBACK_LENGTHS` の長さの R。印は `Exec::new` と呼び出しごとの上書き | 出力のバイト列が host の形の出力のリトルエンディアンと同じ。入力は不変。報告は `query_route` と等しい。呼び出しの列は `a`・`b`・`c` の読み出しと `out` の書き込みの 4 つで、`queue` は 0 回 |
| `elements_are_little_endian_and_start_at_the_first_byte` | 手で書いたバイト列の 2 要素と、3 要素ぶんの buffer | 手で書いた出力のバイト列と同じで、3 要素目は不変 |
| `every_failure_is_returned_as_is_and_leaves_the_output` | 4 つの呼び出しのそれぞれに、`InvalidArgument`・`DeviceMismatch`・`DeviceLost`・`AllocationFailed`・`BackendFailure` を差し込む | 同じ値が返り、失敗した呼び出しで止まり、4 つの buffer が不変（差し込みは写しの前に返る。写しの途中の失敗は照らさない） |
| `short_buffer_is_rejected_by_the_lower_layer` | 4 つの buffer のどれか 1 つが 1 バイト足りない | 下-1 を直に呼んだときと同じ `InvalidArgument` で、4 つの buffer が不変 |
| `missing_usage_is_rejected_by_the_lower_layer` | 入力に `DOWNLOAD` が無い、または `out` に `UPLOAD` が無い | 足りない用途の名前が載った `InvalidArgument` で、4 つの buffer が不変 |
| `buffer_of_another_device_is_a_device_mismatch` | 4 つの buffer のどれか 1 つが別の device のもの | `DeviceMismatch` で、失敗した呼び出しで止まり、`out` が不変 |
| `readback_of_another_length_is_an_error` | 読み出しが頼んだ長さと違うバイト列を返す | `BackendFailure` で、最初の読み出しで止まり、`out` が不変 |
| `other_routes_and_rejected_lengths_do_not_touch_memory` | CPU を許さない印、`GpuEmulated` に決まる印、`n` が 0 と上限を超える値 | 順に `Unavailable`・`Unsupported`・`InvalidArgument` で、下-1 の呼び出しは 0 件 |
| `device_cpu::tests::host_allocation_failure_is_an_error` | 確保できない長さ | `AllocationFailed` |

上の層の buffer（`Buffer::handle_mut()`）を渡す試験は、`crates/upper/tests/cross_layer_types.rs` の `override_call_returns_contract_error_type` と、`crates/upper/tests/upper_exec_same_device.rs` の `exec_cpu_route_writes_upper_buffer_between_upper_calls`。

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

## 段の表

1/4・2/4 に当たる段は [cross-layer-types.md](cross-layer-types.md) の段の表の 1/2・2/2。

| 段 | Issue | 題 |
| -- | ----- | -- |
| 3/4 | 親 #475 | feat(exec): TASK-260 の 3/4 device の buffer の f16_fma を CPU の経路で計算する |
