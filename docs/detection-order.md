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

## 作業の場の記録・規則の型と見てはいけない物の混入の検査（3/6）

### 所在

| 物 | パス |
| -- | ---- |
| 役割・記録・規則・違反・エラーの型、検査、読み込み、書き出し | `measure/crates/detect/src/view_check.rs` |

この module はファイル・環境変数・時計を使わない。JSON の読み込みは `measure-perf` の `jsonread` を使う（外部 crate は使わない）。規則の値は呼び手が引数で渡し、module は禁止・許可の値を持たない。

### 型

| 型 | 内容 |
| -- | ---- |
| `Role`（`ALL`・`as_str`・`from_str_id`） | `maker`・`reviewer` |
| `ViewFile` | `path`・`sha256` |
| `ViewRecord` | `schema`・`role`・`files` |
| `ViewRules` | `schema`・`forbidden_prefixes`・`forbidden_sha256`・`allowed_sha256` |
| `ViewFinding`（`kind_str`・`index`） | 違反。下の表 |
| `ViewError` | 読み込み・検査の失敗。`Display` は固定の英語で入力の値を含まない |

読み込みは `parse_record`・`parse_rules`、書き出しは `ViewRecord::render_json`・`ViewRules::render_json`。どちらも `validate` を通す。

### 記録の JSON のキー

過不足は拒む。

| キー | 形 |
| ---- | -- |
| `schema` | `[A-Za-z0-9._-]` の 1〜64 字 |
| `role` | `maker` か `reviewer` |
| `files` | 配列（空でもよい）。要素は `path` と `sha256` のオブジェクト |

`files` の要素の `path` は `[A-Za-z0-9._/-]` の 1〜200 字で、先頭が `/` でなく、`.`・`..`・空の要素（`a//b`・末尾の `/`）を含まない。`sha256` は小文字 16 進 64 字。`path` の重複は誤り。

### 規則の JSON のキー

過不足は拒む。

| キー | 形 |
| ---- | -- |
| `schema` | 記録と同じ |
| `forbidden_prefixes` | 配列（空でもよい）。要素は `path` と同じ形 |
| `forbidden_sha256` | 配列（空でもよい）。要素は小文字 16 進 64 字 |
| `allowed_sha256` | 配列（空でもよい）。要素は小文字 16 進 64 字 |

各配列の要素の重複は誤り。

### 正規の形

キーの順は上の表の順。記録の `files` は `path` の昇順、規則の各配列は昇順。1 行・空白なし・末尾の改行なし。読み込みはキーの順・要素の順・空白を問わず、書き出しで正規の形になる。

### 検査の規則

`check_view(record, rules)` は記録と規則を `validate` した後、役割ごとに見る。

| `role` | 見るもの | `Err(EmptyRules)` になる規則 |
| ------ | -------- | ---------------------------- |
| `maker` | `forbidden_prefixes`・`forbidden_sha256`（`allowed_sha256` は見ない） | 2 つの配列がどちらも空 |
| `reviewer` | `allowed_sha256`（禁止の 2 配列は見ない） | `allowed_sha256` が空 |

接頭辞は、`path` が接頭辞と等しいか、接頭辞 + `/` で始まるときに当たる（`forbidden-x/…` は `forbidden` に当たらない。`.`・空の要素・末尾の `/` を含む `path` と接頭辞は形の検査で拒否する）。複数の接頭辞に当たっても 1 件。

### 違反

添字 `index` は、`files` を `path` の昇順に並べた位置（0 始まり）。違反は添字の昇順で、同じ添字の中は表の順。

| `kind_str` | 当たる条件 | 識別子 |
| ---------- | ---------- | ------ |
| `forbidden-path` | `maker` で `path` が禁止の接頭辞に当たる | `index()` |
| `forbidden-hash` | `maker` で `sha256` が `forbidden_sha256` にある（名前を変えた複製も当たる） | `index()` |
| `not-allowed` | `reviewer` で `sha256` が `allowed_sha256` に無い | `index()` |

### `Err` になる入力

読み込み・`validate` は最初の違反を返す。検査の順は、記録は `schema` → `files` の各要素（`path` → `sha256`）→ `path` の重複、規則は `schema` → `forbidden_prefixes` → `forbidden_sha256` → `allowed_sha256` → 各配列の重複。`check_view` は `validate` の失敗を `EmptyRules` より先に返す。

| 値 | 当たる入力 |
| -- | ---------- |
| `InvalidJson` | JSON として読めない（空・末尾の余り・非 ASCII・重複キー） |
| `NotObject` | 頭が object でない |
| `MissingField` | 必須のキーが無い |
| `UnknownField` | 未知のキーがある |
| `WrongType` | 型が違う（配列の要素が文字列でないもの、`files` の要素が object でないものを含む） |
| `InvalidValue` | 形が違う・`role` が未知 |
| `DuplicatePath` | `files` の `path` が重複している |
| `DuplicateRule` | 規則の配列の要素が重複している |
| `EmptyRules` | 上の検査の規則の表の入力 |

### 確かめ方

```text
cargo test --manifest-path measure/Cargo.toml --locked -p measure-detect --lib view_check
make measure-verify
```

## 検査のコマンドと合成の記入例（4/6）

### 所在

| 物 | 場所 |
| -- | ---- |
| コマンド `detect-order` | `measure/crates/detect/src/bin/detect-order.rs` |
| 順序の記録の記入例 | `docs/detection-order.example.json` |
| 作業の場の記録の記入例 | `docs/detection-view.example.json` |
| 規則の記入例 | `docs/detection-view-rules.example.json` |

記入例は合成の値だけで、正規の形の 1 行と末尾の改行。順序の記録の記入例は、`docs/detection-manifest.example.json` と `docs/detection-freeze.example.json` に照らす値で作ってある。

### 使い方

```text
detect-order order <manifest> <freeze> <order>
detect-order view <view> <rules>
```

- オプションは受けない（`-` で始まる引数は誤用）
- 読むのは通常のファイルで `MAX_BYTES` 以下のものだけ。ファイルは書かない
- `--help`・`-h` が単独で来たときは使い方を標準出力に出す

### 判定の順

引数の形、全ファイルの読み込み（位置引数の順）、各ファイルの形（位置の順）、検査の順。

### 出力の行と終了コード

| 場合 | 標準出力・標準エラー | 終了コード |
| ---- | -------------------- | ---------- |
| 違反なし（`order`） | 標準出力に `ok stages=<n>` | 0 |
| 違反なし（`view`） | 標準出力に `ok files=<n>` | 0 |
| 違反あり（`order`） | 標準エラーに 1 件 1 行 `finding: <kind>`。段があれば ` <stage>`、一覧の `id` があれば ` <id>` を足す | 1 |
| 違反あり（`view`） | 標準エラーに 1 件 1 行 `finding: <kind> file=<添字>` | 1 |
| 形の違反・検査の `Err` | 標準エラーに `error: <内容>` | 1 |
| 誤用（引数の形・読めないファイル・Unicode でない引数） | 標準エラーに `error: arg <n>: <文言>` と使い方 | 2 |

標準エラーにパスと入力の値は出さない（`finding:` の段・ID・添字を除く）。

### 記入例

| 入力 | 出力 | 終了コード |
| ---- | ---- | ---------- |
| `order` に一覧・凍結の記録・順序の記録の記入例 | `finding: rebuilt-after-freeze m-05`（標準エラー） | 1 |
| `view` に作業の場の記録・規則の記入例 | `ok files=3`（標準出力） | 0 |

### 試験

`detect-order` の bin の中の試験。

| 試験 | 入力と期待 |
| ---- | ---------- |
| `order_example_reports_rebuilt_after_freeze` | `order` の記入例は終了コード 1・標準エラーが上の 1 行だけ |
| `view_example_passes` | `view` の記入例は終了コード 0・標準出力が `ok files=3` |
| `examples_are_in_canonical_form` | 記入例 3 つを読んで書き出した結果が、ファイルの中身（末尾の改行を除く）とバイトで一致 |
| `misuse_exits_with_two` | サブコマンドなし・未知・位置引数の数違い・未知のオプション・存在しないパス・ディレクトリは終了コード 2、標準エラーにパスが出ない |
| `help_exits_zero` | `--help`・`-h` は終了コード 0 |

### 確かめ方

```text
cargo test --manifest-path measure/Cargo.toml --locked -p measure-detect --bin detect-order
cargo run --manifest-path measure/Cargo.toml --locked -p measure-detect --bin detect-order -- order docs/detection-manifest.example.json docs/detection-freeze.example.json docs/detection-order.example.json
cargo run --manifest-path measure/Cargo.toml --locked -p measure-detect --bin detect-order -- view docs/detection-view.example.json docs/detection-view-rules.example.json
make measure-verify
```

## 順序の逆転・混入・作り直しの見本と境界の入力の試験（5/6）

### 所在

- `measure/crates/detect/tests/order_samples.rs`: 公開のパス `measure_detect::…` だけから、記入例と改変した記録を検査に流す。
- `measure/crates/detect/tests/detect_order_cmd.rs`: コマンド `detect-order` を起動して、出力の行・終了コード・標準エラーを確かめる。

### 見本の試験

| 試験 | 入力 | 期待 |
| ---- | ---- | ---- |
| `date_reversal_and_same_day_swap` | 記入例の隣り合う 2 段の `on` を入れ替える。別に、同じ日にした 2 段の `sha256` と `after_sha256` を段ごとに入れ替える | 前者は `DateReversed`（`mutant-creation`）。同じ日だけでは逆転にならず、後者は `ChainBroken` が `mutant-creation`・`review`・`manifest-freeze` の 3 件 |
| `maker_and_reviewer_mixing` | 作る側に禁止の接頭辞の下の path、規則の SHA-256 と同じ SHA-256 を持つ別の path を足す。審査する側に `allowed_sha256` の外のファイルを足す | `ForbiddenPath`・`ForbiddenHash`・`NotAllowed`（添字は `path` の昇順の位置）。足さない審査する側は違反なし |
| `rebuild_after_freeze` | 印の無い一覧を凍結し、要素の 1 つの `diff_sha256` を変える。続けて印を付け、新しい凍結の記録と順序の記録で照らす | `ManifestDigestMismatch` と `freeze::verify` の `DigestMismatch`。印を付けると `RebuiltAfterFreeze`。新しい凍結の記録では数え直しの違反は消え、印の違反は残る |
| `aligned_sample_passes` | 印の無い一覧と、それに合わせた凍結の記録・順序の記録 | 違反なし、`freeze::verify` は `Ok` |
| `examples_report_only_rebuilt_mark` | 記入例の一覧・凍結の記録・順序の記録 | `RebuiltAfterFreeze`（`m-05`）の 1 件だけ |
| `example_view_passes` | 記入例の作業の場の記録と規則 | 違反なし |

### コマンドの試験

| 試験 | 入力 | 期待 |
| ---- | ---- | ---- |
| `success_outputs` | `view` の記入例、合わせた 3 ファイルの `order`、`order` の記入例、`--help`・`-h` | `ok files=3`（0）、`ok stages=6`（0）、`finding: rebuilt-after-freeze m-05` の 1 行（1）、`usage: detect-order` で始まる出力（0） |
| `order_violations_are_exit_one` | 日付の逆転・連鎖の切れ・段の欠け・`harness-freeze` の `sha256` の違い・`manifest-freeze` の `on` の違い | 終了コード 1、標準エラーが `finding:` の行の列（行の列全体で比べる） |
| `view_violations_are_exit_one` | 禁止の接頭辞の下の path・規則と同じ SHA-256・許可の外のファイル | 終了コード 1、`finding: <kind> file=<添字>` の 1 行、足した path が標準エラーに出ない |
| `malformed_contents_are_exit_one` | 各位置に `{}`・`not json`・`[]`。禁止の 2 配列が空の規則 | 終了コード 1、標準エラーに一時ディレクトリのパスが出ない |
| `argument_misuse_is_exit_two` | 引数なし・未知のサブコマンド・位置引数の数違い・サブコマンドの後の `-` で始まる引数・`--help` に続く引数 | 終了コード 2 |
| `misuse_wins_over_content_errors` | 壊れたファイルの後に存在しないファイル、壊れたファイルで位置引数の数違い | 終了コード 2 |
| `unreadable_inputs_are_exit_two_without_path` | 存在しないパス・ディレクトリを各位置に | 終了コード 2、標準エラーにパスが出ない |
| `size_limit_boundary` | 各位置に `MAX_BYTES` ちょうどのファイル、1 バイト多いファイル | ちょうどは形の違反で 1、多いものは 2、標準エラーにパスが出ない |
| `non_unicode_arguments_are_exit_two`（Unix のみ） | Unicode でない引数を先頭・サブコマンドの後・最後の位置に | 終了コード 2 |

### 確かめ方

```text
cargo test --manifest-path measure/Cargo.toml --locked -p measure-detect --test order_samples
cargo test --manifest-path measure/Cargo.toml --locked -p measure-detect --test detect_order_cmd
cargo run --manifest-path measure/Cargo.toml --locked -p measure-detect --bin detect-order -- view docs/detection-view.example.json docs/detection-view-rules.example.json
make measure-verify
```

## 完了の条件の確かめ（6/6）

本リポで観測できるコマンドの出力だけを記録する（`docs/spec/05-tasks.md` の TASK-1087）。コマンドは `measure/` の別 workspace をリポジトリのルートから流した。

| # | 確かめる項目 | 方法 | 結果 |
| - | ------------ | ---- | ---- |
| 1 | 順序の記録の型と JSON の試験が通る | `cargo test --manifest-path measure/Cargo.toml --locked -p measure-detect --lib order_record::` | 17 passed、0 failed、0 ignored。終了コード 0 |
| 2 | 順序の検査の試験が通る | 同じ形に `--lib order_check::` | 14 passed、0 failed、0 ignored。終了コード 0 |
| 3 | 作業の場の記録・規則の型と混入の検査の試験が通る | 同じ形に `--lib view_check::` | 42 passed、0 failed、0 ignored。終了コード 0 |
| 4 | 順序の逆転・混入・作り直しの見本の試験が通る | 同じ形に `--test order_samples` | 6 passed、0 failed、0 ignored。終了コード 0 |
| 5 | コマンドの試験が通る。記入例への `order`・`view` の出力 | 同じ形に `--test detect_order_cmd`。さらに `detect-order order docs/detection-manifest.example.json docs/detection-freeze.example.json docs/detection-order.example.json` と `detect-order view docs/detection-view.example.json docs/detection-view-rules.example.json` | `detect_order_cmd` は 9 passed、0 failed、0 ignored。`order` は標準エラー `finding: rebuilt-after-freeze m-05` の 1 行・終了コード 1。`view` は標準出力 `ok files=3`・終了コード 0 |
| 6 | 規則の値の表が無い | `grep -rn 'forbidden_prefixes\|allowed_sha256' measure/crates/detect/src` と `grep -rnE 'const .*(FORBIDDEN\|ALLOWED)\|static .*(FORBIDDEN\|ALLOWED)' measure/crates/detect` | 前者は `src/view_check.rs` だけに当たる（型の定義・検証・書き出しと読み込み・検査・試験）。後者は 0 件 |
| 7 | 外部依存 0・unsafe 0・path 依存 2 件・依存の差 0 | `measure/crates/detect/Cargo.toml` の `[dependencies]`、`grep -rc unsafe measure/crates/detect`、`make deps-check`、1/6〜5/6 の各 commit の `<commit>^..<commit>` の差 | `[dependencies]` は `fandhe-silicon-core`（`../../../crates/core`）と `measure-perf`（`../perf`）の path 依存 2 件だけ。`unsafe` は全ファイルで 0。`make deps-check` は終了コード 0。各 commit の `measure/Cargo.toml`・`measure/Cargo.lock`・`measure/deps-approved.toml`・`measure/crates/detect/Cargo.toml`・ルートの `Cargo.toml`・`Cargo.lock`・`deps-approved.toml` の差は空 |
| 8 | CI で流れる場所 | `make measure-verify`（CI の `deny` ジョブが呼ぶ）。main の push の CI の run `49105706560`（`gh run view`） | `make measure-verify` は終了コード 0。`measure-detect` は lib が 307 passed、`detect-order` の bin が 5 passed、`order_samples` が 6 passed、`detect_order_cmd` が 9 passed（いずれも 0 failed、0 ignored）。run `49105706560` は `conclusion` が `success`、`headSha` が `f30297e2c94e42a43449be55836d8e93b83f2178`（5/6 の commit） |

### 1/6〜5/6 の対応

| 段 | PR | commit |
| -- | -- | ------ |
| 1/6 | #22240 | `c2a68c9a` |
| 2/6 | #22241 | `56768cda` |
| 3/6 | #22242 | `06064a42` |
| 4/6 | #22243 | `ba450488` |
| 5/6 | #22244 | `f30297e2` |

### 再実行の契機

- `measure/crates/detect/src/` か `measure/crates/detect/tests/` を変えたとき
- `measure/Cargo.toml` か `measure/Cargo.lock` を変えたとき
- 記入例（`docs/detection-order.example.json`・`docs/detection-view.example.json`・`docs/detection-view-rules.example.json`・`docs/detection-manifest.example.json`・`docs/detection-freeze.example.json`）を変えたとき

確かめた base は `f30297e2`、`docs/spec` の gitlink は `65d7c1eb`。
完了の条件の正は private spec 側の記録に従う（ポインタのみ。`docs/spec/05-tasks.md` の TASK-1087）。
