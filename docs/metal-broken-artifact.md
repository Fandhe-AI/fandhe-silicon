# 壊した binary archive・metallib の読み込みの観察（TASK-500）の所在と本リポの現状

壊した binary archive・metallib を Metal の読み込みに渡して結果を区別するための、試験の枠と device に触らない部品の所在を置く。
spec の本文は転記しない（[spec-confidentiality](../.claude/rules/spec-confidentiality.md)）。

## 記録の所在

private spec 側の記録に従う（ポインタのみ。TASK-500）。内容・理由・経緯は本書に置かない。

## 所在

| 項目 | 事実 |
| ---- | ---- |
| module | `crates/contract/src/metal_broken_artifact_device_tests.rs`（契約の crate の単体試験のビルドの中の module） |
| 有効になる条件 | 単体試験のビルドで `backend-metal`・`test-support`・`artifact-inspection`・`native-blocking-wait` の feature がそろうとき |
| 使う口 | `fandhe_silicon_core::artifact::ArtifactHooks`（feature `artifact-inspection`）。製品のコードは変えない |

## 壊し方の 5 つ

`break_with` が入力のバイト列から作る。入力が空のとき、または元と同じ列にしかならないとき（全 0 の入力の `zero-fill`）は `None`。

| 名前 | 動き |
| ---- | ---- |
| `flip-sparse` | 長さの 1/4・1/2・3/4 の位置（長さ 4 未満は位置 0）を 0xff で XOR。長さを保つ |
| `flip-head` | 先頭の最大 16 バイトを XOR。長さを保つ |
| `truncate-half` | 長さを半分にする |
| `zero-fill` | 同じ長さの全 0 |
| `empty` | 長さ 0 |

読み込ませる種類 `Variant` の名前は、`valid`・`other-function` と上の 5 つ。

## 設定と `fail_on_archive_miss`

| 設定 | 子の環境の `MTL_SHADER_VALIDATION` | 子の行の `validation=` |
| ---- | ---- | ---- |
| `normal` | 外す | `off` |
| `validation` | `1` を渡す | `on` |

子は自分の環境の変数の有無で `validation=` を決める。変数があれば `on`。binary archive の読み込みは `fail_on_archive_miss` の `true`・`false` の 2 通りで行い、metallib は `none`。

## 子の行と親の行の書式

観察の値は `ok`・`rejected-binary-archive`・`rejected-compute-pipeline`・`rejected-other`。metallib は拒否の種類によらず `rejected`。
親の観察の行には、検査つきの設定の子が signal で終わったときだけ `child-signaled` が入る。親だけが作る値で、signal の番号は行の欄に持たず標準エラーに 1 行で出す。

| 行 | 書式 |
| ---- | ---- |
| 子の出力（標準出力に 1 行） | `broken-child kind=<archive\|metallib> validation=<on\|off> variant=<名前> fail_on_miss=<true\|false\|none> result=<名前>` |
| 親の観察（binary archive） | `broken-archive setting=<normal\|validation> variant=<名前> fail_on_miss=<true\|false> result=<名前>` |
| 親の観察（metallib） | `broken-metallib setting=<normal\|validation> variant=<名前> result=<名前>` |
| `Reading` の行 | `broken-archive reading setting=… variant=… reading=…`・`broken-metallib reading setting=… variant=… reading=…` |

子の行の解析は、欄の順・名前・小文字・値の組が固定の形に合うときだけ成功し、欄の違い・過不足・大文字・未知の値は `None`。`result=child-signaled` を名乗る子の行も `None`。

## `Reading` の値の表

`read_archive_rows` と `read_metallib_rows` は、1 つの設定の全行から 5 つの壊し方の `Reading` を固定の順で返す。
行が欠けたときは新しい値を作らず、一致しない側（`indeterminate:mixed` など）に流れる。

通常の設定の binary archive は、先に基準を見る。`valid` の `fail_on_miss=true` が `ok` でなければ全部 `indeterminate:valid-control-failed`、次に `other-function` の `fail_on_miss=true` が `rejected-compute-pipeline` でなければ全部 `indeterminate:miss-control-not-detected`。基準を通ると、壊し方ごとに `true` の結果 `T` と `false` の結果 `F` で決まる。

| `T` | `F` | `Reading` |
| ---- | ---- | ---- |
| `rejected-binary-archive` | `rejected-binary-archive` | `rejected-at-load` |
| `rejected-compute-pipeline` | `ok` | `ignored` |
| `rejected-compute-pipeline` | `rejected-compute-pipeline` | `rejected-at-pipeline` |
| `ok` | 任意 | `used` |
| 上のどれでもない | | `indeterminate:mixed` |

検査つきの設定は、`valid` の `T`・`F` のどちらかが `child-signaled` なら全部 `indeterminate:valid-control-failed`。そうでなければ、壊し方の `T`・`F` の組が `valid` の組と同じなら `same-as-valid-control`、違えば `differs-from-valid-control`（壊し方の側だけが `child-signaled` のときも `differs-from-valid-control`）。

metallib は、通常の設定で `valid` が `ok` でなければ全部 `indeterminate:valid-control-failed`、基準を通ると `ok` は `loaded`、`rejected` は `rejected`。検査つきの設定は、`valid` が `child-signaled` なら全部 `indeterminate:valid-control-failed`、そうでなければ名前（`ok`・`rejected`・`child-signaled`）が `valid` と同じなら `same-as-valid-control`、違えば `differs-from-valid-control`。

## 試験（device に触れない `pure_tests`）

| 試験 | 照らす値 |
| ---- | -------- |
| `breaking_changes_the_bytes_and_keeps_the_length_where_it_should` | 5 つの壊し方の長さと内容。空の入力と全 0 の `zero-fill` は `None` |
| `flip_sparse_flips_three_distinct_positions_for_any_length` | 長さ 4〜64 のどの入力でも `flip-sparse` は重ならない 3 箇所だけを壊す |
| `observation_names_and_child_lines_round_trip` | 名前と子の行の往復。欄の違い・余分な欄・大文字の拒否。`child-signaled` は名前だけで、子の行としては受け付けない |
| `archive_readings_follow_the_fixed_table` | 通常の設定の 5 つの `Reading`、基準が外れたときの 2 つ、検査つきの 2 つ、検査つきで基準の子が `child-signaled` のとき、親の行と `Reading` の行の字句 |
| `metallib_readings_follow_the_fixed_table` | `loaded`・`rejected`、基準が外れたとき、検査つきの 2 つ、検査つきで基準の子が `child-signaled` のとき、行の字句 |
| `missing_rows_never_read_as_same_or_used` | 欠けた行は `same-as-valid-control`・`used` と読まず `indeterminate:mixed` 等に倒す |
| `metallib_rejection_variants_read_as_rejected` | metallib の拒否の段の違いを `rejected` に正規化。検査つきでは段が違っても `same-as-valid-control` |
| `only_a_signaled_child_under_validation_becomes_an_observation` | ダミーの子で、検査つきの設定の signal だけが `child-signaled` になり、通常の設定の signal・0 でない終了コード・上限超過・行の食い違いは失敗 |
| `the_remaining_children_run_after_a_signaled_child` | 最初の子が signal で終わっても、検査つきの設定の残りの子（14 回・6 回）を流して行と `Reading` がそろう。通常の設定では最初の失敗で止まる |
| `the_child_test_names_are_listed_as_expected` | 子の試験の名前は macOS で 1 件、ほかでは 0 件。ダミーの子は 1 件 |
| `the_constants_are_fixed` | 環境変数の名前・子 1 つの上限 120 秒・標準出力の上限 1 MiB |
| `the_role_round_trips_and_rejects_other_values` | 役の値の往復。組の違い・欄の過不足・大文字・未知の名前の拒否 |
| `the_child_command_passes_the_role_and_sets_or_drops_shader_validation` | 子の引数と環境。`normal` は変数を外し、`validation` は `1` を渡す |
| `a_parent_with_shader_validation_set_fails_with_a_fixed_message` | 親の環境に変数があると、値を含まない固定の文言で失敗 |
| `the_child_line_is_read_once_even_after_the_harness_prefix` | 試験の枠の前置きの後の行を読む。0 行・2 行・頼んだ値との食い違いは失敗 |
| `a_dummy_child_line_is_collected_and_a_failing_or_late_child_fails` | ダミーの子の行の取り込み。失敗の終了と上限超過の失敗 |
| `scratch_directories_are_distinct_and_removed_on_drop` | 一時ディレクトリは別の名前で、落とすと消える |
| `the_metallib_parts_are_fixed` | metallib で読み込ませる 6 種の並びと名前（`other-function` を含まない）、ファイルの名前、`xcrun` の 2 つの引数の列 |
| `the_scratch_path_is_removed_from_the_message` | 失敗の文言の一時ディレクトリのパスを `<scratch>` に置き換える |

## binary archive の device の要る試験（2/4）

macOS の `device` module にあり、どちらも `#[ignore]` 付き。製品の口 `ArtifactHooks` の `create_pipeline_from_archive_path` を通して読み込ませる。

| 試験 | 動き |
| ---- | ---- |
| `broken_artifact_child` | 子の役。環境変数の役が無ければ何もしない。`archive/<variant>/<true\|false>` の役は、device を取り、relu の MSL を `Safe` で、`fail_on_miss` を役の値にして読み込ませ、子の行を 1 行出す。`metallib/<variant>/none` の役は relu の入口と宣言で `create_pipeline_checked_from_metallib` を呼び、子の行を 1 行出す。値の形が違うときは panic |
| `broken_binary_archives_are_observed_under_both_settings` | 親の試験。archive を書き、子を 1 つずつ直列に起こし、観察の行と `Reading` の行を出す |

- 子の役は環境変数 `FANDHE_BROKEN_ARTIFACT_ROLE`（`archive/<variant>/<true|false>`）、読み込ませるファイルは `FANDHE_BROKEN_ARTIFACT_PATH`（絶対パス）で渡す。
- 親は relu の archive を `valid`、gemm の archive を `other-function` として書き、`valid` のバイト列から 5 つの壊し方でファイルを作る（一時ディレクトリの下。名前は variant の名前）。device は子を起こす前に手放す。
- 子は試験のバイナリ自身を `--exact <名前> --ignored --nocapture --test-threads=1` で起こす。待ちの上限は 1 つ 120 秒で、過ぎたら `kill` して `wait`。標準出力は 1 MiB まで取り込む。
- 設定ごとに子の環境の `MTL_SHADER_VALIDATION` を外す（`normal`）か `1` を渡す（`validation`）。親は変数を持たない。
- 子は 7 つのファイル × `fail_on_miss` の 2 通り × 設定 2 つ = 28 回。並行にしない。
- 出す行は、観察の行 28 件（書式は上の表）と、設定ごとの 5 つの壊し方の `Reading` の行 10 件。
- 検査つきの設定の子が signal で終わったときは観察の値 `child-signaled` の行にして、残りの子を流す。通常の設定の子の signal・上限超過・0 でない終了コード・子の行の食い違いは試験の失敗。
- 試験が照らすのは、子の行がちょうど 1 行で頼んだ `kind`・`variant`・`fail_on_miss`・`validation` と合うこと、28 件そろうこと、一時ディレクトリが消えること。観察の値は照らさない。`Reading` の行は全部出し、一時ディレクトリを消した後で、どれかが `indeterminate:valid-control-failed`（基準の失敗）なら試験を失敗させる（失敗した設定と壊し方を並べる）。それ以外の `Reading` の値は照らさない。

device の要る試験の流し方（`--ignored` を付けたときだけ流れる）:

```sh
cargo test -p fandhe-silicon-contract --lib \
  --features backend-metal,test-support,artifact-inspection,native-blocking-wait \
  -- --ignored --nocapture metal_broken_artifact_device_tests::device::broken_binary_archives
```

確かめ方:

```sh
cargo test -p fandhe-silicon-contract --lib \
  --features backend-metal,test-support,artifact-inspection,native-blocking-wait metal_broken_artifact
```

## metallib の device の要る試験（3/4）

macOS の `device` module にあり、`#[ignore]` 付き。子の試験は上の `broken_artifact_child` を使う。

| 試験 | 動き |
| ---- | ---- |
| `broken_metallibs_are_observed_under_both_settings` | 親の試験。relu の MSL から metallib を作り、壊したファイルを書き、子を 1 つずつ直列に起こし、観察の行と `Reading` の行を出す |

- 子の役は `metallib/<variant>/none`、読み込ませるファイルは `FANDHE_BROKEN_ARTIFACT_PATH`（絶対パス）で渡す。
- 親は `xcrun -sdk macosx metal -c -fmetal-math-mode=safe -o <air> <metal>` と `xcrun -sdk macosx metallib -o <lib> <air>` で `valid.metallib` を作り、そのバイト列から 5 つの壊し方でファイルを作る（名前は `<variant>.metallib`）。`xcrun` はシェルを通さず引数の列で渡し、失敗の文言からは一時ディレクトリのパスを除く。
- 読み込ませるのは `valid` と 5 つの壊し方の 6 つ。`other-function` は使わない。親は device を取らない。
- 子は 6 つのファイル × 設定 2 つ = 12 回。並行にしない。待ちの上限・標準出力の上限・設定の渡し方は binary archive の試験と同じ。
- 出す行は、観察の行 12 件と、設定ごとの 5 つの壊し方の `Reading` の行 10 件。
- 検査つきの設定の子が signal で終わったときは観察の値 `child-signaled` の行にして、残りの子を流す。通常の設定の子の signal・上限超過・0 でない終了コード・子の行の食い違いは試験の失敗。
- 試験が照らすのは、子の行がちょうど 1 行で頼んだ `kind`・`variant`・`fail_on_miss`・`validation` と合うこと、設定ごとに 6 件・合計 12 件そろうこと、一時ディレクトリが消えること。観察の値は照らさない。`Reading` の行は全部出し、一時ディレクトリを消した後で、どれかが `indeterminate:valid-control-failed`（基準の失敗）なら試験を失敗させる（失敗した設定と壊し方を並べる）。それ以外の `Reading` の値は照らさない。

流し方（`--ignored` を付けたときだけ流れる）:

```sh
cargo test -p fandhe-silicon-contract --lib \
  --features backend-metal,test-support,artifact-inspection,native-blocking-wait \
  -- --ignored --nocapture metal_broken_artifact_device_tests::device::broken_metallibs
```
