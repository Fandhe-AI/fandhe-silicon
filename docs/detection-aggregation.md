# 無害な変異体の検出の結果を数える道具（TASK-1083）の所在と現状の事実

無害な変異体の検出の結果を数える道具の現状について、本リポのコードと公開テストから説明できる事実を記録する。
記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-1083。ポインタのみ）。spec の本文・値・規則は転記しない（[spec-confidentiality](../.claude/rules/spec-confidentiality.md)）。

親 Issue は #1452。

## 段の表

| 段 | Issue |
| -- | ----- |
| 1/6 無害な変異体ごとの分類 | #14992 |
| 2/6 偽陽性率の下限・上限とラベル | #14993 |
| 3/6 経路ごとの合算と全経路で未達の読み | #14994 |
| 4/6 成功基準の集約と報告の書式 | #14995 |
| 5/6 集約を出すコマンドと境界の入力の試験 | #14996 |
| 6/6 完了の条件の確かめ | #14997 |

## 無害な変異体ごとの分類（1/6）

### 所在

| 物 | パス |
| -- | ---- |
| 分類の型と関数 | `measure/crates/detect/src/harmless.rs` |
| 数える組と結果の組の共通の検査 `check_pairs` | `measure/crates/detect/src/classify.rs` |

`classify::classify` と `harmless::classify_harmless` は同じ `check_pairs` を呼ぶ。

### 入力と分類

`harmless::classify_harmless` は `HarmlessInput` 1 件から `HarmlessClass` を返す純粋関数である。入力は `Ran` と `NotRun` の 2 形だけで、拒否・等価の形は無い。

| 入力 | 分類 |
| ---- | ---- |
| `NotRun { reason }` | `NotRun { reason }`（理由はそのまま写る） |
| `Ran`: どれかの組が `Positive` | `FalsePositive` |
| `Ran`: `Positive` が無く、どれかの組が `NotCompleted` | `Indeterminate` |
| `Ran`: すべての組が `Negative` | `Negative` |

`HarmlessClass::in_denominator` は `FalsePositive`・`Negative`・`Indeterminate` で真、`NotRun` で偽を返す。

### Err になる入力

`Ran` の入力は次の順に検査し、最初に当たったものを `DetectError` で返す（`classify` と同じ variant）。

| 入力 | variant |
| ---- | ------- |
| 数える組が空 | `EmptyCounted` |
| 数える組に重複 | `DuplicateCounted` |
| 数える組に無い組の結果 | `UnexpectedResult` |
| 同じ組の結果が重複 | `DuplicateResult` |
| 結果が無い組がある | `MissingResult` |

### 確かめ方

- `cargo test --manifest-path measure/Cargo.toml --locked -p measure-detect --lib harmless`
- `make measure-verify`

## 偽陽性率の下限・上限とラベル（2/6）

### 所在

| 物 | パス |
| -- | ---- |
| 閾値・ラベルの関数・集計 | `measure/crates/detect/src/false_positive.rs` |
| 判定不能の理由の定数 | `measure/crates/detect/src/rate.rs` |

### 閾値の定数

`FALSE_POSITIVE_THRESHOLD` は `Fraction { 1, 20 }` の定数で、呼び手は読めるが変えられない。差し替える口は無い。

### false_positive_label

`Bounds` を閾値と比べる。`rate::label` とは比べる向きが違う。

| 入力 | 返し |
| ---- | ---- |
| どちらかの分母が 0 | `Err(ZeroDenominator)` |
| 上限 <= 閾値 | `Ok(Ok)` |
| 下限 > 閾値 | `Ok(Ng)` |
| ほか | `Ok(Indeterminate { reason: REASON_BETWEEN_BOUNDS })` |
| 積があふれた | `Err(Overflow)` |

上限がちょうど閾値なら `Ok`、下限がちょうど閾値でも `Ng` にならない。

### judge_false_positive

`HarmlessClass` の列を受けて `FalsePositiveResult` を返す。

| 項目 | 動き |
| ---- | ---- |
| 数える欄 | 誤検出・陰性・判定不能。分母はこの 3 つの和 |
| `NotRun` | 分母に入れず、理由の昇順の件数だけ持つ |
| 分母が 0 | `Err` にならず、`bounds` は `None`、ラベルは `Indeterminate { reason: REASON_EMPTY_DENOMINATOR }` |
| 分母が 0 より大きい | `rate::bounds` と `false_positive_label` を呼ぶ。分母 1 でもラベルが出る |
| 件数のあふれ | `Err(Overflow)` |

### 判定不能の理由の定数

`REASON_EMPTY_DENOMINATOR`（`no mutants in the denominator`）と `REASON_BETWEEN_BOUNDS` を使う。

### 確かめ方

- `cargo test --manifest-path measure/Cargo.toml --locked -p measure-detect --lib false_positive`
- `make measure-verify`

## 経路ごとの合算と全経路で未達の読み（3/6）

### 所在

| 物 | パス |
| -- | ---- |
| 経路の型・合算・全経路の関数 | `measure/crates/detect/src/route.rs` |

### Route

`Metal`・`Vulkan`・`Cuda` の 3 つ。`Route::ALL` はこの順。

### judge_route

`Route` と `CellResult` の列を受けて `RouteResult` を返す。

| 項目 | 動き |
| ---- | ---- |
| 足す欄 | 検出・見逃し・判定不能。セルのラベルに関わらず足す |
| 足さない欄 | 型で拒否・等価・流していない |
| 分母が 0 | `Err` にならず、`bounds` は `None`、ラベルは `Indeterminate { reason: REASON_EMPTY_DENOMINATOR }` |
| 分母が 0 より大きい | `rate::bounds` と `rate::label` を呼ぶ |
| 件数のあふれ | `Err(Overflow)` |

セルの規則と違い、`MIN_CELL_DENOMINATOR` と未接続の規則は当てない。件数 5 のセル 1 つでも経路のラベルが出る。

### all_routes

3 経路の `RouteResult` を受けて `Result<AllRoutes, DetectError>` を返す。

| 入力 | 返し |
| ---- | ---- |
| 同じ経路の結果が重複 | `Err(DuplicateResult)` |
| 3 つすべてのラベルが `Ng` | `Ok(Hits)` |
| どれかのラベルが `Ok` | `Ok(DoesNotHit)` |
| ほか | `Ok(Indeterminate)` |

### 確かめ方

- `cargo test --manifest-path measure/Cargo.toml --locked -p measure-detect --lib route`
- `make measure-verify`

## 成功基準の集約と報告の書式（4/6）

所在は次のとおり。

| 項目 | 所在 |
| ---- | ---- |
| 集約 | `measure/crates/detect/src/aggregate.rs` の `aggregate` |
| 1 行の JSON | `measure/crates/detect/src/report.rs` の `render_json` |
| 失敗の種類 | `measure/crates/detect/src/lib.rs` の `DetectError::DuplicateCell` |

### aggregate

`Vec<CellEntry>`（経路・クラスの名前・`CellResult`）と `FalsePositiveResult` を受けて `Result<Aggregate, DetectError>` を返す。
`Aggregate` は成功基準・報告の種類・全経路の結果・経路ごとの合算（`Route::ALL` の順）・セル・偽陽性率の結果を持つ。
セルは経路（`Route::ALL` の順）、クラスの昇順に並べる。入力の順は結果に影響しない。

判定は上の行から最初に当たったものを採る。

| 条件 | 成功基準 | 報告の種類 |
| ---- | -------- | ---------- |
| 全経路の結果が `Hits` | `Ng` | `AllRoutesShortfall` |
| `Ng` のセルがある、または偽陽性率のラベルが `Ng`（全経路の結果が `DoesNotHit`） | `Ng` | `PartialShortfall` |
| 同上（全経路の結果が `Indeterminate`） | `Ng` | `ReadingUndetermined` |
| セルが 1 つ以上・全セルと偽陽性率のラベルが `Ok`・3 経路のそれぞれにセルがある | `Ok` | `None` |
| ほか | `Unresolved` | `None` |

`Err` になる入力は次のとおり。

| 入力 | 返し |
| ---- | ---- |
| 同じ経路とクラスのセルが 2 つ以上 | `Err(DuplicateCell)`（経路の判定より先） |
| 経路の合算があふれる | `Err(Overflow)` |

### 報告の種類の識別子

| 種類 | 識別子 | 出る条件 |
| ---- | ------ | -------- |
| `None` | `none` | 上の表の `Ok` と `Unresolved` |
| `PartialShortfall` | `partial-shortfall` | `Ng` で全経路の結果が `DoesNotHit` |
| `AllRoutesShortfall` | `all-routes-shortfall` | 全経路の結果が `Hits` |
| `ReadingUndetermined` | `reading-undetermined` | `Ng` で全経路の結果が `Indeterminate` |

### render_json

`Aggregate` を改行を含まない 1 行の JSON にする。浮動小数は使わず、整数・識別子・文字列だけを出す。

| 場所 | キー（出す順） |
| ---- | -------------- |
| トップ | `success`（`ok`・`ng`・`unresolved`）・`report`・`all_routes`（`hits`・`does-not-hit`・`indeterminate`）・`routes`・`cells`・`false_positive` |
| `routes` の要素 | `route`（`metal`・`vulkan`・`cuda`）・`detected`・`missed`・`indeterminate`・`lower`・`upper`・`label`・`reason` |
| `cells` の要素 | `route`・`class`・`detected`・`missed`・`indeterminate`・`label`・`reason` |
| `false_positive` | `false_positive`・`negative`・`indeterminate`・`not_run`（`reason` と `count` の配列）・`lower`・`upper`・`threshold`・`label`・`reason` |

- `lower`・`upper`・`threshold` は `{"numerator":n,"denominator":d}`。下限・上限が無いときは `null`
- `label` は `ok`・`ng`・`indeterminate`。`reason` は判定不能のときだけ文字列で、ほかは `null`
- `threshold` は `FALSE_POSITIVE_THRESHOLD` を読んで出す
- 文字列は `"`・`\`・改行・復帰・タブを短い形で、ほかの 0x20 未満を `\u00XX` でエスケープする

### 確かめ方

- `cargo test --manifest-path measure/Cargo.toml --locked -p measure-detect --lib aggregate`
- `cargo test --manifest-path measure/Cargo.toml --locked -p measure-detect --lib report`
- `make measure-verify`

## 集約を出すコマンドと境界の入力の試験（5/6）

### 所在

| もの | 場所 |
| ---- | ---- |
| コマンド | `measure/crates/detect/src/bin/detect-aggregate.rs` |
| 件数からセルの結果を出す関数 | `measure_detect::rate::judge_cell_counts` |
| 件数から偽陽性率の結果を出す関数 | `measure_detect::false_positive::judge_false_positive_counts` |
| 分類から JSON までの連鎖の試験 | `measure/crates/detect/tests/aggregation.rs` |
| コマンドの起動の試験 | `measure/crates/detect/tests/detect_aggregate_cmd.rs` |

### コマンドの使い方

`detect-aggregate [--cell <route>:<class>:<d>,<m>,<u>]... [--cell-disconnected <route>:<class>]... --fp <f>,<n>,<u>`

`judge_cell_counts`・`judge_false_positive_counts`・`aggregate`・`render_json` を呼び、1 行の JSON を標準出力に出す。閾値を差し替える口はない。

| 引数 | 形式 |
| ---- | ---- |
| `route` | `metal`・`vulkan`・`cuda` |
| `class` | `[A-Za-z0-9_-]` の 1〜32 字 |
| 件数 | ASCII の数字だけの `u64` |
| `--cell` | 接続したセル。件数は `,` で 3 つ |
| `--cell-disconnected` | 未接続のセル。判定不能で出る |
| `--fp` | ちょうど 1 回。件数は `,` で 3 つ |

### 終了コード

| コード | 当たる入力 |
| ------ | ---------- |
| 0 | 出力した（`--help`・`-h` を含む。分母 0 も 0） |
| 1 | 同じ経路とクラスの重複・件数のあふれ。標準出力は空 |
| 2 | 形式の誤り・`--fp` が 0 回か 2 回以上・未知のオプション・位置引数。計算より先に判定する |

標準エラーは固定の英語の文言と引数の番号だけで、入力の値は出さない。

### 試験

| 試験 | 入力 | 期待 |
| ---- | ---- | ---- |
| `chain_all_routes_shortfall` | 3 経路とも見逃し 10・陰性 20 | `ng`・`all-routes-shortfall`・`hits` |
| `chain_partial_shortfall_by_cell` | 3 経路に検出 10・Metal に見逃し 10 のセル | `ng`・`partial-shortfall`・`does-not-hit` |
| `chain_partial_shortfall_by_false_positive` | 検出 10・誤検出 2・陰性 18 | `ng`・`partial-shortfall` |
| `chain_reading_undetermined` | 2 経路に見逃し 10・CUDA はセル無し | `ng`・`reading-undetermined`・`indeterminate` |
| `chain_ok` | 3 経路に検出 10・陰性 20 | `ok`・`none` |
| `chain_unresolved` | 検出 10・陰性 18・判定不能 2 | `unresolved`・`none` |
| `false_positive_*` | 誤検出 1 に陰性 19 / 18 / 20 | `Ok` / `Ng` / `Ok` |
| `detect_aggregate_cmd` の各試験 | 上の入力と、未接続・分母 0・重複・あふれ・誤用 | 終了コードと 1 行の JSON・標準エラーに値が出ないこと |

### 確かめ方

- `cargo test --manifest-path measure/Cargo.toml --locked -p measure-detect --test aggregation`
- `cargo test --manifest-path measure/Cargo.toml --locked -p measure-detect --test detect_aggregate_cmd`
- `cargo run --manifest-path measure/Cargo.toml --locked -p measure-detect --bin detect-aggregate -- --cell metal:c1:9,1,0 --fp 0,20,0`
- `make measure-verify`

## 完了の条件の確かめ（6/6）

6/6 で記録した。本リポで観測できる事実だけを書く（ポインタ: `docs/spec/05-tasks.md` の TASK-1083）。
GPU の実機なしで、末尾の base で実行した値。件数は実測。

| 成果物 | 本書の節 | 試験 |
| ------ | -------- | ---- |
| `harmless` | 無害な変異体ごとの分類（1/6） | `measure/crates/detect/src/harmless.rs` の単体試験 |
| `false_positive` | 偽陽性率の下限・上限とラベル（2/6） | `measure/crates/detect/src/false_positive.rs` の単体試験 |
| `route` | 経路ごとの合算と全経路で未達の読み（3/6） | `measure/crates/detect/src/route.rs` の単体試験 |
| `aggregate`・`report` | 成功基準の集約と報告の書式（4/6） | `measure/crates/detect/src/aggregate.rs`・`report.rs` の単体試験と `tests/aggregation.rs` |
| `detect-aggregate` | 集約を出すコマンドと境界の入力の試験（5/6） | `measure/crates/detect/tests/detect_aggregate_cmd.rs` |

| # | 確かめる項目 | 方法 | 結果 |
| - | ------------ | ---- | ---- |
| 1 | 無害な変異体の分類の試験が通る | `cargo test --manifest-path measure/Cargo.toml --locked -p measure-detect --lib harmless::` | 12 passed; 0 failed; 0 ignored |
| 2 | 偽陽性率の下限・上限とラベルの境界の試験が通る | 同じ形に `--lib false_positive::` | 16 passed; 0 failed; 0 ignored |
| 3 | 経路ごとの合算と読みの試験が通る | 同じ形に `--lib route::` | 13 passed; 0 failed; 0 ignored |
| 4 | 集約と報告の書式の試験が通る | 同じ形に `--lib aggregate::`、`--lib report::` | `aggregate::` は 12 passed、`report::` は 6 passed（いずれも 0 failed; 0 ignored） |
| 5 | 連鎖の試験とコマンドの試験が通り、合成の引数の出力が得られる | 同じ形に `--test aggregation`、`--test detect_aggregate_cmd`、`cargo run --manifest-path measure/Cargo.toml --locked -p measure-detect --bin detect-aggregate -- --cell metal:c1:9,1,0 --fp 0,20,0` | `--test aggregation` は 9 passed、`--test detect_aggregate_cmd` は 13 passed（いずれも 0 failed; 0 ignored）。出力は 1 行の JSON で `"success":"unresolved"`・`"report":"none"`・`"all_routes":"does-not-hit"`・`"false_positive"` の `"label":"ok"`、終了コード 0 |
| 6 | 閾値が定数で、差し替える口が無い | `grep -n 'pub const FALSE_POSITIVE_THRESHOLD' measure/crates/detect/src/false_positive.rs`、`grep -rn 'env::var\|std::env' measure/crates/detect/src` | 前者は 17 行目。後者のヒットは `src/bin/detect-aggregate.rs` と `src/bin/detect-bounds.rs` の `std::env::args_os()` の各 1 件（計 2 件） |
| 7 | 依存 0・unsafe 0・lock の差が無い | `measure/crates/detect/Cargo.toml` の `[dependencies]`、`grep -rc unsafe measure/crates/detect`、`make deps-check`、1/6〜5/6 の各 squash の `git diff --name-only <squash>^ <squash> -- measure/Cargo.toml measure/Cargo.lock measure/deps-approved.toml Cargo.toml Cargo.lock deps-approved.toml` | `[dependencies]` は空で `[dev-dependencies]` なし。`unsafe` の件数はすべてのファイルで 0。`make deps-check` の終了コードは 0。5 件の squash とも差のファイルは 0 |
| 8 | CI で流れる場所 | `make measure-verify`（CI の `deny` ジョブが呼ぶ）、`gh run view 48393579052 --json conclusion,headSha` | `measure-detect` の lib 87 passed、`tests/aggregation.rs` 9 passed、`tests/detect_aggregate_cmd.rs` 13 passed、`tests/counting.rs` 9 passed、`tests/detect_bounds_cmd.rs` 9 passed（いずれも 0 failed; 0 ignored）。終了コードは 0。main の push の CI の run `48393579052` は commit `ef39164b` で `conclusion` が `success` |

### 1/6〜5/6 の対応

| 段 | PR | commit |
| -- | -- | ------ |
| 1/6 | #21955 | `cd991422` |
| 2/6 | #21964 | `caac31f8` |
| 3/6 | #21970 | `a6308290` |
| 4/6 | #21977 | `169cce82` |
| 5/6 | #21980 | `ef39164b` |

### 再実行の契機

- `measure/crates/detect/src/` の各ファイルまたは `measure/crates/detect/tests/` を変えたとき
- `measure/Cargo.toml` または `measure/Cargo.lock` を変えたとき

確かめた base は `5f7ec618`、`docs/spec` の gitlink は `c4ee3ed`。
完了の条件の正は private spec 側の記録に従う（ポインタのみ。`docs/spec/05-tasks.md` の TASK-1083）。
