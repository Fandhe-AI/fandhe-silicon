# 下-2 の GPU の経路の本体の所在（TASK-933）

下-2（`crates/exec`）の 4 つの操作（`f16_fma`・`subgroup_sum_u32`・`subgroup_sum_f32`・`atomic_add`）で、経路が `Route::Native`・`Route::GpuEmulated` に決まったときの本体の所在と動きをまとめる。
決定の記録は private spec 側の記録に従う（ポインタのみ）。
CPU の経路は [exec-cpu-route.md](exec-cpu-route.md) と [exec-device-cpu-route.md](exec-device-cpu-route.md)、走らせる口は [native-kernel-port.md](native-kernel-port.md)。

## 所在

| 項目 | 内容 |
| ---- | ---- |
| 本体 | `crates/exec/src/device_gpu.rs`（`pub(crate)`。feature `native-blocking-wait` のビルドだけ） |
| 入口 | `crates/exec/src/entry.rs` の 4 つの入口の host の形と device の形の腕 |
| 走らせる口 | `fandhe-silicon-core` の `Device::native_kernels` の `NativeKernelOps::run` |
| 公開の型・関数 | 増減なし |

## 経路ごとの返り値

経路が `Route::Native`・`Route::GpuEmulated` に決まった呼び出しの返しは次のとおり。

| 場面 | 返り値 | 下-1 の `memory()` |
| ---- | ------ | ------------------ |
| host の形・feature あり・device が `native_kernels()` を持つ | `Ok(Outcome::Ran { report })` | 確保・書き込み・読み戻し・解放 |
| host の形・feature あり・`native_kernels()` を持たない | 入口の名前の `Unsupported` | 呼ばない |
| host の形・feature `native-blocking-wait` なし | 入口の名前の `Unsupported` | 呼ばない |
| device の形・feature あり・device が `native_kernels()` を持つ | `Ok(Outcome::Ran { report })` | 印の確保・書き込み・読み戻し・解放 |
| device の形・feature あり・`native_kernels()` を持たない | 入口の名前の `Unsupported` | 呼ばない |

device の形は feature `native-blocking-wait` のビルドにだけある。

f32 の 2 操作で非正規化数の判定に差し込みが無いときは、本体の前に判定がある。device が `native_kernels()` を持てば `run_f32_probe` の `Err` がそのまま返り、持たなければ入口の名前の `Unsupported` が返る。

## host の形の手順

1. 入力・出力・印の buffer を確保する（用途は `STORAGE`・`UPLOAD`・`DOWNLOAD`）。
2. 入力をリトルエンディアンで書き、出力と印を 0 で埋める。長さは 4 の倍数へ切り上げ、余りは 0 にする（f16 の要素数が奇数のときに切り上がる）。`run` に渡す `n` は呼び出しの値のまま。
3. `run` を 1 回呼び、印を読んで経路の値と照らし、出力を読み戻して長さを照らす。
4. 確保した buffer を全部解放してから、成功したときだけ呼び出し側の出力の列へ 1 回写す。

## device の形の手順

1. 印の buffer だけを確保して 0 を書く。
2. 渡された buffer をそのまま `run` に渡して 1 回呼ぶ。入力と出力は host へ写さない。
3. 印を読んで経路の値と照らし、印の buffer を解放する。

buffer の持ち主・用途・長さ・重なりは下の層が照らし、下-2 は先に照らさない。`run` が始まった後の失敗では、出力の buffer の中身を約束しない。投入の前に断られたときは変わらない。
f16 の要素数が奇数でも、そのまま `run` に渡る。CPU の経路の device の形は、転送の長さを 4 の倍数に限る device では同じ要素数が最初の読み出しで断られる。

## 失敗の返し方

host の形は、どの失敗でも出力の列は呼ぶ前のままで、確保した buffer は解放する。ほかの経路でやり直さない。

| 失敗 | 返り値 |
| ---- | ------ |
| 確保・書き込み・`run`・読み戻しの `Err` | そのまま返す |
| 印に経路の値が無い | `op` が入口の名前の `BackendFailure` |
| 読み戻しの長さが頼んだ長さと違う | `op` が `"download_blocking"` の `BackendFailure` |

背後実装が計算の投入を断るときは、`op` が `"submit"` の `Unsupported` がそのまま返る。

## 試験

試験用の device は `crates/exec/tests/common/memory_probe.rs` の `MemoryProbe` で、偽の口は `check_operands` を通し、決めた出力と印を書く。GPU は要らない。

| 試験（`crates/exec/tests/device_gpu_host.rs`） | 確かめること |
| ---- | ---- |
| `four_operations_run_once_on_both_routes` | 4 操作 × 2 経路の成功、`run` が 1 回、下-1 の呼び出しの列 |
| `kernels_receive_the_request_and_little_endian_inputs` | 要求の値、入力のバイト列、0 で埋めた出力と印、用途 |
| `odd_f16_lengths_are_padded_to_the_transfer_unit` | 要素数 1・3 の切り上げと結果 |
| `block_boundaries_and_output_counts` | 要素数 1・255・256・257、出力の数 1・64・4096 |
| `every_failing_call_frees_buffers_and_keeps_the_output` | 呼び出しを 1 つずつ失敗させたときの解放と出力の列 |
| `run_error_is_returned_without_another_route` | `run` の `Err` をそのまま返す |
| `a_missing_or_wrong_marker_is_a_backend_failure` | 印が無い・違う値 |
| `a_short_readback_is_a_backend_failure` | 短い読み戻し |
| `a_device_without_native_kernels_is_not_touched` | 口の無い device |
| `a_rounded_length_over_the_limit_returns_the_allocation_error` | 切り上げた長さが上限を超えるときの確保の失敗 |

| 試験（`crates/exec/tests/device_gpu_device.rs`） | 確かめること |
| ---- | ---- |
| `four_operations_run_on_the_given_buffers` | 4 操作 × 2 経路の成功、`run` が 1 回、印の buffer だけの確保、出力の buffer |
| `rejections_of_the_lower_layer_are_returned` | 別の device の buffer・出力と入力が同じ buffer・短い buffer |
| `odd_f16_length_is_passed_as_is` | 要素数 3 の f16 |
| `every_failing_call_frees_the_marker` | 呼び出しを 1 つずつ失敗させたときの印の解放 |
| `a_missing_or_wrong_marker_is_a_backend_failure` | 印が無い・違う値 |
| `a_device_without_native_kernels_is_not_touched` | 口の無い device |

feature `native-blocking-wait` の無いビルドは `crates/exec/tests/device_gpu_without_wait.rs` が確かめる。

## 経路の選び方と走らせる口の呼び出し（TASK-934）

`crates/exec/tests/route_matrix.rs`（feature `native-blocking-wait`・`fault-injection`）が、4 操作の host の形を `MemoryProbe` の上で呼び、opt-in の 4 通りと下の 6 つの状態の組を照らす。
欄の値は、opt-in が なし・GPU の代わりの実行だけ・CPU だけ・両方 のときの経路。「非対応」は報告の経路が無い結果。

| 状態 | 作り方 | 経路 | `native_reason` |
| ---- | ------ | ---- | --------------- |
| そのまま（`S2`・`S3`） | 能力の問合せの値 | N・N・N・N | 無し |
| 対象の操作だけ外す | `Exec::force_unsupported` | 非対応・G・C・G | `ForcedUnsupported` |
| 対象の鍵の差し替え（`Unsupported`） | `MemoryProbe::set_query_for` | 非対応・G・C・G | `CapabilityUnsupported` |
| 対象の鍵の差し替え（`S0`・`S1`） | 同上 | 非対応・G・C・G | `CapabilityUnknown` |

N は `Route::Native`、G は `Route::GpuEmulated`、C は `Route::Cpu`。非対応の `fallback_reason` は `OptInNotGiven`。

照らすこと。

- 入口を呼ぶ前の `query_route` の報告と、入口の報告が一致する
- N・G は走らせる口の呼び出しが 1 回で、要求の操作と経路が合う
- C と非対応は、`query_route` と入口を合わせて、`memory()` の記録・`queue`・走らせる口の呼び出しが 0 回。非対応は出力の列が呼ぶ前のまま
- `force_unsupported` はその操作だけに効く。鍵の差し替えは同じ鍵を引く操作に効き、`subgroup_sum_u32` と `subgroup_sum_f32` は同じ鍵を引く。ほかの操作は `S2`・`S3` の値のまま `Route::Native` になる
- 能力の問合せの値は、呼び出しの前後で変わらない

同じファイルは、能力の段階の 8 つの値を下-2 の報告の `observed_level` として取り、データの規模 2 × 置き場 3 × 数の型 3 の入力で決定表と 2 つの利用コードの模擬（[decision-policy-mocks](decision-policy-mocks.md)）に通す。
opt-in の 4 通りと入口を呼ぶ前後で、全件が同じになることを照らす。経路の候補が出るのは `S5`・`S6` のそれぞれ 9 件。

確かめ方:

```bash
cargo test -p fandhe-silicon-exec --all-features --test route_matrix
```

