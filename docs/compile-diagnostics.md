# コンパイルの診断の型と診断の一覧を返す操作の口（TASK-504）の所在と本リポの現状

TASK-504 の作業の所在と、本リポの現状の事実を置く。spec の本文は転記しない（[spec-confidentiality](../.claude/rules/spec-confidentiality.md)）。

## 記録の所在

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-504。ポインタのみ）。内容・理由・経緯は本書に置かない。

## 所在

feature の条件なしで公開する。外部依存は無い。

| 名前 | 種類 | 場所 |
| ---- | ---- | ---- |
| `DiagnosticSeverity` | 列挙（`Error`・`Warning`・`Info`） | `crates/core/src/compile_diagnostic.rs`（`fandhe_silicon_core::compile_diagnostic`） |
| `DiagnosticLocation` | 構造体 | 同上 |
| `CompileDiagnostic` | 構造体 | 同上 |
| `offset_of_line_column` | 関数 | 同上 |
| `ComputeOps::compile_diagnostics` | 既定の本体を持つメソッド | `crates/core/src/execution/compute.rs`（`fandhe_silicon_core::execution::ComputeOps`） |

## 型

- 3 つの型は `#[non_exhaustive]`。`DiagnosticSeverity` と `DiagnosticLocation` は `Debug`・`Clone`・`Copy`・`PartialEq`・`Eq`・`Hash`。`CompileDiagnostic` は `Debug`・`Clone`・`PartialEq`・`Eq`
- `DiagnosticLocation` は `line`・`column`・`offset`・`length`（どれも `u32`、`pub`）を持ち、`new` で作る。行と列は 1 始まり、offset は 0 始まり。列・offset・長さは UTF-8 のバイトで数える。長さ 0 は「長さが分からない、または点」
- `CompileDiagnostic` は `severity`・`message: String`・`location: Option<DiagnosticLocation>`（どれも `pub`）を持つ。`new` は位置なしで作り、`with_location` で位置を付ける
- 外の crate から構造体式では作れない（`compile_fail,E0639` の doctest）

## `offset_of_line_column`

`(source, line, column)` から offset を `Option<u32>` で返す。

- 行は `\n` で分け、行末の `\r` はその行の一部として数える。空のソースは行 1 を持ち、末尾が `\n` のソースは空の最終行を持つ
- 列が行の長さ + 1 のときは行末の位置を返す
- 行 0・列 0、行が無い、列が行の外、文字の途中、`u32` に収まらないときは `None`
- 計算は `checked_*` と `u32::try_from` で行い、panic しない

## 操作の口と既定の本体

`compile_diagnostics(&self, PipelineInput<'_>, &BindingLayout) -> Result<Vec<CompileDiagnostic>, ContractError>`。

- 既定の本体は入力を読まず、`ContractError::UnsupportedExtensionDefault { op: "compile_diagnostics" }` を返す
- 上書きした実装の `Ok`・`Err` の値は、そのまま呼び出し側に戻る
- パイプラインは作らず、handle を残さない

## 対応するテスト

| テスト | 確かめること |
| ------ | ------------ |
| `default_body_rejects_without_reading_input` | 複数の入力と layout で既定の値が戻り、`create_pipeline` が 0 回 |
| `override_passes_input_and_returns_values_unchanged` | 入力・layout の受け取りと、`Ok`（位置あり・なし・空）・`Err` がそのまま戻る |
| `callable_through_dyn` | `&dyn ComputeOps` 越しの既定の本体と上書き |
| `type_shapes` | 比較・複製・`Debug`・フィールドの読み出し |
| `offset_boundaries` | `offset_of_line_column` の境界 |

## 確かめ方

```sh
cargo test -p fandhe-silicon-core --test compile_diagnostics
cargo test -p fandhe-silicon-core --doc
```
