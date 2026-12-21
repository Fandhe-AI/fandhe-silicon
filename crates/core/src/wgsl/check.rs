//! WGSL の意味の検査の入口（TASK-1618）。
//!
//! 構文・属性の形・名前解決・式と文の型検査（定数式の評価を含む）・属性の引数の値・`override` の宣言の検査をこの順に通し、
//! どれかが失敗したら最初の 1 件で止める。失敗は固定の英語の句と位置で、入力の断片を載せない。
//! 失敗は `ContractError::ArtifactRejected { kind: "wgsl", .. }` に写せる。

use super::WgslScalar;
use super::ast::{Declaration, TranslationUnit};
use super::attributes;
use super::const_eval::ConstEvaluator;
use super::entry::{REJECTION_KIND, SyntaxFailure, artifact_rejected, parse_source};
use super::overrides;
use super::resolve::{Resolution, SemanticError, resolve};
use super::typecheck::{Checker, LocalTypes};
use super::typecheck_stmt::check_bodies;
use super::types::Type;
use crate::compile_diagnostic::CompileDiagnostic;
use crate::error::ContractError;

/// 意味の検査の失敗（構文の誤りを含む）。診断は長さ 1 の一覧で、重大度 `Error`。
///
/// 外から構造体式では作れない。
///
/// ```compile_fail,E0639
/// use fandhe_silicon_core::wgsl::SemanticFailure;
/// let _ = SemanticFailure { message: "x", diagnostics: vec![] };
/// ```
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct SemanticFailure {
    message: &'static str,
    diagnostics: Vec<CompileDiagnostic>,
}

impl std::fmt::Display for SemanticFailure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "wgsl check error: {}", self.message)
    }
}

impl std::error::Error for SemanticFailure {}

impl SemanticFailure {
    fn semantic(error: SemanticError, source: &str) -> Self {
        Self {
            message: error.message(),
            diagnostics: vec![error.to_diagnostic(source)],
        }
    }

    fn syntax(failure: SyntaxFailure) -> Self {
        Self {
            message: failure.error().message(),
            diagnostics: failure.into_diagnostics(),
        }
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
                reason: self.message.to_string(),
            },
        }
    }
}

/// `override` の宣言の順の番号。宣言の添字ではなく、`override` の中での 0 始まりの序数。
///
/// 外からは作れない。[`CheckedModule::overrides`] が返す。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct OverrideIndex(u32);

impl OverrideIndex {
    pub(crate) fn new(index: u32) -> Self {
        Self(index)
    }

    /// 0 始まりの序数。
    pub fn get(self) -> u32 {
        self.0
    }
}

/// 検査を通した `override` の宣言 1 件の情報。
///
/// 外から構造体式では作れない。
///
/// ```compile_fail,E0639
/// use fandhe_silicon_core::wgsl::OverrideInfo;
/// let _ = OverrideInfo { index: todo!(), scalar: todo!(), id: None, has_default: false };
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub struct OverrideInfo {
    index: OverrideIndex,
    scalar: WgslScalar,
    id: Option<u32>,
    has_default: bool,
}

impl OverrideInfo {
    pub(crate) fn new(
        index: OverrideIndex,
        scalar: WgslScalar,
        id: Option<u32>,
        has_default: bool,
    ) -> Self {
        Self {
            index,
            scalar,
            id,
            has_default,
        }
    }

    /// 宣言の順の番号。
    pub fn index(&self) -> OverrideIndex {
        self.index
    }

    /// 宣言の型。型を書かない宣言は、初期値の型を具体化した型。
    pub fn scalar(&self) -> WgslScalar {
        self.scalar
    }

    /// `@id` の番号。無ければ `None`。
    pub fn id(&self) -> Option<u32> {
        self.id
    }

    /// 初期値を持つなら真。
    pub fn has_default(&self) -> bool {
        self.has_default
    }
}

/// 検査を通したモジュール。公開の口は `override` の一覧だけで、外からは作れない。
///
/// ```compile_fail,E0639
/// use fandhe_silicon_core::wgsl::CheckedModule;
/// let _ = CheckedModule { overrides: vec![] };
/// ```
#[derive(Clone)]
#[non_exhaustive]
pub struct CheckedModule {
    overrides: Vec<OverrideInfo>,
    unit: TranslationUnit,
    source: String,
    resolution: Resolution,
    id: u64,
}

// ソースと識別子を `Debug` に出さないため、一覧だけを出す。
impl std::fmt::Debug for CheckedModule {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CheckedModule")
            .field("overrides", &self.overrides)
            .finish_non_exhaustive()
    }
}

/// 検査のたびに新しい識別子を払い出す（入口点の所属の照合用。複製は同じ識別子を引き継ぐ）。
fn next_module_id() -> u64 {
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
    NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
}

impl CheckedModule {
    /// 生成元の識別子。
    pub(super) fn id(&self) -> u64 {
        self.id
    }

    /// 値の解決が保持する構文木・ソース・名前解決の結果。
    pub(super) fn parts(&self) -> (&TranslationUnit, &str, &Resolution) {
        (&self.unit, &self.source, &self.resolution)
    }

    /// `override` の宣言の一覧。宣言の順。
    pub fn overrides(&self) -> &[OverrideInfo] {
        &self.overrides
    }
}

/// WGSL のソースを構文から `override` の宣言まで検査する。最初の誤り 1 件で `Err` を返す。
///
/// ```
/// use fandhe_silicon_core::error::ContractError;
/// use fandhe_silicon_core::wgsl::check_source;
/// let module = check_source("@id(7) override a: f32 = 1.5;\noverride b = 2;").unwrap();
/// assert_eq!(module.overrides().len(), 2);
/// assert_eq!(module.overrides()[0].id(), Some(7));
/// let failure = check_source("const x = 1 / 0;").unwrap_err();
/// match failure.to_contract_error() {
///     ContractError::ArtifactRejected { kind, reason } => {
///         assert_eq!(kind, "wgsl");
///         assert_eq!(reason, "1:13: division by zero in a constant expression");
///     }
///     other => panic!("{other:?}"),
/// }
/// ```
pub fn check_source(source: &str) -> Result<CheckedModule, SemanticFailure> {
    let unit = parse_source(source).map_err(SemanticFailure::syntax)?;
    check(&unit, source)
        .map(|(overrides, resolution)| CheckedModule {
            overrides,
            unit,
            source: source.to_owned(),
            resolution,
            id: next_module_id(),
        })
        .map_err(|e| SemanticFailure::semantic(e, source))
}

/// 構文木を属性の形から `override` の宣言まで検査する。`source` は `unit` を作ったソース。
///
/// ```
/// use fandhe_silicon_core::wgsl::{check_unit, parse_source};
/// let src = "override k: u32;";
/// let unit = parse_source(src).unwrap();
/// let module = check_unit(&unit, src).unwrap();
/// assert!(!module.overrides()[0].has_default());
/// ```
pub fn check_unit(unit: &TranslationUnit, source: &str) -> Result<CheckedModule, SemanticFailure> {
    check(unit, source)
        .map(|(overrides, resolution)| CheckedModule {
            overrides,
            unit: unit.clone(),
            source: source.to_owned(),
            resolution,
            id: next_module_id(),
        })
        .map_err(|e| SemanticFailure::semantic(e, source))
}

fn check(
    unit: &TranslationUnit,
    source: &str,
) -> Result<(Vec<OverrideInfo>, Resolution), SemanticError> {
    // 属性の形は名前解決の前に照らす。
    attributes::check_shape(unit, source)?;
    let resolution = resolve(unit, source)?;
    let evaluator = ConstEvaluator::new(unit, source, &resolution);
    let count = |c: &Checker<'_>, e: &super::ast::Expression| evaluator.count(c, e);
    let checker = Checker::new(unit, source, &resolution, &count)?;
    // 型の誤りを定数の誤りより先に出すため、型だけの通しを先に行う。
    check_bodies(&checker, unit, &resolution, None)?;
    evaluator.module_constants(&checker)?;
    let locals = LocalTypes::default();
    for (slot, declaration) in unit.declarations.iter().enumerate() {
        let initializer = match declaration {
            Declaration::Variable(d) => d.initializer.as_ref(),
            Declaration::Override(d) => d.initializer.as_ref(),
            _ => None,
        };
        if let Some(e) = initializer
            && let Some(value) = evaluator.evaluate(&checker, &locals, e)?
        {
            // 宣言先の具体の型（`var` は格納する型）へ変換し、範囲外を拒否する。
            let target = u32::try_from(slot)
                .ok()
                .and_then(|n| checker.module_value(n))
                .map(|typed| match &typed.ty {
                    Type::Reference { store, .. } => (**store).clone(),
                    ty => ty.clone(),
                });
            if let Some(target) = target {
                evaluator.convert(value, &target.concretize(), e.span)?;
            }
        }
    }
    check_bodies(&checker, unit, &resolution, Some(&evaluator))?;
    attributes::check_values(&checker, &evaluator, unit, source)?;
    let overrides = overrides::check(&checker, &evaluator, unit, source)?;
    Ok((overrides, resolution))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::compile_diagnostic::DiagnosticSeverity;

    fn reason(source: &str) -> String {
        match check_source(source).expect_err(source).to_contract_error() {
            ContractError::ArtifactRejected { kind, reason } => {
                assert_eq!(kind, "wgsl");
                reason
            }
            other => panic!("{other:?}"),
        }
    }

    // TASK-1618: 段の順に最初の 1 件で止まる。
    #[test]
    fn stops_at_the_first_stage_that_fails() {
        // 構文が名前解決より先。
        assert_eq!(
            reason("fn f() { return 1 }\nconst a = nope;"),
            "1:19: expected ';'"
        );
        // 名前が型より先。
        assert_eq!(
            reason("const a: f32 = 1u;\nfn f() { let b = nope; }"),
            "2:18: unknown identifier"
        );
        // 型が定数の誤りより先。
        assert_eq!(
            reason("const a = 1 / 0;\nconst b: f32 = 1u;"),
            "2:16: initializer type does not match the declared type"
        );
        // 定数の誤りが override の宣言より先。
        assert_eq!(
            reason("override o: vec2<f32>;\nconst a = 1 / 0;"),
            "2:13: division by zero in a constant expression"
        );
        // 関数の本体の定数の誤りが override の宣言より先。
        assert!(reason("override o: vec2<f32>;\nfn f() { const a = 1 / 0; }").starts_with("2:"));
        // 関数の本体の誤りが属性の引数の値より先（属性がソースの前にあっても）。
        assert_eq!(
            reason("@group(-1) @binding(0) var<private> x: i32;\nfn f() { const a = 1 / 0; }"),
            "2:22: division by zero in a constant expression"
        );
        // 属性の引数の値が override の宣言より先（override がソースの前にあっても）。
        assert_eq!(
            reason("override o: vec2<f32>;\n@group(-1) @binding(0) var<private> x: i32;"),
            "2:8: attribute argument is out of range"
        );
    }

    // TASK-1618: 属性の誤りは名前解決より先で、構文の誤りは属性の誤りより先。
    #[test]
    fn attribute_errors_come_after_syntax_and_before_names() {
        assert_eq!(
            reason("@nope var<private> x: i32;\nconst a = missing;"),
            "1:1: unknown attribute"
        );
        assert_eq!(
            reason("@nope var<private> x: i32 = ;"),
            "1:29: expected expression"
        );
    }

    // TASK-1618: 関数の本体の定数式も評価する。
    #[test]
    fn evaluates_constant_subexpressions_in_bodies() {
        for body in [
            "const_assert false;",
            "const x = 1 / 0;",
            "let a = 1 / 0;",
            "var v = 1; v = 2 / 0;",
            "if 1 / 0 == 1 { }",
            "var v = 1; v += 1 / 0;",
            "const x = i32(3000000000);",
        ] {
            let source = format!("fn f() {{ {body} }}");
            assert!(check_source(&source).is_err(), "{body}");
        }
        for body in [
            "const_assert true;",
            "const x = 4 / 2; let a = x;",
            "var v = 1; v = v / 1;",
        ] {
            let source = format!("fn f() {{ {body} }}");
            assert!(check_source(&source).is_ok(), "{body}");
        }
    }

    // TASK-1618: モジュールの `var`・`override` の初期値の定数の部分式も評価する。
    #[test]
    fn evaluates_module_initializers() {
        assert!(check_source("var<private> v: i32 = 1 / 0;").is_err());
        assert!(check_source("override o: i32 = 1 / 0;").is_err());
        assert!(check_source("override a: i32 = 1;\noverride b: i32 = a / 2;").is_ok());
    }

    // TASK-1618: 抽象の定数式が入る具体の型の範囲外は拒否する。
    #[test]
    fn rejects_out_of_range_concretization() {
        for source in [
            "override o: u32 = -1;",
            "var<private> v: u32 = -1;",
            "fn f() { let x: i32 = 3000000000; }",
            "fn f() { var x: u32 = -1; }",
            "fn f() { var x = 3000000000; }",
            "fn f() { var x: u32 = 0; x = -1; }",
            "fn f() { var x: u32 = 0; x += -1; }",
            "fn f() { var x: u32 = 0; x <<= -1; }",
            "fn f() { var x: vec2<u32>; x += vec2(-1, 1); }",
            "fn g(a: u32) {}\nfn f() { g(-1); }",
            "fn g(a: u32) -> u32 { return a; }\nfn f() { let y = g(-1); }",
            "fn f() -> u32 { return -1; }",
            "fn f(s: i32) { switch s { case 3000000000: {} default: {} } }",
            "fn f(x: u32) { let y = x + -1; }",
            "fn f(x: u32) { let y = -1 + x; }",
            "fn f(x: u32) { let y = x * 2 + -1; }",
            "fn f(x: i32) { let y = x < 3000000000; }",
        ] {
            assert!(check_source(source).is_err(), "{source}");
        }
        for source in [
            "override o: u32 = 1;",
            "fn f() { let x: u32 = 4294967295; var y: i32 = -5; y = 2; }",
            "fn f() -> u32 { return 1; }",
            "fn f() { var x: u32 = 0; x += 1; x <<= 2; var y: i32 = 0; y -= 5; }",
            "fn g(a: u32) {}\nfn f() { g(1); g(4294967295); }",
            "fn f(x: u32, z: i32) { let y = x + 1; let w = z + -1; let v = x << 1; }",
        ] {
            assert!(check_source(source).is_ok(), "{source}");
        }
    }

    // TASK-1618: 一覧は宣言の順で、型・`@id`・既定値の有無を返す。
    #[test]
    fn lists_overrides_in_declaration_order() {
        let source = "const k = 3;\n@id(k) override a: u32;\nfn f() {}\noverride b = 1.5;\noverride c = 1;\n@id(65535) override d: bool = true;";
        let module = check_source(source).unwrap();
        let got: Vec<_> = module
            .overrides()
            .iter()
            .map(|o| (o.index().get(), o.scalar(), o.id(), o.has_default()))
            .collect();
        assert_eq!(
            got,
            vec![
                (0, WgslScalar::U32, Some(3), false),
                (1, WgslScalar::F32, None, true),
                (2, WgslScalar::I32, None, true),
                (3, WgslScalar::Bool, Some(65535), true),
            ]
        );
        assert!(check_source("fn f() {}").unwrap().overrides().is_empty());
    }

    // TASK-1618: 失敗は診断 1 件で、`ArtifactRejected` の reason は `<行>:<列>: <句>`。
    #[test]
    fn failure_maps_to_one_located_diagnostic() {
        let failure = check_source("override o: i32 = 1 / 0;").unwrap_err();
        assert_eq!(failure.diagnostics().len(), 1);
        assert_eq!(failure.diagnostics()[0].severity, DiagnosticSeverity::Error);
        assert!(failure.to_string().starts_with("wgsl check error: "));
        assert_eq!(failure.clone().into_diagnostics().len(), 1);
        let syntax = check_source("fn f() {").unwrap_err();
        assert_eq!(reason("fn f() {"), "1:9: unexpected end of source");
        assert_eq!(syntax.diagnostics().len(), 1);
    }

    // TASK-1618: 診断・reason・表示・Debug に識別子の綴りを載せず、句は 128 バイト以下。
    #[test]
    fn messages_do_not_carry_identifiers() {
        for source in [
            "@id(70000) override secretname: i32;",
            "override secretname: vec2<f32>;",
            "const secretname = 1 / 0;",
            "fn f() { let a: f32 = secretname; }",
        ] {
            let failure = check_source(source).unwrap_err();
            let d = &failure.diagnostics()[0];
            assert!(d.message.len() <= 128 && d.message.is_ascii());
            assert!(!d.message.contains("secretname"));
            assert!(!failure.to_string().contains("secretname"));
            assert!(!format!("{failure:?}").contains("secretname"));
            assert!(!reason(source).contains("secretname"));
        }
    }

    // TASK-1618: 構文木から入れる口も同じ結果を返す。
    #[test]
    fn check_unit_matches_check_source() {
        let source = "override a: i32 = 1 / 0;";
        let unit = parse_source(source).unwrap();
        assert_eq!(
            check_unit(&unit, source).unwrap_err(),
            check_source(source).unwrap_err()
        );
    }
}
