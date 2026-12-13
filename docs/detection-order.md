# 順序の記録（TASK-1087）の所在と現状の事実

順序の記録の現状について、本リポのコードと公開テストから説明できる事実を記録する。
記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-1087。ポインタのみ）。spec の本文・値・規則は転記しない（[spec-confidentiality](../.claude/rules/spec-confidentiality.md)）。

親 Issue は #1456。

## 順序の記録の型と JSON の書き出し・読み込み（1/6）

### 所在

| 物 | パス |
| -- | ---- |
| 段・記録・エラーの型、検査、読み込み、書き出し | `measure/crates/detect/src/order_record.rs` |

この module はファイル・環境変数・時計を使わない。JSON の読み込みは `measure-perf` の `jsonread` を使う（外部 crate は使わない）。

### 型

| 型 | 値と JSON の識別子（`ALL` は宣言の順） |
| -- | -------------------------------------- |
| `Stage`（`ALL`・`as_str`・`from_str_id`） | `target-copy`・`harness-freeze`・`mutant-creation`・`review`・`manifest-freeze`・`run-start` |

構造体は `StageRecord`（`stage`・`on`・`sha256`・`after_sha256: Option<String>`）と `OrderRecord`（`schema`・`stages`）。

### 記録の JSON のキー

JSON は object 1 つで、どの object も過不足のあるキーは誤りになる。

| object | キー |
| ------ | ---- |
| 頭 | `schema`（`[A-Za-z0-9._-]` の 1〜64 字）・`stages`（配列。空でもよい） |
| `stages` の要素 | `stage`（上の識別子）・`on`（`YYYY-MM-DD` の形の文字列。月 01〜12・日 01〜31 の範囲だけ見る）・`sha256`（小文字 16 進 64 字）・`after_sha256`（`null` か小文字 16 進 64 字） |

`after_sha256` が `null` かどうかは `parse`・`validate` では見ない。

### 正規の形

`OrderRecord::render_json` は `validate` の後に書き出す。`stages` は `Stage::ALL` の順、キーは上の表の順。1 行で空白と末尾の改行は無く、文字列はエスケープしない（検査済みの形だけを書く）。`self` は変えない。
`parse` はキーの順・要素の順・空白を問わず、同じ内容なら同じ正規の形になる。

### `Err` になる入力

`OrderError` の `Display` は固定の英語で、入力の値を含まない（欄の名前だけ）。

| 値 | 当たる入力 |
| -- | ---------- |
| `InvalidJson` | JSON として読めない（空・末尾の余り・非 ASCII・重複キー・構文の誤り） |
| `NotObject` | 頭が object でない |
| `UnknownField` | 未知のキー。欠けたキーより先に見る |
| `MissingField(キー)` | 欠けたキー |
| `WrongType(キー)` | 型が違う |
| `InvalidValue(キー)` | 形・長さ・文字・未知の `stage` |
| `DuplicateStage` | `stages` の `stage` の重複 |

`validate` は `schema`、`stages` の全要素の形（入力の順に `on`・`sha256`・`after_sha256`）、`stage` の重複の順に見て最初の違反を返す。`parse` は読んだ後に `validate` を通す。

### 確かめ方

```text
cargo test --manifest-path measure/Cargo.toml --locked -p measure-detect --lib order_record
make measure-verify
```

## 順序の検査（2/6）

### 所在

| 物 | パス |
| -- | ---- |
| 違反の型 `OrderFinding` と検査 `check_order` | `measure/crates/detect/src/order_check.rs` |

`check_order(record, m, freeze)` は順序の記録・一覧（`Manifest`）・凍結の記録（`FreezeRecord`）を受けて、違反の列を返す。違反が無ければ空。ファイル・環境変数・時計を使わない。`on` は文字列の比べだけで扱う。

### 違反

`kind_str` の識別子の順に並べる。種類の中は `Stage::ALL` の順で、`rebuilt-after-freeze` だけは `id` の昇順。

| `kind_str` | 当たる条件 | 識別子 |
| ---------- | ---------- | ------ |
| `stage-missing` | 記録に無い段 | `stage()` |
| `date-reversed` | 直前に記録のある段より `on` が小さい段（同じ値は当たらない） | `stage()` |
| `chain-broken` | `target-copy` は `after_sha256` が `null` でない。ほかの段は `after_sha256` が 1 つ前の段の `sha256` と等しくない（`null` も当たる。1 つ前の段が無ければ見ない） | `stage()` |
| `harness-digest-mismatch` | `harness-freeze` の `sha256` が凍結の記録の `harness_sha256` と違う（段が無ければ見ない） | なし |
| `manifest-digest-mismatch` | `manifest_digest(一覧)` が凍結の記録の `manifest_sha256` と違う、または `manifest-freeze` の `sha256` が違う（どちらでも 1 件） | なし |
| `freeze-date-mismatch` | `manifest-freeze` の `on` が凍結の記録の `frozen_on` と違う（段が無ければ見ない） | なし |
| `rebuilt-after-freeze` | 一覧の要素の `deviation` が `Some` | `id()` |

### `Err` になる入力

検査は次の順に行い、最初の失敗を返す。違反の列にはしない。

| 値 | 当たる入力 |
| -- | ---------- |
| `OrderError::Manifest` | 一覧が `validate` に失敗する・`manifest_digest` が失敗する |
| `OrderError::Freeze` | 凍結の記録の形が誤り（`FreezeRecord::render_json` が失敗する） |
| `OrderError` のほかの値 | 順序の記録が `validate` に失敗する |

`Display` は `manifest: …`・`freeze: …` の形で、入力の値を含まない。

### 確かめ方

```text
cargo test --manifest-path measure/Cargo.toml --locked -p measure-detect --lib order_check
make measure-verify
```
