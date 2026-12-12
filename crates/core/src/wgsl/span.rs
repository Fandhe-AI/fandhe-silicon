//! ソース上の範囲と、offset から行・列を求める部品。
//!
//! 位置の基準は [`crate::compile_diagnostic`] と同じ。行・列は 1 始まり、offset は 0 始まりで、
//! 列・offset・長さは UTF-8 のバイトで数える。行は `\n` だけで分け、`\r` はその行の一部として数える。

use crate::compile_diagnostic::DiagnosticLocation;

/// ソース上の範囲（offset と長さ。どちらも UTF-8 のバイト）。
///
/// 外から構造体式では作れない（[`Span::new`] を使う）。
///
/// ```compile_fail,E0639
/// use fandhe_silicon_core::wgsl::span::Span;
/// let _ = Span { offset: 0, length: 0 };
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub struct Span {
    /// 先頭の offset（0 始まり・バイト）。
    pub offset: u32,
    /// 長さ（バイト）。0 は点。
    pub length: u32,
}

impl Span {
    /// 範囲を作る。ソースとの整合は検査しない。
    pub fn new(offset: u32, length: u32) -> Self {
        Self { offset, length }
    }

    /// 終わりの offset（`offset + length`）。`u32` を超えるときは `None`。
    ///
    /// ```
    /// use fandhe_silicon_core::wgsl::span::Span;
    /// assert_eq!(Span::new(2, 3).end(), Some(5));
    /// assert_eq!(Span::new(u32::MAX, 1).end(), None);
    /// ```
    pub fn end(self) -> Option<u32> {
        self.offset.checked_add(self.length)
    }

    /// ソースの終わりを指す長さ 0 の範囲。長さが `u32` に収まらないときは `None`。
    ///
    /// ```
    /// use fandhe_silicon_core::wgsl::span::Span;
    /// assert_eq!(Span::end_of_source("ab\n"), Some(Span::new(3, 0)));
    /// ```
    pub fn end_of_source(source: &str) -> Option<Span> {
        let len = u32::try_from(source.len()).ok()?;
        Some(Span::new(len, 0))
    }

    /// 範囲の先頭の行・列を求め、診断の位置にする。
    ///
    /// 終わりがあふれる・ソースの外に出る・先頭か終わりが文字の途中のときは `None`。
    ///
    /// ```
    /// use fandhe_silicon_core::wgsl::span::Span;
    /// let loc = Span::new(4, 2).location("ab\ncd\n").unwrap();
    /// assert_eq!((loc.line, loc.column, loc.offset, loc.length), (2, 2, 4, 2));
    /// assert!(Span::new(5, 9).location("ab\ncd\n").is_none());
    /// ```
    pub fn location(self, source: &str) -> Option<DiagnosticLocation> {
        let end = usize::try_from(self.end()?).ok()?;
        source.get(..end)?;
        let (line, column) = line_column_of_offset(source, self.offset)?;
        Some(DiagnosticLocation::new(
            line,
            column,
            self.offset,
            self.length,
        ))
    }
}

/// offset（0 始まり・バイト）から行・列（1 始まり・列はバイト）を求める。
///
/// `offset` がソースの長さに等しいときは最終行の行末の位置を返す。
/// 長さを超える・文字の途中・結果が `u32` に収まらないときは `None`。
/// 有効な offset では [`offset_of_line_column`](crate::compile_diagnostic::offset_of_line_column) の逆になる。
///
/// ```
/// use fandhe_silicon_core::wgsl::span::line_column_of_offset;
/// assert_eq!(line_column_of_offset("ab\ncd", 0), Some((1, 1)));
/// assert_eq!(line_column_of_offset("ab\ncd", 4), Some((2, 2)));
/// assert_eq!(line_column_of_offset("ab\ncd", 5), Some((2, 3)));
/// assert_eq!(line_column_of_offset("ab\r\ncd", 2), Some((1, 3)));
/// assert_eq!(line_column_of_offset("é", 1), None);
/// assert_eq!(line_column_of_offset("é", 2), Some((1, 3)));
/// assert_eq!(line_column_of_offset("ab", 3), None);
/// ```
pub fn line_column_of_offset(source: &str, offset: u32) -> Option<(u32, u32)> {
    let off = usize::try_from(offset).ok()?;
    let head = source.get(..off)?;
    let newlines = head.bytes().filter(|&b| b == b'\n').count();
    let line_start = match head.rfind('\n') {
        Some(i) => i.checked_add(1)?,
        None => 0,
    };
    let column0 = off.checked_sub(line_start)?;
    to_line_column(newlines, column0)
}

/// 0 始まりの改行の数と列から、1 始まりの行・列を `u32` で作る。
fn to_line_column(newlines: usize, column0: usize) -> Option<(u32, u32)> {
    let line = u32::try_from(newlines.checked_add(1)?).ok()?;
    let column = u32::try_from(column0.checked_add(1)?).ok()?;
    Some((line, column))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::compile_diagnostic::offset_of_line_column;

    const SOURCES: [&str; 7] = [
        "",
        "ab\ncd",
        "ab\ncd\n",
        "ab\r\ncd\r\n",
        "\n\n",
        "aé\nあい🙂x",
        "🙂",
    ];

    #[test]
    fn empty_source() {
        assert_eq!(line_column_of_offset("", 0), Some((1, 1)));
        assert_eq!(line_column_of_offset("", 1), None);
        assert_eq!(Span::end_of_source(""), Some(Span::new(0, 0)));
    }

    #[test]
    fn multi_line_columns() {
        let s = "ab\ncd";
        let got: Vec<_> = (0..=5).map(|o| line_column_of_offset(s, o)).collect();
        assert_eq!(
            got,
            vec![
                Some((1, 1)),
                Some((1, 2)),
                Some((1, 3)),
                Some((2, 1)),
                Some((2, 2)),
                Some((2, 3)),
            ]
        );
        assert_eq!(line_column_of_offset(s, 6), None);
    }

    #[test]
    fn trailing_newline_gives_empty_last_line() {
        let s = "a\n";
        assert_eq!(Span::end_of_source(s), Some(Span::new(2, 0)));
        assert_eq!(line_column_of_offset(s, 2), Some((2, 1)));
    }

    #[test]
    fn carriage_return_belongs_to_line() {
        let s = "ab\r\ncd";
        assert_eq!(line_column_of_offset(s, 2), Some((1, 3)));
        assert_eq!(line_column_of_offset(s, 3), Some((1, 4)));
        assert_eq!(line_column_of_offset(s, 4), Some((2, 1)));
    }

    #[test]
    fn multibyte_columns_count_bytes() {
        let s = "あ🙂b";
        assert_eq!(line_column_of_offset(s, 3), Some((1, 4)));
        assert_eq!(line_column_of_offset(s, 7), Some((1, 8)));
        for mid in [1, 2, 4, 5, 6] {
            assert_eq!(line_column_of_offset(s, mid), None, "offset {mid}");
        }
    }

    #[test]
    fn round_trip_with_offset_of_line_column() {
        for s in SOURCES {
            for off in 0..=s.len() {
                let o = u32::try_from(off).unwrap();
                match line_column_of_offset(s, o) {
                    Some((l, c)) => {
                        assert!(s.is_char_boundary(off));
                        assert_eq!(offset_of_line_column(s, l, c), Some(o), "{s:?} {off}");
                    }
                    None => assert!(!s.is_char_boundary(off), "{s:?} {off}"),
                }
            }
            let past = u32::try_from(s.len()).unwrap() + 1;
            assert_eq!(line_column_of_offset(s, past), None);
        }
    }

    #[test]
    fn end_overflow() {
        assert_eq!(Span::new(u32::MAX, 0).end(), Some(u32::MAX));
        assert_eq!(Span::new(u32::MAX, 1).end(), None);
        assert_eq!(Span::new(u32::MAX - 1, 5).end(), None);
    }

    #[test]
    fn location_cases() {
        let s = "ab\ncd";
        let loc = Span::new(3, 2).location(s).unwrap();
        assert_eq!((loc.line, loc.column, loc.offset, loc.length), (2, 1, 3, 2));
        let point = Span::new(5, 0).location(s).unwrap();
        assert_eq!((point.line, point.column, point.length), (2, 3, 0));
        assert!(Span::new(4, 2).location(s).is_none());
        assert!(Span::new(u32::MAX, 1).location(s).is_none());
        let m = "あb";
        assert!(Span::new(1, 1).location(m).is_none());
        assert!(Span::new(0, 1).location(m).is_none());
        assert!(Span::new(0, 3).location(m).is_some());
    }

    #[test]
    fn conversion_bounds() {
        assert_eq!(to_line_column(0, 0), Some((1, 1)));
        let max = usize::try_from(u32::MAX).unwrap();
        assert_eq!(to_line_column(max - 1, max - 1), Some((u32::MAX, u32::MAX)));
        assert_eq!(to_line_column(max, 0), None);
        assert_eq!(to_line_column(0, max), None);
        assert_eq!(to_line_column(usize::MAX, 0), None);
        assert_eq!(to_line_column(0, usize::MAX), None);
    }
}
