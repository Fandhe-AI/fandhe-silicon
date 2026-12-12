//! WGSL のソースの解析の置き場（TASK-1617）。feature `wgsl` の裏にある。
//!
//! [`span`] はソース上の範囲の型と、offset から行・列を求める部品を持つ。
//! [`error`] は構文の誤りの型、[`lexer`] は字句解析を持つ。
//! [`ast`] は指示・宣言・属性・型・式の構文木、[`parser`] はその解析を持つ。
//! [`parse_source`] は構文の誤りを位置つきの診断 1 件で返す入口、
//! [`artifact_rejected`] はその診断を `ContractError::ArtifactRejected` に写す。
//! 外部依存を持たず、ファイル・環境変数・時刻・背後実装に触れない。

pub mod ast;
mod entry;
pub mod error;
pub mod lexer;
pub mod parser;
pub mod span;

pub use entry::{REJECTION_KIND, SyntaxFailure, artifact_rejected, parse_source};
