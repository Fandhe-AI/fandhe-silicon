# 検出手段の一覧表（TASK-1084）の所在と現状の事実

検出手段の一覧表の現状について、本リポのコードと公開テストから説明できる事実を記録する。
記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-1084。ポインタのみ）。spec の本文・値・規則は転記しない（[spec-confidentiality](../.claude/rules/spec-confidentiality.md)）。

親 Issue は #1453。

## 一覧表の型と 1 行の JSON（1/4）

### 所在

| 物 | パス |
| -- | ---- |
| 経路・列・状態・一覧表・エラーの型と JSON の組み立て | `measure/crates/detect/src/means_table.rs` |

この module は件数を数えず、ラベルを付けない。ファイル・環境変数・時計を使わない。

### 経路・列・状態

| 型 | 値と JSON の名前 |
| -- | ---------------- |
| `TableRoute`（`ALL` はこの順） | `metal`・`vulkan`・`cuda`・`interop` |
| `Column`（`ALL` はこの順） | `Means(D1)`〜`Means(D9)` が `d1`〜`d9`、最後に `Reach` が `reach` |
| `StateKind` | `applied`・`not-applicable`・`not-run`・`not-applied` |

| `CellState` | `kind()` | 持つ値 |
| ----------- | -------- | ------ |
| `Applied` | `Applied` | 変異体の件数 |
| `NotApplicable` | `NotApplicable` | なし |
| `NotRun` | `NotRun` | 理由と変異体の件数 |
| `NotApplied` | `NotApplied` | なし |

`MeansTable::new` の表は全 40 セルが `NotApplied` で始まる。測定の ID は `[A-Za-z0-9_-]` の 1〜32 字で、違えば `TableError::InvalidId`。

### `set` が `Err` を返す入力

検査は上から順に行い、`Err` のときは表を変えない。成功すれば同じ組でも置き換える。組ごとに拒む規則は持たない。

| 入力 | 返る `TableError` |
| ---- | ----------------- |
| `NotRun` の理由が `[a-z0-9-]` の 1〜40 字でない | `InvalidReason` |
| `Applied`・`NotRun` の件数が 0 | `ZeroCount` |

### 1 行の JSON

`MeansTable::render_json` は 1 行で、末尾の改行は無い。形は `{"id":"<id>","cells":[<セル>×40]}`。セルは `TableRoute::ALL` の順の中に `Column::ALL` の順で並ぶ。

| キー | 値 |
| ---- | -- |
| `route` | 経路の名前 |
| `column` | 列の名前 |
| `state` | 状態の名前 |
| `mutants` | `Applied`・`NotRun` は件数、ほかは `null` |
| `reason` | `NotRun` は理由の文字列、ほかは `null` |

ID と理由は形の検査を通った値だけなので、エスケープしない。小数・ラベルは出さない。

### 確かめ方

```bash
cargo test --manifest-path measure/Cargo.toml --locked -p measure-detect --lib means_table
make measure-verify
```

## 測定ごとの台帳と適用範囲の読み出し（2/4）

所在は `measure/crates/detect/src/means_table.rs` の `MeansTable::columns_in`・`MeansTable::applied_columns`・`Ledger`。

### 台帳の動き

- `Ledger::push` だけで表を足す。足した表は追記の順に `Ledger::tables` で読める。
- 同じ ID の表が既にあるときは `TableError::DuplicateMeasurement` を返し、台帳は変わらない。
- 差し替え・削除・並べ替えの口は無い。

### 読み出しの関数

| 関数 | 返す列 |
| ---- | ------ |
| `MeansTable::columns_in(route, kind)` | 経路で状態の種類が `kind` の列（`Column::ALL` の順） |
| `MeansTable::applied_columns(route)` | `columns_in(route, StateKind::Applied)` と同じ |
| `Ledger::applied_columns(route)` | 経路で、どれかの表が `Applied` にしている列（`Column::ALL` の順・重複なし） |

### 台帳の 1 行の JSON

`Ledger::render_json` は 1 行で、末尾の改行は無い。形は `{"measurements":[<表の JSON>,…]}` で、表は追記の順に並ぶ。表の JSON は上の節の形のまま。空の台帳は `{"measurements":[]}`。

### 確かめ方

```bash
cargo test --manifest-path measure/Cargo.toml --locked -p measure-detect --lib means_table
make measure-verify
```

## 期待との照らしとコマンドと境界の入力の試験（3/4）

所在は `measure/crates/detect/src/means_table.rs` の `Expectation`・`Mismatch`・`check_expectations`、コマンドは `measure/crates/detect/src/bin/detect-means-table.rs`、試験は `measure/crates/detect/tests/means_table.rs` と `measure/crates/detect/tests/detect_means_table_cmd.rs`（TASK-1084）。

### 期待と照らす関数

`check_expectations(table, expected)` は組ごとの期待と表を照らし、食い違いを `Mismatch` で期待の入力の順に返す。

| 入力 | 動き |
| ---- | ---- |
| `Expectation::new` で `NotRun` 以外に理由を付ける | `TableError::ReasonNotAllowed` |
| `Expectation::new` で理由が `[a-z0-9-]` の 1〜40 字でない | `TableError::InvalidReason` |
| 同じ組の期待が 2 つ以上 | `TableError::DuplicateExpectation`（照らさない） |
| 状態の種類が違う | `Mismatch`（`reason_differs` は偽） |
| 種類が両方 `NotRun` で、期待の理由が `Some` かつ表の理由と違う | `Mismatch`（`expected`・`actual` ともに `NotRun`、`reason_differs` は真） |
| 期待の理由が `None` | 理由は見ない |
| 期待に無い組・期待が空 | 見ない（空なら空の列） |

### コマンド `detect-means-table`

```text
detect-means-table --id <id> [--cell <route>:<column>:<state>]... [--expect <route>:<column>:<kind>]...
```

| オプション | 値の形 |
| ---------- | ------ |
| `--cell` | `not-applicable`・`not-applied`・`applied:<n>`・`not-run:<reason>:<n>` |
| `--expect` | `applied`・`not-applicable`・`not-run`・`not-applied`・`not-run:<reason>` |

経路は `metal`・`vulkan`・`cuda`・`interop`、列は `d1`〜`d9`・`reach`。件数は ASCII の 10 進の数字だけ。`--expect` が無ければ照らさず、`MeansTable::render_json` の 1 行を出す。

| 終了コード | 意味 |
| ---------- | ---- |
| 0 | 1 行の JSON を出した（`--help`・`-h` を含む） |
| 1 | 入力の違反（同じ組の `--cell` または `--expect` の重複・件数 0・期待との食い違い）。JSON は出さず、食い違いは標準エラーに `mismatch: <route>:<column>` の行で出す |
| 2 | 誤用（形式の誤り・`--id` が 1 回でない・未知のオプション・位置引数・Unicode でない引数）。形式の誤りは先に判定する |

標準エラーには固定の英語の文言と引数の番号だけを出し、ID・理由の値は出さない。

### 試験

| 試験のファイル | 確かめること |
| -------------- | ------------ |
| `means_table.rs`（5 本） | 当てる手段が無い組・流していない組の JSON、当てていない組と当てた組の台帳での違い、経路ごとの適用範囲、期待との照らし |
| `detect_means_table_cmd.rs`（9 本） | 4 状態の出力の完全一致、期待が合う場合と合わない場合、重複・件数 0、誤用の各形、形式の誤りが先に効くこと、標準エラーに入力の値が出ないこと、`--help`、Unicode でない引数 |

### 確かめ方

```bash
cargo test --manifest-path measure/Cargo.toml --locked -p measure-detect --lib means_table
cargo test --manifest-path measure/Cargo.toml --locked -p measure-detect --test means_table
cargo test --manifest-path measure/Cargo.toml --locked -p measure-detect --test detect_means_table_cmd
make measure-verify
```

## 完了の条件の確かめ（4/4）

4/4 で記録した。本リポで観測できる事実だけを書く（ポインタ: `docs/spec/05-tasks.md` の TASK-1084）。
件数は末尾の base で実測した値。

| 成果物 | 本書の節 | 試験 |
| ------ | -------- | ---- |
| `means_table` の型と 1 行の JSON | 一覧表の型と 1 行の JSON（1/4） | `measure/crates/detect/src/means_table.rs` の単体試験 |
| 台帳と読み出し | 測定ごとの台帳と適用範囲の読み出し（2/4） | 同じファイルの単体試験 |
| 期待との照らし | 期待との照らしとコマンドと境界の入力の試験（3/4） | 同じファイルの単体試験 |
| 連鎖の試験 | 同上 | `measure/crates/detect/tests/means_table.rs` |
| `detect-means-table` | 同上 | `measure/crates/detect/tests/detect_means_table_cmd.rs` |

| # | 確かめる項目 | 方法 | 結果 |
| - | ------------ | ---- | ---- |
| 1 | 一覧表の型と JSON の試験が通る | `cargo test --manifest-path measure/Cargo.toml --locked -p measure-detect --lib means_table` | 30 passed; 0 failed; 0 ignored |
| 2 | 台帳と読み出しの試験が通る | (1) と同じ実行の一部 | `columns_in_splits_kinds_in_column_order`・`columns_in_ignores_other_routes`・`ledger_new_is_empty`・`ledger_push_keeps_order`・`ledger_rejects_duplicate_id_and_keeps_state`・`ledger_applied_columns_is_union`・`ledger_render_json_empty`・`ledger_render_json_two_tables`・`duplicate_measurement_display_is_fixed` がいずれも `ok` |
| 3 | 期待との照らしの試験が通る | (1) と同じ実行の一部 | `check_matches_all_four_kinds`・`check_reports_kind_mismatch`・`check_not_run_reason_cases`・`check_rejects_duplicate_expectation`・`check_empty_unlisted_and_order`・`expectation_new_rejects_bad_reason` がいずれも `ok` |
| 4 | 連鎖の試験とコマンドの試験が通り、合成の引数の出力が得られる | 同じ形に `--test means_table`、`--test detect_means_table_cmd`、`cargo run --manifest-path measure/Cargo.toml --locked -p measure-detect --bin detect-means-table -- --id m-a --cell metal:d1:applied:2 --cell vulkan:d2:not-applicable --cell cuda:d6:not-run:r-x:3 --cell interop:reach:not-applied` | `--test means_table` は 5 passed、`--test detect_means_table_cmd` は 9 passed（いずれも 0 failed; 0 ignored）。出力は 1 行の JSON で、`"id":"m-a"`、セル 40 個、`state` は `applied` 1・`not-applicable` 1・`not-run` 1・`not-applied` 37、終了コード 0 |
| 5 | 既存の module・試験が変わっていない | 1/4〜3/4 の各 squash で `git diff --name-only <squash>^ <squash> -- <classify・rate・route・harmless・false_positive・aggregate・report の各 .rs と tests の counting・aggregation・detect_bounds_cmd・detect_aggregate_cmd>` | 3 件の squash とも差のファイルは 0 |
| 6 | 依存 0・unsafe 0・lock の差が無い | `measure/crates/detect/Cargo.toml` の依存の欄、`grep -rc unsafe measure/crates/detect`、`make deps-check`、1/4〜3/4 の各 squash の `git diff --name-only <squash>^ <squash> -- measure/Cargo.toml measure/Cargo.lock measure/deps-approved.toml Cargo.toml Cargo.lock deps-approved.toml` | `[dependencies]` は空で `[dev-dependencies]` なし。`unsafe` の件数はすべてのファイルで 0。`make deps-check` の終了コードは 0。3 件の squash とも差のファイルは 0 |
| 7 | ファイル・環境変数を使わない | `grep -rn 'env::var\|std::env\|std::fs' measure/crates/detect/src/means_table.rs`、`grep -n 'std::env' measure/crates/detect/src/bin/detect-means-table.rs` | 前者は 0 件。後者のヒットは 177 行目の `std::env::args_os()` の 1 件 |
| 8 | CI で流れる場所 | `make measure-verify`（CI の `deny` ジョブが呼ぶ）、`gh run view 49039618884 --json conclusion,headSha` | `measure-detect` の lib 164 passed、`tests/means_table.rs` 5 passed、`tests/detect_means_table_cmd.rs` 9 passed（いずれも 0 failed; 0 ignored）。終了コードは 0。main の push の CI の run `49039618884` は commit `020eeab2` で `conclusion` が `success` |

### 1/4〜3/4 の対応

| 段 | PR | commit |
| -- | -- | ------ |
| 1/4 | #22217 | `75482b60` |
| 2/4 | #22218 | `c173cf23` |
| 3/4 | #22219 | `020eeab2` |

### 再実行の契機

- `measure/crates/detect/src/` の各ファイルまたは `measure/crates/detect/tests/` を変えたとき
- `measure/Cargo.toml` または `measure/Cargo.lock` を変えたとき

確かめた base は `020eeab2`、`docs/spec` の gitlink は `48cbc93f`。
完了の条件の正は private spec 側の記録に従う（ポインタのみ。`docs/spec/05-tasks.md` の TASK-1084）。
