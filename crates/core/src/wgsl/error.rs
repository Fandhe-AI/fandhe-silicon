//! 構文の誤りの型。
//!
//! 文言は固定の英語の句で、入力の断片（識別子・数値・文字の綴り）を載せない。

use super::span::Span;
use crate::compile_diagnostic::{CompileDiagnostic, DiagnosticSeverity};

/// 構文の誤り（固定の文言と位置）。
///
/// 外から構造体式では作れない。
///
/// ```compile_fail,E0639
/// use fandhe_silicon_core::wgsl::error::SyntaxError;
/// use fandhe_silicon_core::wgsl::span::Span;
/// let _ = SyntaxError { message: "x", span: Span::new(0, 0) };
/// ```
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct SyntaxError {
    message: &'static str,
    span: Span,
}

impl std::fmt::Display for SyntaxError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.message)
    }
}

impl std::error::Error for SyntaxError {}

impl SyntaxError {
    /// 文言と位置から作る。文言は 128 バイト以下の固定の句にする。
    pub(crate) fn new(message: &'static str, span: Span) -> Self {
        Self { message, span }
    }

    /// 固定の文言。
    pub fn message(&self) -> &'static str {
        self.message
    }

    /// 誤りの見つかった範囲。
    pub fn span(&self) -> Span {
        self.span
    }

    /// 重大度 `Error` の診断にする。
    ///
    /// 位置は [`Span::location`] で作る。作れないとき（別のソースを渡したときなど）は位置を付けない。
    ///
    /// ```
    /// use fandhe_silicon_core::wgsl::lexer::tokenize;
    /// let src = "a\n/* b";
    /// let err = tokenize(src).unwrap_err();
    /// let d = err.to_diagnostic(src);
    /// let loc = d.location.unwrap();
    /// assert_eq!((loc.line, loc.column, loc.offset, loc.length), (2, 1, 2, 2));
    /// ```
    pub fn to_diagnostic(&self, source: &str) -> CompileDiagnostic {
        let diagnostic = CompileDiagnostic::new(DiagnosticSeverity::Error, self.message);
        match self.span.location(source) {
            Some(location) => diagnostic.with_location(location),
            None => diagnostic,
        }
    }
}
