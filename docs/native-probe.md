# f32 の小さな確かめを device で流す口（TASK-1347）

`crates/core` の `native_kernel` module（feature `native-blocking-wait` の下）の `run_f32_probe` の所在と動きをまとめる。
private spec 側の記録に従う（ポインタのみ）。

## 所在

| 名前 | 役割 | 確かめ方 |
| ---- | ---- | -------- |
| `run_f32_probe`（`crates/core/src/native_kernel.rs`） | device の `native_kernels()` と `memory()` だけで f32 の要求を 1 回走らせ、出力を返す | `crates/core/tests/native_probe_stub.rs` |
| `crates/core/Cargo.toml` の `[[test]]` | 試験を feature `test-support`・`native-blocking-wait` の下に置く | 下の「確かめ方」 |

## 動き

上から順に照らし、外れたらそこで返す。

| 順 | 照らし | 返す値 |
| -- | ------ | ------ |
| 1 | 操作が `SubgroupSumF32`・`AtomicAdd` のどちらか | 外れは `InvalidArgument` |
| 2 | `m` の規則（`output_len`） | 外れは `InvalidArgument` |
| 3 | `n == 0`、`m == Some(0)` | `InvalidArgument` |
| 4 | 入力の長さが `n` と等しい | 外れは `InvalidArgument` |
| 5 | 入力・出力のバイト数があふれない | あふれは `InvalidArgument` |
| 6 | `native_kernels()` がある | 無ければ `Unsupported { op, backend }`（確保の前） |
| 7 | 入力・出力・印の buffer を確保 | 失敗はそのまま返す |
| 8 | 入力を書き、出力と印を 0 で埋める | 失敗はそのまま返す |
| 9 | `run` を 1 回呼ぶ | `Err` は包まずそのまま返す |
| 10 | 出力を取り出して f32 の列にする | 長さが合わなければ `InvalidArgument` |

- 印は読まない。値の検査もしない。
- 確保した buffer は、成功でも失敗でも解放する。

## 試験

| 試験 | 入力 | 確かめること |
| ---- | ---- | ------------ |
| `gpu_emulated_runs_and_returns_zeros` | 2 操作 × 2 profile × `GpuEmulated` | 長さ 3 で全て 0。要求の記録が 1 件。確保 3・解放 3 |
| `native_returns_unsupported_from_run` | 2 操作 × `Native` | `Unsupported`。記録なし。確保と解放が同数 |
| `bad_requests_are_rejected_without_touching_the_device` | 操作・`n`・`m`・長さ・あふれの外れ | `InvalidArgument`。確保 0。記録なし |
| `cpu_only_is_unsupported_before_allocation` | `CpuOnly` の正しい要求 | `Unsupported`。確保 0 |
| `cpu_only_bad_request_is_invalid_argument` | `CpuOnly` の正しくない要求 | `InvalidArgument` |
| `lost_is_returned_unchanged_and_buffers_freed` | ロストの後 | `DeviceLost` をそのまま返す。確保と解放が同数 |
| `partial_allocation_failure_frees_allocated` | 出力が上限を超える | 確保した 1 つだけ解放 |

## `Exec::probe` の配線（TASK-1347）

`crates/exec/src/entry.rs` の `probe` が、feature `native-blocking-wait` のビルドで device が `native_kernels()` を持つとき、f32 の 2 操作の `Native`・`GpuEmulated` を `run_f32_probe` へつなぐ（要求は private な関数が作り、`n = 768`、`m` は `AtomicAdd` が `Some(3)`）。

| feature | `native_kernels()` | 操作・経路 | 走るもの |
| ---- | ---- | ---- | ---- |
| あり | あり | f32 の 2 操作の `Native`・`GpuEmulated` | `run_f32_probe`。長さ 3 を照らし、`Err` はそのまま返す |
| あり | なし | 同上 | `Unsupported`（今まで通り） |
| なし | - | 同上 | `Unsupported`（今まで通り） |
| どちらも | - | `Cpu` | host の関数 |

試験は `crates/exec/tests/native_probe_routes.rs`（表は `docs/exec-denormal-judgment.md`）。

```sh
cargo test -p fandhe-silicon-exec --features native-blocking-wait,fault-injection
```

## Metal の device の要る試験（3/4）（TASK-1347）

`crates/contract/src/metal_native_probe_device_tests.rs` が、`run_f32_probe` を Metal の device（`Profile::ComputeOnly`）で呼ぶ。`crates/contract/src/lib.rs` の宣言は feature `backend-metal`・`native-blocking-wait` と単体試験のビルドの下にあり、製品のビルドには入らない。

| 項目 | 値 |
| ---- | ---- |
| 入力 | 768 要素。ビット列が `(i % 256) + 1` の正の非正規化数 |
| 要求 | `n = 768`。`SubgroupSumF32` は `m = None`、`AtomicAdd` は `m = Some(3)` |
| 出力 | 3 要素 |

| 試験 | 流れる場所 | 確かめること |
| ---- | ---- | ---- |
| `probe_input_is_768_positive_subnormals` | どの OS でも | 長さ 768・全要素が正の非正規化数・周期 256 |
| `probe_requests_have_three_outputs` | どの OS でも | 2 操作 × 2 経路の要求の `n`・`m` と出力の長さ 3 |
| `probe_line_has_the_fixed_form` | どの OS でも | 出力の行の形 |
| `subgroup_sum_f32_native_probe`・`subgroup_sum_f32_gpu_emulated_probe`・`atomic_add_native_probe`・`atomic_add_gpu_emulated_probe` | macOS（`#[ignore]` 付き） | `Ok` と出力の長さ 3。`probe op=<名前> route=<N または G> bits=<3 つの 16 進>` の 1 行を標準出力へ書く。判定の値は固定しない |

```sh
cargo test -p fandhe-silicon-contract --features backend-metal,native-blocking-wait --lib metal_native_probe_device_tests
cargo test -p fandhe-silicon-contract --features backend-metal,native-blocking-wait --lib metal_native_probe_device_tests::device -- --ignored --nocapture
```

## 確かめ方

```sh
cargo test -p fandhe-silicon-core --features test-support,native-blocking-wait --test native_probe_stub
make verify
```
