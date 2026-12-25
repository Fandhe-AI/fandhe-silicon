# 行列積の性能の回の流れと見積もり（TASK-1065）

`gemm-perf` の副命令 `run` と `estimate`。記録の正は private spec 側の TASK-1065（ポインタのみ）。
1 セルの枠・計画と参照・子の起動（「子に渡る環境変数」）・門の結果の照らし（`require_all`）・記録・集計は [gemm-perf.md](gemm-perf.md)。

## 回の流れ

副命令 `run`（ライブラリは `session::run_session`）は、計画の順に子を 1 つずつ起動する。
引数は全部必須で、既定値は無い。パスは全部絶対パス、sha256 は 64 桁の小文字の 16 進。

| 引数 | 値 |
| ---- | -- |
| `--session-dir` | 回のディレクトリ。下に `runs/` があり、`perf/` は無い |
| `--plan`・`--plan-sha256` | 計画のファイルと sha256 |
| `--reference-dir` | 参照と一覧のディレクトリ |
| `--gate-log` | 門の run の標準出力を集めたファイル |
| `--wgpu-program`・`--wgpu-program-sha256` | `g1`・`g2` の実行ファイルと sha256 |
| `--metal-program`・`--metal-program-sha256` | `g5`・`g7` の実行ファイルと sha256 |
| `--wgsl-source`・`--wgsl-sha256` | `g1`・`g2` のソースと sha256 |
| `--msl-source`・`--msl-sha256`・`--msl-entry` | `g5` のソース・sha256・入口の名前 |
| `--probe-script`・`--probe-limit-secs` | 環境の断面を出すスクリプトと、時間の上限の秒 |
| `--run-prefix` | run ID の前置き |

### 流す前の確かめ

パスが全部絶対パスであること（違えば `Usage`）を見た後、次の順に確かめる。全部が通るまで子も probe も起動せず、`stopped.json` も書かない。

1. 計画のファイルの sha256 と書式
2. 2 つの実行ファイルと 2 つのソースの sha256
3. 門の結果（`require_all`）
4. 計画の行の参照が一覧にあり、長さと sha256 が合う
5. `runs/` がディレクトリで `perf/` が無い。`perf/` とその下の `raw/`・`stdout/`・`stderr/`・`rows/`、計画の写し `perf/plan.json` を作る
6. 前置き・一番長いセルの名・`-r6` をつなげた run ID が `Id` の形に合う

6 で失敗すると `perf/` が残り、同じ回のディレクトリは使えない。

### 行と子

行ごとに、前の断面を読み、子を計画の順に流し、後の断面を読んで、`perf/rows/<行>.json` を書く。
断面は、電源が `ac`・低電力が偽・熱の警告が偽の順に見る。前の断面の probe の失敗だけは、計画の `thermal_wait_secs` を 1 回待って 1 回読み直す。
条件の外れと、後の断面の失敗は、待たずに止める。

- run ID は `<前置き>-<セルの名>-r<arm_run>`
- 引数は `--ignored --exact <試験の名> --nocapture --test-threads=1`。試験の名は `g1`・`g2` が `perf_external_cell`、`g5`・`g7` が `perf_metal_cell`
- 環境は「子に渡る環境変数」の形に、1 セルの枠の 5 つの変数を足す。`g1`・`g2` には `FANDHE_SILICON_KERNEL_SOURCE`・`FANDHE_SILICON_KERNEL_SHA256`、`g5` にはさらに `FANDHE_SILICON_KERNEL_ENTRY` を足す。`g7` にはカーネルの変数を足さない
- 時間の上限は計画の行の秒

子の後に、終わり方、結果のファイル（通常のファイルで、`jsonread::MAX_BYTES` まで）、セル・回数・参照の sha256、`gpu_ns`（`g1`・`g2` は全部 `null`、`g5`・`g7` は全部整数）、カーネルの sha256（門の結果の値）を照らす。
外れたら次の子を起動せず、流し直さない。`exceeded`・`non_finite` が 0 でないことでは止めない。
標準出力は、照らしを通った子ごとの `index=<n> run_id=<ID> wall_ns=<n>` の 1 行だけ。

### 止まる理由

| 語 | 状況 |
| -- | ---- |
| `probe` | 断面を読めない |
| `power` | 電源が `ac` でない |
| `low-power-mode` | 低電力モードが偽でない |
| `thermal` | 熱の警告が偽でない |
| `child-failed` | 起動の失敗、0 以外の終了、シグナル |
| `child-timed-out` | 子が時間の上限を過ぎた |
| `output-missing` | 結果のファイルが無い |
| `output-invalid` | 結果の書式・大きさ・種類、セル・回数・参照の sha256・`gpu_ns` の違い |
| `kernel-digest` | カーネルの sha256 が門の結果と違う |
| `artifact-changed` | 回の終わりに実行ファイルか計画の sha256 が違う |
| `io` | 出力のファイル・行の記録・標準出力などの読み書きの失敗 |

止まるときは `perf/stopped.json`（`gemm-perf-stopped/1`。`reason` と `index`）を書いて終了コード 1。
`index` は、子で止まればその子、行の前の断面なら次に起動する子、行の後と回の終わりなら最後に流した子。
全部の子が通ったら、2 つの実行ファイルと計画の sha256 をもう一度照らして `perf/finished.json` を書く。`finished.json` と `stopped.json` の両方はできない。
照らしと起動の間のファイルの差し替えは防がない。回の終わりの照らしは、差し替えたままの実行ファイルと計画を見つける。

### 出すファイル

`perf/` の下に作る。どれも上書きしない。

| ファイル | 中身 |
| -------- | ---- |
| `plan.json` | 読んだ計画のバイト列 |
| `raw/<run_id>.json` | 子が書く 1 セルの結果 |
| `stdout/<run_id>.txt`・`stderr/<run_id>.txt` | 子の標準出力と標準エラー |
| `probe-<番号>.stdout`・`.stderr` | probe の出力 |
| `rows/<行>.json` | `gemm-perf-row/1`。`row`・`before`・`after`（`utc`・`power_source`・`low_power_mode`・`thermal_warning`・`loadavg`）・`children`（`index`・`run_id`・`started_utc`・`ended_utc`・`wall_ns`） |
| `finished.json` | `gemm-perf-finished/1`。子の数 `children` と行の数 `rows` |
| `stopped.json` | 上の「止まる理由」 |

`finished.json` は `finished.json.partial` に書いてから名前を変える。

| 振る舞い | 対応する試験 |
| -------- | ------------ |
| 計画の順に起動し、記録を残す | `children_run_in_the_planned_order` |
| 腕ごとの実行ファイル・引数・環境 | `each_arm_gets_its_own_program_and_kernel_settings` |
| 流す前の確かめで落ちたら、何も起動しない | `nothing_starts_when_a_gate_cell_is_missing`・`nothing_starts_when_an_artifact_digest_differs`・`nothing_starts_when_a_reference_digest_differs`・`nothing_starts_when_the_runs_directory_is_missing`・`nothing_starts_when_the_perf_directory_exists`・`nothing_starts_when_a_path_or_run_id_is_invalid` |
| 前の断面の読み直しは 1 回だけ | `probe_failure_waits_once_then_stops`・`probe_recovery_continues` |
| 条件の外れと後の断面の失敗は、待たずに止める | `battery_power_stops_without_waiting`・`a_bad_snapshot_after_the_row_stops_without_retrying`・`a_bad_condition_after_the_row_stops_the_session` |
| 子の異常で止め、後の子を起動しない | `failed_child_stops_the_session`・`timed_out_child_stops_the_session`・`missing_output_stops_the_session`・`mismatched_output_stops_the_session`・`kernel_digest_mismatch_stops_the_session`・`gpu_time_on_a_wgpu_arm_is_rejected`・`oversized_or_non_file_output_stops_the_session` |
| 出力のファイル・行の記録・標準出力の書き込みの失敗は `io` で止める | `an_existing_output_or_row_file_stops_with_io`・`a_failing_standard_output_stops_with_io` |
| 許容差の外れでは止めない | `tolerance_miss_does_not_stop_the_session` |
| 回の終わりの照らし直し | `changed_program_is_found_at_the_end`・`changed_plan_is_found_at_the_end` |
| 標準出力はパスと sha256 と計測の標本を出さない | `stdout_has_no_paths_or_values` |
| 引数の欠けは終了コード 2 で、何も書かない | `bin_run_argument_errors_exit_with_two` |

## 所要時間の見積もり

`estimate --session-dir <回> --plan <計画>` は、`finished.json` のある `rehearsal` の回から、`rehearsal` でない計画の所要時間を見積もる。
子 1 つの見積もりは、同じセルの空打ちの子で次の値。

```text
wall_ns + (計画の投入の合計 - 空打ちの投入の合計) * 計測の投入の (encode_ns + submit_complete_ns) の最大
```

行の値は計画のその行の子の和、全体は行の和で、秒は最後に切り上げる。
出力は行ごとの `row=<名> secs=<n>`、子 1 つの見積もりが計画の行の上限を超える行の `over_limit row=<名>`、`total secs=<n>` の順。超える行があれば終了コード 1。
計画の投入の合計が空打ちより少ない、必要な結果が無い、空打ちの回でないものは、何も出さずに失敗する。

| 振る舞い | 対応する試験 |
| -------- | ------------ |
| 計測の投入の最大を使い、cold と warmup は使わない | `estimate_uses_the_largest_measured_sample` |
| 上限を超える行は失敗 | `estimate_over_the_limit_fails` |
| 使えない入力は断る | `estimate_rejects_unusable_inputs`・`estimate_needs_a_rehearsal_session` |
