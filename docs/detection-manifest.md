# 変異体の一覧（TASK-1085）の所在と現状の事実

変異体の一覧の現状について、本リポのコードと公開テストから説明できる事実を記録する。
記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-1085。ポインタのみ）。spec の本文・値・規則は転記しない（[spec-confidentiality](../.claude/rules/spec-confidentiality.md)）。

親 Issue は #1454。

## 一覧の型と JSON の書き出し・読み込み（1/6）

### 所在

| 物 | パス |
| -- | ---- |
| 一覧・要素・列挙・エラーの型、検査、読み込み、書き出し | `measure/crates/detect/src/manifest.rs` |

この module はファイル・環境変数・時計を使わない。JSON の読み込みは `measure-perf` の `jsonread` を使う（外部 crate は使わない）。
`route::Route`・`means_table` の経路の型とは別の独立した型を持つ。

### 型

| 型 | 値と JSON の識別子（`ALL` は宣言の順） |
| -- | -------------------------------------- |
| `ManifestRoute`（`ALL`・`as_str`・`from_str_id`） | `metal`・`vulkan`・`cuda`・`interop` |
| `Classification`（`ALL`・`as_str`・`from_str_id`） | `valid`・`unknown`・`equivalent`・`harmless` |
| `DeviationKind`（`as_str`・`from_str_id`） | `rebuilt-after-freeze` |

### 一覧の JSON のキー

JSON は object 1 つで、キーは次の 7 つ。未知のキーも欠けたキーも誤りになる。

| キー | 型・形 |
| ---- | ------ |
| `schema` | 文字列。`[A-Za-z0-9._-]` の 1〜64 字 |
| `inherited_from` | `null` または `schema` と同じ形の文字列 |
| `target_commit` | 小文字 16 進 40 字 |
| `files` | 配列。要素は `{"path","sha256"}`。`path` は `[A-Za-z0-9._/-]` の 1〜200 字で先頭が `/` でなく `..` の要素を含まない。`sha256` は小文字 16 進 64 字。`path` は重複しない |
| `addendum_ref` | `null` または `schema` と同じ形の文字列 |
| `observations` | 配列。要素は `[A-Za-z0-9_-]` の 1〜32 字の文字列。重複しない |
| `entries` | 配列。要素は下の表の object。`id` は重複しない |

`entries` の要素のキー（過不足があれば誤り）。

| キー | 型・形 |
| ---- | ------ |
| `id` | `[A-Za-z0-9_-]` の 1〜32 字 |
| `class` | `id` と同じ形 |
| `route` | `metal`・`vulkan`・`cuda`・`interop` |
| `feature` | `id` と同じ形 |
| `classification` | `valid`・`unknown`・`equivalent`・`harmless` |
| `diff_sha256` | 小文字 16 進 64 字 |
| `detail_sha256` | 小文字 16 進 64 字 |
| `review_recorded` | `true` または `false` |
| `deviation` | `null` または `rebuilt-after-freeze` |

### 正規の形

`Manifest::render_json` は `validate` の後に次の形で書き出す。

- キーの順は上の表の順
- `files` は `path`、`observations` は文字列、`entries` は `id` の昇順（バイト順）
- 1 行で、空白と末尾の改行を含まない
- 文字列は検査を通った形だけなのでエスケープしない
- `self` は変えない

`parse` はキーの順・要素の順を問わず受け、書き出すと正規の形になる。

### `Err` になる入力

`parse` は `jsonread` の後に各 object で次の順に見る。未知のキーを欠けたキーより先に見て、欠けたキーは表の順に見る。最後に `validate` を通す。

| `ManifestError` | 当たる入力 |
| --------------- | ---------- |
| `InvalidJson` | `jsonread` のどの失敗でも（8 MiB 超え・深すぎる入れ子・非 ASCII・重複キー・空・末尾の余り） |
| `NotObject` | 頭が object でない |
| `UnknownField` | 頭・`files` の要素・`entries` の要素に未知のキーがある |
| `MissingField(キー)` | 欠けたキー |
| `WrongType(キー)` | 型が違う（文字列の欄・`null` を許す欄・`review_recorded`・配列の欄・`observations` の要素・`files`/`entries` の要素が object でない） |
| `InvalidValue(欄)` | 形が違う欄、未知の `route`・`classification`・`deviation` |
| `DuplicateEntryId`・`DuplicateFilePath`・`DuplicateObservation` | 重複 |

`validate` の順は、頭の欄（`schema`・`inherited_from`・`target_commit`・`addendum_ref`）、`files`（要素ごとに形、その後 `path` の重複）、`observations`（形、重複）、`entries`（入力の順に要素ごとに形、`id` の重複）で、最初の違反を返す。
`Display` は固定の英語で、入力の値を含めない（欄の名前だけを出す）。

### 確かめ方

```text
cargo test --manifest-path measure/Cargo.toml --locked -p measure-detect --lib manifest
make measure-verify
```

## 凍結の記録と一覧の SHA-256（2/6）

### 所在

| 物 | パス |
| -- | ---- |
| 実装と crate の中の試験 | `measure/crates/detect/src/freeze.rs` |

SHA-256 は `crates/core` の `hash::sha256_bytes`、JSON の読み込みは `measure-perf` の `jsonread` を使う。外部 crate は無い。

### 一覧の SHA-256

`manifest_digest` は `Manifest::render_json` の正規の形のバイト列の SHA-256 を、小文字 16 進 64 字で返す。入力の順序が違う一覧は同じ値になる。一覧が `validate` を通らないときは、その失敗を返す。

### 記録の JSON

`FreezeRecord::render_json` は形の検査の後に、次の順のキーで 1 行に書き出す。空白と末尾の改行を含まない。`parse` はキーの順を問わず受ける。

| キー | 形 |
| ---- | -- |
| `manifest_sha256` | 小文字 16 進 64 字 |
| `seed` | 呼び手が渡す `u64`（10 進の数） |
| `harness_sha256` | 小文字 16 進 64 字 |
| `frozen_on` | `YYYY-MM-DD` の形の文字列（月は 01〜12、日は 01〜31 の範囲だけを見る） |

### `Err` になる入力

| `FreezeError` | 当たる入力 |
| ------------- | ---------- |
| `InvalidJson` | `jsonread` のどの失敗でも。`seed` の先頭 0 も含む |
| `NotObject` | 頭が object でない |
| `UnknownField` | 未知のキーがある |
| `MissingField(キー)` | 欠けたキー（表の順に見る） |
| `WrongType(キー)` | 文字列の欄が文字列でない。`seed` が数でない |
| `InvalidValue(欄)` | 16 進・日付の形が違う。`seed` が `u64` に入らない（上限超え・負・小数・指数） |
| `Manifest(e)` | 一覧が `validate` を通らない |
| `DigestMismatch` | `verify` で一覧の SHA-256 が記録と違う |

検査の順:

- `parse`: JSON、object、未知のキー、欠けたキー、型、形。
- `freeze`: 一覧、`harness_sha256` の形、`frozen_on` の形。
- `verify`: 一覧、記録の形（`manifest_sha256`・`harness_sha256`・`frozen_on` の順）、SHA-256 の比べ。

`Display` は固定の英語で、入力の値を含めない（欄の名前だけを出す）。

### 確かめ方

```text
cargo test --manifest-path measure/Cargo.toml --locked -p measure-detect --lib freeze::
make measure-verify
```

## 凍結の後の改変の検出（3/6）

### 所在

| 物 | パス |
| -- | ---- |
| 2 つの一覧の差を種類別に返す関数・差の型と、crate の中の試験 | `measure/crates/detect/src/manifest_diff.rs` |

`manifest_diff::diff(old, new)` は 2 つの `Manifest` を比べて `Vec<Change>` を返す。ファイル・環境変数・時計を使わない。

### 差の種類

| `Change` | `kind_str` | 当たる条件 | `id()` |
| -------- | ---------- | ---------- | ------ |
| `HeaderChanged` | `header-changed` | `schema`・`inherited_from`・`target_commit`・`addendum_ref` の値、`files`・`observations` の中身のどれかが違う | `None` |
| `Added { id }` | `added` | `new` だけにある要素 | `Some(id)` |
| `Removed { id }` | `removed` | `old` だけにある要素 | `Some(id)` |
| `Replaced { id }` | `replaced` | 両方にある要素で `diff_sha256` か `detail_sha256` が違う | `Some(id)` |
| `Reclassified { id }` | `reclassified` | 両方にある要素で `classification` が違う | `Some(id)` |
| `Modified { id }` | `modified` | 両方にある要素で `class`・`route`・`feature`・`review_recorded`・`deviation` のどれかが違う | `Some(id)` |

### 出力の順序

- `HeaderChanged` は違いがあれば先頭に 1 件だけ出す。
- 続けて要素を `id` の昇順（バイト順）で並べる。同じ `id` の中は `Replaced`・`Reclassified`・`Modified` の順。
- `entries`・`files`・`observations` の並び順の違いだけでは何も出さない。差が無ければ空。

### `Err` になる入力

`old`、`new` の順に `Manifest::validate` を当て、最初の失敗（`ManifestError`）を返す。

### `verify` との関係

`freeze::verify` は SHA-256 の比べで改変の有無を返し、`diff` は 2 つの一覧から改変の種類を返す。試験では同じ改変に両方を当てている。

### 確かめ方

```text
cargo test --manifest-path measure/Cargo.toml --locked -p measure-detect --lib manifest_diff::
make measure-verify
```

## 件数と内訳・審査の記録・対象外の記録の検査（4/6）

### 所在

| 物 | パス |
| -- | ---- |
| 一覧を期待と照らす関数・期待と違反の型と、crate の中の試験 | `measure/crates/detect/src/manifest_check.rs` |

`manifest_check::check(m, expected, expected_total)` は `Manifest` を期待と照らして `Vec<Violation>` を返す。ファイル・環境変数・時計を使わない。

### 期待の渡し方

- 期待は `&[ExpectedCount]`（経路・分類・件数）と `Option<u64>`（全体の件数）の引数で受ける。本 crate は期待の値を持たない。
- `ManifestRoute::ALL` と `Classification::ALL` の 16 組を見る。期待に無い組は 0 件として照らす。
- `expected_total` が `None` のとき全体の件数は照らさない。

### 違反の種類

| `Violation` | `kind_str` | 当たる条件 |
| ----------- | ---------- | ---------- |
| `CountMismatch { route, classification, expected, actual }` | `count-mismatch` | 経路と分類の組の件数が期待と違う |
| `TotalMismatch { expected, actual }` | `total-mismatch` | `entries` の件数が `expected_total` と違う |
| `HarmlessNotReviewed { id }` | `harmless-not-reviewed` | 分類が `harmless` の要素の `review_recorded` が `false` |
| `ObservationInEntries { id }` | `observation-in-entries` | `observations` の ID が `entries` の `id` にもある |

### 出力の順序

`CountMismatch`（経路・分類の宣言の順）、`TotalMismatch`、`HarmlessNotReviewed`（`id` の昇順）、`ObservationInEntries`（`id` の昇順）の順。違反が無ければ空。

### `Err` になる入力

- `Manifest::validate` の失敗は、その `ManifestError`（最初に判定する）。
- 同じ経路と分類の組の期待が 2 つ以上あると `ManifestError::DuplicateExpectation`。
- 件数の計算があふれると `ManifestError::Overflow`。

`Display` は固定の英語で、入力の値を含めない。

### 確かめ方

```text
cargo test --manifest-path measure/Cargo.toml --locked -p measure-detect --lib manifest_check::
make measure-verify
```
