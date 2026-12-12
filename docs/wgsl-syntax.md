# WGSL のソースの解析（TASK-1617）の所在と本リポの現状

TASK-1617 の作業を進めるにあたり、記録の所在と本リポの現状の事実を置く。
spec の本文は転記しない（[spec-confidentiality](../.claude/rules/spec-confidentiality.md)）。
本書の事実はすべて、本リポのコードと下の「確かめ方」のコマンドの出力から書いている。

## 記録の所在

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-1617。ポインタのみ）。
内容・理由・経緯は本書に置かない。

本書に関わる既存の物。

| 物 | 場所 | 文書 |
| -- | ---- | ---- |
| 成果物の入力の型 `PipelineInput` | `crates/core/src/execution.rs` | [artifact-input-types](artifact-input-types.md) |
| 診断の型と位置の基準 | `crates/core/src/compile_diagnostic.rs` | [compile-diagnostics](compile-diagnostics.md) |
| エラーの型 | `crates/core/src/error.rs` | [contract-error-types](contract-error-types.md) |

## 本リポの現状

確かめ方は、リポジトリのルートで流したコマンドである。

### core の構成

| 項目 | 事実 | 確かめ方 |
| ---- | ---- | -------- |
| 条件なしで公開する module | `lib.rs` に `#[cfg]` なしの `pub mod` が並ぶ（`compile_diagnostic`・`error`・`execution`・`spirv` など）。数は下のコマンドの出力で数える | `grep -n -e "pub mod" -e "cfg(feature" crates/core/src/lib.rs` |
| feature の裏の module | `ext-interop`・`native-blocking-wait`・`test-support`・`fault-injection`・`artifact-inspection`・`graphics`・`wgsl` の裏に、それぞれ module がある | 同上 |
| feature | `test-support`・`fault-injection`・`native-blocking-wait`・`ext-interop`・`graphics`・`artifact-inspection`・`wgsl` の 7 つ。どれも `= []` で、`default` は無い | `crates/core/Cargo.toml` の `[features]` |
| 外部依存 | 0 件（`cargo tree` に子が出ない） | `cargo tree -p fandhe-silicon-core -e normal --depth 1` |
| unsafe | `#![forbid(unsafe_code)]` | `grep -n forbid crates/core/src/lib.rs` |
| `wgsl` の名前 | `PipelineInput::Wgsl` のほかに、`crates/core/src/wgsl/` と feature `wgsl` がある | `grep -rn -i wgsl crates/core/src crates/core/Cargo.toml` |

### 既存の型と位置の基準

| 項目 | 事実 | 確かめ方 |
| ---- | ---- | -------- |
| WGSL の入力 | `PipelineInput::Wgsl { source, entry_point }`（どちらも `&str`）。`source` は WGSL のソース文字列、`entry_point` は入口の関数名 | `grep -n -A5 "Wgsl {" crates/core/src/execution.rs` |
| 診断の型 | `DiagnosticSeverity`・`DiagnosticLocation { line, column, offset, length }`（`new`）・`CompileDiagnostic`（`new`・`with_location`）・関数 `offset_of_line_column`。feature の条件なしで公開する | `grep -n -e "pub fn" -e "pub struct" -e "pub enum" crates/core/src/compile_diagnostic.rs` |
| 位置の基準 | 行・列は 1 始まり、offset は 0 始まり。列・offset・長さは UTF-8 のバイトで数える（詳細は [compile-diagnostics](compile-diagnostics.md)） | 同上 |
| 受け付けないときのエラー | `ContractError::ArtifactRejected { kind: &'static str, reason: String }`。`Display` は `artifact rejected ({kind}): {reason}`、失敗の種類は `FailureClass::Initialization` | `grep -n "ArtifactRejected" crates/core/src/error.rs` |

### 背後実装と検査

| 項目 | 事実 | 確かめ方 |
| ---- | ---- | -------- |
| 背後実装の `Wgsl` | 当たるのは `backend_metal.rs`・`backend_cuda.rs` と、試験 `backend_metal_error_mapping.rs`・`backend_metal_compile_diagnostics.rs`・`backend_cuda_compile_diagnostics.rs` だけ。Metal の `create_pipeline` の入力の分類（`backend_metal.rs` の `PipelineInput::Wgsl { .. } => Err(unsupported())`）と CUDA の `create_pipeline`（`backend_cuda.rs` の `PipelineInput::Wgsl { .. }` の腕）は `Unsupported` を返す。`backend_vulkan` には `Wgsl` の当たりも `impl ComputeOps` も無い | `git grep -n Wgsl -- crates/contract crates/upper crates/exec` |
| 契約の crate の feature の転送 | `native-blocking-wait`・`graphics`・`ext-interop`・`test-support`・`fault-injection`・`artifact-inspection`・`wgsl` は、同名の feature を `fandhe-silicon-core/<名前>` へ転送する | `grep -n "fandhe-silicon-core/" crates/contract/Cargo.toml` |
| 公開名の検査の語 | `public-name-check.conf` と `public-api-webgpu-check.conf` が語の一覧を持つ。公開の名前はこの一覧に当たらない形にする | `cat public-name-check.conf public-api-webgpu-check.conf` |
| rustdoc の警告 | 公開アイテムの doc の欠落は `missing_docs = "warn"`（`-D warnings` で失敗する） | `grep -n -A4 "workspace.lints.rust" Cargo.toml` |
| wasm32 の型検査 | `scripts/wasm-verify.sh` が `fandhe-silicon-core` の試験を wasm32 で型検査する（feature なしと `--all-features`） | `grep -n fandhe-silicon-core scripts/wasm-verify.sh` |

## feature と位置の型（2/12）

| 項目 | 事実 | 確かめ方 |
| ---- | ---- | -------- |
| feature `wgsl` | core は `wgsl = []`、契約の crate は `wgsl = ["fandhe-silicon-core/wgsl"]`。どちらも既定で無効で、`backend-*` や `default` には入らない | `grep -n wgsl crates/core/Cargo.toml crates/contract/Cargo.toml` |
| module の所在 | `crates/core/src/wgsl/mod.rs`（`pub mod span;`）と `span.rs`。`lib.rs` で `#[cfg(feature = "wgsl")] pub mod wgsl;` | `grep -n wgsl crates/core/src/lib.rs` |
| 公開面 | `wgsl::span::Span`（`new`・`end`・`end_of_source`・`location`）と関数 `wgsl::span::line_column_of_offset`。`Span` は `#[non_exhaustive]` | `grep -n "pub " crates/core/src/wgsl/span.rs` |
| 位置の基準 | [compile-diagnostics](compile-diagnostics.md) と同じ（行・列 1 始まり、offset 0 始まり、列・offset・長さは UTF-8 のバイト、`\r` は行の一部）。有効な offset では `offset_of_line_column` の逆になる | 下の試験 |
| `None` を返す入力 | `line_column_of_offset`: offset がソースの長さを超える・文字の途中・結果が `u32` に収まらない。`Span::location`: 終わりがあふれる・ソースの外・先頭か終わりが文字の途中。`Span::end_of_source`: 長さが `u32` に収まらない | 下の試験 |
| 対応する試験 | `span.rs` の `#[cfg(test)]`（空・複数行・`\r\n`・全角・往復・あふれ・数の変換の境界）と各公開アイテムの doctest | `cargo test -p fandhe-silicon-core --features wgsl --lib wgsl::` と `cargo test -p fandhe-silicon-core --features wgsl --doc wgsl` |

## 確かめ方

```sh
grep -n -e "pub mod" -e "cfg(feature" crates/core/src/lib.rs
grep -n forbid crates/core/src/lib.rs
cargo tree -p fandhe-silicon-core -e normal --depth 1
grep -rn -i wgsl crates/core/src crates/core/Cargo.toml
grep -n -A5 "Wgsl {" crates/core/src/execution.rs
git grep -n Wgsl -- crates/contract crates/upper crates/exec
grep -n "fandhe-silicon-core/" crates/contract/Cargo.toml
grep -n wgsl crates/core/Cargo.toml crates/contract/Cargo.toml
cargo test -p fandhe-silicon-core --features wgsl --lib wgsl::
cargo test -p fandhe-silicon-core --features wgsl --doc wgsl
```
