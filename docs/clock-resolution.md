# 時刻の分解能の測定（TASK-2950）の所在と本リポの現状

TASK-2950 の作業のうち、時刻の分解能を測る道具の所在と、本リポで観測できる事実を置く。
spec の本文は転記しない（[spec-confidentiality](../.claude/rules/spec-confidentiality.md)）。

## 記録の所在

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-2950。ポインタのみ）。内容・理由・経緯は本書に置かない。

## 所在

| 項目 | 事実 | 確かめ方 |
| ---- | ---- | -------- |
| crate | `measure/crates/clock-resolution`（package `measure-clock-resolution`。測定の別 workspace `measure/` の member） | `grep -n 'crates/clock-resolution' measure/Cargo.toml` |
| 純粋な関数 | `src/lib.rs` の `adjacent_differences`・`min_nonzero`・`histogram`・`runs`・`distinct_differences`・`min_distinct_difference`・`seconds_span_to_ns`・`elapsed_ns`・`cpu_resolution`・`args_from_os`・`check_time_order` | `grep -n '^pub fn' measure/crates/clock-resolution/src/lib.rs` |
| 出力を担う関数 | `src/lib.rs` の `write_summary`（渡された `Write` に結果の 1 行を書いて flush する）・`run`・`report_error` | `grep -n '^pub fn' measure/crates/clock-resolution/src/lib.rs` |
| 既定の bin | `cargo run -p measure-clock-resolution -- <引数>` は `clock-resolution` を起動する（`Cargo.toml` の `default-run`。`gpu-resolution` は `--bin` で選ぶ） |
| bin | `clock-resolution`（`src/main.rs`。終了コードと失敗の 1 行は `src/lib.rs` の `run_main`・`report_error`・`ResolutionError::exit_code`） | `grep -n 'name = "clock-resolution"' measure/crates/clock-resolution/Cargo.toml` |
| 試験 | `measure/crates/clock-resolution/tests/resolution.rs`・`tests/clock_session.rs`・`src/lib.rs` の単体試験 | 下の「CPU の時計の分解能（1/4）」 |
| GPU の時計の部品 | bin `gpu-resolution` の中の module（lib の公開面には出さない）。`src/bin/gpu-resolution/gpu.rs`（引数の解析 `parse_gpu_args`・分解能の算出 `resolution_of`・記録の組み立て `build_record`・probe の起動 `run_probe`・本体 `run_with`・`run_main`）と、子の起動・待ち・回収の `src/bin/gpu-resolution/process.rs`。1 回の実行で終わる CLI のプロセスの中だけで使い、同じプロセスにほかの子の回収処理は無い。失敗するとプロセスが終わるので、切り離した読み取りスレッドと FD はそこで解放される | `grep -n "^pub(crate) fn" measure/crates/clock-resolution/src/bin/gpu-resolution/gpu.rs` |
| GPU の時計の bin | `gpu-resolution`（`src/bin/gpu-resolution/main.rs`。macOS だけで測る） | `grep -n 'name = "gpu-resolution"' measure/crates/clock-resolution/Cargo.toml` |
| GPU の時計の試験 | bin の中の `#[cfg(test)]` の module `src/bin/gpu-resolution/gpu_tests.rs`・`process_tests.rs` | 下の「GPU の時計の分解能と記録」 |

## CPU の時計の分解能（1/4）

bin `clock-resolution` は `Instant::now()` を 1,000,000 回続けて読み、隣り合う値の差のうち 0 でない最小の値と、差の値ごとの回数を、1 行の JSON で標準出力に書く。ファイルは書かない。

| 項目 | 値 |
| ---- | -- |
| 引数 | `--run-id <ID>`（必須）・`--session-ref <回の ID>`・`--repo-commit <commit>`。UTF-8 でない引数・未知の引数・重複・値の欠け・形に合わない値は、標準出力に書かず、標準エラーに 1 行を出して終了コード 2 |
| 出力の欄（この順） | `task_id`（`TASK-2950`）・`run_id`・`session_ref`（`--session-ref` が無ければ `_none`）・`started_utc`・`ended_utc`・`repo_commit`（無ければ `null`）・`clock`（`cpu-instant`）・`readings`（1000000）・`resolution_ns`・`differences` |
| `differences` | `[差の ns, 回数]` の組を、差の昇順に並べた列。差が 0 の組も含む |
| 失敗 | 0 でない差が無い・CPU の時計の値が直前の値より前・壁時計の終わりが始まりより前（秒未満まで比べる）・値が `u64` の ns に収まらない・列の領域を確保できない（`cannot allocate memory`）ときは、値を出さず標準エラーに 1 行を出して終了コード 1。標準出力に書けない・flush できないときも終了コード 1。標準エラーに書けないときも、終了コードは変えない |
| 時刻の欄 | `started_utc`・`ended_utc` は壁時計の秒未満を切り捨てた UTC |

| 試験 | 照らす値 |
| ---- | -------- |
| `adjacent_differences_are_the_gaps_between_readings` | `[0, 0, 41, 83, 83]` の差は `[0, 41, 42, 0]`。長さ 0・1 は `Empty`、値が前より小さいと `InvalidTime` |
| `min_nonzero_skips_zero_and_rejects_all_zero` | `[0, 42, 41, 0, 83]` は 41。全部 0 は `NoNonzeroDifference`、空は `Empty` |
| `histogram_counts_each_value_in_ascending_order` | `[41, 0, 41, 42, 0, 0]` をその場で `[0, 0, 0, 41, 41, 42]` に並べ、`(0, 3)`・`(41, 2)`・`(42, 1)` を返す。空の列の `runs` は何も返さない |
| `distinct_differences_use_sorted_distinct_values` | `[125, 42, 125, 0, 83]` の異なる値の差は `Ok([42, 41, 42])` で、最小は 41。異なる値が 1 つなら差は空の列で、最小は `NoDistinctPair`、空は `Empty` |
| `seconds_span_rounds_half_away_from_zero` | `(1.0, 1.0)` は 0、`(2.0, 2.0 + 0.5e-9)` は 1、差がちょうど 2.5 ns の `(2.5e-9, 5e-9)` は 3、`(1.0, 1.000001)` は 1000、`(1.0, 3.0)` は 2000000000。始まりが 0・終わりが始まりより前・NaN・無限大は `InvalidTime`、`(1.0, 1.0e11)` は `Overflow` |
| `cpu_resolution_reports_min_nonzero_and_distribution` | `[0, 0, 41, 83, 83, 125]` は読んだ数 6・最小 41・並べた差 `[0, 0, 41, 42, 42]`・分布 `(0, 2)`・`(41, 1)`・`(42, 2)`。差が全部 0 なら `NoNonzeroDifference` |
| `reading_the_cpu_clock_is_monotonic_and_counted` | 1000 回読むと長さ 1000・先頭 0・減らない。1 回は `Empty`。`CPU_READINGS` は 1000000 |
| `parse_args_requires_a_run_id_and_rejects_unknown_or_duplicate` | `--run-id` の欠け・未知の引数・重複・値の欠け・形に合わない ID を、それぞれの `Usage` の文言で拒む |
| `summary_json_has_fixed_fields_and_order` | 欄の順と字句が上の表のとおり |
| `write_summary_writes_one_fixed_line_and_flushes` | 壁時計 `1795132800.6` 秒・`1795132801.2` 秒と列 `[0, 41, 41, 83]` で、`started_utc` は `2026-11-20T00:00:00Z`・`ended_utc` は `2026-11-20T00:00:01Z`・`readings` 4・分布 `[[0,1],[41,1],[42,1]]` の 1 行と改行だけを書き、flush を 1 回呼ぶ |
| `write_summary_rejects_a_wall_clock_going_back_within_a_second` | 同じ秒の中で終わりが始まりより前なら `InvalidTime` で、何も書かない。flush に失敗する出力では `Output` |
| `wall_clock_order_is_compared_below_a_second` | `check_time_order` は等しい・後なら `Ok`、秒をまたいで前・同じ秒の中で前なら `InvalidTime` |
| `elapsed_ns_compares_each_reading_with_the_previous_one` | 先頭からの差が 0・0・41 ns の時刻は `[0, 0, 41]`、0・80・60 ns は `InvalidTime`、1 つだけは `Empty` |
| `reading_an_unallocatable_count_is_an_allocation_error` | `read_cpu_clock(usize::MAX)` は panic せずに `Allocation`（文言 `cannot allocate memory`） |
| `distinct_differences_return_a_failure_to_allocate_the_copy`（`src/lib.rs`） | 値の写しの領域を確保できないと、差を作らずに `Allocation`。確保を求めた長さは `[5]` |
| `distinct_differences_return_a_failure_to_allocate_the_differences`（`src/lib.rs`） | 差の列の領域を確保できないと `Allocation`。確保を求めた長さは `[5, 3]` |
| `adjacent_differences_return_a_failure_to_allocate_the_differences`（`src/lib.rs`） | 差の列の領域を確保できないと `Allocation`。確保を求めた長さは `[2]` |
| `json_strings_are_written_with_the_expected_bytes`（`src/lib.rs`） | 出力へ直に書く文字列は、代表の入力（引用符・逆斜線・制御文字・非 ASCII）の固定の期待のバイトと一致し、全 Unicode スカラー値の 1 文字ずつで `measure_perf::json::push_string` と同じバイト（規則は `measure_perf::json::escape_string_with` の 1 か所） |
| `the_summary_line_of_fixed_readings_is_the_fixed_text` | 1 万個の固定の読みの 1 行を、全文の字句と末尾の改行で照らす |
| `an_argument_list_longer_than_its_declared_length_is_returned_whole` | 実際の要素数（3）より短い長さ（1）を名乗る引数の列でも、全要素が順に返る |
| `an_unallocatable_argument_count_is_an_allocation_error` | 長さ `usize::MAX` を名乗る引数の列は、panic せずに `Allocation` |
| `write_summary_maps_a_failing_output_to_the_output_error` | 固定の読みと時刻で、書き込みも flush も失敗する出力へは `Output` |
| `write_summary_maps_a_failing_flush_to_the_output_error` | 書き込みは通り flush だけ失敗する出力へも `Output`（改行は 1 つ書かれる） |
| `usage_errors_exit_with_2_and_other_failures_with_1` | `Usage` の終了コードは 2、ほかの 8 つの列挙子は 1 |
| `run_main_returns_the_exit_code_of_each_failure_and_writes_one_line` | 未知の引数は 2 で標準エラーに `error: usage: unknown argument` の 1 行、確保できない引数の列は 1 で `error: cannot allocate memory` の 1 行。どちらも標準出力は空。実の時計を読む `--run-id r1` は、成功なら 0 で標準出力に 1 行・標準エラーは空、壁時計が戻ったときは 1 で標準エラーが `error: invalid time value` の 1 行 |
| `run_main_with_exits_1_with_the_output_message_when_stdout_cannot_be_written`（`src/lib.rs`） | 固定の測定のもと、標準出力に書けないときは 1 で、標準エラーは `error: cannot write the output` の 1 行 |
| `run_main_with_exits_0_with_one_line_on_stdout_and_empty_stderr`（`src/lib.rs`） | 固定の測定のもと、成功は 0 で標準出力に 1 行、標準エラーは空 |
| `a_failure_to_write_the_diagnostic_keeps_the_exit_code` | 標準エラーに書けないときも、引数の誤りは 2、確保の失敗は 1 |
| `a_failure_to_flush_the_diagnostic_keeps_the_exit_code` | 標準エラーへの書き込みは通り flush だけ失敗するときも、`report_error` は渡された終了コード、引数の誤りは 2、確保の失敗は 1。書かれた 1 行は変わらない |
| `a_non_utf8_argument_is_a_usage_error_with_exit_code_2` | UTF-8 でない引数は `args_from_os` で `Usage`（`invalid value`）。bin に渡すと終了コード 2、標準出力は空、標準エラーは `error: usage: invalid value` の 1 行（Unix だけ） |

## GPU の時計の分解能と記録

bin `gpu-resolution` は、`measure-metal-gemm-arm` の `run_single_element_add_gpu_times`（要素数 1 の f32 の加算を 20 回の warmup と 1,000 回の計測で投入する）の GPU 時間から、run ごとの記録を 1 ファイル書き、結果を 1 行の JSON で標準出力に書く。macOS 以外では測らず、標準エラーに 1 行を出して終了コード 1。

| 項目 | 値 |
| ---- | -- |
| 引数（すべて必須。`--session-ref` だけ任意で、無ければ `_none`） | `--run-id`・`--session-ref`・`--repo-commit`・`--out-dir`（作らない。在るディレクトリ）・`--probe-script`（起動する `scripts/metal-session.sh` のパス。bin をビルドしたのと同じ作業ツリーのものに限る。下の probe の行）・`--kernel-source`（固定の sha256 と照らすカーネルのソース）・`--cpu`・`--os-version`・`--rustc-version`・`--xcode-version`・`--metal-toolchain`。未知の引数・重複・値の欠け・必須の欠け・形に合わない値・空のパス（`--out-dir`・`--probe-script`・`--kernel-source`）は、標準出力に書かず終了コード 2 |
| 手順 | 出力先の事前確認（ディレクトリが無い・記録のファイルが既にある・記録のファイルの有無を調べられないときは、ビルドの設定・ソースの読み込み・機種の確認・probe のどれも起動せずに失敗）→ ビルドの設定 → カーネルのソースの読み込み → 機種の確認 → 測定の直前の probe → 測定 → 測定の直後の probe → 壁時計の前後と、probe の時刻が測定の区間を挟むことの確認 → 分解能の算出 → 出力先の固定（cwd） → 記録の書き出し → 結果の 1 行を標準出力へ（出力へ直に書く。記録を書いた後に標準出力へ書けない・flush できないときは終了コード 1 だが、書いた記録は残り、同じ run の ID の再実行は `FileExists`〔終了コード 1〕で測らずに止まる） |
| ビルドの設定 | `build.rs` が `PROFILE`・`OPT_LEVEL`・`OUT_DIR` から抜いたプロファイルのディレクトリ名・`CARGO_CFG_TARGET_FEATURE` をコンパイル時の環境変数に埋める。`OUT_DIR` はそのまま出さず、ディレクトリ名を `debug`・`release` のときだけ出す。環境由来の値は許す文字（`[A-Za-z0-9_+.,-]`）に収まるときだけ埋め、収まらなければ空にする（target feature は記録の形に合わない印にして、feature なしとして通らないようにする）。記録の `build_profile` は 2 組だけを受ける（`dev`: `PROFILE=debug`・プロファイルのディレクトリ名 `debug`・`OPT_LEVEL=0`・`debug_assertions` 真、`release`: `PROFILE=release`・ディレクトリ名 `release`・`OPT_LEVEL=3`・`debug_assertions` 偽）。ディレクトリ名は `OUT_DIR` の `<dir>/build/<pkg>/out` または `<dir>/build/<pkg>/<hash>/out` から取り、カスタムプロファイル・最適化の水準の上書き・形が想定と違う `OUT_DIR`（ディレクトリ名が空になる）は測らずに失敗。`RUSTFLAGS`・設定ファイルの `rustflags` など rustc への追加のフラグが空でないビルド（`CARGO_ENCODED_RUSTFLAGS`）も同じく失敗する。コード生成に関わる `CARGO_PROFILE_{DEV,RELEASE}_<OPT_LEVEL・LTO・CODEGEN_UNITS・DEBUG_ASSERTIONS・OVERFLOW_CHECKS・PANIC・DEBUG・INCREMENTAL・STRIP・SPLIT_DEBUGINFO・RPATH>` が環境に 1 つでも在れば同じく失敗する。bin が見るのは `CARGO_PROFILE_*` の環境変数と `rustflags`（`CARGO_ENCODED_RUSTFLAGS`）で、`cargo rustc -- <フラグ>` で最終のターゲットにだけ直に渡したフラグ（`-Copt-level=0` など）は `CARGO_ENCODED_RUSTFLAGS` に表れず検出できない（`OPT_LEVEL` もプロファイルの値のまま）。印を付けるビルドでは `cargo rustc` の追加の引数を使わない。Cargo は 1 回のビルドで選んだ package の依存の feature をまとめるので、`--workspace` などでほかの crate と一緒にビルドすると、ほかの crate が有効にする核の試験専用の feature `test-support` もこの bin に入る。これも bin には検出できない（`make measure-verify` が確かめるのは、この crate だけを選んだときの通常の依存）。印を付けるビルドは `-p measure-clock-resolution --bin gpu-resolution` でこの crate だけを選ぶ。Cargo の設定ファイルの package 単位の上書きは、この crate のものも、依存の crate（GPU を投入する crate を含む）のものも検出できない。`target_features` は有効な feature をすべて、並べ替えて重複を除いて記録し、記録の形に合わない名前があれば失敗。確かめたビルドの入口の印（環境変数 `CLOCK_RESOLUTION_PINNED_BUILD` に入る、ビルド元の commit の 40 桁の小文字の 16 進の SHA）が無い、または `--repo-commit` と一致しないビルドは、ビルドの段（ソースの読み込み・機種の確認・probe より前）で測らずに失敗し、記録を作らない。`build.rs` は 40 桁の小文字の 16 進のときだけ埋め、それ以外は空にする。印は、ビルドのときに環境変数 `CLOCK_RESOLUTION_PINNED_BUILD=<40 桁の小文字の 16 進の SHA>` で付ける。印が、Cargo の設定を確かめたビルドで付いたかどうかは、bin には見分けられない（ビルドの条件を固定する手順はこのリポジトリのスクリプトの外にあり、`TASK-2950` のポインタに従う）。bin は印の形と `--repo-commit` との一致だけを見る（環境変数の値が 40 桁の小文字の 16 進のときだけ埋まる）。印の判定は `BuildInfo::current()` の中にあり、`run_with`・`run_steps` は呼び手が渡した `BuildInfo` を信じる。これらのビルドの条件で拒むときは、直すのが再ビルドか引数かを見分けられるように、理由ごとに固定の文言 `build cannot be recorded: <理由>`（`GpuError::Build(BuildFault)`。印が無い `Unpinned`・印が `--repo-commit` と食い違う `CommitMismatch`・追加の rustc のフラグ `ExtraRustflags`・プロファイルの上書き `ProfileOverride`・標準の dev・release でない `Profile`）を出す（値・パスは含めない） |
| 機種の確認 | 測る前に `/usr/sbin/system_profiler -json -detailLevel mini SPHardwareDataType` を probe と同じ時間の上限・プロセスグループの扱いで流し、`machine_name` だけを読んで、記録の機材の名前に当たる機種名（`gpu.rs` の定数 1 か所）と完全一致しなければ測らずに失敗（終了コード 1）。読めない出力も同じ。出力の中身は誤り・記録に出さない |
| probe | `<パス> probe` を、固定の `/bin/sh` の包み（下の「子の扱い」の行）の下で起動する（パスと引数は位置パラメータ `"$@"` で渡し、シェルの文字列に連結しない。Unix だけ。Unix 以外では何も起動せず失敗。標準入力・標準エラーは捨て、相対パスは絶対パスにして起動する）。起動の前に、`/usr/bin/true` を起動して上限つき（`min(2 秒, 残り時間)`で、全体の期限に入る）で回収できることを確かめ、回収できない（`SIGCHLD` が無視されて子が自動で回収される）か時間切れ（回収を見た時刻が確認の期限の後なら、全体の期限の中でも時間切れ）なら、probe を起動せずに失敗にする。probe の起動の直前にも全体の期限を確かめ、過ぎていれば起動しない。独立したプロセスグループで起動し、標準出力は起動直後から別スレッドで読み続け、先に終了の観測とグループの停止を行ってから、固定の 2 秒（`HELPER_TIMEOUT`）を上限に受け取る（標準出力を継承した子孫が残っても、グループの停止で閉じれば読み切れる。停止の後に受け取れない・上限を超えていれば失敗。停止された子孫の書きかけが出力に混ざりうるが、後段の JSON の検査で落ちる）。子が動いている間に、読み取りが上限を超えたと分かれば（終了の観測の周回ごとに、待たずに確かめる）、期限を待たずに止める段へ進み、出力の上限の段で失敗する。終了コードが 0 でない（読み取り側が上限に達して閉じた後に子が `SIGPIPE` などで非ゼロで終わったときは、段は終了コードでなく出力の上限）・標準出力が 65536 バイトを超える・起動できない・60 秒（`PROBE_TIMEOUT`）の中に終わらない・終了を見た後にグループの停止を確かめられないときは失敗（期限の判定は `Z` を見た時点で、期限内に `Z` を見たら、後始末で期限を超えても成功のまま。後始末は補助の上限 2 秒が `KILL`・停止の確認・回収の 3 つで、停止と回収に最大約 6 秒。その後に標準出力の受け取りを固定の 2 秒まで待つので、`Z` を見てから戻るまでは出力の待ちを含めて最大約 8 秒（期限内に `Z` を見た経路の、期限の後に延びうる分の上限）。`setsid` などでグループを抜けた子孫は見えず、止まらない）。標準出力は `measure_perf::probe::env_snapshot_from_probe` に渡し、断面を作れないときも失敗。bin は probe の中身を照らさず、渡されたパスのスクリプトをそのまま起動する。渡す probe は、bin をビルドしたのと同じ作業ツリー（埋めた印のコミット）の `scripts/metal-session.sh` に限る（その作業ツリーを書き換えられる人は bin 自体も差し替えられるので、probe の信頼の境は bin と同じにする）。ほかの作業ツリー（レビューの前の変更を含むものなど）の probe を渡さないのは実行者の手順で、`TASK-2950` のポインタに従う |
| 子の終了の待ち（`process::drive`） | 入口で子が回収できることを確かめる（上の probe の行）。これで、未回収の子の pid とグループの ID は再利用されない、が全経路の前提になる（前提は、実行中にこのプロセスの `SIGCHLD` の扱いを変えないこと）。全部の経路が「回収せずに観測 → グループへのシグナル → 回収 → 終了コードで分類」の順を通る。観測は回収せずに `/bin/ps -o stat= -p <pid>` を 20 ms 間隔で流し、1 回の観測には絶対の期限（`min(観測の開始 + 2 秒, 全体の期限)`）を渡して補助の中で作り直させず、結果を分類する前に全体の期限を確かめ直す（期限を過ぎていれば結果が何であれ期限切れの経路へ進み、`Unobservable` にしない。残り 0 なら流さず期限切れの経路へ）。`ps` の失敗・空・読めない形は「観測できない」で、期限切れと同じ止め方になる。状態が `?` で始まる遷移の途中（macOS の `ps` が `exec`・終了の途中の瞬間に出す）は観測できないのではなく、`Running` と同じに 20 ms 待って観測し直す（期限は同じく効く）。失敗は落ちた段（`FailureStage`。期限切れ・観測できない・グループの停止・回収・終了コード・出力の時間切れ・出力の上限・出力の読み取りなど）を持ち、試験の失敗と `Debug` で読める。成否の判定には使わず、bin の標準出力と終了コードは変わらない。probe と機種の確認の失敗は、`run_main` に渡された `err` に `process stage: <段>` の 1 行を書いてから `error: ...` の行を書く。止める段でグループへの `KILL` を送れなかった・グループの停止を確かめられなかった・直下の子を回収できなかったときは、落ちた段を元のまま保ち、段の行の次に `process cleanup: <種類>`（`GroupKill`・`Reap`・`GroupKillAndReap`・`GroupStop`・`GroupStopAndReap`。`CleanupFault`）の 1 行を足す（段と種類は失敗の値が持つ。どちらも書けない・flush できなくても終了コードは変わらない）（段の名前だけで、環境の値・出力の中身・パスは含まない）。`Z`（終了して未回収）を見て期限内なら、グループへ `KILL` を送り（終了コードは見ない。未回収のリーダーだけが残るグループへの送信は環境によって失敗するため）、`/bin/ps -A -o pgid=,stat=` でそのグループに `Z` 以外が居ないことを 2 秒を上限に確かめ、確かめられたら回収して終了コードで分類する（グループの確認には、補助の中で作り直さない絶対の期限を渡し、居なくなったという結果も確認の期限内に得たものだけを受け入れる）（正常終了も非ゼロ終了も同じ経路）。確かめられない・`ps` が失敗したときは失敗にする。期限の判定は `Z` を見た時点に一本化している。期限切れ・`Z` を見たときに期限が過ぎていた・観測できない・グループの停止を確かめられないときは、未回収のままグループへ `TERM`、1 秒の猶予、`KILL`（送れなければ直下の子を直に止める）、`KILL` を送れたときはグループに `Z` 以外が居なくなったことの確認（2 秒の上限。直下の子を回収する前で、グループの ID は保たれる）、回収、失敗。最後のシグナルの後の回収は `ps` に依存しない。回収は `reap_bounded` の 1 つで、`try_wait` を期限まで繰り返し、超えたら子を止めてから `Child` を切り離したスレッドへ渡して `wait` させ、呼び手は止まらずに返る。`reap_bounded` は終了を回収すると期限を見ずに返すので、呼び手は回収を見た時刻を同じ絶対の期限と照らし（`status_in_time`）、期限の後の回収は成功の終了でも回収の段の失敗にする。補助（`ps`・`/bin/kill`）は呼び手が渡した期限の 1 本だけを使い、期限内に終了を観測できたときだけ結果を返す（時間切れは必ず子を止めてから回収を切り離す。終了の回収も `reap_bounded`）。観測とグループの数えは、終了コードが成功のときだけ出力を使う。グループの停止の確認は、補助の後に時刻を取り直し、期限を過ぎていれば待たずに失敗にする |
| probe の時刻の確認 | 記録と同じ秒の精度（秒未満は切り捨て）で `前の probe の時刻 <= 開始 <= 終了 <= 後の probe の時刻` を確かめる（等しいのは通る）。外れる・probe の時刻が無いときは、記録を作らず終了コード 1 で失敗にする。標準エラーの文言は `error: probe time does not bracket the measurement: <種類>` で、種類は前の probe が開始より後・後の probe が終了より前・時刻が無いの 3 つ |
| 子の扱い（親が中断したとき） | probe と機種の確認の子は `/bin/sh` の包み（グループの先頭）の下で動き、親は包みの標準入力のパイプの書き込み端を、停止・回収と出力の受け取りが済むまで持つ。包みは見張りを背景に起動し、本来のコマンドは標準入力 `/dev/null` で包みの前景で動かす（非対話のシェルの背景は `SIGINT`・`SIGQUIT` の無視を継がせるので、本来のコマンドのシグナルの扱いを直に起動したときと変えない）。見張りはパイプの EOF（親が `SIGINT`・`SIGTERM`・`SIGKILL` のどれで終わっても書き込み端が閉じる）を待つ。EOF が来たら自分のグループへ `TERM`、1 秒の後（待ちは固定のパスの `/bin/sleep`。`PATH` から探さない。`/bin/kill` と同じ）に `KILL` を送る。見張りは自分も受ける `TERM` と、親が終わってグループが孤立したときに OS が止まったメンバーの居るグループへ送る `HUP` を無視する（`HUP` で先に終わって、`HUP` を無視する子孫を残さない）。無視は見張りを起動する前に包みで設定し、見張りはそれを継いで起動する（見張りの初期化を待たずに本来のコマンドが動いても、無視の前の隙間が無い）。包みは見張りを起動した後に既定へ戻してから本来のコマンドを動かす。本来のコマンドが終わっても包みは見張りを止めず、本来のコマンドの終了コードで終わる（直下のコマンドが同じグループに子孫を残して終わり、親がグループへ停止を送る前に中断されても、見張りが EOF でグループを止められる）。見張りは、親が成功の経路でリーダーの終了の後に必ずグループへ送る `KILL`（グループに `Z` 以外が居ないことを確かめてから回収する）か、期限切れの停止の `KILL` で止まる。標準出力は本来のコマンドと共有し、終了コード・出力の上限・期限・`ps` によるグループの観測は変わらない。包みを使うので、起動できないコマンド（無いパス）は終了コード 127 の失敗（段は終了コード）になる。シグナルのハンドラ・`unsafe`・依存は使わない |
| 出力先の安全確認 | 何かを書く前（手順の最初、事前確認より前）に 1 回だけ、指定されたパスを、`canonicalize` に頼らず根から部品を 1 つずつ自前でたどって絶対の実パスにし（相対のパスは `std::env::current_dir()` を起点にし、起点のパスも根から同じ規則でたどる）、以降の事前確認はその実パスで行い、書くのは下の固定の後。各部品は `symlink_metadata` で見る。シンボリックリンクは、リンク自体の持ち主が自分か root であることを確かめ（リンクの置かれた親はその時点で判定済み）、`read_link` の中身を残りの部品の前に差し込む（絶対のリンクは根からやり直す）。`.` は飛ばし、`..` は、今の実パスのディレクトリで検索の権限が成り立つこと（`<今>/.` の `symlink_metadata` が成功すること）を確かめてから、リンクを解決した後の実パスで 1 つ上に戻る（成り立たなければ拒む。OS では解決できないパスを通さない）。リンクをたどる回数は 40 回までで、超えたら（ループを含む）拒む。たどったディレクトリは、ディレクトリであること・持ち主が自分の uid か root であること・group と other の書き込みのビット（`0o022`）が立っていないこと（sticky `0o1000` が立っている**祖先**は許す。出力先そのものには sticky の例外を当てず、sticky でも拒む。他の人が新しい名前を作れて、記録の名前を先に置かれうるため。Linux の POSIX ACL は mask が group のビットに表れるのでこの判定で拒める）を要する。macOS では、固定のパスの `/bin/ls -ldeq -- <dir>`（`-q` で名前の中の制御文字を `?` にする）を期限付きで流し、1 行目の最初の項目が `+` で終わるか、2 行目以降に ACL の項目の行（`<番号>: ...`）があれば、拡張の ACL が付いているとして拒む（拡張属性 `@` が付くと `+` が出ないので ACL の項目の行も見る）。これで、たどったディレクトリとリンクはすべて、自分と root 以外には差し替えられない。最後に着いたディレクトリは出力先の規則（sticky でも拒む）で判定し直す。（Unix 以外では出力先の安全確認ができず、測定の経路も無いので、非対応の失敗になる）。自分の uid は固定のパスの `/usr/bin/id -u` を期限付きで流して読み、取れなければ拒む。最後に着いたディレクトリは読み取りで開き（macOS と値を確かめた Linux の arch では `O_NONBLOCK` を付ける。確かめた後に FIFO へ差し替えられても `open` で止まらず、種別の判定で拒む。付けない target では、その差し替えだけは `open` が止まりうる。開く部品は `measure_metal_gemm_arm::source::open_for_read`）、bin の終わりまで記述子を保持する（inode の番号の再利用も防ぐ。読み取れないディレクトリは拒む）。開いた記述子の `metadata()` の種別・持ち主・mode も出力先の規則で判定し直し、経路の確認の最後の判定で見た dev・ino と一致することも確かめる（最後の判定は、mode を見た後に ACL を見て、dev・ino を見直して同じディレクトリに当たったことを確かめる。確かめてから開くまでの間に、同じ持ち主・mode の別のディレクトリへ差し替えられたときに拒む）。**固定**は、測定と後の probe まで終わり、ほかの子を起動しない公開の直前に行う（cwd はプロセス全体の状態なので、固定より前の子〔probe・機種の確認・`ps`・`id`〕には出力先を cwd として継がせない。相対のパスの引数〔probe・カーネルのソース・出力先〕は固定より前に使い終わり、固定の後に開く相対のパスは無い）。経路が保持した記述子と同じディレクトリを指すことを確かめてから `set_current_dir(<検査した実パス>)` し、`metadata(".")` の dev・ino が記述子と一致しなければ何も書かずに失敗にする。固定の後に、記述子の `metadata()` で持ち主と mode を判定し直し、macOS では `/bin/ls -ldeq -- .` で ACL も見直す。以後の書き込みは 1 部品の相対名だけで行う。cwd は inode に結びつくので、固定の後に経路（リンク・改名・マウント）を差し替えられても、検査したディレクトリの外には書かない。この部品と記録の公開は Unix だけ（Unix 以外では出力先の安全確認ができず、測定の経路も無いので、非対応の失敗になる）。通らなければ何も作らず、終了コード 1 で `error: output directory is not safe: <理由> (directory depth <根から数えた深さ>)`（パスは含まない）。root は信頼する前提で、この bin は root と、ファイルシステムによる持ち主・権限の強制を信頼して出力先を確かめる。所有権を無視する設定のボリュームなど、その前提を崩す場所は出力先に使わない。その前提が崩れた場所でも、固定は検査したディレクトリの外への書き込みを防ぐ。防がないのは、その前提が崩れた場所で、他者が検査したディレクトリの中身を書き換えること。名前を指定したファイルは一切消さない（下の記録の行）。出力先とその上に、自分と root 以外が書き込めるディレクトリ（祖先の sticky を除く）や拡張の ACL が付いたディレクトリがあれば拒むので、共有の書き込み可能なディレクトリ（`/tmp` そのものなど）には出力できない（`/tmp` の下に自分で作った `0o700` のディレクトリには出力できる）。自分の一時ディレクトリを使う（macOS のホームのディレクトリは、既定の ACL `group:everyone deny delete` が付くため拒まれる） |
| 記録 | 測定と 2 回の probe がすべて成功した後に、`<out-dir>/<run-id>.json` へ 1 回だけ書く（既存のファイルは上書きしない。固定したディレクトリ（`.`）の中に、`.` で始まり `.json` で終わらない一時のファイル `.t<衝突を避けるための 32 桁の 16 進>`（`RandomState` のハッシュから作る。128 ビットの乱数の強さは導けないので、名前の排他は乱数でなく `create_new` で確保する）を `create_new`（`mode(0o600)`）で直に作り（作業用のディレクトリは作らない）、書き切って `sync_all` してから、1 部品の相対名の最終の名前へ `hard_link` で公開し、公開した最終の名前の `symlink_metadata` の dev・ino が書いた記述子の身元と一致しリンクでないことを確かめる（書いた記述子は確かめが済むまで開いたまま持つ）。一致しなければ最終の名前は消さずに失敗にする（一時の名前がリンクに差し替わったときに、リンクがそのまま記録として公開されるのを検出する。終了コード 1 で、残った最終の名前は有効な記録として扱わない。同じ run の ID は事前確認で `FileExists` になって止まるので、別の run の ID で測り直す）。公開したファイルの mode は、開いた記述子に `set_permissions` で当てた `0o600`（umask に依らない。当てられなければ公開しない）。乱数は `std::collections::hash_map::RandomState`（std が OS の乱数で種を作る。`unsafe`・依存なし）から取る。名前は最終の名前と無関係で `OsString` だけで組むので、最終の名前が非 UTF-8 でも長くても一時の側で失敗しない。誤りは、一時のファイルの作成・書き込みの失敗と、最終の名前への公開の失敗を区別し、公開の側の `AlreadyExists` だけを「記録が既にある」（`record file already exists`）にする。出力先にハードリンクを作れることを要する。一時のファイルは、成功のときも失敗のときも消さずに残す（成功のときは記録と同じ inode のハードリンク）。身元を確かめてから名前で消す形は、確かめと消すの間に同じ uid の別のプロセスが名前を差し替えると別のファイルを消しうるので採らない。残った一時のファイルは次の実行を妨げない。出力先には実行ごとに新しく作った空のディレクトリを使い、ほかのファイルを置かない。記録を持ち帰る前に、`.t` と 32 文字の小文字の 16 進だけからなる名前〔`^\.t[0-9a-f]{32}$`〕の一時のファイルを実行者が消す。`.t` で始まるだけの名前は消さない）。ファイルを作る前の失敗では記録は残らない。最終の名前が残る失敗は 3 つある。記録を書いた後の標準出力の失敗と、公開の後のディレクトリの同期の失敗（成功を返す前に、最終の名前を足したディレクトリを同期する。中身は書き切って同期済みで、欠けるのは障害の後に名前が残る保証だけ）は、終了コード 1 で、残った記録は有効。公開の後の身元の確かめの失敗は、終了コード 1 で、残った最終の名前は有効な記録として扱わない。どちらも、同じ run の ID は `FileExists` で止まる |
| 分解能 | 計測の区間の 1,000 個の GPU 時間（整数 ns）の、異なる値の間の 0 でない最小の差（`resolution_ns`）。GPU 時間は開始・終了時刻（浮動小数点の秒）の差を整数 ns に丸めた実行時間で、丸めの前の浮動小数点の誤差で隣り合う整数値が出ると差が 1 ns になり得る。`resolution_ns` は GPU の時計の刻みそのものとは限らない。異なる値が 2 つ未満（全投入が同じ値を含む）なら `NoDistinctPair` で終了コード 1 となり、記録も書かない |
| 結果の 1 行 | `clock-resolution` と同じ欄の順で、`clock` は `gpu-command-buffer`、`readings` は 1000、`differences` は異なる値の隣どうしの差の `[差の ns, 回数]` の組（差の昇順） |
| 終了コード | 引数の誤りは 2、ほかの失敗は 1。失敗の 1 行は標準エラーに `error: <文言>`。probe または機種の確認の失敗（子の起動・待ちの失敗）では、標準エラーが `process stage: <段>`、`error: <文言>` の 2 行になる（この順。段の名前は固定の語）。止める段の後始末で確かめられなかったことがあれば、その間に `process cleanup: <種類>` の 1 行が入って 3 行になる（種類の名前も固定の語）。`KILL` を送れたときは、直下の子を回収する前にグループに `Z` 以外が居なくなったことを 2 秒を上限に確かめ、確かめられなければ `GroupStop`（回収もできなければ `GroupStopAndReap`）を出す。文言は固定の英語で、環境の値・probe の中身・パスを含まない |

記録の欄の埋め方は `src/bin/gpu-resolution/gpu.rs` の `build_record` が示し、試験 `the_record_carries_the_fixed_fields` が字句を照らす。

| 試験 | 照らす値 |
| ---- | -------- |
| `arguments_require_every_field_and_reject_bad_input` | 引数を 1 つずつ外すと `--session-ref` 以外は `Usage`（終了コード 2）。未知・重複・値の欠け・形に合わない版も `Usage` |
| `resolution_is_the_smallest_gap_between_distinct_values` | 合成の GPU 時間 1000・1042・1084 の分解能は 42、差は `[42, 42]`。1125 を混ぜると 41 で、差は `[41, 42, 42]` |
| `identical_gpu_times_have_no_resolution` | 全投入が同じ値なら `Resolution(NoDistinctPair)` |
| `the_record_carries_the_fixed_fields` | 上の表の欄の字句。`cargo_lock_sha256` はその場で読んだファイルの sha256 と一致する |
| `the_record_is_refused_when_the_run_disagrees_with_the_launch_count` | 最後の出力が投入の総数と食い違う・device の名前が記録の形に合わない・計測の区間が空のときは作らない |
| `the_library_versions_match_the_pinned_manifest` | 定数の版が `metal-gemm-arm/Cargo.toml` の `=x.y.z` と一致する |
| `a_successful_run_writes_one_record_and_one_summary_line` | probe 2 回・測定 1 回で、記録が 1 行 1 ファイル、結果の 1 行が固定の字句。2 回目は測らずに `FileExists` |
| `a_missing_output_directory_stops_before_any_probe` | 出力先が無ければ probe も測定も流さない |
| `an_output_directory_that_cannot_be_searched_stops_before_any_probe`（unix） | 検索権限の無い出力先では、記録のファイルの有無を調べられず `Precheck`（パスを含まない固定の文言）で、probe も測定も流さない。権限が効かない環境（root など）では前提が成り立たないので、その旨を標準エラーに出して検査しない |
| `identical_gpu_times_fail_without_writing_a_record_or_a_line` | 全投入が同じ値なら、ファイルも標準出力も空 |
| `a_failing_probe_before_stops_the_measurement_and_writes_nothing` | 前の probe の失敗では測らず、何も書かない |
| `a_failing_probe_after_writes_nothing` | 後の probe の失敗では、測った後でも何も書かない |
| `an_unusable_snapshot_or_measurement_or_clock_writes_nothing` | `unavailable` が非空の probe の出力・測定の失敗・壁時計が秒未満で戻るときは、何も書かない |
| `a_failing_stdout_is_an_output_error_after_the_record_is_written`・`a_failing_stdout_after_the_record_keeps_the_record_and_blocks_a_rerun` | 標準出力に書けないときは `Output`（終了コード 1）。記録は残り、同じ run の ID の再実行は測らずに `FileExists` |
| `the_launch_total_is_bounded_by_the_exactly_countable_limit` | 投入の総数が 2 の 24 乗は通り、それを超えると `Value`。最後の出力が総数と違っても `Value` |
| `each_build_fault_has_its_own_fixed_message_and_exit_code_one` | ビルドの条件で拒む 5 つの理由が、それぞれ固定の別の文言になり、終了コードはどれも 1 |
| `a_build_with_extra_rustflags_is_refused` | 追加のフラグの印が空なら通り、空でなければ `Build(ExtraRustflags)` |
| `a_build_without_the_pin_or_from_another_commit_is_refused`・`the_pin_is_embedded_only_when_it_is_a_40_digit_lowercase_hex`・`the_build_step_fails_without_the_pin_before_the_source_the_machine_check_or_any_probe` | 印が 40 桁の SHA で `--repo-commit` と一致するときだけ通る。印が無い・形が違えば `Build(Unpinned)`、食い違えば `Build(CommitMismatch)` と、別の理由で拒む。印が無ければビルドの段で失敗し、ソースの読み込み・機種の確認・probe を呼ばず、記録も作らない |
| `a_profile_override_in_the_environment_is_refused` | 上書きの変数の名前が 1 つでも埋まっていれば `Build(ProfileOverride)`、空なら通る |
| `empty_path_arguments_are_usage_errors` | 空のパスは `Usage`（終了コード 2） |
| `an_option_value_starting_with_a_dash_is_a_usage_error` | 値が `-` で始まる引数（値が欠けて次のオプションを値に取った形）は `Usage`。`./` を付けた `-` 始まりのパスは通る |
| `the_state_of_a_child_is_read_from_the_first_letter_of_the_ps_output` | `Z` で始まれば回収待ち、ほかの大文字なら動作中、`?` で始まれば遷移の途中（macOS の `ps` が `exec`・終了の途中の瞬間に出す `?NE` など）、空・小文字・数字・非 UTF-8 は観測できない |
| `a_transient_state_is_observed_again_like_a_running_child`・`a_transient_state_that_never_settles_is_stopped_by_the_deadline` | 遷移の途中は止めず、`Running` と同じに待って観測し直す（次に `Z` なら正常に終わる）。落ち着かないまま続いても期限は効き、期限切れの経路で止まる |
| `a_before_probe_later_than_the_start_writes_no_record`・`an_after_probe_earlier_than_the_end_writes_no_record`・`probe_times_equal_to_the_start_and_the_end_pass`・`a_missing_probe_time_cannot_bracket_the_measurement` | 前の probe が開始より後、後の probe が終了より前は、記録を書かずに終了コード 1 の失敗。開始・終了と等しいのは通り、記録が 1 つ残る。時刻が無いときは確かめられず失敗 |
| `the_failed_stage_line_reaches_err_before_the_error_line`・`a_failing_err_does_not_change_the_exit_code_or_panic` | 段を持つ失敗は `err` に段の行、続けて `error:` の行が出る。後始末で確かめられなかったことを持つ失敗は、段の行と `error:` の行の間に `process cleanup:` の行が出る（5 種類とも）。段の無い失敗は段の行も後始末の行も出さない。書き込みも flush も失敗する `err` でも panic せず、終了コードは 1（引数の誤りは 2）のまま |
| `a_probe_group_does_not_outlive_a_parent_ended_by_sigint`・`..._sigterm`・`..._sigkill`・`the_watcher_wrapper_keeps_the_exit_status_and_output_of_the_command`（`process_tests.rs`・unix） | 親（この試験のバイナリを起動し直したもの）が長い probe を起動した後、`SIGINT`・`SIGTERM`・`SIGKILL` で終わると、probe のグループが 8 秒の内に居なくなる。包みがあっても、終了コード・標準出力・シグナル終了の失敗は変わらず、成功のあとにグループへ見張りが残らない |
| `a_descendant_left_by_a_finished_command_is_stopped_when_only_the_pipe_is_closed`（`process_tests.rs`・unix） | 直下のコマンドが背景の子孫を残して 0 で終わった後、グループ停止を送らずにパイプだけを閉じると、見張りが EOF でグループを止め、8 秒の内にグループが消える（親を kill する競合に頼らない） |
| `the_watcher_survives_a_hangup_to_the_group_and_still_stops_it`（`process_tests.rs`・unix） | 孤立の `HUP` の代わりにグループへ `HUP` を直に送った後でも、パイプを閉じると見張りがグループを止め、`HUP` と `TERM` を無視する子孫も 8 秒の内に消える。子孫の回り続けは約 30 秒で終わり、試験が途中で落ちても、未回収のリーダーを保ったままグループへ `KILL` を送ってから回収する |
| `a_temporary_file_left_by_an_interrupted_write_does_not_block_the_same_run_id` | 中断で残った一時のファイルがあっても、同じ run の ID の記録を書ける（事前確認に引っかからず、残った一時のファイルも今の実行の一時のファイルも消されない） |
| `publish::tests::a_temporary_name_swapped_for_a_link_is_a_mismatch_and_nothing_is_removed`・`the_names_are_long_random_hex_start_with_a_dot_and_do_not_end_with_json` | 一時の名前がリンクに差し替わった形で `hard_link` すると、最終の名前の身元の食い違いで失敗し、最終の名前・一時の名前のリンク・リンク先のどれも消えない。名前は衝突を避けるための 32 文字の小文字の 16 進で毎回違い、`.t` で始まり `.json` で終わらない（`^\.t[0-9a-f]{32}$` の形） |
| `publish::tests::*`（上のほか） | 公開の部品: 公開したファイルは全体の中身と `0o600` を持ち、一時のファイルは記録と同じ inode のハードリンクとして残る・`0o600` は開いた記述子に当てる（作るときの mode と違うファイルでも `0o600` になる）・最終の名前が既にあれば上書きせず何も消さない・途中で失敗しても最終の名前ができない・残った一時のファイルがあっても書けて消さない・最終の名前が非 UTF-8（ファイルシステムが受け付ける環境）でも長くても書ける |
| `a_path_swapped_after_the_pin_does_not_redirect_the_record`・`a_path_swapped_before_the_pin_fails_without_writing_or_changing_the_directory`・`relative_paths_run_to_the_end_with_the_real_pin_and_children_keep_the_original_directory`（`gpu_tests.rs`・unix） | 実物の固定（`set_current_dir`）は、試験の bin を子として起動した別プロセスで確かめる（プロセス全体の cwd を、複数スレッドで流れる試験の中では変えない）。子は本体を最後まで流した後に試験の名前を含む完了の印の行を書き、親は終了ステータスに加えてその印を確かめる（名前のずれで 0 件の実行のまま成功にしない）。固定の後に経路を改名してリンクに差し替えても、記録は検査したディレクトリにだけでき、おとりには何も起きない。固定の前に差し替えると、身元の食い違いで何も書かず cwd も変えずに失敗する。相対の `--out-dir`・probe・ソースのパスで最後まで通り、probe の cwd は出力先ではない |
| `outdir::tests::*`・`an_unsafe_output_directory_is_refused_before_any_step_and_nothing_is_written`・`a_symlinked_output_directory_is_written_through_its_real_path` | 判定の表（持ち主・mode・種別・祖先か出力先か。自分と root 以外の持ち主、sticky なしの group・other の書き込みを拒み、sticky は祖先だけ許す）。自分が持つ `0o700` の出力先は書ける。シンボリックリンク越しの指定は実パスで確かめて書く。出力先や途中のディレクトリが `0o777`（sticky なし）なら拒んで何も作らず、出力先そのものが `0o1777` でも拒み、祖先が `0o1777` で出力先が自分の `0o700` なら書ける。macOS で出力先に ACL を付けると拒む。`ls` の出力の ACL の読み取り。経路の確認は最後の判定で見た dev・ino を返し、確かめた後・開く前に同じ持ち主・mode の別のディレクトリがその実パスに来た形（`hold_checked` に別のディレクトリを渡す）は拒む。開く前に FIFO へ差し替わった形も、開く操作で止まらずに拒む（macOS・Linux） |
| `an_unobservable_result_received_after_the_deadline_is_an_expiry_not_unobservable`・`an_observation_is_given_the_earlier_of_the_helper_limit_and_the_overall_deadline`・`a_probe_that_writes_more_than_the_limit_fails_and_does_not_hang`・`an_output_over_the_limit_stops_the_running_child_without_waiting_for_the_deadline`・`a_probe_that_keeps_running_after_writing_over_the_limit_is_stopped_early`（`process_tests.rs`） | 観測の結果を期限の後に得たときは `Unobservable` でなく期限切れで止まる。観測へ渡すのは絶対の期限。上限を超えて書き続けて `SIGPIPE` で終わる子は、出力の上限の段で失敗する。上限を超えて書いた後も動き続ける子は、上限を超えたと分かった周回で止める段（`TERM`・猶予・`KILL`・グループの確認・回収）へ進み、期限を待たずに出力の上限の段で失敗する |
| `a_temporary_file_failure_is_a_record_failure_not_an_existing_record` | 一時のファイルを作れない失敗は、記録が既にあるという誤りにならない |
| `a_link_owned_by_the_current_user_in_a_safe_parent_is_followed`・`a_link_inside_a_world_writable_parent_is_refused`・`a_chain_of_links_through_an_unsafe_directory_is_refused`・`relative_links_dot_and_dotdot_resolve_through_the_real_path`・`a_dotdot_through_a_directory_without_search_permission_is_refused`（検索の権限が無い自分のディレクトリを経由した `..` は拒み、通常の `..` は通る）・`a_link_loop_is_refused`・`a_root_owned_link_in_the_path_is_followed`（macOS） | 自分のリンクは安全な親の中なら越えて書ける。sticky なしの `0o777` の親の中のリンク・安全でない途中のディレクトリを通るリンクの連鎖は拒む。相対のリンク・`.`・`..` はリンクを解決した後の実パスで解決される。ループは拒む。root のリンク（`/var` → `private/var`）越しでも書ける |
| `an_existing_record_stops_before_the_source_the_machine_check_or_any_probe`・`a_missing_output_directory_stops_before_the_source_the_machine_check_or_any_probe`・`the_steps_run_in_the_fixed_order_when_the_precheck_passes` | 手順の本体 `run_steps` を差し替えた処理で流し、呼び出しを 1 つの列に記録する。既存の run の ID・出力先なしでは、ビルドの設定・ソース・機種の確認・probe・測定のどれも呼ばれない。通るときの列は、ビルドの設定、ソースの読み込み、機種の確認、前の probe、測定、後の probe の順 |
| `the_deadline_is_checked_before_the_child_is_polled` | 残り 0 以下なら、観測せず止める段へ進む判定 |
| `a_clean_exit_goes_through_observe_signal_group_check_reap_in_that_order`・`a_nonzero_or_signalled_exit_takes_the_same_path_and_is_a_failed_exit`・`a_failing_kill_after_the_zombie_does_not_turn_a_clean_exit_into_a_failure`・`an_unreapable_leader_after_the_group_stopped_is_a_failure`（`process_tests.rs`） | 注入した操作の列で、正常終了・非ゼロ終了・シグナル終了が観測 → `KILL` → グループの確認 → 回収の同じ列を通り、`KILL` が失敗しても正常終了は失敗にならない |
| `a_success_waits_until_the_group_has_no_live_process`・`a_group_that_never_stops_fails_through_the_stop_stage`・`a_ps_that_cannot_count_the_group_fails_through_the_stop_stage` | グループに `Z` 以外が居る間は待ち、居なくなってから回収する。止まらない・数えられないときは止める段を通って失敗 |
| `an_expired_deadline_stops_with_term_grace_kill_and_the_group_check_then_reaps`・`a_zombie_seen_after_the_deadline_is_stopped_unreaped_and_fails`・`an_unobservable_child_is_stopped_like_a_timeout`・`a_failing_group_signal_falls_back_to_killing_the_leader_before_reaping` | 期限切れ・`Z` と期限の競合・観測できない・グループへ送れない経路は、`TERM`・猶予・`KILL`・回収の順で、回収がシグナルより前に来ない。回収の前に `ps` を流すのは、グループへの `KILL` を送れたときのグループの停止の確認（`ps -A`）だけで、最後のシグナルの後の回収そのものは `ps` に依存しない（グループへ送れないときは確認をせずに直下の子を止めて回収する）。グループへ送れないときは落ちた段を元のまま、後始末の失敗 `GroupKill` を添える |
| `a_stop_that_cannot_reap_keeps_the_original_stage_and_reports_the_cleanup`・`a_stop_that_reaps_a_nonzero_exit_has_no_cleanup_fault`（`process_tests.rs`） | 止める段で回収できなければ、落ちた段を元のまま `Reap`（グループへも送れなければ `GroupKillAndReap`）を添える。止めた子の終了コードが 0 でなくても、回収できれば後始末の失敗は無い |
| `a_stop_checks_the_group_with_the_absolute_end_before_reaping`・`a_group_not_confirmed_stopped_after_the_kill_is_a_cleanup_fault`（`process_tests.rs`） | 止める段は `KILL` の後、回収の前に、確認の終わり（今 + 2 秒）を補助に渡してグループの停止を確かめる。確認の上限の内に止まらない・数えられなければ、落ちた段を元のまま `GroupStop`（回収もできなければ `GroupStopAndReap`）を添える |
| `no_helper_runs_when_no_time_is_left`・`helper_time_limits_are_the_smaller_of_two_seconds_and_the_time_left` | 残り 0 なら観測を流さない。観測の上限は `min(2 秒, 残り時間)` で、待ちの長さは観測の後に取り直した時刻から計算し、`Z` の後の `KILL` と回収の上限は固定の 2 秒 |
| `a_stopped_result_received_after_the_check_deadline_is_not_accepted`・`a_helper_is_given_the_absolute_end_of_the_check` | 「止まった」という結果を確認の期限の後に得たときは確かめたことにせず、止める段で失敗にする。補助へは確認の終わりの絶対の期限を渡す |
| `the_watcher_sleeps_with_the_fixed_path_even_when_path_has_a_fake_sleep`（`process_tests.rs`・unix） | `PATH` の先頭に、すぐ終わる偽の `sleep` を置いても、`TERM` を無視する子孫が `TERM` の 0.5 秒後にはまだ居て、1 秒後の `KILL` で消える（子孫の回り続けは約 30 秒で終わる） |
| `the_group_check_gives_up_without_sleeping_when_the_clock_passed_its_end_during_a_helper` | グループの停止の確認で、補助の後に取り直した時刻が期限を過ぎていれば、待たずに止める段へ進む |
| `live_processes_of_a_group_are_counted_from_the_ps_listing` | `ps -A -o pgid=,stat=` の出力から、グループの `Z` 以外の数を数える（`?` で始まる遷移の途中の行は `Z` 以外として数え、居なくなっていない扱いで数え直す）。読めない行がある・対象のグループの行が無い（空・対象の行が無い）ときは数えず、確認は失敗になる。生きた行だけ（`KILL` の直後でリーダーがまだ `Z` でない）のときはその数を返し、0 にはならないので確認は待って数え直す |
| `a_stuck_reader_thread_does_not_keep_the_process_alive`（`process_tests.rs`・unix） | 出力を持ったままグループを抜けた子孫が残る probe は失敗で返り、別プロセスで流すと、切り離した読み取りスレッドを待たずにプロセスが終わる |
| `real::*`（`process_tests.rs`・unix） | 実物の `ps`・`/bin/kill` で、正常終了が成功のまま返る。リーダーが終わって孫（標準出力を持たない）が残る probe は、孫が止まってから成功になる。`reap_bounded` は回収した状態を返し、終わらない子は期限で止めて切り離し、呼び手を止めない。標準出力を持つ孫が残る probe は、孫が止まって標準出力が閉じるので時間切れにならず成功になる。上限を超えて書く probe は失敗で返る。Linux では `SIGCHLD` を無視して起動したとき、確認の子が回収できず probe が起動されない（macOS は実行中に設定したときだけ自動回収になるため、この試験は Linux だけ。`SIGCHLD` を無視した内側の実行だけは、子を回収できることを確かめない版の錠を取る）。入口の確認は、成功で回収でき、回収を見た時刻が確認の期限を過ぎていないときだけ通る（`reaped_in_time`。期限の後の回収・失敗の終了・回収できない・時間切れは通らない）。回収の結果は回収を見た時刻を期限と照らし、期限の後なら成功の終了でも回収の失敗になる（`status_in_time`） |
| `the_written_record_is_eligible_in_a_synthetic_session` | 合成の回の記録と書いた記録を `scripts/perf-record-check.sh --session` に渡すと、終了コード 0 で `session: eligible` と `run 1: eligible` |
| `the_written_line_is_eligible_in_a_synthetic_session`・`the_written_line_is_excluded_when_the_after_probe_ends_before_the_run`・`the_written_line_with_every_difference_distinct_is_eligible`・`cleanup_truncates_every_written_file_without_touching_names`（`tests/clock_session.rs`） | `write_summary_json` で 100 万回分の 1 行を作り、合成の回（`session.json`・`runs/`・`clock/`・`logs/probe-before.json`・`logs/probe-after.json`）に置いて `scripts/perf-record-check.sh --session --clock` に渡すと、終了コード 0 で `session: eligible` と `clock 1: eligible`。後の probe の時刻が 1 行の終了より前なら `clock 1: excluded: outside-probe-window`（1）。差が 1〜999,999 で 1 回ずつの読みから作った 8 MiB を超える 1 行も `clock 1: eligible`。作業ディレクトリは一時ディレクトリの実パスの下に既存の名前を避けて新しく作り（mode `0o700`）、名前では消さず、検査を流した後に、書いたファイルを書いたときに開いた記述子で長さ 0 に切り詰める（名前をたどらないので、名前が差し替えられてもほかのファイルには触れない。記述子は書く前に控えるので、途中まで書いて落ちたファイルも切り詰める。空のファイルとディレクトリの名前は一時ディレクトリの掃除に任せる。片づけの後は名前が残ったまま 0 バイト。試験は書いた後に記述子から mode を 0 にし、パスで書き込みに開けないことを確かめてから片づけるので、パスで開き直す片づけでは落ちる。切り詰めの失敗は試験の失敗にし、途中で失敗したときも同じ片づけを試みる）。作る前に親とその祖先が、持ち主が自分か root で、group・other の書き込みのビットが無いか sticky で、macOS では拡張の ACL が無いことをルートから順に確かめる（満たさなければ失敗）。unix だけ |
| `the_machine_name_must_equal_the_expected_name_exactly`・`an_unreadable_machine_output_is_refused` | 合成の出力で、完全一致だけが通り、前後の空白・大文字小文字の違い・空・欠け・型の誤りは `Machine`。文言は固定 |
| `the_profile_is_recorded_only_for_the_two_standard_builds`・`the_profile_directory_is_taken_from_the_end_of_the_out_dir`・`environment_values_are_embedded_only_when_they_fit_the_allowed_characters`・`target_features_are_sorted_deduplicated_and_validated`・`the_embedded_build_settings_are_recordable`・`the_current_build_info_carries_the_embedded_settings` | 標準の組だけを受ける・並び・重複・形に合わない名前の拒否・手元のビルドが埋めた値がそのまま記録の値になる（プロファイルは、試験自体のビルドが標準の組で上書きが無いときだけ受け、そうでなければ拒むことを確かめる。標準でない設定で試験を流しても失敗にしない） |
| `a_fifo_given_as_the_kernel_source_is_rejected_without_blocking`（`gpu_tests.rs`・unix） | カーネルのソースの読み込み（`measure_metal_gemm_arm::source` の `load_source`・`load_source_against`）に、試験の一時ディレクトリの中の実物の FIFO のパスを渡すと、開く前の検査で 10 秒の期限内に `Unreadable` を返す |
| `a_temporary_directory_is_private_from_creation`（`test_dir.rs`・unix） | 試験の一時ディレクトリは、一時ディレクトリの実パスとその祖先が自分と root 以外に名前を差し替えられない場所（出力先の祖先と同じ規則）であることをルートから順に確かめてから（macOS では拡張の ACL が付いていないことも出力先の確認と同じ部品で確かめる。uid と ACL を読む子の起動は、子を起動する試験の錠の中でプロセスに 1 回だけ）、作成時から mode `0o700` で作る。作ったディレクトリは消さずに残す（std だけでは、名前の照合から削除までの置き換えを排除して消す形を作れないため、再帰の削除をしない） |
| `the_process_guard_is_not_taken_again_on_the_same_thread_and_is_released_after`（`process_tests.rs`） | 子を起動する試験の錠は、同じスレッドが既に持っていれば取り直さず（錠を持つ試験の中から試験の一時ディレクトリを作っても止まらない）、外側を落とした後は別のスレッドが取れる。錠を取ったら、本番の入口と同じく子を回収できることを確かめ、できなければ試験を落とす（試験が直接起動した子の ID へシグナルを送る試験も錠を取るので、自動で回収されて再利用された ID へ送らない） |
| `probe_process::*`（unix） | 偽のスクリプトを `probe` の引数つきで起動して標準出力を返す・終了コード 1・上限を超える出力・無いファイルは失敗。出力せず終わらない・標準出力を閉じて終わらない偽のスクリプトは、短い上限（`run_probe_with_grace`）で失敗し、子が残らない（負荷でスクリプトが始まらなかった実行だけを最大 3 回やり直す）。失敗する probe では測らず、ファイルを残さない |
| `run_main_exits_2_for_usage_errors_with_an_empty_stdout`・`run_main_rejects_a_non_utf8_argument_with_exit_code_2` | 引数の誤りは 2、標準出力は空 |
| `run_main_fails_with_exit_code_1_outside_macos`（macOS 以外） | 引数が正しくても終了コード 1 で、記録を作らない |
| `the_device_run_writes_one_record`（macOS・`#[ignore]`） | 環境変数 `GPU_RESOLUTION_BIN` が指す、印を付けてビルドした `gpu-resolution` を子として起動し、device・固定のソース（`FANDHE_SILICON_ELEMENTWISE_SOURCE`）・probe のスクリプトで 1 回流して記録を書く。`git` と bin の子の起動は、子を起動する試験の錠の中で行う。`--repo-commit` はこのリポジトリの `HEAD`。ハーネスの中では測らず、変数が無ければ理由を出して失敗する。通常の試験では流さない |

## 1 行の判定（`--clock`）

CPU の時計の 1 行は、`scripts/perf-record-check.sh --session <回の記録> --clock <1 行のパス>` で回に突き合わせて判定する。1 行のファイルは回のディレクトリの `clock/` の直下に置き、回の前後の probe は `logs/probe-before.json`・`logs/probe-after.json` から読む。

- 形: 欄は 10 個で順も固定（`task_id`・`run_id`・`session_ref`・`started_utc`・`ended_utc`・`repo_commit`・`clock`・`readings`・`resolution_ns`・`differences`）。`readings` は 1000000、`differences` は `[差, 回数]` の組が差の昇順で、回数の合計が `readings - 1`、0 でない差を持ち、`resolution_ns` はその最小の差と一致する。`resolution_ns`・差・回数は u64 の範囲で、差と回数の積の累計（最後と最初の読みの差に当たる）も u64 の最大まで、`session_ref` は `_none` か ID の形。形に合わない 1 行と、置き場を確かめた後に読めない 1 行は `invalid-shape`（次の 1 行の判定は続ける）
- 判定の順と理由の語は [metal-run-procedure](./metal-run-procedure.md) の突き合わせの節に置く（回の側・重複・回への参照・回の時間帯・probe の有無と形・取得不能・probe の時間帯・電源・低電力・熱）
- 試験は `scripts/test-perf-record-check.sh` の `clock:` のケースと、上の表の `tests/clock_session.rs`

## 確かめ方

```bash
cargo test --manifest-path measure/Cargo.toml -p measure-clock-resolution
make measure-verify
```

unix の子を起動する試験（`process_tests.rs`）は perl（`POSIX` の module 付き）を使う。`make measure-verify` は入口で、perl が無いか `POSIX` を読めなければ失敗する。

## 完了の条件の確かめ（4/4）

TASK-2950 の 4/4（#8401）として、ここまでの成果物を、device に触れずに本リポで観測できる事実だけで確かめた記録。(1)〜(7) は macOS での手元の実行、(8) は #8497 のマージの後の main の push の run（run id `45923690786`）の conclusion。

| # | 確かめ | コマンド | 結果 |
| - | ------ | -------- | ---- |
| 1 | crate が `measure/` の member で、製品の workspace の外にある | `grep -n '^members' measure/Cargo.toml`、`grep -n '^exclude' Cargo.toml` | `members` に `"crates/clock-resolution"` がある。`exclude = ["baseline-wgpu", "measure", "wasm"]` |
| 2 | CPU の時計の分解能の試験が通る | `cargo test --manifest-path measure/Cargo.toml --locked -p measure-clock-resolution` の lib の単体試験・`tests/resolution.rs`・`tests/clock_session.rs` | `ok. 6 passed; 0 failed; 0 ignored`・`ok. 24 passed; 0 failed; 0 ignored`・`ok. 3 passed; 0 failed; 0 ignored` |
| 3 | GPU の時計の bin の試験が通る | 同じコマンドの bin `gpu-resolution` の単体試験、`-- --list --ignored` | `ok. 139 passed; 0 failed; 1 ignored`。ignore は device の要る `gpu_tests::the_device_run_writes_one_record` の 1 本 |
| 4 | 要素数 1 の加算の投入の時刻の試験が通る | `cargo test --manifest-path measure/Cargo.toml --locked -p measure-metal-gemm-arm --test single_element_add_gpu_times` | `ok. 1 passed; 0 failed; 2 ignored`（ignore はソースを読む試験と device で投入する試験） |
| 5 | unsafe の個数 | 同 `--test unsafe_count` | `ok. 5 passed; 0 failed; 0 ignored` |
| 6 | probe の JSON からの環境の断面と run の記録の試験が通る | `cargo test --manifest-path measure/Cargo.toml --locked -p measure-perf` の `tests/probe.rs`・`tests/record.rs`・`tests/repeat.rs` | `ok. 13 passed; 0 failed; 0 ignored`・`ok. 26 passed; 0 failed; 1 ignored`（ignore は umask 000 の子として起こす入口）・`ok. 6 passed; 0 failed; 0 ignored` |
| 7 | 回の記録の形と、回・run・時計の 1 行の突き合わせの回帰テストが通る | `make test-session-record-check`、`make test-perf-record-check` | `passed: 149, failed: 0`、`passed: 446, failed: 0` |
| 8 | CI | `gh run view 45923690786 --json headSha,conclusion,jobs` | headSha は `77a12c1348763799ec521df0165a0fd0f8371489`、conclusion は `success`。`make verify (fmt + clippy + test)`・`make verify + build-profiles (macos-latest)`・`make deny (cargo-deny)`・`ci-complete` の conclusion はいずれも `success` |

本節は device に触れない。`#[ignore]` の device の試験と、実機での CPU の時計と GPU の時計の分解能の測定は流していない。測定の値と回の記録は本リポに置かない（[metal-run-procedure](./metal-run-procedure.md)）。

完了の条件の正は private spec 側の記録に従う（ポインタのみ。`docs/spec/05-tasks.md` の TASK-2950）。

確かめた base は `77a12c13`、`docs/spec` の gitlink は `5841582626a6e7768558b03e50e5389ec90e0c54`。

## 段

| 段 | 内容 | Issue |
| -- | ---- | ----- |
| 1/4 | CPU の時計の分解能を測る bin と純粋な関数を足す | #7348 |
| GPU | GPU の時計の分解能を測って run ごとの記録を書く bin を足す | #8400 |
| 4/4 | 完了の条件の確かめ | #8401 |
