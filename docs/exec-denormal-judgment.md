# 下-2 の f32 の非正規化数の判定の所在（TASK-925）

下-2（`crates/exec`）の `Exec::route_report` が経路の選び方に渡す、f32 の非正規化数の判定の中身の所在と、本リポの現状の事実をまとめる。
決定の記録は private spec 側の記録に従う（ポインタのみ）。`docs/spec/05-tasks.md` の TASK-925（親の Issue は #869）。

## 本リポの現状の事実

記録時点の commit は `904126a`（`origin/main`）。

| 項目 | 事実 | コマンド |
| ---- | ---- | -------- |
| exec の `src/` のファイル | `denormal.rs`・`denormal_tests.rs`・`entry.rs`・`hooks.rs`・`length.rs`・`lib.rs`・`operands.rs`・`opt_in.rs`・`report.rs`・`route.rs`・`select.rs` | `ls crates/exec/src` |
| 通常の依存 | `fandhe-silicon-core` だけ | `cargo tree -p fandhe-silicon-exec -e normal --depth 1` |
| unsafe | `#![forbid(unsafe_code)]` | `grep -n forbid crates/exec/src/lib.rs` |

## 判定と操作・経路ごとの保持（1/6）

### 所在

- 入力・判定・保持: `crates/exec/src/denormal.rs`（module は private。項目は `pub(crate)` か private で、公開の面には無い）
- 呼び出し: `Exec::route_report` が経路の選び方に渡す判定の関数が、保持の `judge` を呼ぶ（`grep -n 'held\|judge' crates/exec/src/entry.rs`）
- 試験用の部品と `Exec` 越しの試験: `crates/exec/src/denormal_tests.rs`（`#[cfg(test)]` だけ）

### 入力

判定を求める操作は `SubgroupSumF32` と `AtomicAdd`。入力はループで計算して作る。

| 操作 | 要素数 | 列の作り方 |
| ---- | ------ | ---------- |
| `SubgroupSumF32` | 768 | 要素 t（0〜255）は f32 のビット列 `t + 1`、要素 256 + t はその符号を反転したもの、要素 512〜767 はビット列 `0x0000_FFFF` |
| `AtomicAdd` | 768 | 添字 i の要素は上の列の要素 `(i mod 3) × 256 + ⌊i ÷ 3⌋`（出力 `i mod 3` に足す値） |
| `F16Fma`・`SubgroupSumU32` | なし | 入力は無い（`None`） |

### 判定

`-0.0` を `+0.0` にしたビット列で比べる。保つときの 3 つの出力のビット列は `0x0000_8080`・`0x8000_8080`・`0x00FF_FF00`。

| 3 つの出力 | 判定 |
| ---------- | ---- |
| 保つときのビット列と一致 | `Preserve` |
| 3 つとも 0 | `FlushToZero` |
| それ以外（NaN・±Inf・出力ごとに分かれる値を含む） | `Unknown` |

### 保持の動き

保持は `Exec` の値ごとに、(2 操作 × 3 経路) の組あたり 1 つ持つ。

| 呼び出し | 返し | 保持 |
| -------- | ---- | ---- |
| 保持あり | 保持した判定を `Ok` で返す。試しの実行を流さない | そのまま |
| 保持なし・試しの実行が `Ok` | 判定して `Ok` で返す | 保持する（`Unknown` も保持する） |
| 保持なし・試しの実行が `Err` | `Err` をそのまま返す | 保持しない |
| `F16Fma`・`SubgroupSumU32` | 試しの実行を流さず `Err(ContractError::InvalidArgument(..))` | 保持しない |

試しの実行の手段を持たない `Exec`（`new`・`deny_by_default` で作った値）で判定を求められた組は、`Err(ContractError::Unsupported { op: <入口の関数名 または "query_route">, .. })` を返し、保持しない。

### `Native`・`GpuEmulated` の試しの実行（TASK-1347）

feature `native-blocking-wait` のビルドで device が `native_kernels()` を持つとき、`SubgroupSumF32`・`AtomicAdd` の `Native`・`GpuEmulated` の試しの実行は core の `run_f32_probe` を 1 回呼び、読み戻した 3 つの出力を判定へ渡す。
要求は `n = 768`、`m` は `AtomicAdd` が `Some(3)`・`SubgroupSumF32` が `None`。`Err` はそのまま返し、保持しない。
feature が無いビルドと、`native_kernels()` を持たない device は上の `Unsupported` のまま。

| 試験（`crates/exec/tests/native_probe_routes.rs`） | 確かめること |
| ---- | ---- |
| `gpu_emulated_is_judged_through_stub_kernels` | `GpuEmulated` が判定の値を返し、要求が 1 回だけ届く。2 回目は保持で増えない |
| `native_is_judged_through_recording_kernels` | 記録する口を差すと `Native` が判定の値を返し、要求が 1 回届く |
| `cpu_is_judged_on_host_without_device_requests` | `Cpu` は device に要求を出さない |
| `stub_native_run_error_is_returned_unchanged` | 試験用の device の `Native` は `run` の `Unsupported { op: <操作名> }` をそのまま返す |
| `devices_without_native_kernels_keep_unsupported` | `native_kernels()` が無いと `op` が `"query_route"` の `Unsupported` |
| `lost_kernels_error_is_not_held` | `DeviceLost` を返し、保持しない |

```sh
cargo test -p fandhe-silicon-exec --features native-blocking-wait --test native_probe_routes
```

### 試験の口

試しの実行を差す口（`Exec` の欄と `with_probe`）は `#[cfg(test)]` だけにあり、公開の面には無い。
`make exec-surface-check` の `record:` は `port_names_all=6`・`other_fns=5`・`unlisted_fns=0` のまま。

### 試験

| 試験 | 入力 | 期待 |
| ---- | ---- | ---- |
| `denormal::tests::preserve_values_do_not_depend_on_order` | 2 操作の入力の順・逆順・f64 の和の丸め | どれも保つときのビット列で、判定は `Preserve` |
| `denormal::tests::inputs_are_denormal_only` | 2 操作の入力、ほかの 2 操作 | 768 要素がどれも非正規化数、ほかは `None` |
| `denormal::tests::classify_maps_outputs` | 保つ値、0、-0、1 つだけ 0・1 ulp ずれ・符号反転・NaN・±Inf | `Preserve`・`FlushToZero`・`Unknown` |
| `denormal::tests::judgment_is_kept_per_op_and_route` | 同じ組の 2 回目、別の経路、別の操作、`Unknown` | 同じ組は流さない、別の組は流す、`Unknown` も保持、受けた入力は入力の関数の値と等しい |
| `denormal::tests::errors_are_not_kept` | `Err(Timeout)` の後に `Ok` | `Err` を返し、次の呼び出しで流して保持する |
| `denormal_tests::query_route_and_entries_share_judgment` | `query_route` と入口を両方の順で呼ぶ | 試しの実行は 1 回、報告は同じ |
| `denormal_tests::each_exec_value_keeps_its_own_judgment` | 同じ device の 2 つの `Exec` | それぞれ 1 回流す |
| `denormal_tests::flush_to_zero_and_fallback_routes_are_reported` | 3 つとも 0、`Unsupported` の device と上書き | `FlushToZero`、経路ごとに流す先が決まる |
| `denormal_tests::ports::judgment_survives_ports`（feature `fault-injection`） | 保持の後に `force_unsupported`・`inject_denormal` | 同じ組の試しの実行は増えない |

### 確かめ方

```text
cargo test -p fandhe-silicon-exec --locked --lib denormal
cargo test -p fandhe-silicon-exec --all-features --locked --lib denormal
make exec-surface-check
```

## 報告の資料の記述の項（2/6）

### 所在

- `crates/exec/src/entry.rs` の `route_report` の最後の段と、その段が呼ぶ private な関数 `with_documented`
- `crates/exec/src/report.rs` の `F32DenormalReport::documented`
- 試験は `crates/exec/src/denormal_tests.rs` の `mod documented`

### 組

`route_report` が組み立てた報告の `f32_denormal` が `Some` のときだけ、`documented` を次の表で決める。
判定・経路の選び方・`behavior`・`basis` には使わない（`basis` が `Observed` でも `Injected` でも同じ）。

| device の `backend()` | 操作 | 経路 | `documented` |
| --------------------- | ---- | ---- | ------------ |
| `BackendKind::Cuda` | `OpId::AtomicAdd` | `Route::Native` | `Some(F32DenormalBehavior::FlushToZero)` |
| ほか | ほか | ほか | `None` |

経路が `None` の報告は `f32_denormal` も `None` のままで、`documented` から作らない。

### 試験

| 試験 | 入力 | 期待 |
| ---- | ---- | ---- |
| `denormal_tests::documented::documented_is_set_for_one_combination` | `Cuda`・`AtomicAdd`、保つ値・0・判定できない値の runner | 保つ値と 0 では `behavior` は観察のまま `documented` が `Some(FlushToZero)`、判定できない値では `f32_denormal` が `None` |
| `denormal_tests::documented::documented_is_none_elsewhere` | `Cuda` の `SubgroupSumF32`、`Cuda` の `AtomicAdd` の 2 つの上書き、ほかの 3 つの `backend()` | どれも `documented` は `None` |
| `denormal_tests::documented::documented_with_injection`（feature `fault-injection`） | `Cuda`・`AtomicAdd`・`Native` に `inject_denormal` | `basis` は `Injected`、`documented` は `Some(FlushToZero)`、試しの実行は流れない |

### 確かめ方

```text
cargo test -p fandhe-silicon-exec --locked --lib denormal_tests::documented
cargo test -p fandhe-silicon-exec --all-features --locked --lib denormal_tests::documented
```

## 拒否した呼び出しと経路の無い呼び出しで試しの実行を流さない試験（3/6）

### 所在

試験は `crates/exec/src/denormal_tests.rs` の `mod rejected`。ライブラリのコードは変えない。

### 組

| 軸 | 値 |
| -- | -- |
| 上書きの `opt_in` | `None`・全拒否・`G_ONLY`・`C_ONLY`・`BOTH` の 5 通り |
| `Exec::new` の既定の印 | 全拒否・`G_ONLY`・`C_ONLY`・`BOTH` の 4 通り |
| device | 能力が `S2` の device、能力が `Unsupported`（`UnknownFeature`）の device の 2 通り |

数えるのは、模擬の runner が呼ばれた回数を各呼び出しの前後で読んだ差。戻り値の文言は照らさない。

### 試験

| 試験 | 入力 | 期待 |
| ---- | ---- | ---- |
| `rejected_calls_do_not_run_judgment` | 上の 40 組で、`n` が 0、`atomic_add` の `m` が 0、`n` が `u64::MAX`、`n` または `m` が上限を 1 超える長さ | どれも `InvalidArgument`、runner の回数の差は 0 |
| `rejection_does_not_consume_judgment` | 40 組で、拒否の呼び出しの後に長さの合う入口または `query_route` | `InvalidArgument` ではなく、経路が届く組は回数が 1、届かない組は 0 |
| `calls_without_route_do_not_run_judgment` | 能力が `S0`・`S1` の device、全拒否の効く印 | 入口は `Ok(Outcome::Unavailable { .. })`、`query_route` の経路は `None`、回数は 0 |
| `forced_calls_without_opt_in_do_not_run_judgment`（feature `fault-injection`） | `S2` の device で `force_unsupported` した操作 | 全拒否では回数 0、`G_ONLY` では `GpuEmulated` で 1 回、`Native` は 0 回 |
| `f16_and_u32_never_run_judgment` | 40 組で `f16_fma`・`subgroup_sum_u32` の入口と `query_route` | 回数は 0 のまま |

### 確かめ方

```text
cargo test -p fandhe-silicon-exec --locked --lib denormal_tests::rejected
cargo test -p fandhe-silicon-exec --all-features --locked --lib denormal_tests::rejected
```

## 試しの実行の失敗をそのまま返す試験（4/6）

### 所在

試験は `crates/exec/src/denormal_tests.rs` の `mod failure`。ライブラリのコードは変えない。
失敗を作る部品は core の `FaultInjecting`・`FaultScript`・`StubDevice`（[docs/contract-fault-injection.md](contract-fault-injection.md)）。`Exec` に渡す device は別の試験用の device で、`FaultInjecting` は筋書きを運ぶ値としてだけ使う。

### 模擬の投入

模擬の runner は、呼ばれた (操作, 経路) を記録してから `FaultInjecting<StubDevice>` の `allocate_with`・`submit_with`・`wait_blocking_with` を順に呼ぶ。最初の `Err` をそのまま返し、全部 `Ok` なら保つときの出力を返す。下-1 は呼ばない。

### 筋書き

| 筋書き | 返る `ContractError` | `submit_call_count()` の 1 回の呼び出しあたりの増え |
| ------ | -------------------- | -------------------------------------------------- |
| `AllocationFails` | `AllocationFailed { .. }` | 0 |
| `RuntimeError` | `BackendFailure { .. }` | 1 |
| `CompletionUnknown` | `Timeout` | 1 |
| `PassThrough` | エラーなし（経路 `Route::Native`） | 1 |

数えるのは、runner が呼ばれた (操作, 経路) の回数と `submit_call_count()` の、呼び出しの前後の差。期待のエラーは同じ筋書きで別に作った `FaultInjecting` に同じ口を 1 回呼んだ値で、`==` で比べる。文言は照らさない。

### 試験

| 試験 | 入力 | 期待 |
| ---- | ---- | ---- |
| `injected_failures_are_returned` | 失敗の 3 筋書き × `SubgroupSumF32`・`AtomicAdd` × 上書き `None`・`BOTH`。同じ `Exec` で `query_route` と入口を 1 回ずつ | どちらも期待のエラーを `Err` で返す。runner は呼び出しごとに `Route::Native` で 1 回、`Route::GpuEmulated`・`Route::Cpu` は 0 回 |
| `failure_is_not_kept` | いつも失敗する runner を 2 回。1 回目だけ失敗する runner を 3 回 | 前者は 2 回とも同じ `Err` で runner は 2 回。後者は 2 回目で `Route::Native`・保つ扱いの報告、3 回目は runner を呼ばない |
| `failure_after_unknown_route_is_returned` | `Route::Native` は判定できない値、`Route::GpuEmulated` は失敗、`Route::Cpu` は保つ runner。上書き `BOTH` で 2 回 | 2 回とも期待のエラー。`Route::Native` は 1 回のまま、`Route::GpuEmulated` は 1 回目 1・2 回目 2、`Route::Cpu` は 0 |
| `pass_through_reaches_route` | `PassThrough` の runner で `query_route` | 経路 `Route::Native`、保つ扱いの報告 |

### 確かめ方

```text
cargo test -p fandhe-silicon-exec --locked --lib denormal_tests::failure
cargo test -p fandhe-silicon-exec --all-features --locked --lib denormal_tests::failure
```

## 組み合わせの表の呼び出しの回数と判定できない経路を外す試験（5/6）

### 所在

試験は `crates/exec/src/denormal_tests.rs` の `mod matrix`・`mod injected_unknown`（どちらも feature `fault-injection`）と `mod judged_unknown`。ライブラリのコードは変えない。

### 組み合わせの表

device は能力が `S2` の device。4 操作それぞれに次の 9 行を、行ごとに新しい `Exec` で、入口を代表の長さ n = 1000（`atomic_add` は m = 64）で 1 回呼ぶ。host の列は長さを合わせる。

| 強制 | 上書き | 経路 | 回数（`SubgroupSumF32`・`AtomicAdd`） |
| ---- | ------ | ---- | ------------------------------------- |
| なし | 全拒否 | `Route::Native` | 1 |
| なし | `G_ONLY` | `Route::Native` | 1 |
| なし | `C_ONLY` | `Route::Native` | 1 |
| なし | `BOTH` | `Route::Native` | 1 |
| その操作 | 全拒否 | なし | 0 |
| その操作 | `G_ONLY` | `Route::GpuEmulated` | 1 |
| その操作 | `C_ONLY` | `Route::Cpu` | 1 |
| その操作 | `BOTH` | `Route::GpuEmulated` | 1 |
| 別の操作 | 全拒否 | `Route::Native` | 1 |

`F16Fma`・`SubgroupSumU32` の 18 行は、どれも回数 0。別の操作の対応は次のとおり。

| 操作 | 別の操作 |
| ---- | -------- |
| `F16Fma` | `AtomicAdd` |
| `SubgroupSumU32` | `SubgroupSumF32` |
| `SubgroupSumF32` | `SubgroupSumU32` |
| `AtomicAdd` | `F16Fma` |

36 呼び出しの後の合計は `Route::Native` 10・`Route::GpuEmulated` 4・`Route::Cpu` 2（計 16）。同じ 36 行を入口の代わりに `query_route` で流しても同じ。数えるのは、模擬の runner が呼ばれた (操作, 経路) ごとの回数の、各呼び出しの前後の差。入口の戻り値の種類と文言は照らさない。

### 判定できない経路

| 差し込み・runner の答え | 上書き | 経路 | `native_reason` | `fallback_reason` | `basis` |
| ----------------------- | ------ | ---- | --------------- | ----------------- | ------- |
| `Route::Native` に `DenormalInjection::Unknown` | `G_ONLY`・`BOTH` | `Route::GpuEmulated` | `F32DenormalBehaviorUnknown` | なし | `Observed` |
| `Route::Native`・`Route::GpuEmulated` に `Unknown` | `BOTH` | `Route::Cpu` | `F32DenormalBehaviorUnknown` | なし | `Observed` |
| 3 経路に `Unknown` | `BOTH` | なし | `F32DenormalBehaviorUnknown` | `F32DenormalBehaviorUnknown` | なし |
| 3 経路に `Unknown` | 全拒否 | なし | `F32DenormalBehaviorUnknown` | `OptInNotGiven` | なし |
| `Route::GpuEmulated` にだけ `FlushToZero` | なし・`BOTH` | `Route::Native` | なし | なし | `Observed` |
| `Route::Native` の出力が判定できない値 | `G_ONLY` | `Route::GpuEmulated` | `F32DenormalBehaviorUnknown` | なし | `Observed` |
| `Route::Native` の出力が判定できない値 | 全拒否 | なし | `F32DenormalBehaviorUnknown` | `OptInNotGiven` | なし |
| 3 経路の出力が判定できない値 | `BOTH` | なし | `F32DenormalBehaviorUnknown` | `F32DenormalBehaviorUnknown` | なし |

差し込みは feature `fault-injection` の `inject_denormal`。出力が判定できない値の場面は feature なしで流れる。

### 試験

| 試験 | 入力 | 期待 |
| ---- | ---- | ---- |
| `table_calls_count_judgment_runs`（feature `fault-injection`） | 上の 36 呼び出しを入口で | 行ごとに表の回数、合計は `Route::Native` 10・`Route::GpuEmulated` 4・`Route::Cpu` 2 |
| `table_query_routes_count_judgment_runs`（同） | 同じ 36 行を `query_route` で | 同じ |
| `injected_unknown_native_moves_to_observed_route`（同） | `SubgroupSumF32`・`AtomicAdd` × 上書き `G_ONLY`・`BOTH`、`Route::Native` に `Unknown` | 経路 `Route::GpuEmulated`、`native_reason` は `F32DenormalBehaviorUnknown`、`basis` は `Observed`、runner は `Route::GpuEmulated` に 1 回・`Route::Native` に 0 回 |
| `injected_unknown_two_routes_moves_to_cpu`（同） | `Route::Native`・`Route::GpuEmulated` に `Unknown`、上書き `BOTH` | 経路 `Route::Cpu`、`native_reason` は `F32DenormalBehaviorUnknown`、`basis` は `Observed`、runner は `Route::Cpu` に 1 回 |
| `all_injected_unknown_is_unavailable`（同） | 3 経路に `Unknown`、上書き `BOTH` と全拒否で入口を呼ぶ | `Ok(Outcome::Unavailable { .. })`、経路なし、`fallback_reason` は表のとおり、runner は 0 回 |
| `injection_on_unchosen_route_keeps_observed_basis`（同） | `Route::GpuEmulated` にだけ `FlushToZero` | 経路 `Route::Native`、`behavior` は `Preserve`、`basis` は `Observed` |
| `unknown_output_moves_to_next_route` | `Route::Native` だけ判定できない値を返す runner、上書き `G_ONLY` | 経路 `Route::GpuEmulated`、`native_reason` は `F32DenormalBehaviorUnknown`、`basis` は `Observed`。2 回目は runner の回数が増えず同じ報告 |
| `unknown_without_opt_in_is_unavailable` | 判定できない値を返す runner、上書き全拒否と `BOTH` | 経路なし、理由は表のとおり。`BOTH` では runner は 3 経路に 1 回ずつ |

### 確かめ方

```text
cargo test -p fandhe-silicon-exec --locked --features fault-injection --lib denormal_tests
cargo test -p fandhe-silicon-exec --locked --lib denormal_tests::judged_unknown
```

## 完了の条件の確かめ（6/6）

6/6（#6032）で、下-2 の f32 の非正規化数の判定について本リポで観測できる事実だけを記録する。対応する作業は `docs/spec/05-tasks.md` の TASK-925（ポインタのみ）。GPU の無い Linux の作業ツリーで実行した。件数は実測で、コードと試験は変えていない。

確かめた時点は、main のコミット `e69d8ee` と、`docs/spec` の gitlink `8e2bc9c0d89ce5c106b6d722cfd630cb393ebf45`。

| # | 確かめる項目 | 方法 | 結果 |
| - | ------------ | ---- | ---- |
| (1) | 判定の入力・判定の関数・保持 | `cargo test -p fandhe-silicon-exec --all-features --locked --lib denormal::` | `Running unittests src/lib.rs` の `test result: ok. 5 passed; 0 failed; 0 ignored`（79 件中、74 filtered out）。走った試験は `denormal::tests::` の `classify_maps_outputs`・`errors_are_not_kept`・`inputs_are_denormal_only`・`preserve_values_do_not_depend_on_order`・`judgment_is_kept_per_op_and_route` |
| (2) | `query_route` と入口の共有・値ごとの保持 | `cargo test -p fandhe-silicon-exec --all-features --locked --lib -- denormal_tests::query_route_and_entries_share_judgment denormal_tests::each_exec_value_keeps_its_own_judgment denormal_tests::flush_to_zero_and_fallback_routes_are_reported denormal_tests::ports::` | `test result: ok. 4 passed; 0 failed; 0 ignored`（75 filtered out）。`ports::judgment_survives_ports` を含む |
| (3) | 報告の資料の記述の項 | `cargo test -p fandhe-silicon-exec --all-features --locked --lib denormal_tests::documented` | `test result: ok. 3 passed; 0 failed; 0 ignored`（76 filtered out） |
| (4) | 拒否と経路の無い呼び出しで試しの実行を流さない | `cargo test -p fandhe-silicon-exec --all-features --locked --lib denormal_tests::rejected` | `test result: ok. 5 passed; 0 failed; 0 ignored`（74 filtered out） |
| (5) | 試しの実行の失敗をそのまま返す | `cargo test -p fandhe-silicon-exec --all-features --locked --lib denormal_tests::failure` | `test result: ok. 4 passed; 0 failed; 0 ignored`（75 filtered out） |
| (6) | 組み合わせの表の回数と判定できない経路 | `cargo test -p fandhe-silicon-exec --locked --features fault-injection --lib denormal_tests::matrix`、同 `denormal_tests::injected_unknown`、feature なしの `cargo test -p fandhe-silicon-exec --locked --lib denormal_tests::judged_unknown` | `matrix` は 2 passed; 0 failed; 0 ignored（76 filtered out）、`injected_unknown` は 4 passed; 0 failed; 0 ignored（74 filtered out）、`judged_unknown` は 2 passed; 0 failed; 0 ignored（54 filtered out） |
| (7) | 製品のビルドの動き（既存の試験） | `cargo test -p fandhe-silicon-exec --all-features --locked --lib -- entry::tests:: entry::forced_tests:: entry::injected_tests:: select::tests:: select::combination_tests::`、`cargo test -p fandhe-silicon-exec --all-features --locked --tests`、`grep -n 'cfg(test)' crates/exec/src/entry.rs`。1/6 の前の commit `dc1ae4a`（`e9d9a67` の親）は `git archive dc1ae4a` を一時ディレクトリへ展開して同じコマンドを流した | 既存の試験の絞り込みは、今の commit も `dc1ae4a` も `35 passed; 0 failed; 0 ignored`（今は 44 filtered out、`dc1ae4a` は 15 filtered out）。`--tests` の lib は今 79 passed、`dc1ae4a` は 50 passed（差は 29。`denormal::tests` が 5、`denormal_tests::` が 24）。`tests/*.rs` の 10 本（`device_operands` 1・`fault_injection_ports` 8・`length_device` 1・`length_limit` 4・`length_zero` 5・`opt_in_default` 5・`reasons_and_denormal` 4・`route_evidence_calls` 4・`route_query` 6・`unsupported_fields` 1）は両方で同じ本数。`entry.rs` の `cfg(test)` は 65・79・87・224・333 行 |
| (8) | 公開の面と依存 | `make exec-surface-check`、`make public-api-check`、`gh pr diff <n> --name-only`（#7966〜#7970 のそれぞれを `grep -E 'Cargo.toml\|Cargo.lock\|deps-approved.toml\|crates/core\|crates/upper\|scripts/\|crates/exec/tests/'` に通した）、`grep -n forbid crates/exec/src/lib.rs` | `record:` と `ok:` の行は下のコードブロックのとおり。`make public-api-check` の exec の行は `public_items=458`（production）・`public_items=511`（all-features）で、どちらも `wgpu_type_refs=0 wgpu_other_refs=0`。5 本の PR の grep の出力は空。`crates/exec/src/lib.rs` の 19 行に `#![forbid(unsafe_code)]` |
| (9) | CI で流れる場所 | main の push の CI の run `41781760002`（`gh run view 41781760002 --json conclusion,headSha`）の job `make verify (fmt + clippy + test)` のログ（`gh run view 41781760002 --job 126414677734 --log`）を grep | `conclusion` は `success`、`headSha` は `e69d8ee50a56f2f4547d3cf4afcea90170b36600`。`make verify` のステップは exec の `Running unittests src/lib.rs` の `test result: ok. 79 passed; 0 failed; 0 ignored`（間に `test denormal` で始まる行が 29）。`make build-profiles` のステップは exec を 3 組で流し、`56 passed`（`test denormal` の行 20）・`57 passed`（20）・`78 passed`（29）。いずれも `0 failed; 0 ignored` |

(8) の `make exec-surface-check` の出力のうち `record:` と `ok:` の行:

```text
record: commit=e69d8ee50a56f2f4547d3cf4afcea90170b36600 rs_files=22 build_rs=no env_fs=0 items_default=458 items_all=511 port_names_default=0 port_names_all=6 port_names_missing_all=0 op_fns=7 op_fns_with_report=7 other_fns=5 unlisted_fns=0
ok: exec surface check passed
```

完了の条件の正は private spec 側の記録に従う（ポインタのみ。`docs/spec/05-tasks.md` の TASK-925）。

### 確かめ方

```text
cargo test -p fandhe-silicon-exec --all-features --locked --lib denormal::
cargo test -p fandhe-silicon-exec --all-features --locked --lib -- denormal_tests::query_route_and_entries_share_judgment denormal_tests::each_exec_value_keeps_its_own_judgment denormal_tests::flush_to_zero_and_fallback_routes_are_reported denormal_tests::ports::
cargo test -p fandhe-silicon-exec --all-features --locked --lib denormal_tests::documented
cargo test -p fandhe-silicon-exec --all-features --locked --lib denormal_tests::rejected
cargo test -p fandhe-silicon-exec --all-features --locked --lib denormal_tests::failure
cargo test -p fandhe-silicon-exec --locked --features fault-injection --lib denormal_tests::matrix
cargo test -p fandhe-silicon-exec --locked --features fault-injection --lib denormal_tests::injected_unknown
cargo test -p fandhe-silicon-exec --locked --lib denormal_tests::judged_unknown
cargo test -p fandhe-silicon-exec --all-features --locked --tests
make exec-surface-check
make public-api-check
grep -n forbid crates/exec/src/lib.rs
gh run view 41781760002 --json conclusion,headSha
```

## 段の表

| 段 | Issue・PR | 節 |
| -- | --------- | -- |
| 1/6 | #6027（PR #7966） | 判定と操作・経路ごとの保持（1/6） |
| 2/6 | #6028（PR #7967） | 報告の資料の記述の項（2/6） |
| 3/6 | #6029（PR #7968） | 拒否した呼び出しと経路の無い呼び出しで試しの実行を流さない試験（3/6） |
| 4/6 | #6030（PR #7969） | 試しの実行の失敗をそのまま返す試験（4/6） |
| 5/6 | #6031（PR #7970） | 組み合わせの表の呼び出しの回数と判定できない経路を外す試験（5/6） |
| 6/6 | #6032 | 完了の条件の確かめ（6/6） |

親 Issue は #869。

## 今の値の補い（base dbbb5c0）

記録時点の表と既存の節は書き換えない。以下は base `dbbb5c0` で観測した今の値（0 failed; 0 ignored。実行環境は GPU なしの Linux）。

### 記録時点の commit

「本リポの現状の事実」の記録時点の commit `904126a` と、完了の条件の確かめ（6/6）の確かめた時点 `e69d8ee` の関係は、`git log --format='%h %p %s' 904126a..dbbb5c0` の出力で次のとおり。

| commit | 親 | 件名 |
| ------ | -- | ---- |
| `904126a` | `411c789` | test(exec): 長さの検査の出力のバイト数を操作ごとに確かめる (#7964) |
| `dc1ae4a` | `904126a` | docs: 入口の長さの検査の後の今の値を補う (#7965) |
| `e9d9a67` | `dc1ae4a` | 1/6 の PR #7966 |
| `e69d8ee` | `dace194` | 5/6 の PR #7970 |
| `c368abb` | `e69d8ee` | 6/6 の PR #7971 |

`904126a` は `dc1ae4a`（#7965）を挟んで 1/6 のマージコミット `e9d9a67` の 2 つ前にあたる。`904126a` と `e69d8ee` は、どちらも `dbbb5c0` の祖先（`git merge-base --is-ancestor <sha> dbbb5c0` が終了コード 0）。

### 完了の条件の確かめ（6/6）の「今は」の値

| 表の行 | 記録の値 → 今の値 | 測ったコマンド |
| ------ | ----------------- | -------------- |
| (1) | 5 passed（79 件中、74 filtered out）→ 6 passed（86 件中、80 filtered out）。`denormal::tests::unjudged_ops_reject_without_running_or_touching_held` が加わった（`F16Fma`・`SubgroupSumU32` と `Native`・`GpuEmulated`・`Cpu` の 6 組で `HeldJudgments::judge` が `InvalidArgument` を返し、`run` を呼ばないこと、その後に `SubgroupSumF32`・`AtomicAdd` の `judge` が `run` を 1 回ずつ呼ぶことを照らす） | `cargo test -p fandhe-silicon-exec --all-features --locked --lib denormal::` |
| (2) | 4 passed（75 filtered out）→ 4 passed（82 filtered out） | (2) の `--lib -- denormal_tests::…` の 4 つの絞り込み |
| (3) | 3 passed（76 filtered out）→ 3 passed（83 filtered out） | `cargo test -p fandhe-silicon-exec --all-features --locked --lib denormal_tests::documented` |
| (4) | 5 passed（74 filtered out）→ 5 passed（81 filtered out） | `cargo test -p fandhe-silicon-exec --all-features --locked --lib denormal_tests::rejected` |
| (5) | 4 passed（75 filtered out）→ 4 passed（82 filtered out） | `cargo test -p fandhe-silicon-exec --all-features --locked --lib denormal_tests::failure` |
| (6) | `matrix` 2 passed（76 filtered out）→ 2 passed（83 filtered out）、`injected_unknown` 4 passed（74 filtered out）→ 4 passed（81 filtered out）、`judged_unknown` 2 passed（54 filtered out）→ 2 passed（61 filtered out） | (6) の 3 つのコマンド |
| (7) の既存の試験の絞り込み | 35 passed（44 filtered out）→ 36 passed（50 filtered out） | (7) の `--lib -- entry::tests:: entry::forced_tests:: entry::injected_tests:: select::tests:: select::combination_tests::` |
| (7) の `--tests` の lib | 79 passed → 86 passed | `cargo test -p fandhe-silicon-exec --all-features --locked --tests` |
| (7) の `tests/*.rs` | 10 本 → 12 本。`cpu_f16_fma` 4・`device_operands` 2・`fault_injection_ports` 8・`length_device` 2・`length_host` 2・`length_limit` 4・`length_zero` 5・`opt_in_default` 6・`reasons_and_denormal` 4・`route_evidence_calls` 4・`route_query` 6・`unsupported_fields` 2（`cpu_f16_fma`・`length_host` が加わり、`device_operands`・`length_device`・`opt_in_default`・`unsupported_fields` の本数が増えた） | 同上 |
| (7) の `entry.rs` の `cfg(test)` | 65・79・87・224・333 行 → 67・81・89・226・356 行 | `grep -n 'cfg(test)' crates/exec/src/entry.rs` |
| (8) の `record:` | `rs_files=22` → `rs_files=26`（ほかの欄は変わらない）。`public_items=458`（production）・`511`（all-features）のまま。`crates/exec/src/lib.rs` の `forbid` の行は 19 行 → 20 行 | `make exec-surface-check`、`grep -n forbid crates/exec/src/lib.rs` |

「保持の動き」の表の下の、試しの実行の手段を持たない `Exec` の文と、「試験の口」の節の文は、今のコードと合う。`Exec::probe` は、runner を差していないとき（製品のビルドは常にこちら）`self.unsupported(name)` を返す（`crates/exec/src/entry.rs` の `fn probe`。`name` は入口の関数名か `"query_route"`）。`make exec-surface-check` の `record:` は `port_names_all=6`・`other_fns=5`・`unlisted_fns=0` のまま。`f16_fma` が経路 `Route::Cpu` で host の形なら host で計算する分岐（`crates/exec/src/entry.rs`）は、`F16Fma` が判定を求めない操作なので、保持の動きの表の `F16Fma` の行を変えない。

### 段の表

| 段 | Issue・PR | 節 |
| -- | --------- | -- |
| 6/6 | #6032（PR #7971） | 完了の条件の確かめ（6/6） |

## 今の値の補い（base 515bb19）

記録時点の表と既存の節は書き換えない。以下は base `515bb19` で観測した今の値（0 failed; 0 ignored。実行環境は GPU なしの Linux）。

### 試しの実行の手段を持たない `Exec`

「保持の動き」の表の下の、試しの実行の手段を持たない `Exec`（`new`・`deny_by_default` で作った値）の文は、(`OpId::SubgroupSumF32`, `Route::Cpu`) の組については次のとおり。

| 組 | 試しの実行 | 保持 |
| -- | ---------- | ---- |
| (`OpId::SubgroupSumF32`, `Route::Cpu`) | 入力を CPU の経路の f32 の総和の関数（`crate::cpu::subgroup_sum_f32`）で計算した 3 つの出力で判定する | 保持する（`entry::tests::cpu_judgment_is_kept_per_exec`。同じ `Exec` の 2 回の `query_route` と入口の報告が等しい） |
| ほかの組 | `Err(ContractError::Unsupported { op: <入口の関数名 または "query_route">, .. })` | 保持しない |

`crates/exec/src/entry.rs` の `fn probe`（223 行）が `match (op, route)` で分ける。差し込みの無い `Route::Cpu` の経路は、`entry::tests::uninjected_cpu_route_is_judged_on_host` が `behavior` を `Preserve`、`basis` を `Observed`、`documented` を `None` と照らす。「試験の口」の節の文（試しの実行を差す口は `#[cfg(test)]` だけにあり、公開の面には無い）は、今のコードと合う。`make exec-surface-check` の `record:` は `port_names_all=6`・`other_fns=5`・`unlisted_fns=0` のまま。`F16Fma`・`SubgroupSumU32` の `HeldJudgments::judge` は、保持の動きの表の最後の行のとおり `InvalidArgument` を返す。

### 完了の条件の確かめ（6/6）の「今は」の値

| 表の行 | 記録の値 → 今の値 | 測ったコマンド |
| ------ | ----------------- | -------------- |
| (1) | 6 passed（86 件中、80 filtered out）→ 6 passed（92 件中、86 filtered out） | `cargo test -p fandhe-silicon-exec --all-features --locked --lib denormal::` |
| (2) | 4 passed（82 filtered out）→ 4 passed（88 filtered out） | (2) の `--lib -- denormal_tests::…` の 4 つの絞り込み |
| (3) | 3 passed（83 filtered out）→ 3 passed（89 filtered out） | `cargo test -p fandhe-silicon-exec --all-features --locked --lib denormal_tests::documented` |
| (4) | 5 passed（81 filtered out）→ 5 passed（87 filtered out） | `cargo test -p fandhe-silicon-exec --all-features --locked --lib denormal_tests::rejected` |
| (5) | 4 passed（82 filtered out）→ 4 passed（88 filtered out） | `cargo test -p fandhe-silicon-exec --all-features --locked --lib denormal_tests::failure` |
| (6) | `matrix` 2 passed（83 filtered out）→ 2 passed（89 filtered out）、`injected_unknown` 4 passed（81 filtered out）→ 4 passed（87 filtered out）、`judged_unknown` 2 passed（61 filtered out）→ 2 passed（66 filtered out） | (6) の 3 つのコマンド |
| (7) の既存の試験の絞り込み | 36 passed（50 filtered out）→ 39 passed（53 filtered out） | (7) の `--lib -- entry::tests:: entry::forced_tests:: entry::injected_tests:: select::tests:: select::combination_tests::` |
| (7) の `--tests` の lib | 86 passed → 92 passed | `cargo test -p fandhe-silicon-exec --all-features --locked --tests` |
| (7) の `tests/*.rs` | 12 本 → 13 本。`cpu_f16_fma` 4・`cpu_subgroup_sum` 6・`device_operands` 3・`fault_injection_ports` 8・`length_device` 3・`length_host` 4・`length_limit` 4・`length_zero` 5・`opt_in_default` 8・`reasons_and_denormal` 4・`route_evidence_calls` 4・`route_query` 6・`unsupported_fields` 4（`cpu_subgroup_sum` が加わり、`device_operands`・`length_device`・`length_host`・`opt_in_default`・`unsupported_fields` の本数が増えた） | 同上 |
| (7) の `entry.rs` の `cfg(test)` | 67・81・89・226・356 行 → 68・82・90・230・409 行 | `grep -n 'cfg(test)' crates/exec/src/entry.rs` |
| (8) の `record:` | `rs_files=26` → `rs_files=27`（ほかの欄は変わらない）。`public_items=458`（production）・`511`（all-features）のまま。`crates/exec/src/lib.rs` の `forbid` の行は 20 行 → 21 行。`crates/exec/src` は 13 ファイルのまま | `make exec-surface-check`、`grep -n forbid crates/exec/src/lib.rs` |

## 今の値の補い（base 8e4b99b）

記録時点の表と既存の節は書き換えない。以下は base `8e4b99b` で観測した今の値（0 failed; 0 ignored。実行環境は GPU なしの Linux）。

### 試しの実行の手段を持たない `Exec`

「今の値の補い（base 515bb19）」の表は、(`OpId::AtomicAdd`, `Route::Cpu`) の組については次のとおり。

| 組 | 試しの実行 | 保持 |
| -- | ---------- | ---- |
| (`OpId::SubgroupSumF32`, `Route::Cpu`)・(`OpId::AtomicAdd`, `Route::Cpu`) | 入力を CPU の経路の関数（`crate::cpu::subgroup_sum_f32`・`crate::cpu::atomic_add`）で計算した 3 つの出力で判定する | 保持する |
| ほかの組 | `Err(ContractError::Unsupported { op: <入口の関数名 または "query_route">, .. })` | 保持しない |

`crates/exec/src/entry.rs` の `fn probe`（207 行）が `match (op, route)` で分ける。差し込みの無い `Route::Cpu` の経路は、`entry::tests::uninjected_cpu_route_is_judged_on_host` が `SubgroupSumF32` と `AtomicAdd` の両方で `behavior` を `Preserve`、`basis` を `Observed`、`documented` を `None` と照らす。`AtomicAdd` の `Route::GpuEmulated` で試しの実行が `Err` を返す呼び出しは、`op` が入口の関数名または `"query_route"` の `Unsupported` を返す。`make exec-surface-check` の `record:` は `port_names_all=6`・`other_fns=5`・`unlisted_fns=0` のまま。`F16Fma`・`SubgroupSumU32` の `HeldJudgments::judge` は、保持の動きの表の最後の行のとおり `InvalidArgument` を返す。

### 完了の条件の確かめ（6/6）の「今は」の値

| 表の行 | 前の値 → 今の値 | 測ったコマンド |
| ------ | --------------- | -------------- |
| (1) | 6 passed（92 件中、86 filtered out）→ 6 passed（93 件中、87 filtered out） | `cargo test -p fandhe-silicon-exec --all-features --locked --lib denormal::` |
| (2) | 4 passed（88 filtered out）→ 4 passed（89 filtered out） | (2) の `--lib -- denormal_tests::…` の 4 つの絞り込み |
| (3) | 3 passed（89 filtered out）→ 3 passed（90 filtered out） | `cargo test -p fandhe-silicon-exec --all-features --locked --lib denormal_tests::documented` |
| (4) | 5 passed（87 filtered out）→ 5 passed（88 filtered out） | `cargo test -p fandhe-silicon-exec --all-features --locked --lib denormal_tests::rejected` |
| (5) | 4 passed（88 filtered out）→ 4 passed（89 filtered out） | `cargo test -p fandhe-silicon-exec --all-features --locked --lib denormal_tests::failure` |
| (6) | `matrix` 2 passed（89 filtered out）→ 2 passed（90 filtered out）、`injected_unknown` 4 passed（87 filtered out）→ 4 passed（88 filtered out）、`judged_unknown` 2 passed（66 filtered out）→ 2 passed（67 filtered out） | (6) の 3 つのコマンド |
| (7) の既存の試験の絞り込み | 39 passed（53 filtered out）→ 39 passed（54 filtered out） | (7) の `--lib -- entry::tests:: entry::forced_tests:: entry::injected_tests:: select::tests:: select::combination_tests::` |
| (7) の `--tests` の lib | 92 passed → 93 passed | `cargo test -p fandhe-silicon-exec --all-features --locked --tests` |
| (7) の `tests/*.rs` | 13 本 → 14 本。`cpu_atomic_add` 5・`cpu_f16_fma` 4・`cpu_subgroup_sum` 6・`device_operands` 4・`fault_injection_ports` 8・`length_device` 4・`length_host` 6・`length_limit` 4・`length_zero` 5・`opt_in_default` 9・`reasons_and_denormal` 4・`route_evidence_calls` 4・`route_query` 6・`unsupported_fields` 5（`cpu_atomic_add` が加わり、`device_operands`・`length_device`・`length_host`・`opt_in_default`・`unsupported_fields` の本数が増えた） | 同上 |
| (7) の `entry.rs` の `cfg(test)` | 68・82・90・230・409 行 → 67・81・89・214・422 行 | `grep -n 'cfg(test)' crates/exec/src/entry.rs` |
| (8) の `record:` | `rs_files=27` → `rs_files=28`（ほかの欄は変わらない）。`public_items=458`（production）・`511`（all-features）のまま。`crates/exec/src/lib.rs` の `forbid` の行は 21 行 → 22 行。`crates/exec/src` は 13 ファイルのまま | `make exec-surface-check`、`grep -n forbid crates/exec/src/lib.rs` |
