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
