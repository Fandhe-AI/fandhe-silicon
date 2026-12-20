# 下-2 の f32 の非正規化数の判定の今の値の補い（TASK-925）

[exec-denormal-judgment.md](exec-denormal-judgment.md)（記録時点の事実と段ごとの節）に対する、今の値の補いを集めた頁。
記録時点の表と既存の節は書き換えず、base ごとの節を足す。決定の記録は private spec 側の記録に従う（ポインタのみ）。`docs/spec/05-tasks.md` の TASK-925。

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

## 今の値の補い（base 1f51b26）

記録時点の表と既存の節は書き換えない。以下は base `1f51b26` で観測した今の値（0 failed; 0 ignored。実行環境は GPU なしの Linux）。

### 判定を求める操作と保持の組

元の頁の「入力」の節の判定を求める操作の説明と、「保持の動き」の節の「(2 操作 × 3 経路) の組あたり 1 つ」は、今のコードでは次のとおり。

| 項目 | 今の値 | 確かめ方 |
| ---- | ------ | -------- |
| 判定を求める操作 | `SubgroupSumF32`・`AtomicAdd`・`SmallMatmulF32` の 3 つ（`crates/exec/src/denormal.rs` の `op_slot`） | `git grep -n 'fn op_slot' -A12 crates/exec/src/denormal.rs` |
| 保持の数 | `Exec` の値ごとに (3 操作 × 3 経路) の 9 組あたり 1 つ（`HeldJudgments` の `cells: [[Cell<Option<DenormalJudgment>>; 3]; 3]`） | `git grep -n 'cells:' crates/exec/src/denormal.rs` |
| `SmallMatmulF32` の入力 | `SubgroupSumF32` と同じ 768 要素の列（`input_of`） | `git grep -n 'fn input_of' -A5 crates/exec/src/denormal.rs` |
| 入力が `None` で `judge` が `InvalidArgument` を返す操作 | `F16Fma`・`SubgroupSumU32`・`IntegerDotProduct`・`AtomicOutsideAdd`・`ExternalInteropSharedMemory`・`HardwareRayTracing`・`UnifiedMemorySharing`・`SmallMatmulF16` | 同上 |

判定を求める操作の入力と判定の試験は、`denormal::tests::small_matmul_input_is_denormal_and_f16_has_none` が `SmallMatmulF32` の入力と `SmallMatmulF16` の `None` を照らす。元の頁の「試験」の節の表にある「2 操作」の行は、記録時点の `SubgroupSumF32`・`AtomicAdd` の 2 つについての記述。

### 試しの実行の手段を持たない `Exec`

「今の値の補い（base 8e4b99b）」の表に、(`OpId::SmallMatmulF32`, `Route::Cpu`) が加わった。

| 組 | 試しの実行 | 保持 |
| -- | ---------- | ---- |
| (`OpId::SubgroupSumF32`, `Route::Cpu`)・(`OpId::AtomicAdd`, `Route::Cpu`)・(`OpId::SmallMatmulF32`, `Route::Cpu`) | 入力を CPU の経路の関数（`crate::cpu::subgroup_sum_f32`・`crate::cpu::atomic_add`・`crate::cpu::small_matmul_f32`）で計算した 3 つの出力で判定する。`SmallMatmulF32` は入力を 3 行 256 列の a、全部 1.0 の 256 行 1 列の b とみなす | 保持する |
| ほかの組 | `Err(ContractError::Unsupported { op: <入口の関数名 または "query_route" または "query_route_small_matmul">, .. })` | 保持しない |

`crates/exec/src/entry.rs` の `fn probe`（343 行）が `match (op, route)` で分ける。feature `native-blocking-wait` で device が `native_kernels()` を持つ組は、`match` の前に core の `run_f32_probe` で流す。`make exec-surface-check` の `record:` は `port_names_all=6`・`unlisted_fns=0` のまま。

### 完了の条件の確かめ（6/6）の「今は」の値

| 表の行 | 前の値 → 今の値 | 測ったコマンド |
| ------ | --------------- | -------------- |
| (1) | 6 passed（93 件中、87 filtered out）→ 7 passed（119 件中、112 filtered out）。`denormal::tests::small_matmul_input_is_denormal_and_f16_has_none` が加わった | `cargo test -p fandhe-silicon-exec --all-features --locked --lib denormal::` |
| (2) | 4 passed（89 filtered out）→ 4 passed（115 filtered out） | (2) の `--lib -- denormal_tests::…` の 4 つの絞り込み |
| (3) | 3 passed（90 filtered out）→ 3 passed（116 filtered out） | `cargo test -p fandhe-silicon-exec --all-features --locked --lib denormal_tests::documented` |
| (4) | 5 passed（88 filtered out）→ 5 passed（114 filtered out） | `cargo test -p fandhe-silicon-exec --all-features --locked --lib denormal_tests::rejected` |
| (5) | 4 passed（89 filtered out）→ 4 passed（115 filtered out） | `cargo test -p fandhe-silicon-exec --all-features --locked --lib denormal_tests::failure` |
| (6) | `matrix` 2 passed（90 filtered out）→ 2 passed（112 filtered out）、`injected_unknown` 4 passed（88 filtered out）→ 4 passed（110 filtered out）、`judged_unknown` 2 passed（67 filtered out）→ 2 passed（88 filtered out） | (6) の 3 つのコマンド |
| (7) の既存の試験の絞り込み | 39 passed（54 filtered out）→ 42 passed（77 filtered out） | (7) の `--lib -- entry::tests:: entry::forced_tests:: entry::injected_tests:: select::tests:: select::combination_tests::` |
| (7) の `--tests` の lib | 93 passed → 119 passed | `cargo test -p fandhe-silicon-exec --all-features --locked --tests` |
| (7) の `tests/*.rs` | 14 本 → 23 本。`cpu_atomic_add` 5・`cpu_f16_fma` 4・`cpu_small_matmul` 7・`cpu_subgroup_sum` 6・`device_cpu_f16_fma` 8・`device_cpu_sums` 8・`device_operands` 4・`fault_injection_ports` 9・`length_device` 4・`length_host` 6・`length_limit` 4・`length_zero` 5・`native_probe_routes` 6・`no_route_ops` 8・`opt_in_default` 9・`reasons_and_denormal` 4・`route_evidence_calls` 4・`route_query` 6・`small_matmul_device` 2・`small_matmul_lengths` 6・`small_matmul_routes` 7・`three_entries` 9・`unsupported_fields` 5 | 同上 |
| (7) の `entry.rs` の `cfg(test)` | 67・81・89・214・422 行 → 161・175・183・350・756・1741 行 | `grep -n 'cfg(test)' crates/exec/src/entry.rs` |
| (8) の `record:` | `rs_files=28` → `rs_files=39`、`items_default=458` → `518`、`items_all=511` → `578`、`op_fns=7` → `11`、`op_fns_with_report=7` → `11`、`other_fns=5` → `6`、`shader_inputs=0` の欄が加わった。`port_names_all=6`・`unlisted_fns=0` のまま。`crates/exec/src/lib.rs` の `forbid` の行は 22 行 → 28 行。`crates/exec/src` は 13 ファイル → 14 ファイル | `make exec-surface-check`、`grep -n forbid crates/exec/src/lib.rs`、`find crates/exec/src -type f` |
