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

| 行 | 書式 |
| ---- | ---- |
| 子の出力（標準出力に 1 行） | `broken-child kind=<archive\|metallib> validation=<on\|off> variant=<名前> fail_on_miss=<true\|false\|none> result=<名前>` |
| 親の観察（binary archive） | `broken-archive setting=<normal\|validation> variant=<名前> fail_on_miss=<true\|false> result=<名前>` |
| 親の観察（metallib） | `broken-metallib setting=<normal\|validation> variant=<名前> result=<名前>` |
| `Reading` の行 | `broken-archive reading setting=… variant=… reading=…`・`broken-metallib reading setting=… variant=… reading=…` |

子の行の解析は、欄の順・名前・小文字・値の組が固定の形に合うときだけ成功し、欄の違い・過不足・大文字・未知の値は `None`。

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

検査つきの設定は基準を使わず、壊し方の `T`・`F` の組が `valid` の組と同じなら `same-as-valid-control`、違えば `differs-from-valid-control`。

metallib は、通常の設定で `valid` が `ok` でなければ全部 `indeterminate:valid-control-failed`、基準を通ると `ok` は `loaded`、`rejected` は `rejected`。検査つきの設定は binary archive と同じ `same-as-valid-control`・`differs-from-valid-control`。

## 試験（device に触れない `pure_tests`）

| 試験 | 照らす値 |
| ---- | -------- |
| `breaking_changes_the_bytes_and_keeps_the_length_where_it_should` | 5 つの壊し方の長さと内容。空の入力と全 0 の `zero-fill` は `None` |
| `flip_sparse_flips_three_distinct_positions_for_any_length` | 長さ 4〜64 のどの入力でも `flip-sparse` は重ならない 3 箇所だけを壊す |
| `observation_names_and_child_lines_round_trip` | 名前と子の行の往復。欄の違い・余分な欄・大文字の拒否 |
| `archive_readings_follow_the_fixed_table` | 通常の設定の 5 つの `Reading`、基準が外れたときの 2 つ、検査つきの 2 つ、親の行と `Reading` の行の字句 |
| `metallib_readings_follow_the_fixed_table` | `loaded`・`rejected`、基準が外れたとき、検査つきの 2 つ、行の字句 |
| `missing_rows_never_read_as_same_or_used` | 欠けた行は `same-as-valid-control`・`used` と読まず `indeterminate:mixed` 等に倒す |
| `metallib_rejection_variants_read_as_rejected` | metallib の拒否の段の違いを `rejected` に正規化。検査つきでは段が違っても `same-as-valid-control` |

確かめ方:

```sh
cargo test -p fandhe-silicon-contract --lib \
  --features backend-metal,test-support,artifact-inspection,native-blocking-wait metal_broken_artifact
```
