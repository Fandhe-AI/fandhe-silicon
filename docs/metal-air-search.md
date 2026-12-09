# Metal の中間表現の命令の検索の所在（TASK-937）

Metal の中間表現（LLVM IR のテキスト）を関数ごとに分け、命令の名前の呼び出しを数える試験用の純粋関数と、その確かめ方をまとめる。
private spec 側の記録に従う（ポインタのみ）。`docs/spec/05-tasks.md` の TASK-937（親の Issue は #1362）。

## 所在

| 項目 | 事実 |
| ---- | ---- |
| 関数と型 | `crates/core/src/air_search.rs`。feature `test-support` の裏にだけ公開され、依存は `std` だけ |
| 試験 | `crates/core/tests/air_search.rs`（`[[test]]` の `required-features = ["test-support"]`）。device には触れない |
| contract の試験の module | `crates/contract/src/metal_air_search_device_tests.rs`（`cfg(test)`・feature `backend-metal`・`test-support`）。純粋な試験はどの OS でも流れ、device の要る試験は macOS の `device` module にあって `#[ignore]` 付き |
| 確かめ方 | この頁 |

## 公開の項目

| 項目 | 内容 |
| ---- | ---- |
| `AirPattern` | 名前（`id`）と数える識別子（`symbol`） |
| `F16_FMA_PATTERN` / `SUBGROUP_SUM_U32_PATTERN` / `SUBGROUP_SUM_F32_PATTERN` / `ATOMIC_ADD_PATTERN` | 4 操作のパターン。`symbol` は順に `air.fma.f16`・`air.simd_sum.u.i32`・`air.simd_sum.f32`・`air.atomic.global.add.f32` |
| `OP_PATTERNS` | 上の 4 つをこの順に並べた配列 |
| `AirReport` | `count(function, id)`（無ければ `None`）と `functions()`（本文のある関数を出現の順で） |
| `AirSearchError` | `Err` の種類。`as_str()` と `Display` は固定の英語の文言 |
| `search` | `search(text, patterns)` が `Result<AirReport, AirSearchError>` を返す |
| `AirRoute` / `AirExpectation` / `AirRouteRow` | 判定の経路（`N`・`G`）・期待（`at-least-1`・`zero`）・1 行 |
| `judge_routes` / `route_line` | 8 つの数の判定と、1 行の文字列にする関数 |

## 検索の規則

- 行頭に字下げの無い `define` の行から、`}` だけの行までを 1 つの関数の本文とし、`define` の行の最初の `@` の後ろの識別子を名前にする。
- 数えるのは本文の中だけ。`declare` の行と、関数の外の行は数えない。
- 本文の行は、文字列リテラルの外の最初の `;` から行末を除き、文字列リテラルの中身も除く。`call`・`invoke` の語（`%`・`@`・`!` や識別子の字に続く語は除く）を見つけた行だけを、空白に頼らず字句に分けて左から読む（関数アドレスの参照・引数の中・メタデータの中の `@` は数えない）。
- 読む順は、前置（`tail`・`musttail`・`notail`・fast-math のフラグ・呼び出しの規約）、戻り値の属性（`noundef`・`signext`・`zeroext`・`inreg`・`nonnull`・`noalias`・`align`・`dereferenceable`・`range` など。括弧つきは括弧ごと）、型、型の後ろの `*`・`addrspace(N)`、関数の型の仮引数の括弧、呼び出し先。
- 読める型は `void`・`iN`・浮動小数の型・`ptr`・`<..>`・`[..]`・`{..}`・名前つきの型 `%name`（型名が `%asm` でもよい）。
- 呼び出し先が `@name` なら直接呼び出しで、その識別子を数える。`%name` の間接呼び出し（`call void %fp ()` を含む）と、呼び出し先の位置の `asm` は数えない。
- 知らない字句がある行、呼び出し先とその後ろの `(` が同じ行で読めない行（`call noundef %T()` の次の行に `@target()` がある形など）は `UnparsedCall` の `Err` にする。
- 識別子が `symbol` と等しいか `symbol.` で始まるとき、そのパターンに 1 件足す（`air.simd_sum.f32.v2` は `air.simd_sum.f32` に当たり、`air.fma.f16x` は `air.fma.f16` に当たらない）。
- u32 の総和と f32 の総和は接尾辞まで含めて区別し、互いの呼び出しを数えない。
- 別の関数の呼び出しは、その関数の件数に足さない。
- 識別子に使う字は英数字と `_`・`.`・`$`・`-` だけ。本文の中の `@"name"` の形（引用符つきの名前）は読めないので `QuotedIdentifier` の `Err` で返す。パターンの id と symbol が空のときは `EmptyPatternKey` の `Err`。
- 文字列リテラルの中の `@`（`"// @air.fma.f16"` など）は数えない。

### `Err` になる入力

| 入力 | 種類 |
| ---- | ---- |
| 空白だけを含む空の入力 | `EmptyInput` |
| `define` の行が無い | `NoDefine` |
| `{` で終わらない `define` の行 | `DefineNotOpened` |
| 呼び出し先が同じ行で決まらない `call`・`invoke` の行 | `UnparsedCall` |
| 名前の無い `define` の行 | `MissingFunctionName` |
| 閉じない本文、本文の中の次の `define` の行 | `UnterminatedFunction` |
| 本文のある関数の名前の重複 | `DuplicateFunctionName` |
| パターンの列が空 | `EmptyPatterns` |
| パターンの id か symbol が空 | `EmptyPatternKey` |
| 本文の中の `@"name"` の形（引用符つきの名前） | `QuotedIdentifier` |
| パターンの id の重複 | `DuplicatePatternId` |
| 判定で指した入口が報告に無い | `FunctionNotFound` |
| 判定で指した id が報告のパターンに無い | `UnknownPatternId` |

## 8 つの数の判定

`judge_routes(report, ops)` は、組 `(操作の id, N の入口名, G の入口名)` ごとに、N の行（件数が 1 件以上で ok）、続けて G の行（件数が 0 で ok）を返す。入口の名前は呼ぶ側が渡す。

```text
op=<id> route=<N|G> function=<入口名> count=<n> expected=<at-least-1|zero> ok=<true|false>
```

## 確かめ方の手順

private spec 側の記録に従う（ポインタのみ。`docs/spec/05-tasks.md` の TASK-937）。この頁はコードと試験が示す振る舞いだけを書く。

## N・G のソースのオフラインのコンパイルと検索の試験

`crates/contract/src/backend_metal/native_kernels.metal` を `include_str!` で取り込み（実行時と同じバイト）、数学モード safe でコンパイルして逆アセンブルし、`search` と `judge_routes` で数える。

入口名の表は 4 操作 × N・G。操作の id は core のパターンの定数の `id` を使う。

| 操作 | N の入口 | G の入口 |
| ---- | -------- | -------- |
| f16 の fma | `fandhe_native_f16_fma_n` | `fandhe_native_f16_fma_g` |
| u32 の総和 | `fandhe_native_subgroup_sum_u32_n` | `fandhe_native_subgroup_sum_u32_g` |
| f32 の総和 | `fandhe_native_subgroup_sum_f32_n` | `fandhe_native_subgroup_sum_f32_g` |
| f32 の atomic 加算 | `fandhe_native_atomic_add_f32_n` | `fandhe_native_atomic_add_f32_g` |

使う `xcrun` の引数（`/usr/bin/xcrun`。言語版の旗と関数の精度の旗は付けない）。

```text
-sdk macosx metal -c -fmetal-math-mode=safe -o <air> <metal>
-sdk macosx metal-objdump --disassemble <air>
```

- 純粋な試験: 8 つの入口名が `kernel void <名前>(` としてソースにあること、名前が重ならないこと、表の id が `OP_PATTERNS` の並びと等しいこと、2 つの引数の列が完全に等しいこと、手で書いた IR で 8 行が `route_line` の形で ok になり G の呼び出しが 1 件あると ng になること。
- device の要る試験は、逆アセンブルの標準出力を `search` から `judge_routes` に通し、`route_line` の 8 行を標準出力に書いて、全行が ok であることを確かめる。道具の呼び出しが失敗したら標準エラーを載せて失敗する。

```text
cargo test -p fandhe-silicon-contract --features backend-metal,test-support metal_air_search_device_tests
cargo test -p fandhe-silicon-contract --features backend-metal,test-support metal_air_search_device_tests -- --ignored
```

2 行目は macOS で Metal のツールチェーンが要る。

## 実行時に書き出した binary archive の検索と判定の試験

`count_bytes(haystack, needle)` は、バイト列の中の `needle` の出現を左から重ならないように数える。`needle` が空、または `haystack` より長いと 0。前後の字の境界は見ない。

`judge_archive` は `(操作の id, 経路, 件数)` の 8 組（`OP_PATTERNS` の 4 操作 × N・G）から `AirArchiveVerdict` を返す。入力の順は問わない。

| 判定 | `as_str()` | 条件（上から順に当てる） |
| --- | --- | --- |
| 食い違い | `contradicts` | G のどれかが 1 件以上 |
| 観測できない | `not-observable` | G がすべて 0 で、N のどれかが 0 |
| 一致 | `consistent` | N がすべて 1 件以上で、G がすべて 0 |

- id が `OP_PATTERNS` に無いと `UnknownPatternId`、8 組がちょうど 1 回ずつそろわない（欠け・重複・空）と `ArchiveCountsIncomplete`。
- 件数を数える名前は `OP_PATTERNS` の `symbol` で、入口ごとの archive のバイト列に当てる。

device の要る試験（feature `artifact-inspection`・`#[ignore]`）は、`Device::artifact_hooks()` の `compile_and_write_binary_archive` で 8 入口の archive を数学モード safe で書き出し、返ったバイト列が空でなく書き出したファイルと等しいことを確かめる。続けて次の 9 行を標準出力に書く。

```text
op=<id> route=<N|G> archive_count=<n>
archive_verdict=<consistent|not-observable|contradicts>
```

純粋な試験は、手で書いたバイト列で 8 組の並びと 3 つの判定、行の形を確かめる。

```text
cargo test -p fandhe-silicon-core --features test-support --test air_search
cargo test -p fandhe-silicon-contract --features backend-metal,test-support,artifact-inspection metal_air_search_device_tests -- --ignored --nocapture
```

2 行目は macOS で Metal の device が要る。

## 確かめ方

```text
cargo test -p fandhe-silicon-core --features test-support --test air_search
```

## 完了の条件の確かめ（TASK-937）

4/4（#14654）で、Metal の中間表現の命令の検索について本リポで観測できる事実だけを記録する。コードと試験は変えていない。

| # | 確かめる項目 | 方法 | 結果 |
| - | ------------ | ---- | ---- |
| (1) | core の手で書いた入力の試験 | `cargo test -p fandhe-silicon-core --features test-support --test air_search` | `test result: ok. 42 passed; 0 failed; 0 ignored` |
| (2) | core の module の場所と unsafe の禁止 | `grep -n -B1 'pub mod air_search' crates/core/src/lib.rs`、`grep -n forbid crates/core/src/lib.rs` | 109 行目 `#[cfg(feature = "test-support")]`・110 行目 `pub mod air_search;`。`forbid` は 46 行目 `#![forbid(unsafe_code)]` |
| (3) | contract の試験の一覧（Linux） | `cargo test -p fandhe-silicon-contract --features backend-metal,test-support,artifact-inspection --lib metal_air_search_device_tests` に `-- --list` を付けたものと、付けないもの | 下の出力のとおり。`device` module は `#[cfg(target_os = "macos")]` なので Linux のビルドには載らず、`pure_tests` の 11 件だけが載る。付けないほうは `11 passed; 0 failed; 0 ignored` |
| (4) | device の要る試験が `#[ignore]` で数えられる（macOS） | main の push の CI run `48204579320` の macOS のジョブのログを `grep 'metal_air_search_device_tests::device'` で絞る | 下の出力のとおり。`--ignored` は付けていない |
| (5) | `metal-objdump` を呼ぶ箇所 | `grep -rn 'metal-objdump' crates --include='*.rs'`、`grep -n 'Command::new' crates/contract/src/metal_air_search_device_tests.rs` | `Command::new(XCRUN)` は 357 行目（コンパイル）と 367 行目（逆アセンブル）。`metal-objdump` の行は 66 行目（引数の組み立て）・171 行目（引数の期待）・370 行目（逆アセンブルの呼び出しの `expect`）・373 行目（失敗のメッセージ） |
| (6) | unsafe | `grep -c unsafe` を `crates/core/src/air_search.rs`・`crates/core/tests/air_search.rs`・`crates/contract/src/metal_air_search_device_tests.rs` に、3 つの squash（`7cd04dcc`・`ebc8a35b`・`af40f0ab`）の `git diff --name-only <c>^ <c> -- crates/contract/tests crates/contract/src/backend_metal.rs crates/contract/src/backend_metal`、`cargo test -p fandhe-silicon-contract --all-features --test backend_metal_unsafe_count --test common_unsafe_count_samples` | 3 ファイルとも 0。差は 3 つとも空。個数の試験は `1 passed` と `16 passed`（どちらも 0 failed） |
| (7) | 依存の差 | 3 つの squash の `git diff --name-only <c>^ <c> -- Cargo.lock deps-approved.toml Cargo.toml 'crates/*/Cargo.toml'`、`git diff 7cd04dcc^ 7cd04dcc -- crates/core/Cargo.toml`、`make deps-check` | `7cd04dcc` は `crates/core/Cargo.toml` だけで、差は `[[test]] name = "air_search"`・`required-features = ["test-support"]` の 1 節。`ebc8a35b`・`af40f0ab` は空。`make deps-check` は終了コード 0 |
| (8) | CI | `gh run view 48204579320 --json conclusion,headSha,event,headBranch`、`git merge-base --is-ancestor af40f0ab <時点のコミット>` | run `48204579320`・`headSha` は `af40f0ab1ac970b87192bc0c9e57c12d72e39bf1`・`event` は `push`・`headBranch` は `main`・`conclusion` は `success`。`merge-base` の終了コードは 0 |

(3) の `--list` の出力。

```text
metal_air_search_device_tests::pure_tests::archive_counts_follow_entry_table_order: test
metal_air_search_device_tests::pure_tests::archive_counts_missing_entry_is_none: test
metal_air_search_device_tests::pure_tests::archive_lines_have_fixed_shape: test
metal_air_search_device_tests::pure_tests::archive_verdicts_follow_counts: test
metal_air_search_device_tests::pure_tests::call_in_g_entry_is_flagged: test
metal_air_search_device_tests::pure_tests::compile_args_are_exact: test
metal_air_search_device_tests::pure_tests::disassemble_args_are_exact: test
metal_air_search_device_tests::pure_tests::entry_names_are_distinct_and_suffixed: test
metal_air_search_device_tests::pure_tests::entry_names_exist_in_source: test
metal_air_search_device_tests::pure_tests::table_ids_follow_op_patterns: test
metal_air_search_device_tests::pure_tests::wiring_yields_eight_ok_rows: test
```

(4) の出力（ジョブ `make verify` の行。時刻の欄は除く）。

```text
test metal_air_search_device_tests::device::archive::runtime_archives_report_name_counts ... ignored, touches the Metal device; run only in a dedicated device session
test metal_air_search_device_tests::device::offline_compiled_air_has_expected_route_counts ... ignored, touches the Metal toolchain; run only in a dedicated device session
```

確かめた時点は、main のコミット `f43f41b6` と、`docs/spec` の gitlink `c4ee3ed818c59c8c453ffd15c8642bbc4910c2cb`。

完了の条件の正は private spec 側の記録に従う（ポインタのみ。`docs/spec/05-tasks.md` の TASK-937）。
