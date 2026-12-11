//! NVRTC のコンパイルのログから診断の一覧を作る純粋な部品（TASK-541）。
//! device にも NVRTC にも触れず、文字列だけを解析する。

#![cfg_attr(not(test), allow(dead_code))]

use fandhe_silicon_core::compile_diagnostic::{CompileDiagnostic, DiagnosticSeverity};

/// ログに `Error` の行が無いときの、ログが空のメッセージ。
const EMPTY_LOG_MESSAGE: &str = "NVRTC reported a compilation failure without a log";

/// NVRTC のログから診断の一覧を作る。
///
/// - 行ごとに `<名前>(<行>): <種別>: …` か、空白を含まない 1 語の前置きの形
///   （例 `nvrtc: error: …`）、または種別で始まる形だけを診断にする。ほかの行は捨てる。
/// - 種別は `error`・`catastrophic error` が `Error`、`warning` が `Warning`、
///   `remark`・`note` が `Info`。種別の後ろの ` #<数字>`・` #<数字>-D` は外して照らす。
/// - メッセージは前後の空白を除いた原文の 1 行。位置は付けない。順はログの順。
/// - `Error` が 1 件も無いときは、ログ全体（空なら固定の文）の `Error` を先頭に足す。
pub(super) fn diagnostics_from_log(log: &str) -> Vec<CompileDiagnostic> {
    let mut out: Vec<CompileDiagnostic> = log
        .split('\n')
        .filter_map(|line| parse_line(line.strip_suffix('\r').unwrap_or(line)))
        .collect();
    if !out.iter().any(|d| d.severity == DiagnosticSeverity::Error) {
        let whole = log.trim();
        let message = if whole.is_empty() {
            EMPTY_LOG_MESSAGE
        } else {
            whole
        };
        out.insert(
            0,
            CompileDiagnostic::new(DiagnosticSeverity::Error, message),
        );
    }
    out
}

fn parse_line(line: &str) -> Option<CompileDiagnostic> {
    let t = line.trim();
    let (head, rest) = t.split_once(": ")?;
    let severity = if let Some(s) = severity_of(head) {
        s
    } else if is_prefix(head) {
        severity_of(rest.split_once(": ")?.0)?
    } else {
        return None;
    };
    Some(CompileDiagnostic::new(severity, t))
}

/// `<名前>(<数字>)` か、空白を含まない 1 語。
fn is_prefix(head: &str) -> bool {
    if let Some(body) = head.strip_suffix(')')
        && let Some((name, digits)) = body.rsplit_once('(')
    {
        return !name.is_empty() && is_digits(digits);
    }
    !head.is_empty() && !head.contains(char::is_whitespace)
}

fn is_digits(s: &str) -> bool {
    !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit())
}

fn severity_of(word: &str) -> Option<DiagnosticSeverity> {
    let base = match word.split_once(" #") {
        Some((base, num)) => {
            if !is_digits(num.strip_suffix("-D").unwrap_or(num)) {
                return None;
            }
            base
        }
        None => word,
    };
    match base {
        "error" | "catastrophic error" => Some(DiagnosticSeverity::Error),
        "warning" => Some(DiagnosticSeverity::Warning),
        "remark" | "note" => Some(DiagnosticSeverity::Info),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SUMMARY: &str = "1 error detected in the compilation of \"default_program\".";

    fn sev(d: &[CompileDiagnostic]) -> Vec<DiagnosticSeverity> {
        d.iter().map(|x| x.severity).collect()
    }

    #[test]
    fn single_error_line_becomes_one_error() {
        let line = "default_program(3): error: identifier \"x\" is undefined";
        let d = diagnostics_from_log(&format!("{line}\n\n{SUMMARY}\n"));
        assert_eq!(sev(&d), [DiagnosticSeverity::Error]);
        assert_eq!(d[0].message, line);
        assert!(d[0].location.is_none());
    }

    #[test]
    fn error_and_warning_keep_the_log_order() {
        let log = "default_program(1): warning: unused\ndefault_program(2): error: bad\n";
        let d = diagnostics_from_log(log);
        assert_eq!(
            sev(&d),
            [DiagnosticSeverity::Warning, DiagnosticSeverity::Error]
        );
        assert!(d.iter().all(|x| x.location.is_none()));
    }

    #[test]
    fn catastrophic_error_maps_to_error() {
        let line = "default_program(1): catastrophic error: cannot open source file \"mma.h\"";
        let d = diagnostics_from_log(line);
        assert_eq!(sev(&d), [DiagnosticSeverity::Error]);
        assert_eq!(d[0].message, line);
    }

    #[test]
    fn numbered_error_maps_to_error() {
        let line = "default_program(2): error #20: identifier \"y\" is undefined";
        let d = diagnostics_from_log(line);
        assert_eq!(sev(&d), [DiagnosticSeverity::Error]);
        assert_eq!(d[0].message, line);
    }

    #[test]
    fn numbered_warning_with_d_suffix_maps_to_warning() {
        let log = "default_program(5): warning #177-D: variable \"z\" was declared but never referenced\ndefault_program(6): error: bad";
        let d = diagnostics_from_log(log);
        assert_eq!(
            sev(&d),
            [DiagnosticSeverity::Warning, DiagnosticSeverity::Error]
        );
    }

    #[test]
    fn remark_and_note_map_to_info() {
        let log = "default_program(1): remark: r\ndefault_program(2): note: n\ndefault_program(3): error: e";
        let d = diagnostics_from_log(log);
        assert_eq!(
            sev(&d),
            [
                DiagnosticSeverity::Info,
                DiagnosticSeverity::Info,
                DiagnosticSeverity::Error
            ]
        );
    }

    #[test]
    fn prefix_word_without_name_is_parsed() {
        let line = "nvrtc: error: invalid value for --gpu-architecture (-arch)";
        let d = diagnostics_from_log(line);
        assert_eq!(sev(&d), [DiagnosticSeverity::Error]);
        assert_eq!(d[0].message, line);
        assert!(d[0].location.is_none());
    }

    #[test]
    fn summary_and_other_lines_are_dropped() {
        let log = format!(
            "default_program(3): error: bad\n\n      int x = y;\n              ^\n\n{SUMMARY}\n"
        );
        let d = diagnostics_from_log(&log);
        assert_eq!(d.len(), 1);
        assert_eq!(d[0].message, "default_program(3): error: bad");
    }

    #[test]
    fn crlf_lines_are_parsed() {
        let d = diagnostics_from_log("a(1): error: one\r\na(2): warning: two\r\n");
        assert_eq!(d[0].message, "a(1): error: one");
        assert_eq!(d[1].message, "a(2): warning: two");
        assert_eq!(d.len(), 2);
    }

    #[test]
    fn warning_only_log_gets_a_leading_error_with_the_whole_log() {
        let log = format!("a(1): warning: w\n{SUMMARY}\n");
        let d = diagnostics_from_log(&log);
        assert_eq!(
            sev(&d),
            [DiagnosticSeverity::Error, DiagnosticSeverity::Warning]
        );
        assert_eq!(d[0].message, log.trim());
        assert!(d.iter().all(|x| x.location.is_none()));
    }

    #[test]
    fn summary_only_log_becomes_one_error() {
        let d = diagnostics_from_log(SUMMARY);
        assert_eq!(sev(&d), [DiagnosticSeverity::Error]);
        assert_eq!(d[0].message, SUMMARY);
    }

    #[test]
    fn empty_log_uses_the_fixed_message() {
        for log in ["", "  \n\t\n"] {
            let d = diagnostics_from_log(log);
            assert_eq!(sev(&d), [DiagnosticSeverity::Error]);
            assert_eq!(d[0].message, EMPTY_LOG_MESSAGE);
            assert!(d[0].location.is_none());
        }
    }

    #[test]
    fn multibyte_line_keeps_the_message() {
        let line = "default_program(1): error: 識別子 \"変数\" が未定義です";
        let d = diagnostics_from_log(line);
        assert_eq!(sev(&d), [DiagnosticSeverity::Error]);
        assert_eq!(d[0].message, line);
    }

    #[test]
    fn leading_and_trailing_spaces_are_trimmed() {
        let d = diagnostics_from_log("   a(1): error:  two  spaces   \n");
        assert_eq!(d[0].message, "a(1): error:  two  spaces");
    }
}
