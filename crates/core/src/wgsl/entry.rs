//! 入口の関数と、構文の誤りの `ContractError` への写し。
//!
//! どれも純粋関数で、ファイル・環境変数・時刻・背後実装に触れない。

use super::ast::TranslationUnit;
use super::error::SyntaxError;
use super::parser::parse;
use crate::compile_diagnostic::CompileDiagnostic;
use crate::error::ContractError;

/// `ContractError::ArtifactRejected` の `kind` に入れる名前。
pub const REJECTION_KIND: &str = "wgsl";

/// 構文の誤り 1 件と、その診断の一覧（長さ 1）。
///
/// 外から構造体式では作れない。
///
/// ```compile_fail,E0639
/// use fandhe_silicon_core::wgsl::SyntaxFailure;
/// let _ = SyntaxFailure { error: todo!(), diagnostics: vec![] };
/// ```
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct SyntaxFailure {
    error: SyntaxError,
    diagnostics: Vec<CompileDiagnostic>,
}

impl std::fmt::Display for SyntaxFailure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "wgsl syntax error: {}", self.error)
    }
}

impl std::error::Error for SyntaxFailure {}

impl SyntaxFailure {
    /// 元の構文の誤り。
    pub fn error(&self) -> &SyntaxError {
        &self.error
    }

    /// 診断の一覧。重大度 `Error` の 1 件で、位置が付く。
    pub fn diagnostics(&self) -> &[CompileDiagnostic] {
        &self.diagnostics
    }

    /// 診断の一覧を取り出す。
    pub fn into_diagnostics(self) -> Vec<CompileDiagnostic> {
        self.diagnostics
    }

    /// `ArtifactRejected` に写す。先頭の診断を [`artifact_rejected`] に当てる。
    pub fn to_contract_error(&self) -> ContractError {
        match self.diagnostics.first() {
            Some(d) => artifact_rejected(d),
            None => ContractError::ArtifactRejected {
                kind: REJECTION_KIND,
                reason: self.error.message().to_string(),
            },
        }
    }
}

/// WGSL のソースから翻訳単位を作る。最初の構文の誤りで `Err` を返す。
///
/// ```
/// use fandhe_silicon_core::wgsl::parse_source;
/// assert!(parse_source("fn f() { return; }").is_ok());
/// let failure = parse_source("fn f() { return 1 }").unwrap_err();
/// let d = &failure.diagnostics()[0];
/// assert_eq!(d.message, "expected ';'");
/// let loc = d.location.unwrap();
/// assert_eq!((loc.line, loc.column), (1, 19));
/// ```
pub fn parse_source(source: &str) -> Result<TranslationUnit, SyntaxFailure> {
    parse(source).map_err(|error| {
        let diagnostics = vec![error.to_diagnostic(source)];
        SyntaxFailure { error, diagnostics }
    })
}

/// 診断を `ArtifactRejected { kind: "wgsl", reason }` に写す。
///
/// `reason` は位置があれば `<行>:<列>: <文言>`、無ければ文言だけ。
///
/// ```
/// use fandhe_silicon_core::error::ContractError;
/// use fandhe_silicon_core::wgsl::{artifact_rejected, parse_source};
/// let failure = parse_source("fn f() {").unwrap_err();
/// match artifact_rejected(&failure.diagnostics()[0]) {
///     ContractError::ArtifactRejected { kind, reason } => {
///         assert_eq!(kind, "wgsl");
///         assert_eq!(reason, "1:9: unexpected end of source");
///     }
///     other => panic!("{other:?}"),
/// }
/// ```
pub fn artifact_rejected(diagnostic: &CompileDiagnostic) -> ContractError {
    let reason = match diagnostic.location {
        Some(l) => format!("{}:{}: {}", l.line, l.column, diagnostic.message),
        None => diagnostic.message.clone(),
    };
    ContractError::ArtifactRejected {
        kind: REJECTION_KIND,
        reason,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::compile_diagnostic::DiagnosticSeverity;
    use crate::error::FailureClass;

    // TASK-1617: 入口は診断 1 件（重大度 Error・位置つき）を返す。
    #[test]
    fn failure_has_one_located_error_diagnostic() {
        let f = parse_source("fn f() { a }").unwrap_err();
        assert_eq!(f.diagnostics().len(), 1);
        let d = &f.diagnostics()[0];
        assert_eq!(d.severity, DiagnosticSeverity::Error);
        assert!(d.location.is_some());
        assert_eq!(f.clone().into_diagnostics().len(), 1);
        assert!(f.to_string().starts_with("wgsl syntax error"));
    }

    // TASK-1617: 写しは kind と reason の形、失敗の種類を保つ。
    #[test]
    fn mapping_shape() {
        let src = "const a = 1;\nfn f() { _ += 1; }";
        let f = parse_source(src).unwrap_err();
        let e = f.to_contract_error();
        match &e {
            ContractError::ArtifactRejected { kind, reason } => {
                assert_eq!(*kind, "wgsl");
                assert_eq!(reason, "2:12: expected '='");
            }
            other => panic!("{other:?}"),
        }
        assert_eq!(e.failure_class(), FailureClass::Initialization);
        assert_eq!(
            e.to_string(),
            "artifact rejected (wgsl): 2:12: expected '='"
        );
    }

    // TASK-1617: 位置の無い診断は文言だけを reason にする。
    #[test]
    fn mapping_without_location() {
        let d = CompileDiagnostic::new(DiagnosticSeverity::Error, "x");
        match artifact_rejected(&d) {
            ContractError::ArtifactRejected { reason, .. } => assert_eq!(reason, "x"),
            other => panic!("{other:?}"),
        }
    }

    // TASK-1617: 入力の断片を診断・reason・Display に載せない。
    #[test]
    fn nothing_echoes_input() {
        let mark = "zqxmarker";
        for src in [
            format!("fn f() {{ {mark} ]"),
            format!("fn f() {{ let {mark} 1; }}"),
            format!("fn f() {{ {mark}(1 }}"),
            format!("fn f() {{ switch {mark} {{ }} }}"),
            format!("fn f() {{ for ({mark};;) {{}} }}"),
            format!("fn f() {{ @{mark} return; }}"),
        ] {
            let f = parse_source(&src).unwrap_err();
            let d = &f.diagnostics()[0];
            assert!(d.message.len() <= 128);
            assert!(!d.message.contains(mark));
            assert!(!f.to_string().contains(mark));
            assert!(!f.to_contract_error().to_string().contains(mark), "{src}");
        }
    }

    // TASK-1617: 固定の種の入力でパニックせず、誤りの範囲がソースの内側に収まる。
    #[test]
    fn pseudo_random_statements() {
        let alphabet = [
            "fn f() {",
            "}",
            "{",
            "(",
            ")",
            "[",
            "]",
            ";",
            ",",
            ":",
            "=",
            "+=",
            "++",
            "<",
            ">",
            "if",
            "else",
            "switch",
            "case",
            "default",
            "loop",
            "continuing",
            "break",
            "for",
            "while",
            "return",
            "let",
            "var",
            "const",
            "discard",
            "continue",
            "_",
            "*",
            "&",
            "a",
            "b",
            "1",
            "@x",
            " ",
            "\n",
            "$",
            "変",
        ];
        let mut state: u64 = 0x1234_5678_9abc_def1;
        let mut next = || {
            state = state
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407);
            usize::try_from(state >> 33).unwrap()
        };
        let (mut ok, mut bad) = (0, 0);
        for _ in 0..8000 {
            let n = next() % 14;
            let mut src = String::from("fn f() {");
            for _ in 0..n {
                src.push_str(alphabet[next() % alphabet.len()]);
                src.push(' ');
            }
            if next() % 2 == 0 {
                src.push('}');
            }
            match parse_source(&src) {
                Ok(_) => ok += 1,
                Err(f) => {
                    bad += 1;
                    let end = f.error().span().end().unwrap();
                    assert!(usize::try_from(end).unwrap() <= src.len(), "{src:?}");
                    assert!(f.diagnostics()[0].location.is_some(), "{src:?}");
                }
            }
        }
        assert!(ok > 50 && bad > 50, "ok={ok} bad={bad}");
    }
}
