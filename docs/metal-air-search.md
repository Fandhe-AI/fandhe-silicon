# Metal の中間表現の命令の検索の所在（TASK-937）

Metal の中間表現（LLVM IR のテキスト）を関数ごとに分け、命令の名前の呼び出しを数える試験用の純粋関数と、その確かめ方の手順をまとめる。
private spec 側の記録に従う（ポインタのみ）。`docs/spec/05-tasks.md` の TASK-937（親の Issue は #1362）。

## 所在

| 項目 | 事実 |
| ---- | ---- |
| 関数と型 | `crates/core/src/air_search.rs`。feature `test-support` の裏にだけ公開され、依存は `std` だけ |
| 試験 | `crates/core/tests/air_search.rs`（`[[test]]` の `required-features = ["test-support"]`）。device には触れない |
| 手順 | この頁 |

## 公開の項目

| 項目 | 内容 |
| ---- | ---- |
| `AirPattern` | 名前（`id`）と数える識別子（`symbol`） |
| `F16_FMA_PATTERN` / `SUBGROUP_SUM_U32_PATTERN` / `SUBGROUP_SUM_F32_PATTERN` / `ATOMIC_ADD_PATTERN` | 4 操作のパターン。`symbol` は順に `air.fma.f16`・`air.simd_sum`・`air.simd_sum`・`air.atomic.global.add.f32` |
| `OP_PATTERNS` | 上の 4 つをこの順に並べた配列 |
| `AirReport` | `count(function, id)`（無ければ `None`）と `functions()`（本文のある関数を出現の順で） |
| `AirSearchError` | `Err` の種類。`as_str()` と `Display` は固定の英語の文言 |
| `search` | `search(text, patterns)` が `Result<AirReport, AirSearchError>` を返す |
| `AirRoute` / `AirExpectation` / `AirRouteRow` | 判定の経路（`N`・`G`）・期待（`at-least-1`・`zero`）・1 行 |
| `judge_routes` / `route_line` | 8 つの数の判定と、1 行の文字列にする関数 |

## 検索の規則

- 行頭に字下げの無い `define` の行から、`}` だけの行までを 1 つの関数の本文とし、`define` の行の最初の `@` の後ろの識別子を名前にする。
- 数えるのは本文の中だけ。`declare` の行と、関数の外の行は数えない。
- 本文の行は最初の `;` から行末を除き、残りの `@` ごとに後ろの識別子を読む。
- 識別子が `symbol` と等しいか `symbol.` で始まるとき、そのパターンに 1 件足す（`air.simd_sum.u.i32` は `air.simd_sum` に当たり、`air.fma.f16x` は `air.fma.f16` に当たらない）。
- `symbol` が同じ 2 つのパターンには、それぞれに 1 件ずつ足す。
- 別の関数の呼び出しは、その関数の件数に足さない。

### `Err` になる入力

| 入力 | 種類 |
| ---- | ---- |
| 空白だけを含む空の入力 | `EmptyInput` |
| `define` の行が無い | `NoDefine` |
| `{` で終わらない `define` の行 | `DefineNotOpened` |
| 名前の無い `define` の行 | `MissingFunctionName` |
| 閉じない本文、本文の中の次の `define` の行 | `UnterminatedFunction` |
| 本文のある関数の名前の重複 | `DuplicateFunctionName` |
| パターンの列が空 | `EmptyPatterns` |
| パターンの id の重複 | `DuplicatePatternId` |
| 判定で指した入口が報告に無い | `FunctionNotFound` |
| 判定で指した id が報告のパターンに無い | `UnknownPatternId` |

## 8 つの数の判定

`judge_routes(report, ops)` は、組 `(操作の id, N の入口名, G の入口名)` ごとに、N の行（件数が 1 件以上で ok）、続けて G の行（件数が 0 で ok）を返す。入口の名前は呼ぶ側が渡す。

```text
op=<id> route=<N|G> function=<入口名> count=<n> expected=<at-least-1|zero> ok=<true|false>
```

## 確かめ方の手順

1. `crates/contract/src/backend_metal/native_kernels.metal` の 8 入口のソースを、数学モード safe でオフラインにコンパイルし、中間表現を逆アセンブルしたテキストを `search` と `judge_routes` に渡して 8 つの数を数える。
2. 同じソースを実行時の経路（`ArtifactHooks::compile_and_write_binary_archive`）で書き出した binary archive のバイト列を、同じ 4 つの名前で数える。
3. 2 の 8 つの数から 3 通りに分ける。G のどれかが 1 件以上なら食い違い。そうでなく N のどれかが 0 件なら観測できない。どちらでもなければ一致で、これは検索の結果が一致したことだけを表す。観測できない・食い違いのときは、1 の数を実行時の成果物の裏付けとして扱わない。

## 確かめ方

```text
cargo test -p fandhe-silicon-core --features test-support --test air_search
```
