# PTX の命令の検索の道具の所在（TASK-100）

PTX のテキストを関数ごとに分け、命令の opcode に名前つきのパターンを当てて件数を数える、試験用の純粋関数の所在と、本リポの現状の事実をまとめる。
決定の記録は private spec 側の記録に従う（ポインタのみ）。`docs/spec/05-tasks.md` の TASK-100（親の Issue は #389）。
CUDA の N・G の 8 入口の PTX にこの検索を当てる対応表と判定は [cuda-native-ptx-search.md](cuda-native-ptx-search.md)（TASK-956）。

## 本リポの現状の事実

記録時点の commit は `a2c63a0`（`origin/main`）。

| 項目 | 事実 | コマンド |
| ---- | ---- | -------- |
| 所在 | `crates/core/src/ptx_search.rs` | `ls crates/core/src/ptx_search.rs` |
| 有効になる条件 | feature `test-support` の裏にだけ公開される | `grep -n -B1 'pub mod ptx_search' crates/core/src/lib.rs` |
| 依存 | core の中の `std` だけ | `grep -n '^use' crates/core/src/ptx_search.rs` |
| unsafe | なし（core は `#![forbid(unsafe_code)]`） | `grep -n forbid crates/core/src/lib.rs` |

## 検索の関数（1/4）

### 公開の項目

| 項目 | 内容 |
| ---- | ---- |
| `OpcodeRule` | opcode に当てる規則（`root`・`all_parts`・`any_parts`） |
| `InstructionPattern` | 名前（`id`）と規則の列。どれか 1 つの規則に当たる命令を 1 件と数える |
| `F16_INSTRUCTIONS` / `SUBGROUP_INSTRUCTIONS` / `F32_ATOMIC_ADD_INSTRUCTIONS` / `MATRIX_MMA_INSTRUCTIONS` | 組み込みのパターン 4 つ |
| `BUILTIN_PATTERNS` | 上の 4 つを並べた配列 |
| `UnitKind` / `PatternCount` / `UnitReport` / `SearchReport` | 結果の型。`SearchReport::total(id)` は全関数の和（無い id・あふれは `None`） |
| `PtxSearchError` | `Err` の種類。`as_str()` と `Display` は固定の英語の文言 |
| `search` | `search(ptx, patterns)` が `Result<SearchReport, PtxSearchError>` を返す |

### 読み方

- `//` から行末まで、`/* … */`、`"…"` を字ごとに空白へ置き換える（改行は残す）。
- 関数の外は、`;`・`{`・`}` までを 1 つの文として読み、`.entry`・`.func` の語を探す。`{` が続けば対応する `}` までを本文とし、`;` が続けば宣言として名前だけ控える。
- 本文は `;` で文に分け、文の頭の `{`・`}`・ラベル・述語（`@…`）・`.loc`・`.file`（行末まで）を外す。残りの最初の語が opcode で、空または `.` で始まる語は命令に数えない。
- opcode は `.` で分け、最初を根、残りを部分とする。部分の一致は語ごとの完全一致。

### 組み込みのパターン

| id | 当たる例 | 当たらない例 |
| -- | -------- | ------------ |
| `f16` | `fma.rn.f16`・`cvt.f32.f16`・`add.f16x2` | `cvt.rn.bf16.f32` |
| `subgroup` | `shfl.sync.bfly.b32`・`redux.sync.add.u32`・`vote.sync.ballot.b32` | `red.global.add.f32` |
| `f32-atomic-add` | `atom.global.add.f32`・`red.global.add.f32` | `atom.global.add.u32`・`redux.sync.add.u32` |
| `matrix-mma` | `mma.sync.aligned.m16n8k16.row.col.f32.f16.f16.f32`・`wmma.mma.sync.aligned.row.row.m16n16k16.f32.f32` | `wmma.load.a.sync.aligned.row.m16n16k16.global.f16` |

### `Err` になる入力

| 入力 | 種類 |
| ---- | ---- |
| パターンの列が空 | `EmptyPatterns` |
| パターンの id の重複 | `DuplicatePatternId` |
| 閉じない `/*` | `UnterminatedBlockComment` |
| 閉じない `"` | `UnterminatedString` |
| 閉じない `{`、関数の外の余分な `}`、関数の頭の後に `{` も `;` も無い入力 | `UnbalancedBraces` |
| 名前の無い `.entry`・`.func` | `MissingFunctionName` |
| 本文のある関数の名前の重複 | `DuplicateFunctionName` |
| 本文のある `.entry` が無い入力（空を含む） | `NoEntry` |
| 件数の加算のあふれ | `CountOverflow` |

### 確かめ方

```text
cargo test -p fandhe-silicon-core --features test-support --lib ptx_search
```

## 手で書いた入力の試験（2/4）

外の crate からの試験 `crates/core/tests/ptx_search.rs`（`[[test]]` の `required-features = ["test-support"]`）。公開のパス `fandhe_silicon_core::ptx_search` だけを使い、入力は試験の中に組んだ最小の PTX のテキスト（`.target sm_80`）。パターンは `BUILTIN_PATTERNS`。

| 試験 | 入力の形 | 期待 |
| ---- | -------- | ---- |
| `counts_each_pattern_per_entry` | `.visible .entry` が 2 つ。片方は 4 つのパターンに当たる命令、もう片方は `add.s32`・`ld.global.u32`・`st.global.u32`・`ret` だけ | 前者は `instructions` 7・`f16` 3（`mma.sync…f32.f16.f16.f32` は `matrix-mma` と `f16` の両方に当たる）・`subgroup` 1・`f32-atomic-add` 2・`matrix-mma` 1 と `opcodes` の字句ごとの件数。後者は `instructions` 4 で全パターン 0 |
| `directives_comments_and_strings_are_not_counted` | `.file` の文字列の中の `.entry`・`//`、`.reg .f16`・`.shared`・`.pragma`・`.loc`、行コメントとブロックコメントの中の命令 | 関数は 1 つ（名前 `k`）で `instructions` 2、全パターン 0 |
| `labels_predicates_and_scopes` | ラベル・述語 `@%p1`・`@!%p1`・入れ子の範囲 `{ … }` の中の命令 | `instructions` 4。`shfl.sync.bfly.b32`・`cvt.rn.f16.f32` が 1 件ずつ |
| `vector_operand_braces_are_part_of_the_instruction` | オペランドに `{…}` を持つ `wmma.mma…` の 1 行、`wmma.load…f16` の 1 行 | 前者は `instructions` が 1 増えるだけで `matrix-mma` 1。後者は `matrix-mma` 0・`f16` 1 |
| `func_bodies_and_declarations` | `.extern .func … ;` の宣言、戻りつきの本文のある `.func`、`.entry` | `declarations` は `ext`。`units` は `Func` の `helper`・`Entry` の `k` の順。`total` は 2 つの関数の和 |
| `top_level_initializers_are_skipped` | 関数の外の `.global … = {…};` の後の `.entry` | 関数は 1 つで `instructions` 2・`f16` 1、宣言なし |
| `malformed_inputs_are_errors` | 空・`.version` などだけ・閉じない `{`・余分な `}`・閉じない `/*`・閉じない `"`・名前の無い `.entry`・同じ名前の `.entry` 2 つ・空のパターンの列・id の重複 | それぞれ `NoEntry`・`NoEntry`・`UnbalancedBraces`・`UnbalancedBraces`・`UnterminatedBlockComment`・`UnterminatedString`・`MissingFunctionName`・`DuplicateFunctionName`・`EmptyPatterns`・`DuplicatePatternId`（variant だけを照らす） |
| `builtin_patterns_are_the_four` | `BUILTIN_PATTERNS` | id が `f16`・`subgroup`・`f32-atomic-add`・`matrix-mma` の順で重複なし |

### 確かめ方

```text
cargo test -p fandhe-silicon-core --features test-support --test ptx_search
```

## 結果を 1 行ずつ出す例（3/4）

関数 `report_lines`（`crates/core/src/ptx_search.rs`）は `SearchReport` を `key=value` の文字列の列にする。example `crates/core/examples/ptx_search_lines.rs`（`[[example]]` の `required-features = ["test-support"]`）は引数のファイルを順に読み、`BUILTIN_PATTERNS` で検索して、その行を標準出力に出す。ファイルの番号は 1 始まりで、パスは出力に出さない。

```text
cargo run -q -p fandhe-silicon-core --features test-support --example ptx_search_lines -- <file>...
```

### 行の形

| 出力先 | 行 | 内容 |
| ------ | -- | ---- |
| 標準出力 | `file=<n> sha256=<hex>` | 読めたファイルの内容の SHA-256（64 桁の小文字の 16 進） |
| 標準出力 | `file=<n> unit=<entry\|func>:<name> instructions=<n>` | 本文のある関数ごとの命令の数 |
| 標準出力 | `file=<n> unit=<entry\|func>:<name> pattern=<id> count=<n> opcodes=<opcode>:<n>,…` | 関数ごと・パターンごとの件数。当たりが無いときは `opcodes=-` |
| 標準出力 | `file=<n> total pattern=<id> count=<n>` | パターンごとの全関数の和。和が無いかあふれたときは `count=-`。関数が無ければ出さない |
| 標準出力 | `file=<n> declaration=<name>` | 本文の無い関数 |
| 標準エラー | `file=<n> error=<理由>` | 検索が `Err`・読めない・UTF-8 でない |

### 終了コード

| 終了コード | 入力 |
| ---------- | ---- |
| 0 | すべてのファイルの検索が `Ok` |
| 1 | 検索が `Err` のファイルがある（続くファイルも処理する） |
| 2 | 引数が 0 個、`-` で始まる引数がある（どのファイルも読まない）、読めないファイル、UTF-8 でないファイル、標準出力の書き出しの失敗 |

### 確かめ方

```text
cargo test -p fandhe-silicon-core --features test-support --lib ptx_search
```

手で書いた最小の PTX を一時ファイルにして example に渡すと、上の行が出る。

```text
.version 8.0
.target sm_80
.address_size 64
.extern .func ext(.param .b32 a);
.visible .entry k(.param .u64 p)
{
shfl.sync.bfly.b32 %r1, %r2, 1, 31, -1;
ret;
}
```

## 完了の条件の確かめ（4/4）

4/4（#3545）で、PTX の命令の検索の道具について本リポで観測できる事実だけを記録する。件数は実測で、コードと試験は変えていない。

| # | 確かめる項目 | 方法 | 結果 |
| - | ------------ | ---- | ---- |
| (1) | 検索の関数が feature `test-support` の裏にあり、既定の feature で消える | `grep -n -B1 'pub mod ptx_search' crates/core/src/lib.rs`、`cargo clippy -p fandhe-silicon-core --all-targets -- -D warnings`、同じ clippy に `--features test-support` を付けたもの | grep は 94 行目 `#[cfg(feature = "test-support")]`・95 行目 `pub mod ptx_search;`。clippy は 2 つとも終了コード 0 |
| (2) | crate の中の試験 | `cargo test -p fandhe-silicon-core --features test-support --lib ptx_search` | 11 passed; 0 failed; 0 ignored（242 filtered out） |
| (3) | 手で書いた入力の試験 | `cargo test -p fandhe-silicon-core --features test-support --test ptx_search` | 8 passed; 0 failed; 0 ignored（0 filtered out） |
| (4) | 例のビルドと終了コード | 手で書いた PTX（3/4 の節の例）を一時ファイルにして `cargo run -q -p fandhe-silicon-core --features test-support --example ptx_search_lines -- <file>`、続けて引数 0 個で同じコマンド | 前者は終了コード 0・標準出力 11 行。後者は終了コード 2 |
| (5) | 依存・unsafe・依存の差分 | `cargo metadata --no-deps --format-version 1` の `fandhe-silicon-core` の `dependencies`、`grep -n forbid crates/core/src/lib.rs`、`grep -c unsafe` を `crates/core/src/ptx_search.rs`・`crates/core/examples/ptx_search_lines.rs`・`crates/core/tests/ptx_search.rs` に、`make core-deps-check`、`make deps-check`、`git diff --stat a2c63a0 HEAD -- Cargo.lock deps-approved.toml` | 依存は 0 件（出力 `[]`）。`forbid` は 39 行目 `#![forbid(unsafe_code)]`。`unsafe` の数は 3 ファイルとも 0。`core-deps-check`・`deps-check` は終了コード 0。`git diff --stat` の出力は空 |
| (6) | wasm32 | `make wasm-verify` | 終了コード 0 |
| (7) | CI で流れる場所 | `make verify`（`cargo test --workspace --all-features`） | 終了コード 0。`Running tests/ptx_search.rs` は 8 tests。core の lib の試験のうち `ptx_search::tests::` の ok の行は 11 |

補い: (7) の lib の試験は core の lib の試験のバイナリにまとまって流れる。

確かめた時点は、main のコミット `cace353` と、`docs/spec` の gitlink `f50c86bf8919b4ee68e62948491886fb25c9ae12`。

完了の条件の正は private spec 側の記録に従う（ポインタのみ。`docs/spec/05-tasks.md` の TASK-100）。

## 段

| 段 | 内容 | Issue |
| -- | ---- | ----- |
| 1/4 | 検索の関数 | #3542 |
| 2/4 | 手で書いた入力の試験 | #3543 |
| 3/4 | 結果を 1 行ずつ出す例 | #3544 |
| 4/4 | 完了の条件の確かめ | #3545 |
