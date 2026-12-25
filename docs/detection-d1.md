# 変異体の作業ツリーで cargo test を流す実行器（TASK-1090）の所在と現状の事実

変異体の作業ツリーで `cargo test` を流す実行器の現状について、本リポのコードと公開テストから説明できる事実を記録する。
記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-1090。ポインタのみ）。spec の本文・値・規則は転記しない（[spec-confidentiality](../.claude/rules/spec-confidentiality.md)）。

親 Issue は #1459。

## 段の表

| 段 | Issue |
| -- | ----- |
| 1/5 プロセスの監督（終了・signal・打ち切り）と出力の取り込み | #15022 |
| 2/5 試験の出力の読み取りと陽性の判定 | #15023 |
| 3/5 ビルドと試験の実行器と型で拒否の扱い | #15024 |
| 4/5 判定を 1 行で出すコマンドと見本の変異体の試験 | #15025 |
| 5/5 完了の条件の確かめ | #15026 |

## プロセスの監督（1/5）

### 所在

| 物 | パス |
| -- | ---- |
| 子プロセスの監督（Unix のみ） | `measure/crates/detect/src/supervise.rs` |

### 終わり方（`Ended`）

| 形 | なる条件 |
| -- | -------- |
| `Exited(code)` | 終了コードを返して終わった |
| `Signaled(n)` | 終了コードが無く、signal `n` で終わった |
| `TimedOut` | 打ち切りの時間を過ぎ、プロセスグループ全体を止めた |

### 定数

| 定数 | 値 |
| ---- | -- |
| `D1_TIMEOUT_SECS` | 300 |
| `MAX_CAPTURE_BYTES` | 16 MiB（16 * 1024 * 1024） |

### 動き

- `supervise` は子を新しいプロセスグループで起動し、標準入力を閉じ、標準出力・標準エラーをパイプで取り、それぞれ別のスレッドで読む。
- 打ち切りでは `KILL` をプロセスグループ全体に送るので孫も止まる。送れなかったときは `Child::kill` に倒す。
- 直接の子が終わったときも、残ったプロセスグループ全体（孫）に `KILL` を送って止める。
- 取り込みは出力ごとに先頭から上限まで。超えた分は読み捨てて読み続け（子を塞がない）、`Captured::truncated` が真になる。メモリ・ディスクは上限より増えない。
- 子を回収した後、出力のスレッドの終わりを 2 秒までだけ待つ。プロセスグループを離れた孫がパイプを握り続けても戻り、それまでに取り込んだ分を返す。
- 出力の読み取りに失敗したときは `D1Error::OutputRead` を返す。

### 失敗（`D1Error`）

| variant | `Display` |
| ------- | --------- |
| `Spawn` | `failed to start the process` |
| `Wait` | `failed to wait for the process` |
| `InvalidTimeout` | `timeout is too large` |
| `OutputLimit` | `captured output exceeded the limit` |
| `OutputRead` | `failed to read the process output` |
| `BaselineNotCompleted` | `baseline run did not complete` |
| `BuildTimedOut` | `build timed out` |
| `BuildAbnormal` | `build ended abnormally` |
| `Detect(e)` | `detect error: ` に続けて内側の文言 |

### 確かめ方

```bash
cargo test --manifest-path measure/Cargo.toml --locked -p measure-detect --lib supervise
make measure-verify
```

## 試験の出力の読み取りと陽性の判定（2/5）

### 所在

| ファイル | 内容 |
| -------- | ---- |
| `measure/crates/detect/src/testout.rs` | `parse_tests`・`signal_reports`（純粋関数。Unix 以外でも使える） |
| `measure/crates/detect/src/d1.rs` | `report_from`・`judge`・`to_pair_result`（Unix のみ） |

### 出力の読み取り（`testout`）

- `parse_tests`: 標準出力を読む。`running N tests`（1 件は `running 1 test`）の行で塊を始め、`test result:` の行で塊を閉じる。
    - 試験の鍵は塊の番号（0 から）と名前の組。同じ名前でも塊が違えば別の鍵になる。名前は最後の ` ... ` で分ける。
    - 状態の語は `ok`・`FAILED`・`ignored`（`ignored, …` を含む）。ほかの語や状態の無い行は飛ばす。
    - 1 行ずつ「塊の外・試験の行・詳細」の状態を遷移する。塊の外は `running` の行だけを見る。
    - 試験の行の状態で `failures:`・`successes:` の行が来たら詳細へ移る。詳細では、`test result:` で始まる行でだけ塊を閉じ、ほかの行（取り込まれた試験の出力、`running` の行を含む）は読み捨てる。同じ件数の対象が続いても、後ろの行は見ない。
    - 試験の引数に `--show-output`・`--nocapture` を渡さない前提で読む。この前提は `supervise_tests` が実行の前に確かめ、引数、または子へ明示に設定した環境変数 `RUST_TEST_NOCAPTURE` に当たれば `D1Error::UnsupportedTestOutput` で拒み、親から継承する同名の変数は子の環境から除く。この前提の下では、詳細の本文は失敗した試験があるときにしか出ない。失敗した試験の `FAILED` の行は詳細より前に記録されるので、本文の行が何であっても陽性の判定は変わらない。
    - 試験の行の状態で `test result:` の無いまま `running` の行が来たとき、また出力の終わりで閉じていない塊は、閉じていない塊として残す。
    - 同じ鍵が 2 回出たとき、先に `FAILED` があればそれを残す。
    - `complete` は塊ごとに `test result:` で閉じたかを持つ。
- `signal_reports`: 標準エラーの `process didn't exit successfully` を含む行から、`(signal: N` の番号を出た順に返す。番号が `i32` に読めない行は数えず捨てる。`(exit status: N)` の行は取らない。
- `report_from`: 取り込んだ出力が上限で切れていれば `D1Error::OutputLimit`。切れていなければ両方を読み、終わり方と合わせて `RunReport` にする。

### 判定（`d1::judge`）

基準の run が次の 4 つをすべて満たさなければ、変異体を見ずに `D1Error::BaselineNotCompleted` を返す。

| 条件 |
| ---- |
| 終わり方が `Exited(0)` |
| signal の報告が無い |
| 塊が 1 つ以上あり、すべて閉じている |
| `ok` の試験が 1 件以上ある |

変異体の入力ごとの返しは次のとおり。理由は上から順に最初に当たるものを返す。

| 変異体 | 条件 | 返し |
| ------ | ---- | ---- |
| `TypeRejected` | なし | `TypeRejected` |
| `Ran` | 基準で `FAILED` でない鍵が `FAILED`（基準に無い鍵を含む） | `Positive(TestFailed)` |
| `Ran` | signal の報告がある、または `Signaled(_)` で終わった | `Positive(Signal)` |
| `Ran` | `TimedOut` | `Positive(TimedOut)` |
| `Ran` | 閉じない塊がある、塊の数が基準と違う、または基準で `ok` の鍵が無い（終了コードを問わない） | `NotCompleted(Incomplete)` |
| `Ran` | 上のどれでもなく `Exited(0)` | `Negative` |
| `Ran` | 上のどれでもなく `Exited(0)` 以外 | `NotCompleted(ExitedWithoutFailure)` |

基準で `ok` の鍵が `ignored` になっただけなら、鍵が無いとは数えない（ほかに当たらなければ `Negative`）。

### 組の結果への写し（`to_pair_result`）

| 判定 | 返し |
| ---- | ---- |
| `Positive(_)` | `Some(PairResult::Positive)` |
| `Negative` | `Some(PairResult::Negative)` |
| `NotCompleted(_)` | `Some(PairResult::NotCompleted)` |
| `TypeRejected` | `None`（`classify` では分母に入らない） |

### 確かめ方

```bash
cargo test --manifest-path measure/Cargo.toml --locked -p measure-detect --lib testout
cargo test --manifest-path measure/Cargo.toml --locked -p measure-detect --lib d1
make measure-verify
```

## ビルドと試験の実行器と型で拒否の扱い（3/5）

### 所在

- 実装: `measure/crates/detect/src/d1.rs`（`D1Config`・`run_tree`・`run_d1`・`is_rebuild_target`。Unix のみ）
- 試験: `d1.rs` の単体試験と `measure/crates/detect/tests/d1_runner.rs`

### `D1Config`

| 欄 | 既定 |
| -- | ---- |
| `timeout` | `D1_TIMEOUT_SECS`（300 秒） |
| `build_timeout` | `BUILD_TIMEOUT_SECS`（1800 秒） |
| `test_args` | 空。`cargo test` の後ろへそのまま並べる |
| `cargo` | 環境変数 `CARGO` があればそれ、無ければ `cargo` |

### 流す 2 つの `cargo`

| 順 | 引数 | 打ち切り |
| -- | ---- | -------- |
| ビルド | `test --locked --no-run` + `test_args` | `build_timeout` |
| 試験 | `test --locked --no-fail-fast` + `test_args` | `timeout` |

どちらも作業ツリーを作業ディレクトリにし、`CARGO_TARGET_DIR`・`CARGO_BUILD_TARGET_DIR` を環境から外し、`CARGO_TERM_COLOR=never` を付ける。シェルを経由せず、引数は配列で渡す。

### `run_tree` の返し

| 場面 | 返し |
| ---- | ---- |
| `test_args` が出力の取り込みを壊す形 | 何も起動せず `Err(UnsupportedTestOutput)` |
| `test_args` が出力先を差し替える形（`--target-dir`・target-dir を含む `--config`） | 何も起動せず `Err(UnsupportedTargetDir)`（出力先は `--target-dir target` で作業ツリーごとに明示する） |
| ビルドの出力が上限を超えた | `Err(OutputLimit)` |
| ビルドが `Exited(0)` | 試験へ進む |
| ビルドが `Exited(0)` 以外 | `Ok(D1Run::TypeRejected)` |
| ビルドが `Signaled(_)` | `Err(BuildAbnormal)` |
| ビルドが `TimedOut` | `Err(BuildTimedOut)` |
| 試験を流し終えた | `Ok(D1Run::Ran(_))`（出力が上限を超えていれば `Err(OutputLimit)`） |

### `run_d1` の返し

| 場面 | 返し |
| ---- | ---- |
| 基準の作業ツリーが `TypeRejected` | `Err(BaselineNotCompleted)` |
| 基準が `Ran` だが完走していない | 変異体を流さず `Err(BaselineNotCompleted)` |
| 基準が `Ran` で完走 | 変異体を `run_tree` で流し、`judge` の返し |

### `is_rebuild_target`

| 判定 | 返し |
| ---- | ---- |
| `TypeRejected` | `true`（`to_pair_result` は `None`、`classify` では分母に入らない） |
| 上以外 | `false` |

### 確かめ方

```bash
cargo test --manifest-path measure/Cargo.toml --locked -p measure-detect --lib d1
cargo test --manifest-path measure/Cargo.toml --locked -p measure-detect --test d1_runner
make measure-verify
```

## 判定を 1 行で出すコマンドと見本の変異体の試験（4/5）

### 所在

| 物 | 所在 |
| -- | ---- |
| コマンド `detect-d1`（Unix のみ。Unix でないときは標準エラーに英語 1 行を出して終了コード 2） | `measure/crates/detect/src/bin/detect-d1.rs` |
| 見本の作業ツリーで `run_d1`・`run_tree`・`judge` の判定を確かめる試験 | `measure/crates/detect/tests/d1_samples.rs` |
| コマンドを見本の作業ツリーで流して出力の 1 行と終了コードを確かめる試験 | `measure/crates/detect/tests/detect_d1_cmd.rs` |

### 使い方

```text
detect-d1 --group <名前> --baseline <作業ツリー> --mutant <作業ツリー> [-- <cargo test に渡す引数>...]
```

- `--group`・`--baseline`・`--mutant` は、それぞれちょうど 1 回、値つきで渡す
- `--group` の値は `[a-z0-9-]{1,64}`
- `--` より後ろは、そのまま `D1Config` の `test_args` になる
- 打ち切りの長さを変えるオプションは無い。環境変数は `D1Config::default` が読む `CARGO` だけ

### 出力の欄

標準出力に 1 行の JSON と改行を出す。

| キー | 値 |
| ---- | -- |
| `means` | `"d1"` |
| `group` | `--group` の値 |
| `result` | `positive`・`negative`・`not-completed`・`type-rejected` |
| `reason` | 陽性は `test-failed`・`signal`・`timed-out`。完走しないときは `incomplete`・`exited-without-failure`。ほかは `null` |
| `rebuild` | `is_rebuild_target` の値（型で拒否のときだけ `true`） |

### 終了コード

| 終了コード | 場面 |
| ---------- | ---- |
| 0 | 判定を出した |
| 2 | 未知のオプション・位置引数・値の欠け・同じオプションの 2 回目・必須の欠け・`--group` の値が不正・UTF-8 でない `--group` の値や試験の引数・作業ツリーがディレクトリでない・`run_d1` の `Err` |

2 のとき標準出力は空で、標準エラーは固定の英語 1 行。入力の値・パスは出さない。

### 見本の変異体と判定

基準の作業ツリーは、足し算の関数と通常の試験 1 件、`harness = false` の試験の対象 1 件（`fn main() {}`）を持つ。
変異体は、その写しの 1 か所を差し替える。

| 差し替え | `run_d1` の返し |
| -------- | --------------- |
| 差し替えなし | `Negative` |
| 足し算を引き算にして試験が失敗 | `Positive(TestFailed)` |
| 試験の本文を `std::process::abort()` だけにする | `Positive(Signal)` |
| 試験の本文を無限ループにして短い `timeout` で流す（`run_tree` と `judge`） | `Positive(TimedOut)`（経過は打ち切りに数秒を足した内） |
| 型エラーの 1 行を足す | `TypeRejected`（`is_rebuild_target` が真、`to_pair_result` が `None`） |
| `harness = false` の試験の対象が `exit(3)` で終わる | `NotCompleted(ExitedWithoutFailure)` |
| 試験の本文を `std::process::exit(3)` だけにする | `NotCompleted(Incomplete)` |
| 失敗する試験を持つ作業ツリーを基準に渡す | `Err(BaselineNotCompleted)` |

`detect_d1_cmd` は、差し替えなし・試験の失敗・`abort`・型エラーの 4 つの出力の 1 行を文字列の完全一致で照らし、誤用の入力が終了コード 2 になることを確かめる。

### 確かめ方

```bash
cargo test --manifest-path measure/Cargo.toml --locked -p measure-detect --test d1_samples
cargo test --manifest-path measure/Cargo.toml --locked -p measure-detect --test detect_d1_cmd
cargo test --manifest-path measure/Cargo.toml --locked -p measure-detect --bin detect-d1
make measure-verify
```

## 完了の条件の確かめ（5/5）

5/5 で記録した。本リポで観測できる事実だけを書く（ポインタ: `docs/spec/05-tasks.md` の TASK-1090）。
末尾の base で実行した値。件数は実測。

| 成果物 | 本書の節 | 試験 |
| ------ | -------- | ---- |
| `supervise` | プロセスの監督（1/5） | `measure/crates/detect/src/supervise.rs` の単体試験 |
| `testout`・`d1::judge` | 試験の出力の読み取りと陽性の判定（2/5） | `measure/crates/detect/src/testout.rs`・`d1.rs` の単体試験 |
| `run_tree`・`run_d1` | ビルドと試験の実行器と型で拒否の扱い（3/5） | `measure/crates/detect/tests/d1_runner.rs` |
| `detect-d1`・見本の変異体 | 判定を 1 行で出すコマンドと見本の変異体の試験（4/5） | `measure/crates/detect/tests/d1_samples.rs`・`tests/detect_d1_cmd.rs` |

| # | 確かめる項目 | 方法 | 結果 |
| - | ------------ | ---- | ---- |
| 1 | プロセスの監督の試験が通る | `cargo test --manifest-path measure/Cargo.toml --locked -p measure-detect --lib supervise::` | 16 passed; 0 failed; 0 ignored |
| 2 | 出力の読み取りと判定の試験が通る | 同じ形に `--lib testout::`、`--lib d1::` | `testout::` は 17 passed、`d1::` は 14 passed（いずれも 0 failed; 0 ignored） |
| 3 | 見本の変異体の判定が通る | 同じ形に `--test d1_runner`、`--test d1_samples` | `d1_runner` は 9 passed、`d1_samples` は 8 passed（いずれも 0 failed; 0 ignored）。見本ごとの判定は下の表 |
| 4 | コマンドの試験が通り、見本の組の出力が得られる | 同じ形に `--test detect_d1_cmd`、`--bin detect-d1` | `detect_d1_cmd` は 6 passed、`detect-d1` の単体試験は 6 passed（いずれも 0 failed; 0 ignored）。差し替えなしの組の出力は `{"means":"d1","group":"s1","result":"negative","reason":null,"rebuild":false}`（試験の期待の文字列） |
| 5 | 打ち切りが定数で、規則を差し替える口が無い | `grep -n 'pub const D1_TIMEOUT_SECS' measure/crates/detect/src/supervise.rs`、`grep -rn 'env::var\|std::env' measure/crates/detect/src` | 前者は 18 行目で値は 300。後者のヒットは 4 件で、`src/d1.rs` の `std::env::var_os("CARGO")` が 1 件、`src/bin/detect-aggregate.rs`・`detect-bounds.rs`・`detect-d1.rs` の `std::env::args_os()` が各 1 件 |
| 6 | 依存 0・unsafe 0・lock の差が無い | `measure/crates/detect/Cargo.toml` の `[dependencies]`、`grep -rc unsafe measure/crates/detect`、`make deps-check`、1/5〜4/5 の各 squash の `git diff --name-only <squash>^ <squash> -- measure/Cargo.toml measure/Cargo.lock measure/deps-approved.toml Cargo.toml Cargo.lock deps-approved.toml` | `[dependencies]` は空で `[dev-dependencies]` なし。`unsafe` の件数はすべてのファイルで 0。`make deps-check` の終了コードは 0。4 件の squash とも差のファイルは 0 |
| 7 | CI で流れる場所 | `make measure-verify`（CI の `deny` ジョブと `verify-macos` ジョブが呼ぶ）、`gh run view 49000368502 --json conclusion,headSha` | `measure-detect` の lib 134 passed、`src/bin/detect-d1.rs` 6 passed、`tests/d1_runner.rs` 9 passed、`tests/d1_samples.rs` 8 passed、`tests/detect_d1_cmd.rs` 6 passed、`tests/aggregation.rs` 9 passed、`tests/counting.rs` 9 passed、`tests/detect_aggregate_cmd.rs` 13 passed、`tests/detect_bounds_cmd.rs` 9 passed（いずれも 0 failed; 0 ignored）。終了コードは 0。main の push の CI の run `49000368502` は commit `8a2a7983` で `conclusion` が `success` |

### 見本ごとの判定（行 3）

| 見本 | 試験（`tests/d1_samples.rs`） | 判定 |
| ---- | ----------------------------- | ---- |
| 変更なし | `identical_is_negative` | `Negative` |
| 足し算を引き算に変える | `failing_test_is_positive` | `Positive(TestFailed)` |
| 試験の本文が `abort` | `abort_is_positive_signal` | `Positive(Signal)` |
| 無限ループと短い打ち切り | `infinite_loop_is_positive_timed_out` | `Positive(TimedOut)` |
| 型エラー | `type_error_is_rebuild_target` | `TypeRejected`（`is_rebuild_target` が真、`to_pair_result` が `None`） |
| `harness = false` の対象が `exit(3)` | `plain_target_exit_is_not_completed` | `NotCompleted(ExitedWithoutFailure)` |
| 試験の本文が `exit(3)` | `exit_inside_test_is_not_completed_incomplete` | `NotCompleted(Incomplete)` |
| 失敗する試験を持つ作業ツリーを基準に渡す | `failing_baseline_is_error` | `Err(BaselineNotCompleted)` |

### 1/5〜4/5 の対応

| 段 | PR | commit |
| -- | -- | ------ |
| 1/5 | #22201 | `5b542813` |
| 2/5 | #22204 | `c0db2adf` |
| 3/5 | #22207 | `ef0c4b0a` |
| 4/5 | #22208 | `8a2a7983` |

### 再実行の契機

- `measure/crates/detect/src/` の各ファイルまたは `measure/crates/detect/tests/` を変えたとき
- `measure/Cargo.toml` または `measure/Cargo.lock` を変えたとき

確かめた base は `8a2a7983`、`docs/spec` の gitlink は `48cbc93f`。
見本ごとの判定の「試験の本文が `exit(3)`」の行は、結果がそろわない run を `NotCompleted(Incomplete)` とする判定で `make measure-verify` を流した結果（`d1_samples` は 8 passed）。
完了の条件の正は private spec 側の記録に従う（ポインタのみ。`docs/spec/05-tasks.md` の TASK-1090）。
