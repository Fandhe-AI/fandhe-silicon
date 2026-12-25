# 行列積の性能の run（TASK-1065）

記録の正は private spec 側の TASK-1065（ポインタのみ）。

## 所在

| 対象 | 場所 |
| ---- | ---- |
| 1 セルの枠 | `crates/core/src/parity/gemm_perf.rs`（feature `test-support` の裏） |
| 試験 | `crates/core/tests/parity_gemm_perf.rs` |
| 計画と参照の書き出し | `measure/crates/gemm-perf/`（package `measure-gemm-perf`、bin `gemm-perf`） |
| 同じく試験 | `measure/crates/gemm-perf/tests/`・`src/reference.rs` の単体試験 |
| 子の起動 | `measure/crates/gemm-perf/src/launch.rs` |
| 門の結果の照らし | `measure/crates/gemm-perf/src/gatelog.rs` |
| 1 セルの結果の読み | `measure/crates/gemm-perf/src/raw.rs` |
| 回の流れ | `measure/crates/gemm-perf/src/session.rs`・`src/rowfile.rs`（行の記録） |
| 所要時間の見積もり | `measure/crates/gemm-perf/src/estimate.rs` |
| 記録と集計 | `measure/crates/gemm-perf/src/runrecord.rs`・`src/judge.rs`・`src/finished.rs`（完了した回の読み） |

## 1 セルの枠

`run_perf_selected_from_env`（名前から値を引く関数を渡す形は `run_perf_selected_from_lookup`）は、環境変数で選ばれた 1 セルを 1 プロセスで 1 回だけ流す。
腕は関数として渡し、セル・binary16 の入力・投入の回数を受けて `PerfSeries`（時間は ns の整数）を返す。枠は device に触れず、時計を持たない。

| 振る舞い | 対応する試験 |
| -------- | ------------ |
| 未設定なら腕を呼ばない | `unselected_does_not_call_arm` |
| 不正な識別名は拒み、値をエラーに出さない | `invalid_selection_does_not_echo_value` |
| 受けるのは `g1`・`g2`・`g5`・`g7` の `f16acc` の 20 セル | `only_the_twenty_cells_are_accepted` |
| debug のビルドは断る | `debug_build_is_rejected` |
| 検証レイヤーの環境変数は未設定か `0` に限る | `validation_layer_must_be_off` |
| 回数は厳格に読み、合計は `MAX_PERF_SUBMISSIONS` まで | `counts_are_parsed_strictly` |
| パスは絶対パスに限り、結果のパスに何か在れば断る | `relative_paths_are_rejected`・`existing_output_is_not_overwritten` |
| 参照は長さ、sha256 の順に照らす | `reference_length_is_checked_before_digest`・`reference_digest_mismatch_is_rejected` |
| 読めない参照は `ReferenceUnreadable` | `unreadable_reference_is_rejected` |
| 2 つの検査に落ちる指定は、「検査の順」の先のエラーを返す | `earlier_check_wins` |
| 腕のエラーと戻り値の形の違いは、ファイルを書かずに返す | `arm_error_is_propagated_and_no_file_is_written`・`submission_count_must_match`・`mixed_gpu_times_are_rejected`・`wrong_output_length_is_rejected` |
| 腕の実行中に結果のパスに作られたファイルは上書きせず、`WriteFailed` を返す | `file_created_while_arm_runs_is_not_overwritten` |
| `T1` の外れはエラーにせず、件数を書く | `perturbed_output_is_reported_not_rejected` |
| 結果は 1 行の JSON で、キーの順は固定。device の名前は字と長さを検査する | `json_line_has_the_fixed_keys_in_order` |
| 同じプロセスの 2 度目は拒む | `second_run_in_process_is_rejected` |

## 環境変数

| 定数 | 変数 | 値 |
| ---- | ---- | -- |
| `PERF_CELL_ENV` | `FANDHE_SILICON_GEMM_PERF_CELL` | セルの識別名 |
| `PERF_COUNTS_ENV` | `FANDHE_SILICON_GEMM_PERF_COUNTS` | `<cold>,<warmup>,<measured>` |
| `PERF_REFERENCE_ENV` | `FANDHE_SILICON_GEMM_PERF_REFERENCE` | 参照のファイル（リトルエンディアンの f32、行優先の M×N）の絶対パス |
| `PERF_REFERENCE_SHA256_ENV` | `FANDHE_SILICON_GEMM_PERF_REFERENCE_SHA256` | 参照の sha256（64 桁の小文字の 16 進） |
| `PERF_OUTPUT_ENV` | `FANDHE_SILICON_GEMM_PERF_OUTPUT` | 結果を書く新しいファイルの絶対パス |

## 検査の順

前の検査で落ちたら、後には進まない。

1. セルの選択（`NotSelected`・`InvalidSelection`）
2. 同じプロセスの 2 度目（`AlreadyRanInProcess`）
3. 受けるセルか（`UnsupportedCell`）
4. ビルドの種類（`DebugBuild`）
5. 検証レイヤーの環境変数（`ValidationLayerEnabled`）
6. 回数（`InvalidCounts`）
7. 参照と結果のパス（`InvalidPath`・`OutputExists`）
8. 参照の読み込み（`ReferenceUnreadable`・`ReferenceLength`・`ReferenceDigest`）
9. 入力の生成と sha256
10. 腕の呼び出し（1 回）
11. 戻り値の形（`SubmissionCount`・`GpuTimeMixed`・`OutputLength`・`DeviceName`）
12. 参照との比べ
13. 新しいファイルへの 1 行の書き出しと同期（`WriteFailed`）

書き出しに失敗したファイルは残りうる。`Ok` が返ったときだけ結果として扱う。
検査と書き出しの間に親のディレクトリを差し替えられることは、枠は防がない。

## 計画と参照

`gemm-perf` の `plan` と `reference` は、流すプロセスの順を固定する計画のファイルと、行ごとの CPU の参照のファイルを書き出す。device には触れない。
`run`・`estimate`・`record`・`judge` の引数は「回の流れ」「所要時間の見積もり」「記録」「集計」。
path で依存するのは core（`test-support`）と `measure-perf` だけ。

### 副命令と引数

引数は全部必須で、回数・上限・待ち・下限の run の数に既定値は無い。`--limit-secs` だけは行の数だけ繰り返す。

| 副命令 | 引数 | 値 |
| ------ | ---- | -- |
| `plan` | `--kind` | `rehearsal`・`perf`・`remeasure` |
| `plan` | `--cold`・`--warmup`・`--measured` | 投入の回数（`--measured` は 1 以上） |
| `plan` | `--min-taken-runs` | 1 以上、`VariationRule::Poc9` の run の数以下 |
| `plan` | `--thermal-wait-secs` | 温度の待ちの秒 |
| `plan` | `--limit-secs <行>=<秒>` | 行の時間の上限（1 秒以上） |
| `plan` | `--rows <行,行…>` | 流す行 |
| `plan` | `--out` | 新しい計画のファイル |
| `reference` | `--rows <行,行…>` | 参照を作る行 |
| `reference` | `--out-dir` | 在るディレクトリ |

数は ASCII の数字だけで、符号・空白・先頭の 0（`0` だけは可）は断る。終了コードは引数の誤りが 2（下限の run の数の範囲の外・上限と行の不一致・行の重複のような値の誤りを含む）、ほかの失敗が 1。
エラーは標準エラーに英語 1 行で、値とパスを出さない。
`plan` は標準出力に `plan_sha256=<値> processes=<数>`、`reference` は行ごとに `row=<名> sha256=<値>` を出す。

### 振る舞い

| 振る舞い | 対応する試験 |
| -------- | ------------ |
| `perf`・`remeasure` は行ごとに `g1`・`g2`・`g5`・`g7` とその逆順を、`Poc9` の run の数の半分の周回だけ並べる | `perf_order_is_the_arms_then_reversed_for_every_lap`・`perf_plan_has_one_hundred_twenty_processes`・`every_arm_has_six_runs_per_row` |
| `rehearsal` は各セルを 1 回 | `rehearsal_runs_every_cell_once` |
| 行は渡した順に依らず `GemmGateRow::ALL` の順。重複と空は断る | `rows_follow_the_population_order_regardless_of_input_order`・`duplicate_rows_are_rejected` |
| 上限は流す行とちょうど同じ行の集まり。下限の run の数が 0 か run の数より大きければ断る | `missing_or_extra_limit_is_rejected` |
| 同じ指定なら同じバイト列。読み直しは組み直しとのバイト一致を求める | `plan_json_is_deterministic_and_round_trips`・`edited_plan_is_rejected` |
| 必須の引数が欠けたら終了コード 2 で、何も書かない | `counts_have_no_default` |
| 失敗は標準エラーに固定の英語 1 行で、渡した値とパスを含まない。引数の拒否は、下限の run の数・上限・行の重複の誤りを含めて終了コード 2 | `bin_failure_prints_one_fixed_line_without_values_or_paths` |
| 在るファイルは上書きしない | `existing_plan_is_not_overwritten`・`existing_reference_is_not_overwritten` |
| `--out-dir` が無いかディレクトリでなければ、何も書かずに断る | `missing_or_non_directory_out_dir_is_rejected` |
| `reference` は行ごとの行を標準出力に出す。引数の欠け・未知の行・行の重複は終了コード 2 で、何も書かない | `bin_reference_prints_a_line_for_each_row`・`bin_reference_argument_errors_exit_with_two` |
| 参照は 1 セルの枠の `read_reference` で読める | `reference_round_trips_through_the_cell_reader` |
| 一覧は参照の後に書く。途中で失敗したら一覧は無い | `manifest_is_written_last`・`a_failure_on_the_second_row_leaves_no_manifest` |
| 書き換えた一覧・大きすぎる一覧は断る | `edited_manifest_is_rejected` |
| 一覧の読み込みは参照のファイル自体を照らさない | `manifest_loads_without_checking_reference_files` |

### 書式

計画（`gemm-perf-plan/1`）は改行と空白のない 1 行の JSON で、末尾に改行を付けない。ファイルの sha256 は `plan_sha256` と同じになる。
キーは `schema`・`kind`・`counts`（`cold`・`warmup`・`measured`）・`min_taken_runs`・`thermal_wait_secs`・`limits`（`row`・`secs`）・
`rows`・`processes`（`index`・`row`・`lap`・`arm_run`・`cell`）の順。`index` は 0 から、`lap` と `arm_run` は 1 から数える。

参照は `<行の名前>.f32le`（リトルエンディアンの f32、行優先の M×N。入力は binary16、累積は f32）。
一覧 `reference-manifest.json`（`gemm-perf-reference/1`）は `schema` と `rows`（`row`・`elements`・`sha256`）を持つ。
一覧を読むときは参照のパスを行の名前から作り、参照のファイル自体は照らさない（1 セルの枠が照らす）。

### 途中で失敗したとき

書いた参照は残り、一覧は作らない。自動では消さないので、流し直すときは別のディレクトリを使う。
一覧の書き込み中に失敗すると、不完全な一覧が残りうる。読み込みは書式に合わない一覧を断る。
大きい行の参照の計算は時間がかかるので、release のビルドで作る。

```bash
cargo run --release --manifest-path measure/Cargo.toml -p measure-gemm-perf --locked -- reference --rows <行,行…> --out-dir <ディレクトリ>
```

## 子の起動

`launch` は回の流れが使うライブラリの部品。`run_child` は絶対パスの実行ファイルを、シェルを介さず引数の配列で起動する。
標準入力は空で、標準出力と標準エラーは呼び出し側が渡すファイルに書かせる。

### 子に渡る環境変数

子の環境は空から作り、`ChildSpec` の `env` に並べた変数だけを持つ。`child_env` は次の順に組む。

| 変数 | 値 |
| ---- | -- |
| `PASSED_ENV`（`PATH`・`HOME`・`TMPDIR`・`DEVELOPER_DIR`） | 引く関数が返したものだけを、その値で |
| `MTL_DEBUG_LAYER` | `0` |
| 呼び出し側が足す変数 | 渡した値 |

`run_child` は、同じ名が 2 回ある環境と、`MTL` で始まる名（値が `0` の `MTL_DEBUG_LAYER` を除く）がある環境を、起動せずに `Launch` で断る。
`child_env` 自体は名前を検査しない。

### 終わり方

| 状況 | 返る値 |
| ---- | ------ |
| 終了コード 0 | `ChildEnd::Success` |
| 0 以外の終了コード、またはシグナル | `ChildEnd::Failure` |
| 上限を過ぎた（子を止めて回収する） | `ChildEnd::TimedOut` |
| 相対パス・断る環境・起動の失敗・待ちの失敗・時計の読みの失敗 | `ToolError::Launch` |

止めるのは起動した子だけで、子が起こした孫は止めない。プロセスの一覧も外部のコマンドも使わない。

`read_probe` は `<script> probe` を `child_env` の環境で起動し、標準出力を作業のディレクトリの新しいファイル（`probe-<番号>.stdout`・`.stderr`）に受けて環境の断面にする。
起動の失敗・0 以外の終了・上限・64 KiB を超える出力・断面にできない出力は `Session`、ファイルを作れないときは `Io`。

| 振る舞い | 対応する試験 |
| -------- | ------------ |
| 子に渡るのは上の表の変数だけ | `child_sees_only_the_allowed_environment`・`debug_layer_is_passed_as_zero` |
| 断る環境では子を起動しない | `own_mtl_variables_are_rejected` |
| 相対パスは断る | `relative_program_is_rejected` |
| 0 以外の終了とシグナルは失敗 | `non_zero_exit_is_a_failure` |
| 上限で子を止める | `child_is_stopped_at_the_limit` |
| probe の出力を断面にし、失敗はエラーにする | `probe_output_becomes_a_snapshot`・`failing_probe_is_an_error` |

## 門の結果の照らし

`gatelog::parse` は、門の run の標準出力を 1 つに集めたバイト列を行ごとに読む。

- 結果の行は `cell=` を含む行で、`cell=` から行末までを、`GateCellResult` の表示のキー（`cell`・`compared`・`exceeded`・`non_finite`・`bit_mismatches`・`max_abs_diff`・`sha256`・`validation`）がこの順で空白 1 つ区切りの形として読む
- カーネルの行は、結果の行の後に最初に来る `source_sha256=`（`g1`・`g2`・`g5`）か `metallib_sha256=`（`g7`）で始まる行
- ほかの行は飛ばす。`g1`・`g2`・`g5`・`g7` の `f16acc` でないセルの結果の行は、書式を見た後に飛ばす

`require_all` は、渡した行と `ARMS` の全部のセルを照らして `GateTable` を返す。次はすべて `ToolError::Gate`。

| 断る条件 | 対応する試験 |
| -------- | ------------ |
| 1 行に `cell=` が 2 つ以上、キー・区切り・値の書式の違い、余り、知らない識別名 | `malformed_lines_are_rejected` |
| カーネルの行が無い、種類が腕と違う、値の綴りが違う | `malformed_lines_are_rejected` |
| `compared` がセルの行数と列数の積と違う | `compared_count_other_than_the_output_size_is_rejected` |
| 同じセルが 2 回ある | `duplicate_cell_is_rejected` |
| 要るセルが無い、行の指定が空 | `missing_cell_is_rejected` |
| `exceeded` か `non_finite` が 0 でない、`validation=off` | `validation_off_is_not_a_match` |
| `g1`・`g2` の sha256 が WGSL の値と違う、`g5` が MSL の値と違う | `mismatched_kernel_digest_is_rejected` |
| `g7` の sha256 が行の間でそろわない | `differing_metallib_digests_are_rejected` |

読める形は `result_after_the_test_name_is_parsed`・`gate_lines_are_parsed` が確かめる。

### 1 セルの結果の読み

`raw::parse` は 1 セルの枠が書く 1 行の JSON を読む。次はすべて `ToolError::Record`。

- キーの集まりと順の違い、型の違い、書式の名前の違い、`release` でないビルド、受けないセル
- `compared` がセルの行数と列数の積と違う（`compared_count_other_than_the_output_size_is_rejected`）
- `submissions` の数が `counts` の合計と違う、要素が 3 つでない、`gpu_ns` の `null` と整数の混在
- device の名前が 1〜128 バイトの ASCII の印字文字でない、または `"`・`\` を含む

対応する試験は `raw_line_round_trips_from_the_core_report`・`raw_line_with_a_changed_key_is_rejected`。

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

## 記録

`record` は、`finished.json` のある回の子ごとに `runs/<run_id>.json` を書き、`records=<数>` を出す。
引数は全部必須で、`--session-dir`・`--session-ref`・`--gpu`・`--cpu`・`--os-version`・`--rustc-version`・`--repo-commit`・`--xcode-version`・`--metal-toolchain`・`--wgpu-lockfile`・`--metal-lockfile`・`--wgpu-version`・`--wgpu-basis`。パスは絶対パス。値の形の誤りは `Usage`。

| 欄 | 値 |
| -- | -- |
| 芯 | `task_ids` は `TASK-1065`、`behavior_ids` は空、組み合わせは `metal-mac-mini`、ラベルは `pending`、時刻は子の開始と終了 |
| `evidence` | device の名前、入力 `a`・`b` と出力の sha256。カーネルの sha256 は `g1`・`g2`・`g5` が `kernel_sha256` の `source`、`g7` が `artifact_sha256` の `metallib` |
| `environment` | 引数の値、行の前後の断面、`macos`・`release`・検証レイヤー無効。`Cargo.lock` の sha256 は腕の workspace のもの。`feature_set` は `g5`・`g7` だけ `gemm-gate`。ほかの列と表は空 |
| `wgpu_baseline` | `g1`・`g2` だけ。`crates-io` |
| 本体 | `cpu_ns` は投入から完了まで、`gpu_ns` は GPU の時間（`g1`・`g2` は `null`）。投入数と dispatch 数は投入の合計 |

エンコードと読み戻しの時間は `perf/raw/` に残る。結果や断面の欠け、書く名前が 1 つでも在る場合は 1 件も書かない。

| 振る舞い | 対応する試験 |
| -------- | ------------ |
| `evidence` と `environment` に欠けが無い | `records_have_no_unavailable_fields` |
| 腕ごとの欄 | `wgpu_arms_have_no_gpu_statistics`・`wgpu_baseline_is_only_on_the_wgpu_arms` |
| 書かない場合 | `records_are_not_written_for_an_unfinished_session`・`existing_records_are_not_overwritten`・`missing_results_and_incomplete_snapshots_are_rejected`・`record_command_checks_its_arguments_before_writing` |

## 集計

`judge --first <回> [--second <回>…] --min-taken-runs <数> --gate-log <ファイル> --wgsl-sha256 <値> --msl-sha256 <値>` は、行ごとの結果を 1 行の JSON（`gemm-perf-judge/1`）で出す。
`--first` は `perf`、`--second`（測り直しの回）は `remeasure` の計画の回に限る。投入の回数と下限の数は全部の回で同じこと。`--min-taken-runs` が計画の値と違えば `Judge`。
`--gate-log` は計画の行の全部のセルを `require_all` で照らし、1 つでも外れれば何も出さずに `Gate`。

run の値は、計測の投入の時間の中央値（1/4 ns の整数）。腕の値は採った run の値の中央値で、丸めないように 2 倍で持つ。
採った run が下限に足りない腕は、中央値と当たりが `null`。変動の当たりは `VariationRule::Poc9` の係数（最大 ÷ 最小）で、採った run の数が 6 未満でも同じ係数を使う。
腕の欄は、門を通ったか、出力のある run の数、採った run の値、採らなかった run、投入から完了・GPU・エンコード・読み戻しの run 間の中央値（GPU の時間が無い腕は `"gpu_ns":null`）、出力が門の出力と同じか。

| 採らない理由 | 範囲 |
| ------------ | ---- |
| 門を通らない（run のカーネルの sha256 が門の表と違う。関数 `judge` では表に無いときも） | その腕 × 行の全 run（`gate_passed` が偽） |
| `tolerance-miss`（`exceeded` か `non_finite` が 0 でない） | その run だけ |
| `output-missing`（結果のファイルが無い） | その run だけ |

最初の回で `g1`・`g2`・`g5` のどれかが当たった行は `needs-remeasure` で、比を持たない（終了コードは 0）。`g7` の当たりは欄に残すだけ。
測り直しの回を渡した行は、その回の値だけで数える。要らない行、計画の 1 行分の run がそろわない行、2 つの回にある行は `Judge`。

比は `g1`÷`g2` と `g2`÷`g5` の 2 つで、10,000 倍を整数で四捨五入した `ratio_e4`。出せないときは `null` で、理由は次の順で最初に当たるもの。

| `reason` | 状況 |
| -------- | ---- |
| `gate-not-passed` | 関わる腕の `gate_passed` が偽 |
| `not-measured` | 関わる腕に出力のある run が無い |
| `too-few-taken-runs` | 採った run が下限に足りない |
| `run-spread-exceeded` | 測り直しの回でも当たる |

| 振る舞い | 対応する試験 |
| -------- | ------------ |
| 腕の値と当たり | `median_of_twenty_is_exact_in_quarters`・`six_runs_agree_with_the_shared_rule`・`boundary_of_the_spread_rule_hits` |
| 採らない run | `five_taken_runs_are_judged`・`four_taken_runs_are_indeterminate`・`tolerance_miss_drops_only_that_run`・`gate_failure_drops_the_whole_pair`・`arm_without_any_output_is_not_measured` |
| 測り直し | `exceeded_ratio_arm_needs_a_remeasure`・`exceeded_g7_does_not_need_a_remeasure`・`second_attempt_replaces_the_first`・`second_attempt_still_exceeded_is_indeterminate`・`second_attempt_on_a_clean_row_is_rejected`・`malformed_attempts_are_rejected`・`run_id_without_output_must_have_the_id_shape` |
| 出力 | `only_two_ratios_are_rendered`・`ratio_is_rounded_with_integers`・`rendered_line_has_no_class_words` |
| 回の読み | `unfinished_session_is_rejected`・`incomplete_gate_log_is_rejected`・`two_sessions_are_judged_together`・`files_that_differ_from_the_plan_are_rejected`・`judge_command_needs_its_arguments` |

## 確かめ方

```bash
cargo test -p fandhe-silicon-core --features test-support --test parity_gemm_perf
cargo test --manifest-path measure/Cargo.toml -p measure-gemm-perf --locked
```
