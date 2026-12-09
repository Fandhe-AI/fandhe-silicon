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
