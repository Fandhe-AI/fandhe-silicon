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

## 4 種類・割り当ての内側・打ち切りの秒数・推測の記録の検査（2/4）

### 所在

| 項目 | 内容 |
| ---- | ---- |
| 置き場 | `measure/crates/detect/src/review_check.rs` |
| 入口 | `review_check::check(&Manifest, &ReviewRecord, &CheckOptions)` が違反の列を返す |
| 性質 | 純粋関数。ファイル・環境変数・時計を使わない |

`bounded_class`（`bounds` を持つべき要素の一覧の `class`）と `required_notes`（`conjecture` で在るべき注記の `id`）は呼び手が `CheckOptions` で渡す。module は識別子の値を持たない。

### 違反（返す順）

| 順 | `kind_str` | 当たる条件 |
| -- | ---------- | ---------- |
| 1 | `missing-review` | 一覧にあり、記録の `entries` に無い |
| 2 | `unknown-review` | 記録にあり、一覧に無い |
| 3 | `prohibited-kind` | 4 種類の確認が `present`（種類ごとに 1 件） |
| 4 | `timeout-out-of-guard` | `timeout_secs` が 0 か `RUN_TIMEOUT_GUARD_SECS`（300）を超える |
| 5 | `bounds-missing` | 一覧の `class` が `bounded_class` で、`bounds` が無い |
| 6 | `bounds-unexpected` | 一覧の `class` が `bounded_class` でなく、`bounds` がある |
| 7 | `outside-allocation` | `max_end_bytes` が `alloc_bytes` を超える |
| 8 | `note-missing` | `required_notes` の注記が `notes` に無い |
| 9 | `note-not-conjecture` | `required_notes` の注記の区別が `conjecture` でない |

3・4・7 は記録の全要素に、5・6 は一覧と記録の両方にある要素に当てる。分類は問わない。

### 順序

種類の順に並べ、種類の中は `id` の昇順。`prohibited-kind` は要素ごとに `ProhibitedKind::ALL` の順。`required_notes` は入力の順によらず昇順で返す。

### `Err` になる入力

検査は次の順に見て、最初の失敗を返す。

| 順 | 値 | 当たる入力 |
| -- | -- | ---------- |
| 1 | `Manifest(..)` | 一覧の `validate` の失敗 |
| 2 | 記録の `validate` の失敗 | 1/4 の節の表のとおり |
| 3 | `InvalidValue("bounded_class")` | `[A-Za-z0-9_-]` の 1〜32 字でない |
| 4 | `InvalidValue("required_notes")` | 要素が同じ形でない |
| 5 | `DuplicateRequiredNote` | `required_notes` の重複 |

`Display` は固定の英語で、入力の値を含まない。

### 確かめ方

```text
cargo test --manifest-path measure/Cargo.toml --locked -p measure-detect --lib review_check
make measure-verify
```

## 検査のコマンドと合成の記入例と見本の変異体の試験（3/4）

### 所在

| 物 | パス |
| -- | ---- |
| コマンド `detect-review` | `measure/crates/detect/src/bin/detect-review.rs` |
| 公開のパスだけで見本を突き合わせる試験 | `measure/crates/detect/tests/review_samples.rs` |
| コマンドを起動して出力と終了コードを見る試験 | `measure/crates/detect/tests/detect_review_cmd.rs` |
| 合成の記録の記入例（`docs/detection-manifest.example.json` の 6 要素に 1 件ずつ） | `docs/detection-review.example.json` |

### 使い方

```text
detect-review check <manifest> <review> --bounded-class <id> [--require-note <id>]...
```

- `--bounded-class` は必須で 1 回だけ。`--require-note` は 0 回以上で、同じ値の重複は誤用。どちらの値も `[A-Za-z0-9_-]` の 1〜32 字。
- ファイルは通常のファイルで、大きさが `measure_perf::jsonread::MAX_BYTES` 以下のものだけ読む。書き込みはしない。
- 引数の `<id>` は `review_check::check` の `CheckOptions` にそのまま渡す。

### 判定の順

1. 引数の形。違えば終了コード 2。
2. 2 つのファイルの読み込み（位置引数の順）。読めなければ終了コード 2。
3. 一覧・記録の読み込みと `review_check::check`。違反は終了コード 1。

### 出力の行と終了コード

| 場合 | 出力 | 終了コード |
| ---- | ---- | ---------- |
| 違反が無い | 標準出力に `ok entries=<一覧の要素数>` | 0 |
| 検査の違反 | 標準エラーに 1 件 1 行 `violation: <kind> <id>`（`prohibited-kind` は `violation: prohibited-kind <id> <kind>`）。順は 2/4 の節のとおり | 1 |
| 一覧・記録の形の違反 | 標準エラーに `error: <Display>` | 1 |
| `--help`・`-h` | 標準出力に使い方 | 0 |
| 誤用・読めないファイル・Unicode でない引数 | 標準エラーに `error: arg <n>: <固定の文言>` | 2 |

標準エラーにパスと入力の値は出さない（`violation:` の行の ID を除く）。

### 記入例

`docs/detection-review.example.json` は `m-01`〜`m-06` の全件を持つ。4 種類の確認は全部 `absent`、`timeout_secs` は 60。`cls-a` の `m-01`・`m-02` だけ `bounds` を持ち（`m-01` は `max_end_bytes` が `alloc_bytes` と等しい）、ほかは `null`。`notes` は `note-a`（`conjecture`）が 1 件。
次の引数で通る。

```text
detect-review check docs/detection-manifest.example.json docs/detection-review.example.json --bounded-class cls-a --require-note note-a
```

### 試験

| ファイル | 試験 | 入力と期待 |
| -------- | ---- | ---------- |
| `review_samples.rs` | `each_prohibited_kind_is_rejected` | 4 種類を 1 つずつ `present` にすると `ProhibitedKind` だけ |
| 同 | `access_inside_allocation_passes` | `max_end_bytes` が `alloc_bytes` 以内（等しい場合を含む）で違反が空 |
| 同 | `access_outside_allocation_is_rejected` | `max_end_bytes` が 1 超えると `OutsideAllocation` だけ |
| 同 | `timeout_boundary` | 0・301 は `TimeoutOutOfGuard`、1・300 は空 |
| 同 | `every_manifest_entry_needs_a_review` | 記録から 1 件外すと `MissingReview` だけ |
| 同 | `conjecture_note_stated_as_fact_is_rejected` | `fact` にすると `NoteNotConjecture` だけ |
| 同 | `entry_added_after_freeze_is_rejected` | 凍結の後に要素を足すと `DigestMismatch`・`Change::Added`・`MissingReview`。割り当ての外の記録を足すと `ProhibitedKind` と `OutsideAllocation` |
| 同 | `example_pair_passes` | 記入例の 2 ファイルで違反が空 |
| `detect_review_cmd.rs` | `success_outputs` | `ok entries=6` の完全一致と `--help`・`-h` |
| 同 | `prohibited_kinds_are_exit_one`・`other_violations_are_exit_one`・`violations_are_listed_in_order`・`malformed_contents_are_exit_one` | 終了コード 1 と各行 |
| 同 | `argument_misuse_is_exit_two` | 引数の誤り 18 通り |
| 同 | `misuse_wins_over_content_errors` | 引数の誤りと中身の違反が同時なら 2 |
| 同 | `unreadable_inputs_are_exit_two_without_path` | 存在しないパス・ディレクトリを両方の位置で。標準エラーにパスが無い |
| 同 | `size_limit_boundary` | `MAX_BYTES` ちょうどは 1、1 バイト超は 2 |
| 同 | `non_unicode_arguments_are_exit_two` | Unix で位置ごとに 2 |

### 確かめ方

```text
cargo test --manifest-path measure/Cargo.toml --locked -p measure-detect --test review_samples
cargo test --manifest-path measure/Cargo.toml --locked -p measure-detect --test detect_review_cmd
cargo run --manifest-path measure/Cargo.toml --locked -p measure-detect --bin detect-review -- check docs/detection-manifest.example.json docs/detection-review.example.json --bounded-class cls-a --require-note note-a
make measure-verify
```

## 完了の条件の確かめ（4/4）

本リポで観測できるコマンドの出力だけを記録する（`docs/spec/05-tasks.md` の TASK-1086）。コマンドは `measure/` の別 workspace をリポジトリのルートから流した。

| # | 確かめる項目 | 方法 | 結果 |
| - | ------------ | ---- | ---- |
| 1 | 記録の型と JSON の試験が通る | `cargo test --manifest-path measure/Cargo.toml --locked -p measure-detect --lib review_record` | 12 passed、0 failed、0 ignored。終了コード 0 |
| 2 | 検査の試験が通る | 同じ形に `--lib review_check` | 16 passed、0 failed、0 ignored。終了コード 0 |
| 3 | 4 種類の見本の拒否と割り当ての内側の通過・凍結の後の追加の拒否の試験が通る | 同じ形に `--test review_samples` | 8 passed、0 failed、0 ignored。終了コード 0 |
| 4 | コマンドの試験が通り、記入例が通る | 同じ形に `--test detect_review_cmd`。さらに `detect-review check docs/detection-manifest.example.json docs/detection-review.example.json --bounded-class cls-a --require-note note-a` | `detect_review_cmd` は 10 passed、0 failed、0 ignored。終了コード 0。`check` は標準出力 `ok entries=6`・終了コード 0 |
| 5 | 実物の値が公開側に無い | `grep -rn 'bounded_class\|required_notes' measure/crates/detect/src` と `grep -rn 'const .*\(CLASS\|NOTE\)' measure/crates/detect/src/review_check.rs` | 前者は `src/review_check.rs`（型の欄・入力の検査・規則の判定・試験）と `src/bin/detect-review.rs`（引数の読みと受け渡し）に当たる。後者は 0 件 |
| 6 | 外部依存 0・unsafe 0・path 依存 2 件 | `measure/crates/detect/Cargo.toml` の `[dependencies]`、`grep -rc unsafe measure/crates/detect`、`make deps-check`、1/4〜3/4 の各 commit の `<commit>^` との差 | `[dependencies]` は `fandhe-silicon-core`（`../../../crates/core`）と `measure-perf`（`../perf`）の path 依存 2 件だけ。`unsafe` は全ファイルで 0。`make deps-check` は終了コード 0。各 commit の `measure/Cargo.toml`・`measure/Cargo.lock`・`measure/deps-approved.toml`・`measure/crates/detect/Cargo.toml`・ルートの `Cargo.toml`・`Cargo.lock`・`deps-approved.toml` の差は空 |
| 7 | CI で流れる場所 | `make measure-verify`（CI の `deny` ジョブが呼ぶ）。main の push の CI の run `49088644509`（`gh run view`） | `make measure-verify` は終了コード 0。`measure-detect` は lib が 250 passed、`review_samples` が 8 passed、`detect_review_cmd` が 10 passed（いずれも 0 failed、0 ignored）。run `49088644509` は `conclusion` が `success`、`headSha` が `6eaf414eda241107eaf56845d0a401a73d124c2a`（3/4 の commit） |

### 1/4〜3/4 の対応

| 段 | PR | commit |
| -- | -- | ------ |
| 1/4 | #22236 | `7af5a6c9` |
| 2/4 | #22237 | `b1c96128` |
| 3/4 | #22238 | `6eaf414e` |

### 再実行の契機

- `measure/crates/detect/src/` か `measure/crates/detect/tests/` を変えたとき
- `measure/Cargo.toml` か `measure/Cargo.lock` を変えたとき
- 記入例（`docs/detection-manifest.example.json`・`docs/detection-review.example.json`）を変えたとき

確かめた base は `6eaf414e`、`docs/spec` の gitlink は `65d7c1eb`。
完了の条件の正は private spec 側の記録に従う（ポインタのみ。`docs/spec/05-tasks.md` の TASK-1086）。
