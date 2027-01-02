# 性能を測る共通の道具（TASK-27）の今の値と、足した部品

[measurement-tool](measurement-tool.md) から節を分けた頁。突き合わせ・測る bin・部品の節と、記録時点の値に対する今の値の節を置く。
「上の表」「冒頭の表」「現状の形（9/11）」と行番号は、分ける前の [measurement-tool](measurement-tool.md) のものを指す。

## 回の run_ids との突き合わせ（TASK-2947）

回の記録の `run_ids` と run の記録の突き合わせを `--session` に足した（親 #7154）。完了の条件の正は private spec 側の記録に従う（ポインタ: `docs/spec/05-tasks.md` の TASK-2947）。

| 段 | Issue | 内容 |
| -- | ----- | ---- |
| 1/3 | #7155 | 検査と回帰テスト |
| 2/3 | #7156 | 実機の手順書（[metal-run-procedure](metal-run-procedure.md) の「4. `run_ids` を埋めて突き合わせる」） |
| 3/3 | #7157 | 完了の条件の確かめ（本節） |

| 振る舞い | 対応するテスト |
| -------- | -------------- |
| 所属: 渡した run の `run_id` が `run_ids` に無ければ、その run は `excluded: not-in-run-ids` | `session: run_id not in run_ids` |
| 実在: `run_ids` の各 ID について、回の記録の隣の `runs/<ID>.json` が通常のファイルとして無ければ、回が `excluded: run-record-missing`（終了コード 1）。ディレクトリの entry は無いものとして扱う | `session: missing run record`・`session: runs entry is a directory` |
| 空の `run_ids`: run を渡さなければ合格、渡せば `not-in-run-ids` | `session: empty run_ids and no run`・`session: empty run_ids with a run` |
| 一部の run だけを渡してもよい。集合の一致・中身・`runs/` の走査は見ない | `session: subset of runs is enough`・`session: extra file in runs is ignored` |
| 優先順位: low-power と interrupted は missing より先。session-mismatch は not-in-run-ids より先。not-in-run-ids は時間帯より先 | `session: low power wins over missing record`・`session: interrupted wins over missing record`・`session: mismatch wins over not in run_ids`・`session: not in run_ids wins over window` |
| 回の記録の場所から決めるので cwd に依らない | `session: relative paths from another cwd` |
| 標準エラーは `run_ids[N]` の番号だけで、ID の値を出さない | `session: low power wins over missing record` の否定アサーション |
| 記入例の配置 | `session: docs examples have no runs dir`・`session: run record from runs dir`・`r5_session_mode_uses_the_documented_examples` |

### 完了の条件の確かめ（TASK-2947）

| # | 確かめる項目 | 方法 | 結果 |
| - | ------------ | ---- | ---- |
| G1 | 所属・実在・空の `run_ids` の回帰テスト | `make test-perf-record-check` | 終了コード 0・193 件通過 |
| G2 | 記入例を並びに置いた組での `--session` | `make measure-verify`（`repeat.rs` の r5 を含む） | 終了コード 0・74 件通過（`repeat.rs` は 6 件） |
| G3 | CI の `deny` ジョブで流れる | main の push run（`32cdcb2`）の `make deny (cargo-deny)` ジョブの `make measure-verify`・`make test-perf-record-check` の step | どちらも success |
| G4 | 実機の手順書の 1 手順 | [metal-run-procedure](metal-run-procedure.md) の「4. `run_ids` を埋めて突き合わせる」と回帰テストの表の行 | 記載あり |
| D | 品質ゲート | `make check`・`make test-perf-record-check`・`make measure-verify` | 終了コード 0 |

実機の回の記録の確かめは private spec 側の記録に従う（ポインタのみ。TASK-2947）。

確かめた base は `32cdcb2`、`docs/spec` の gitlink は `f0ff0fe`。

## CPU の演算の時間を測る bin（TASK-2960）

### 所在

- crate `measure/crates/cpu-ops-arm`（package `measure-cpu-ops-arm`、bin `cpu-ops-arm`）。測定専用の別 workspace `measure/` の member
- 依存は path のみ: `fandhe-silicon-contract`（`default-features = false`、feature は `cpu-ops` だけ。`test-support`・`fault-injection` は有効にしない）、`fandhe-silicon-core`（`test-support`。入力の生成器 `parity::gemm_inputs` を使う）、`measure-perf`。`measure-perf` の Cargo.toml は変えていない。外部 crate の依存は無い
- 向きは測定 → 製品の一方向のまま。`crates/` は変えていない
- 本文は `src/lib.rs`（引数の解析 `parse_args`・測定と書き出し `run`・照合 `check_known_output`）、probe の起動は `src/probe.rs`（TASK-2962）、入口は `src/main.rs`、公開テストは `tests/arms.rs`・`tests/probe.rs`（共有の部品は `tests/common/mod.rs`）

### 腕

1 プロセスが 1 run で、`ARMS` の 10 個を順に測り、腕ごとに記録を 1 ファイル書く。`DefaultCpuOps` の公開の口を呼ぶ。

| 腕の名前の型 | 数 | 呼ぶ口 | 入力 |
| ------------ | -- | ------ | ---- |
| `gemm-scalar-<形>`・`gemm-simd-<形>` | 6 | `gemm_scalar`・`gemm_simd` | `64`（64³）・`256`（256³）・`37x41x53` |
| `elementwise-scalar-<演算>`・`elementwise-simd-<演算>` | 4 | `elementwise_scalar`・`elementwise_simd` | `relu`（`Relu`）・`add-scalar`（`AddScalar(0.5)`）、長さ 1,000,003 |

- 入力は `wasm/crates/parity-host` の `gen` と同じ生成器・同じ値（`tests/arms.rs` が `a`・`b`・`input` の sha256 を `gen` の値で固定している）
- 標本は腕ごとに cold 1 回・warmup 20 回・計測 200 回（定数 `DEFAULT_COLD`・`DEFAULT_WARMUP`・`DEFAULT_MEASURED`）。`measure_perf::sample::collect` で集める。入力と出力には `std::hint::black_box` を当てる。GPU 時間は無く、記録の `gpu_ns` は取得不能の形で出る
- 記録は `measure_perf::record` で作る。`machine_combination` は `metal-mac-mini`、`machine` は `mac-mini`、`label` は `pending`、`task_ids` は `TASK-2960`。`evidence.input_sha256`（行列積は `a`・`b`、要素ごと演算は `input`）と `output_sha256` に sha256 を入れる。`adapter_backend`・`adapter_name`・`environment.gpu` は取得不能の形。`target_features` は neon が有効なビルドでだけ `neon` を含む

### 引数

`--run-id <id>`（必須。腕ごとの run の ID は `<id>-<腕の名前>`）、`--out-dir <dir>`（必須。呼び手が作る）、`--probe-script <パス>`（必須。`scripts/metal-session.sh` のパス。空は拒否）、`--session-ref <id>`（省略時は回に属さない予約語）、`--repo-commit <40 桁>`、`--cpu <名前>`、`--os-version <版>`、`--rustc-version <版>`。`--cold`・`--warmup`・`--measured` は回数を変える試験用の口。不正な引数・未知の引数・重複は標準エラーに英語 1 行を出して非ゼロで終える。測る前に出力先の存在と 10 ファイルの不在を確かめ、既存のファイルは上書きしない。

### 環境の断面（TASK-2962）

腕ごとに、測定の直前と直後に `<--probe-script> probe` を起動し、標準出力を `measure_perf::probe::env_snapshot_from_probe` に渡して、記録の `environment.before`・`after` を作る（欄は時刻・電源・低電力モード・熱の警告・負荷平均）。`clock-resolution` の `gpu-resolution` と同じ形である。

- 起動は固定の `/bin/sh` の包み（`exec "$0" "$@"`）で、パスと引数は位置パラメータで渡す（文字列に連結しない）。相対パスは絶対パスにしてから起動する。標準入力・標準エラーは捨て、標準出力は 64 KiB（`PROBE_MAX_BYTES`）まで、待つ時間は 60 秒（`PROBE_TIMEOUT`）まで。`gpu-resolution` のプロセスグループの見張りは持たず、時間切れ・上限超えでは子（包みが `exec` したスクリプト）だけを止める
- 終了コードが 0 でない・出力が上限を超える・時間切れ・起動できない・断面を作れない（JSON の不正・欄の欠け・`unavailable` が空でない）・前の probe の時刻が測定の開始より後、または後の probe の時刻が測定の終了より前、のいずれでも、記録を 1 つも書かずに非ゼロで終える。10 腕の測定と 20 回の probe がすべて成功した後にだけ、10 ファイルを書く
- 失敗の文言は固定の英語で、環境の値・probe の中身・パスを含まない
- 測る腕・入力・出力の sha256 の照合・記録のほかの欄は変えていない

### 出力の読み方

標準出力は `neon=<true|false>` の行に続き、腕ごとに `arm=<名前> neon=<..> median_ns=<..> output_sha256=<..>` の 1 行を出す。

- aarch64 で `neon` が有効なビルド（`neon=true`）では、simd の腕の出力の sha256 を `KNOWN_NEON_OUTPUT_SHA256` と照合し、一致しなければその腕の記録を書かず非ゼロで終える。定義は `wasm-parity-host` の `*.native-neon.bin`（f32 のリトルエンディアンのバイト列）の sha256 と同じ
- それ以外のビルドでは照合しない。simd の腕は scalar と同じ計算になる

### 確かめ方

- `make measure-verify`: `tests/arms.rs` が、10 ファイルが読めて（偽の probe を差して流す） `label`・`machine_combination`・`task_ids` が決めた値であること、既定の回数、腕の名前が 10 個で重複しないこと、入力の sha256、照合の関数が有効なときだけ値の違いで失敗すること（陽性対照）、不正な引数（`--probe-script` の欠け・空を含む）・存在しない出力先・既存のファイルで失敗することを確かめる。`tests/probe.rs` が、偽の probe で成功のとき断面の欄が probe の値になり（前 ≤ 開始 ≤ 終了 ≤ 後）、終了コード非 0・直後だけの失敗・出力の上限超え・壊れた JSON・`unavailable`・時刻が測定を挟まない・スクリプトが無い、のとき記録を書かないこと、時間切れの probe を止めて失敗にすることを確かめる。aarch64 を要求しない
- 実走: `cargo run --release --manifest-path measure/Cargo.toml -p measure-cpu-ops-arm -- --run-id <id> --out-dir <dir> --probe-script scripts/metal-session.sh` で出た 10 ファイルを `scripts/perf-record-check.sh <ファイル>` に通す
- 回の検査: 腕の記録は `adapter_backend` などが取得不能の形で、`environment.before`・`after` は probe の値で入る（TASK-2962。電源などの欄が null になることによる `unavailable-field` はこの段で無くなる）。ほかの欄の取得不能の形で除外されるかは、`scripts/perf-record-check.sh --session <回> <run>` の判定の行で確かめる。`--session` には回の記録だけを渡し、`run_ids` の各 ID の `runs/<ID>.json` の実在を見る
- run 間の集計: `across-runs` は渡したファイルだけを集計し、腕の違いを見ない。同じ腕の run の記録だけを渡す

## 依存の承認の件数の現状

上の確かめの表と本書の記録の、依存の承認の件数（0 件）は記録時点の値で、書き換えない。今の値は次のとおり。

- `core` の外部依存は 0 のまま（`cargo tree -p fandhe-silicon-core -e normal --depth 1` が自身だけを出す）
- `grep -c '^used_by = .*fandhe-silicon-core' deps-approved.toml` は 0 が返る（`core` を `used_by` に持つ記録は無い）
- `grep -c '^\[\[approval\]\]' deps-approved.toml` は 4 が返る。4 件は `crates/contract` を `used_by` に持つ macOS 向けの記録（`objc2` 系）

測定の道具に関わる件数は、`grep -c '^used_by = .*measure-perf' deps-approved.toml` が 0 を返す（ルートに `measure-perf` を `used_by` に持つ記録は無い）。

今の `measure/Cargo.lock` の `[[package]]` は `fandhe-silicon-contract`・`fandhe-silicon-core`・`measure-cpu-ops-arm`・`measure-detect`・`measure-perf` の 5 件である（`grep -c '^\[\[package\]\]' measure/Cargo.lock` が 5 を返す）。

## 今の値の補い（base 3e32680）

記録時点の表と既存の節は書き換えない。以下は base `3e32680` で観測した今の値（実行環境は GPU なしの Linux）。

| 表の行 | 前の値 → 今の値 | 測ったコマンド |
| ------ | --------------- | -------------- |
| 冒頭の表の「製品の workspace」の行 | 外部依存の承認の記録は 4 件（契約の crate の macOS 向け optional 依存）→ 5 件（macOS 向けの optional 依存 4 件と、wasm32 以外向けの optional 依存 `cudarc` 1 件。どれも `crates/contract`）。`members` は 4 crate のまま | `grep -c '^\[\[' deps-approved.toml`（5 が返る） |
| 冒頭の表の「外部依存」の行 | 製品の workspace の承認の記録は `crates/contract` の macOS 向けの 4 件 → `crates/contract` の 5 件（macOS 向けの `objc2` 系 4 件と、wasm32 以外向けの `cudarc` 1 件）。`measure-perf` を `used_by` に持つ記録は 0 件のまま | `grep -c '^\[\[approval\]\]' deps-approved.toml`（5 が返る）、`grep -c '^used_by = .*measure-perf' deps-approved.toml`（0 が返る） |
| 「依存の承認の件数の現状」の節の `grep -c '^\[\[approval\]\]'` の行 | 4 が返る（4 件は `crates/contract` を `used_by` に持つ macOS 向けの `objc2` 系）→ 5 が返る（`objc2` 系 4 件に、wasm32 以外向けの `cudarc` の 1 件が加わった。5 件とも `used_by` は `fandhe-silicon-contract`）。`measure/Cargo.lock` に `cudarc`・`objc2` の package は載らない | `grep -c '^\[\[approval\]\]' deps-approved.toml`、`grep -c '^name = "objc2' deps-approved.toml`（4 が返る）、`grep -n -A3 '^name = "cudarc"' deps-approved.toml`、`grep -c 'name = "cudarc"' measure/Cargo.lock`（0 が返る） |

## 今の値の補い（base d082bc1）

記録時点の表と既存の節は書き換えない。以下は base `d082bc1` で確かめた今の値。

| 節・行 | 前の値 → 今の値 | 確かめ方 |
| ------ | --------------- | -------- |
| 現状の形（9/11）の `baseline-wgpu/` の依存の承認の記録（226 行目） | `scripts/deps-check.sh baseline-wgpu/Cargo.toml` を `make deny` が呼ぶ → `make deny` は `scripts/deps-check.sh --allow-path-root "${ROOT_DIR}/crates" "${ROOT_DIR}/baseline-wgpu/Cargo.toml"` の形で呼ぶ（`crates/` 配下への path だけを免除する） | `scripts/deny.sh` の 115〜116 行目 |
| 同 `ビルド`（228 行目） | `baseline-wgpu/` のビルド・実行は `make` にも CI にも入れない → `make baseline-verify`（`scripts/baseline-verify.sh`）が本 workspace の fmt --check / clippy / test を流し、CI の `deny` ジョブが呼ぶ。`make deny` 自体はビルドをしないまま。`baseline-wgpu/` の bin の実行は `make` にも CI にも入れていない | `.github/workflows/ci.yml` の 269〜271 行目、`scripts/baseline-verify.sh` |
| 完了の条件の確かめの C2（197 行目） | `measure/deps-approved.toml` の `[[` の数 0 件 → 3 件（`objc2`・`objc2-metal`・`objc2-core-graphics`。`used_by` は `measure-metal-gemm-arm`、macOS 向けの依存）。`measure/Cargo.toml` の `members` は 4 crate（`cpu-ops-arm`・`detect`・`metal-gemm-arm`・`perf`） | `grep -c '^\[\[approval\]\]' measure/deps-approved.toml`（3 が返る）、`measure/crates/metal-gemm-arm/Cargo.toml` の `[target.'cfg(target_os = "macos")'.dependencies]`（28〜31 行目）、`measure/Cargo.toml` の `members`（10 行目） |

## 今の値の補い（base 55fd9c1）

記録時点の表と既存の節は書き換えない。以下は base `55fd9c1` で観測した今の値（実行環境は GPU なしの Linux）。

| 節・行 | 前の値 → 今の値 | 確かめ方 |
| ------ | --------------- | -------- |
| 「依存の承認の件数の現状」の節の `measure/Cargo.lock` の `[[package]]` の件数（347 行目） | 5 件 → 13 件。`fandhe-silicon-contract`・`fandhe-silicon-core`・`measure-cpu-ops-arm`・`measure-detect`・`measure-metal-gemm-arm`・`measure-perf` の 6 件に、`bitflags` と `objc2` 系 6 件（`objc2`・`objc2-core-foundation`・`objc2-core-graphics`・`objc2-encode`・`objc2-foundation`・`objc2-metal`）が加わった | `grep -c '^\[\[package\]\]' measure/Cargo.lock`（13 が返る）、`grep '^name = ' measure/Cargo.lock` |
| 「今の値の補い（base 3e32680）」の `measure/Cargo.lock` の `cudarc`・`objc2` の package の行（357 行目の「`objc2` の package は載らない」） | `cudarc`・`objc2` の package は載らない → `objc2` 系 6 件の package が載る（`objc2-metal` などは `measure/crates/metal-gemm-arm` の macOS 向けの依存から入る。`measure/deps-approved.toml` の記録は 3 件で、残りは推移的依存）。`cudarc` の package は載らないまま | `grep -c 'name = "cudarc"' measure/Cargo.lock`（0 が返る）、`grep -c '^name = "objc2' measure/Cargo.lock`（6 が返る）、`grep -c '^\[\[approval\]\]' measure/deps-approved.toml`（3 が返る） |

## 今の値の補い（base 2847d3c）

記録時点の表と既存の節は書き換えない。以下は base `2847d3c` で観測した今の値（実行環境は GPU なしの Linux）。

| 表の行 | 前の値 → 今の値 | 測ったコマンド |
| ------ | --------------- | -------------- |
| 「今の値の補い（base 55fd9c1）」の `measure/Cargo.lock` の `[[package]]` の件数 | 13 件 → 15 件。13 件に `dispatch2` と `measure-kernel-accept` が加わった（`objc2` 系は 6 件のまま） | `grep -c '^\[\[package\]\]' measure/Cargo.lock`（15 が返る）、`grep '^name = ' measure/Cargo.lock`、`grep -c '^name = "objc2' measure/Cargo.lock`（6 が返る） |

## 今の値の補い（base 592f8f19）

記録時点の表と既存の節は書き換えない。以下は今の形。

| 表の行 | 前の値 → 今の値 | 確かめ |
| ------ | --------------- | ------ |
| B2 の `record.rs`（24 件） | t13b と子の入口の 2 件を外した（今の `record.rs` は 25 件が通過・ignore 0 件）。`write_new` の mode は作った直後の記述子で 0o022 を外す `strip_group_other_write` に移り、単体試験 `strip_group_other_write_clears_bits_without_loosening`（`src/record.rs`）が確かめる | `cargo test --manifest-path measure/Cargo.toml -p measure-perf` |

## 今の値の補い（base c7a1954c）

記録時点の表と既存の節は書き換えない。以下は今の形。

| 表の行 | 前の値 → 今の値 | 確かめ |
| ------ | --------------- | ------ |
| [measurement-tool](measurement-tool.md) の「性能を測る道具」と、完了の条件の確かめの C4 の行 | 時間を測る標準ライブラリの型の使用は `baseline-wgpu/` に無い（C4 は 0 件） → `baseline-wgpu/crates/gemm-arm/src/device.rs` にもある（繰り返しの入口の時間） | `grep -rln -e Instant -e 'std::time' baseline-wgpu/crates/*/src`（`device.rs` だけが返る） |

## probe の JSON から環境の断面を作る部品（TASK-2950・Issue #8488）

`measure-perf` に、`scripts/metal-session.sh probe` の標準出力のバイト列から `EnvSnapshot` を作る `probe`（`measure/crates/perf/src/probe.rs`・外部依存は増えない）を足した。OS に依らず、probe を起動する処理は持たない。

| 項目 | 振る舞い | 試験 |
| ---- | -------- | ---- |
| 公開面 | `env_snapshot_from_probe(&[u8]) -> Result<EnvSnapshot, ProbeError>` と、読んだ JSON の object から同じ 5 つの値を作る `env_snapshot_from_value(&Value) -> Result<EnvSnapshot, ProbeError>`（`unavailable` は見ない）。`ProbeError` は `Json`・`Missing`・`WrongType`・`InvalidValue`・`Unavailable` の固定の種類で、値を含まない | `tests/probe.rs` の `errors_do_not_echo_values` |
| 読むキー | `utc`・`power_source`・`low_power_mode`・`thermal_warning`・`loadavg`。`unavailable` を先に調べ、空の配列のときだけ読む（probe が取れなかった欄は null で `unavailable` に載るので `Unavailable` になる）。5 欄とも `Some` で返す。`unavailable` が空のときの欠け・null は `Missing`、型の誤りは `WrongType`、時刻・電源の綴り・負荷平均の字句の誤りは `InvalidValue` | `missing_keys_fail`・`null_values_fail`・`wrong_types_fail`・`malformed_values_fail` |
| `loadavg` | 数 3 つの配列。字句を空白 1 つで連結して `LoadAvg::parse` に渡す（`f64` を経由しない）。長さが 3 でない・数でない要素は失敗 | `loadavg_keeps_lexemes` |
| `unavailable` | 空の配列のときだけ通す。非空・欠け・null・配列でない値は `Unavailable`。`reference.*` だけが原因で 5 値が有効な出力（probe は終了コード 1）も失敗 | `unavailable_must_be_an_empty_array` |
| 読まないキー | `reference`・`not_probed`。JSON を出すときの probe の終了コードは `unavailable` の配列で決まり、空なら 0、非空なら 1 | `reference_and_not_probed_are_not_read` |

確かめ方は `make measure-verify`（`cargo test --manifest-path measure/Cargo.toml --locked --test probe` で単独でも流せる）。

## 今の値の補い（base 2ff141ab）

記録時点の表と既存の節は書き換えない。以下は base `2ff141ab` の今の値。

| 節・行 | 前の値 → 今の値 | 確かめ方 |
| ------ | --------------- | -------- |
| 「今の値の補い（base 2847d3c）」の `measure/Cargo.lock` の `[[package]]` の件数 | 15 件 → 25 件 | `grep -c '^\[\[package\]\]' measure/Cargo.lock`（25 が返る） |
| 「今の値の補い（base 3e32680）」と「今の値の補い（base 55fd9c1）」の、`measure/Cargo.lock` の `cudarc` の package | 0 件 → 1 件（`measure/crates/upper-dispatch` の feature `cuda` が契約の crate の `backend-cuda` を有効にする） | `grep -c 'name = "cudarc"' measure/Cargo.lock`（1 が返る）、`grep -n 'backend-cuda' measure/crates/upper-dispatch/Cargo.toml` |
| 「今の値の補い（base 3e32680）」の `deps-approved.toml` の記録の件数 | 5 件 → 8 件（`block2`・`ash`・`libloading` が加わった。8 件とも `used_by` は `fandhe-silicon-contract`） | `grep -c '^\[\[approval\]\]' deps-approved.toml`（8 が返る）、`grep -n '^name\|^used_by' deps-approved.toml` |
| 同じ節の、製品の workspace の `members` | 4 crate → 5 crate（`crates/wasm-abi` が加わった） | ルートの `Cargo.toml` の `members` |
| 「今の値の補い（base d082bc1）」の `measure/Cargo.toml` の `members` | 4 crate → 8 crate（`clock-resolution`・`gemm-perf`・`kernel-accept`・`upper-dispatch` が加わった） | `measure/Cargo.toml` の `members` |

## 今の値の補い（base a742a221）

記録時点の表と既存の節は書き換えない。以下は `measure-validation-cost`（TASK-1571）を足した後の値。

| 節・行 | 前の値 → 今の値 | 確かめ方 |
| ------ | --------------- | -------- |
| 「今の値の補い（base 2ff141ab）」の `measure/Cargo.toml` の `members` | 8 crate → 9 crate（`validation-cost` が加わった） | `measure/Cargo.toml` の `members` |
| 同じ節の `measure/Cargo.lock` の `[[package]]` の件数 | 25 件 → 26 件 | `grep -c '^\[\[package\]\]' measure/Cargo.lock`（26 が返る） |

## 今の値の補い（base 721d0bdb）

記録時点の表と既存の節は書き換えない。以下は `measure-cuda-code`（TASK-2972）を足した後の値。

| 節・行 | 前の値 → 今の値 | 確かめ方 |
| ------ | --------------- | -------- |
| 「今の値の補い（base a742a221）」の `measure/Cargo.toml` の `members` | 9 crate → 10 crate（`cuda-code` が加わった） | `measure/Cargo.toml` の `members` |
| 同じ節の `measure/Cargo.lock` の `[[package]]` の件数 | 26 件 → 27 件 | `grep -c '^\[\[package\]\]' measure/Cargo.lock`（27 が返る） |

## 今の値の補い（base 2efc7062）

記録時点の表と既存の節は書き換えない。以下は `measure-draw-gate`（TASK-855）を足した後の値。
`exec-metal-buffers`（TASK-260）の分も、この節の前の値との差に含む。

| 節・行 | 前の値 → 今の値 | 確かめ方 |
| ------ | --------------- | -------- |
| 「今の値の補い（base 721d0bdb）」の `measure/Cargo.toml` の `members` | 10 crate → 12 crate（`exec-metal-buffers`・`draw-gate` が加わった） | `measure/Cargo.toml` の `members` |
| 同じ節の `measure/Cargo.lock` の `[[package]]` の件数 | 27 件 → 29 件 | `grep -c '^\[\[package\]\]' measure/Cargo.lock`（29 が返る） |
