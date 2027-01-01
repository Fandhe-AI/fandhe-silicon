# CUDA の機械語の記録を作る道具

TASK-2972。記録の正は private spec 側の TASK-2971・TASK-2972（ポインタのみ）。

`nvdisasm` の JSON の出力を読み、件数だけを記録に残す。逆アセンブルの結果は記録に残さない。

## 所在

コードは `measure/crates/cuda-code/`（package `measure-cuda-code`、bin `cuda-code`）にある。依存は path の `fandhe-silicon-core`・`measure-perf`・`measure-detect`（unix だけ）で、device には触れない。

| `src/` のファイル | 受け持ち |
| --- | --- |
| `recipe.rs` | 人が書く入力の解釈 |
| `tool.rs` | 子プロセスとしての `nvdisasm` |
| `listing.rs` | 返ってきた JSON を件数に畳む |
| `record.rs` | 記録の JSON |
| `pairing.rs` | 2 つの記録を突き合わせる条件 |

入力と出力の例は [cuda-machine-code-recipe.example.json](cuda-machine-code-recipe.example.json) と [cuda-machine-code-record.example.json](cuda-machine-code-record.example.json)（中の値はどれも作り物）。

## 作り方のファイル

cubin を用意した手順を書く JSON で、上限は 64 KiB。例にある欄を全部、1 回ずつ書く。ほかの欄があれば受け付けない。

- `target`: `sm_121` の形。数は 10〜999 で、末尾に `a` か `f` を足せる。数を 10 で割った商と余りを、出力が名乗る `SM` の major・minor と比べる
- `nvdisasm_version`: 使う道具の版（`x.y.z`）
- `annotations`: コンパイラの注記を読むなら `true`
- `entries`: 入口の関数名を 1〜64 個。先頭は英字か `_`・`$`・`%`、2 文字目からは英数字か `_`・`$`。1,024 バイトまでで、記号 1 字だけの名前は不可
- `sources`: `--sources-dir` の直下にあるファイル名を 1〜64 個。ヘッダーも並べる。使えるのは ASCII の英数字と `.`・`_`・`-` で、先頭は英数字、64 文字まで
- `compile_steps`: 1〜4 段。各段は `tool`（`nvcc`・`nvrtc`・`ptxas` のどれか）、`version`（`x.y.z`）、`options`（64 個まで）

`options` の 1 個は 128 文字までの表示できる ASCII で、`_` で始められず、`/`・`\`・`~`・引用符と空白を含められない。版と指定は書かれたとおりに記録へ写す。`entries` と `sources` の中の重複も受け付けない。

## 流し方

```text
cuda-code record        --recipe FILE --cubin FILE --sources-dir DIR --nvdisasm ABS_PATH --out FILE
cuda-code match-run     --record FILE --run FILE
cuda-code match-records --before FILE --after FILE
```

リポジトリの根からは `cargo run --manifest-path measure/Cargo.toml -p measure-cuda-code -- <副命令> …` で起動する。どの引数も省けず、2 回は書けない。`--nvdisasm` には絶対パスを渡す。

終了コードは、成功が 0、引数か作り方のファイルに誤りがあれば 2、それ以外の失敗が 1。成功の表示は副命令の順に `recorded`・`matched`・`comparable`。失敗の表示は標準エラーへの 1 行で、固定の字句だけを使い、読んだ中身やパスは混ぜない。

`record` が動くのは unix だけ。`nvdisasm` を直接（shell を介さず）、環境を空にして起動し、引数は `--emit-json`、`annotations` が真なら `--annotate`、最後に cubin の絶対パスを渡す。`--out` に何かがすでにあれば、上書きせずに終わる。

どの副命令も、読むファイルが通常のファイルでなければ（FIFO やディレクトリなど）失敗する。

- `cuda-code` がシグナル（SIGTERM など）で終わらされると、起動した `nvdisasm` は別のプロセスグループなので残ることがある
- `record` が `recorded` の行を標準出力に書けないときは終了コード 1 になるが、書き終えた記録は残る

## 記録の欄

出力は改行で終わる 1 行の JSON。日時と計算機の情報は入れない。

| 欄 | 中身 |
| --- | --- |
| `record_kind` | いつも `cuda-machine-code` |
| `schema_version` | いつも `1` |
| `target`・`compile_steps` | 作り方のファイルから写す |
| `source_sha256` | `sources` の各ファイルを読んで求めたハッシュ |
| `cubin_sha256`・`cubin_bytes` | cubin のハッシュと大きさ |
| `nvdisasm_version`・`nvdisasm_schema_version` | 出力の先頭の要素が示す版 |
| `nvdisasm_options` | 起動に使ったオプション |
| `entries` | `entries` に書いた関数の件数（名前順） |
| `other_functions` | 出力にあった残りの関数の件数（名前順） |

関数 1 つ分は次の形。

| 欄 | 中身 |
| --- | --- |
| `name`・`code_bytes` | 名前と長さ |
| `instruction_count` | `opcode` が空でない要素の数 |
| `gap_count` | `opcode` が空の要素の数 |
| `opcode_counts` | `opcode` の綴りそのままを鍵にした数 |
| `base_opcode_counts` | 綴りを最初の `.` で切った前半を鍵にした数 |
| `local_load_count`・`local_store_count` | 前半が `LDL`・`STL` のものの数 |
| `register_count` | `register` の注記の `R-regs`。注記が無いか読まないときは `null` |

## 記録を作らずに終わる場合

次のどれでも、`--out` のファイルはできない。

起動と実行:

- `--nvdisasm` の先が通常のファイルでない、実行ビットが無い、起動に失敗する
- 子プロセスが 0 以外で終わる、シグナルで落ちる、60 秒以内に終わらない
- 標準エラーへの出力がある（内容は問わない）
- 標準出力が 8 MiB より大きい

出力の内容:

- JSON として読めない（ASCII でないバイトや、同じ鍵の繰り返しも含む）
- 使う欄が欠けているか型が違う。関数が 0 個か 1,025 個以上
- `Producer` が `nvdisasm V` と版で始まらない、版や `SM` が作り方のファイルと食い違う
- 関数の名前（`entries` に無いものも含む）が 1〜1,024 バイトの表示できる ASCII でない、または空白・`/`・`\`・`~`・`"`・`'` を含む。記録を読む側も同じ条件で断る
- `opcode` の欄が無い、または綴りが受け付ける形（先頭が `A`〜`Z`、以降は英数字と `_`、`.` は語の区切りに 1 つずつ、全体で 64 バイトまで）でない
- 要素の数の 16 倍が `length` と一致しない
- 関数名が重複する、空でない命令を 1 つも持たない関数がある、`entries` の名前が見つからない
- `annotations` が真で、`register` の注記が重複するか値が数でない、または入口の関数に注記が無い

使わない欄は、増えていても読み飛ばす。

入力のファイル:

- cubin の先頭 4 バイトが ELF のものでない
- 起動の前に読んだ cubin と、後で読み直した cubin のハッシュが違う
- cubin かソースが読めない、通常のファイルでない、または 16 MiB より大きい

## 結び付けと比べ

`match-run --record A --run B` は、測定値を持つ run の記録 B が、機械語の記録 A の cubin を使った回かを調べる。`matched` になるのは、B の `evidence` が次のとおりのときだけ。

- `adapter_backend` の値は `cuda`
- `artifact_sha256` に `cubin` の項があって A のハッシュに等しく、`ptx` の項は無い
- `kernel_sha256` は表として書かれていて、載っている値がどれも A の `source_sha256` にある。項が 1 つも無い表は通り、`null` は通らない

`match-records` は 2 つの記録の件数を横に並べられるかを調べる。`target`、`compile_steps` の道具と版の列、`nvdisasm` の版とオプション、`entries` の関数名が両方で揃っていれば `comparable`。コンパイルの指定と cubin のハッシュは違っていてよい。揃っていない項目があると `error: differs: <項目名>` を出す。

## 数の読み方

- 件数は機械語に書かれた数で、実行された回数ではない
- 件数は関数ごと。申告していない関数は `other_functions` にある
- `register_count` は、注記を読まないときと注記が無いときに `null`
- `LD`・`ST` はローカルメモリの件数に含めない
