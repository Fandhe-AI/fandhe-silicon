//! コンパイルの診断の型と、ソースの行・列から offset を求める関数（TASK-504）。
//!
//! 外部依存を持たず、feature の条件なしで公開する。診断の一覧を返す操作の口は
//! [`ComputeOps::compile_diagnostics`](crate::execution::ComputeOps::compile_diagnostics)。

/// 診断の重大度。
///
/// ```
/// use fandhe_silicon_core::compile_diagnostic::DiagnosticSeverity;
/// assert_ne!(DiagnosticSeverity::Error, DiagnosticSeverity::Warning);
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum DiagnosticSeverity {
    /// コンパイルできない誤り。
    Error,
    /// 警告。
    Warning,
    /// 情報。
    Info,
}

/// ソース上の位置。
///
/// 行と列は 1 始まり、offset は 0 始まり。列・offset・長さは UTF-8 のバイトで数える。
/// 長さ 0 は「長さが分からない、または点」を表す。外の crate からは `new` で作る。
///
/// ```
/// use fandhe_silicon_core::compile_diagnostic::DiagnosticLocation;
/// let l = DiagnosticLocation::new(2, 3, 10, 4);
/// assert_eq!((l.line, l.column, l.offset, l.length), (2, 3, 10, 4));
/// ```
///
/// 構造体式は拒まれる。
///
/// ```compile_fail,E0639
/// use fandhe_silicon_core::compile_diagnostic::DiagnosticLocation;
/// let _ = DiagnosticLocation { line: 1, column: 1, offset: 0, length: 0 };
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub struct DiagnosticLocation {
    /// 行（1 始まり）。
    pub line: u32,
    /// 列（1 始まり。バイト）。
    pub column: u32,
    /// ソース先頭からの offset（0 始まり。バイト）。
    pub offset: u32,
    /// 長さ（バイト）。0 は不明または点。
    pub length: u32,
}

impl DiagnosticLocation {
    /// 値をそのまま持つ位置を作る。検査はしない。
    pub fn new(line: u32, column: u32, offset: u32, length: u32) -> Self {
        Self {
            line,
            column,
            offset,
            length,
        }
    }
}

/// コンパイルの診断 1 件。
///
/// ```
/// use fandhe_silicon_core::compile_diagnostic::{CompileDiagnostic, DiagnosticLocation, DiagnosticSeverity};
/// let d = CompileDiagnostic::new(DiagnosticSeverity::Error, "bad")
///     .with_location(DiagnosticLocation::new(1, 1, 0, 0));
/// assert!(d.location.is_some());
/// ```
///
/// 構造体式は拒まれる。
///
/// ```compile_fail,E0639
/// use fandhe_silicon_core::compile_diagnostic::{CompileDiagnostic, DiagnosticSeverity};
/// let _ = CompileDiagnostic { severity: DiagnosticSeverity::Error, message: String::new(), location: None };
/// ```
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct CompileDiagnostic {
    /// 重大度。
    pub severity: DiagnosticSeverity,
    /// メッセージ。
    pub message: String,
    /// 位置。無ければ `None`。
    pub location: Option<DiagnosticLocation>,
}

impl CompileDiagnostic {
    /// 位置なしの診断を作る。
    pub fn new(severity: DiagnosticSeverity, message: impl Into<String>) -> Self {
        Self {
            severity,
            message: message.into(),
            location: None,
        }
    }

    /// 位置を付けた診断を返す。
    pub fn with_location(mut self, location: DiagnosticLocation) -> Self {
        self.location = Some(location);
        self
    }
}

/// ソースの行・列（どちらも 1 始まり、列はバイト）から offset を求める。
///
/// 行は `\n` で分け、行末の `\r` はその行の一部として数える。空のソースは行 1 を持ち、
/// 末尾が `\n` のソースは空の最終行を持つ。列が行の長さ + 1 のときは行末の位置を返す。
/// 行・列が 0、行が無い、列が行の外、文字の途中、`u32` に収まらないときは `None`。
///
/// ```
/// use fandhe_silicon_core::compile_diagnostic::offset_of_line_column;
/// assert_eq!(offset_of_line_column("ab\ncd", 1, 1), Some(0));
/// assert_eq!(offset_of_line_column("ab\ncd", 1, 3), Some(2));
/// assert_eq!(offset_of_line_column("ab\ncd", 0, 1), None);
/// ```
pub fn offset_of_line_column(source: &str, line: u32, column: u32) -> Option<u32> {
    if line == 0 || column == 0 {
        return None;
    }
    let target = usize::try_from(line).ok()?;
    let mut line_start: usize = 0;
    let mut text = None;
    for (i, l) in source.split('\n').enumerate() {
        if i.checked_add(1)? == target {
            text = Some(l);
            break;
        }
        line_start = line_start.checked_add(l.len())?.checked_add(1)?;
    }
    let text = text?;
    let col = usize::try_from(column - 1).ok()?;
    if col > text.len() || !text.is_char_boundary(col) {
        return None;
    }
    u32::try_from(line_start.checked_add(col)?).ok()
}
