# 審査の確認の記録（TASK-1086）の所在と現状の事実

審査の確認の記録の現状について、本リポのコードと公開テストから説明できる事実を記録する。
記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-1086。ポインタのみ）。spec の本文・値・規則は転記しない（[spec-confidentiality](../.claude/rules/spec-confidentiality.md)）。

親 Issue は #1455。

## 審査の確認の記録の型と JSON の書き出し・読み込み（1/4）

### 所在

| 物 | パス |
| -- | ---- |
| 記録・要素・列挙・エラーの型、検査、読み込み、書き出し | `measure/crates/detect/src/review_record.rs` |

この module はファイル・環境変数・時計を使わない。JSON の読み込みは `measure-perf` の `jsonread` を使う（外部 crate は使わない）。

### 型

| 型 | 値と JSON の識別子（`ALL` は宣言の順） |
| -- | -------------------------------------- |
| `ProhibitedKind`（`ALL`・`as_str`・`from_str_id`） | `out-of-allocation`・`non-terminating-loop`・`divergent-barrier`・`over-limit-allocation` |
| `Presence`（`ALL`・`as_str`・`from_str_id`） | `absent`・`present` |
| `Label`（`ALL`・`as_str`・`from_str_id`） | `fact`・`conjecture` |

構造体は `Checks`（4 種類の `Presence`。`get(kind)` で引く）・`Bounds`（`alloc_bytes`・`max_end_bytes`）・`ReviewEntry`（`id`・`checks`・`timeout_secs`・`bounds: Option<Bounds>`）・`Note`（`id`・`label`・`detail_sha256`）・`ReviewRecord`（`schema`・`entries`・`notes`）。

### 記録の JSON のキー

JSON は object 1 つで、どの object も過不足のあるキーは誤りになる。

| object | キー |
| ------ | ---- |
| 頭 | `schema`（`[A-Za-z0-9._-]` の 1〜64 字）・`entries`（配列）・`notes`（配列。空でもよい） |
| `entries` の要素 | `id`（`[A-Za-z0-9_-]` の 1〜32 字）・`checks`・`timeout_secs`（符号・小数・指数のない `u64`）・`bounds`（`null` か下の object） |
| `checks` | `ProhibitedKind` の 4 つの識別子。値は `absent` か `present` |
| `bounds` | `alloc_bytes`・`max_end_bytes`（どちらも `u64`） |
| `notes` の要素 | `id`（`entries` の `id` と同じ形）・`label`（`fact` か `conjecture`）・`detail_sha256`（小文字 16 進 64 字） |

### 正規の形

`ReviewRecord::render_json` は `validate` の後に書き出す。`entries`・`notes` は `id` の昇順（バイト順）、キーは上の表の順（`checks` は `ProhibitedKind::ALL` の順）。1 行で空白と末尾の改行は無く、文字列はエスケープしない（検査済みの形だけを書く）。`self` は変えない。
`parse` はキーの順・要素の順・空白を問わず、同じ内容なら同じ正規の形になる。

### `Err` になる入力

`ReviewError` の `Display` は固定の英語で、入力の値を含まない（欄の名前だけ）。

| 値 | 当たる入力 |
| -- | ---------- |
| `InvalidJson` | JSON として読めない（空・末尾の余り・非 ASCII・重複キー・構文の誤り・先頭 0 の数） |
| `NotObject` | 頭が object でない |
| `UnknownField` | 未知のキー。欠けたキーより先に見る |
| `MissingField(キー)` | 欠けたキー |
| `WrongType(キー)` | 型が違う。親の配列の型を子の要素より先に見る |
| `InvalidValue(キー)` | 形・長さ・文字・未知の列挙値・`u64` に入らない数 |
| `DuplicateEntryId` / `DuplicateNoteId` | `entries` / `notes` の `id` の重複 |

`validate` は `schema`、`entries`（要素ごとに `id` の形、続けて重複）、`notes`（要素ごとに `id`・`detail_sha256` の形、続けて重複）の順に見て最初の違反を返す。`parse` は読んだ後に `validate` を通す。

### 確かめ方

```text
cargo test --manifest-path measure/Cargo.toml --locked -p measure-detect --lib review_record
make measure-verify
```
