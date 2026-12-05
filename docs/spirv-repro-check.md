# SPIR-V の出力の再現を確かめるスクリプト

GLSL の compute シェーダーを SPIR-V にコンパイルし、同じ入力から作った出力のバイト列が再現するかを見るスクリプト `scripts/spirv-repro-check.sh` と、その回帰テスト `scripts/test-spirv-repro-check.sh` の所在と使い方をまとめる。
入力ごとに、別々のプロセス・別々の一時ディレクトリで 2 回コンパイルして SHA-256 を比べ、1 回目の出力を `spirv-val` にも通して報告の件数を数える。

## 記録の所在

private spec 側の記録に従う（ポインタのみ）。`docs/spec/05-tasks.md` の TASK-99。

## 所在

| 項目 | 事実 | 確かめ方 |
| ---- | ---- | -------- |
| 本体 | `scripts/spirv-repro-check.sh`。make ターゲットは持たない（GLSL の引数が要るため） | `ls -l scripts/spirv-repro-check.sh` |
| 回帰テスト | `scripts/test-spirv-repro-check.sh`。`make test-spirv-repro-check` が呼ぶ。CI の `test-hooks` ジョブも呼ぶ | `ls -l scripts/test-spirv-repro-check.sh`、`grep -n test-spirv-repro-check Makefile .github/workflows/ci.yml` |
| 要るもの | bash と python3（標準ライブラリだけ）。コンパイラと検証器は引数で差し替えられる | `sed -n 1,35p scripts/spirv-repro-check.sh` |

## 使い方

```text
scripts/spirv-repro-check.sh [--glslang <コマンド>] [--spirv-val <コマンド>] <名前>=<GLSL のパス> [<名前>=<GLSL のパス> ...]
```

- `--glslang` の既定は `glslangValidator`、`--spirv-val` の既定は `spirv-val`（どちらも PATH 上のコマンド名）。絶対パスで差し替えられる。
- 名前は `[a-z0-9_-]` の 1〜64 文字で、重複しない。GLSL のパスは読める通常のファイルで、先頭が `-` でないもの。入力は 1 件以上。
- コンパイラへ渡す引数は `-V --target-env vulkan1.3 -o <一時ディレクトリ>/<名前>.spv <GLSL のパス>` だけ。
- 検証器へ渡すのは 1 回目の出力のファイルだけ。
- 入力の GLSL は利用者が用意する。リポジトリには置かない。

## 標準出力の行の形

終了コードが 0 と 1 のとき、次の行をこの順に出す。入力ごとの行は引数の順。

| 行 | 内容 |
| -- | ---- |
| `glslang_version=…` | コンパイラの `--version` の 1 行目。印字できる ASCII の 200 文字まで。取れなければ `unavailable` |
| `spirv_val_version=…` | 検証器の `--version` の 1 行目。同じ整え方 |
| `op=<名前> sha256_1=<64 桁> sha256_2=<64 桁> same=<true\|false> spirv_val_findings=<件数>` | 入力ごとの行 |
| `reproduction matched=<一致した数> total=<入力の数> label=<ok\|ng>` | `ok` は全件で 2 回の SHA-256 が一致したときだけ |
| `spirv_val clean=<報告が 0 件の入力の数> total=<入力の数> label=<ok\|ng>` | `ok` は全件で報告が 0 件のときだけ |

- 版の行は `--version` の 1 行目を記録するだけで、版を比べない。
- 報告の件数は、検証器の標準出力と標準エラーの空でない行の数。終了コードが 0 でなく行が無ければ 1 件。

## 終了コードと標準エラー

| 終了コード | 意味 |
| ---------- | ---- |
| 0 | 再現率と `spirv_val` の両方が `ok` |
| 1 | どちらかが `ng` |
| 2 | 誤用、コマンドが無い・実行できない、コンパイルの失敗 |

標準エラーの固定の文言のうち、回帰テストが確かめているもの:

- `usage:`（誤用）
- `error: compile failed (op=<名前> run=1)`
- `error: glslang command not found`
- `error: spirv-val command not found`

標準出力と標準エラーには、一時ディレクトリ・入力のパス・`HOME` の値を出さない。回帰テストの `judge` が全ケースで確かめる。

## 一時ディレクトリの扱い

- `scripts/lib.sh` の `private_test_dir` で、`${TMPDIR:-/tmp}` の下に自分専用の作業ディレクトリを 1 つ作る。
- 作業ディレクトリの中に、コンパイルのたびに新しい `run.XXXXXX` を `mktemp -d` で作り、使い終えたら消す。
- 作業ディレクトリは終了時（`trap` の EXIT・INT・TERM）に消す。
- 回帰テストは、同じ入力の 2 回で `-o` のディレクトリが違うこと（節 5）と、終了後に何も残らないこと（`judge`）を確かめる。

## 偽のコマンドで差し替える口と回帰テスト

回帰テストは、一時ディレクトリに作る偽のコンパイラ・偽の検証器（小さなシェルスクリプト）を `--glslang`・`--spirv-val` に絶対パスで渡す。PATH の先頭には、呼ばれたら印を残す番兵を置き、本物の名前を引かないことを確かめる。入力は 1 行の合成のテキストだけ。

| 振る舞い | 試験の節 |
| -------- | -------- |
| 3 入力が再現し、報告が無いとき全行が `ok`・終了コード 0。版の行は 1 行目だけ | 1 |
| 出力に自分の一時ディレクトリを書く偽のコンパイラは `same=false`・終了コード 1 | 2 |
| 1 入力だけ毎回違う出力は `matched=2 total=3 label=ng` | 3 |
| 検証器の報告の件数（2 行で 2 件、出力なしの非 0 は 1 件） | 4 |
| コンパイラへ渡す引数の完全一致と、2 回で一時ディレクトリが違うこと | 5 |
| コンパイルの失敗は終了コード 2 | 6 |
| コマンドが無い・実行できないとき終了コード 2 | 7 |
| 誤用（入力が無い・名前の重複と不正・`=` が無い・パスが読めない・定義にないオプションなど）は終了コード 2 | 8 |
| 入力の行の順が引数の順 | 10 |
| 本物のコマンド名を PATH から引かない | 番兵 |
| 本体の先頭の説明に終了コード 0・1・2 が書かれている | 11 |

次の振る舞いは回帰テストのケースを持たない。本体の先頭の説明を参照する。

- `-` で始まるパスの拒否
- `unavailable`
- 200 文字の切り詰め
- `spirv-val failed to run`
- `run=2` のコンパイルの失敗
- INT・TERM の終了コード

確かめ方:

```sh
make test-spirv-repro-check
env PATH=/usr/bin:/bin make test-spirv-repro-check
```

最後の行は `test-spirv-repro-check: passed=<件数> failed=0` の形になる。

## 本物のコマンドで流す例

入力の GLSL とコマンドは利用者が用意する。

```sh
scripts/spirv-repro-check.sh add=/path/to/add.comp

scripts/spirv-repro-check.sh \
  --glslang /path/to/glslangValidator \
  --spirv-val /path/to/spirv-val \
  add=/path/to/add.comp mul=/path/to/mul.comp
```

出力の形の例（版の字句と SHA-256 はダミー）:

```text
glslang_version=fake-glslang 0.0-test
spirv_val_version=fake-spirv-val 0.0-test
op=add sha256_1=<64 桁> sha256_2=<64 桁> same=true spirv_val_findings=0
reproduction matched=1 total=1 label=ok
spirv_val clean=1 total=1 label=ok
```

## 3 演算の名前を渡す例

GEMM・部分 Top-k・要素ごとの演算の 3 つの名前（`gemm`・`topk`・`elementwise`）を渡して流す。入力の GLSL は利用者が用意し、リポジトリにシェーダーは置いていない。

```sh
scripts/spirv-repro-check.sh \
  --glslang /path/to/glslangValidator \
  --spirv-val /path/to/spirv-val \
  gemm=/path/to/gemm.comp topk=/path/to/topk.comp elementwise=/path/to/elementwise.comp
```

回帰テストの 12 番目の節（TASK-481）が、偽のコマンドと 1 行の合成の入力で、終了コード 0・`reproduction matched=3 total=3 label=ok`・`spirv_val clean=3 total=3 label=ok` と、`op=` の行が引数の順（`gemm`・`topk`・`elementwise`）に並ぶことを確かめる。本物のコマンドは流さない。
