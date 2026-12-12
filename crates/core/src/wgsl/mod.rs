//! WGSL のソースの解析の置き場（TASK-1617）。feature `wgsl` の裏にある。
//!
//! [`span`] はソース上の範囲の型と、offset から行・列を求める部品を持つ。
//! [`error`] は構文の誤りの型、[`lexer`] は字句解析を持つ。
//! [`ast`] は指示・宣言・属性・型・式の構文木、[`parser`] はその解析を持つ。
//! 外部依存を持たず、ファイル・環境変数・時刻・背後実装に触れない。

pub mod ast;
pub mod error;
pub mod lexer;
pub mod parser;
pub mod span;
