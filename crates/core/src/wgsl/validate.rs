//! 検査を通したモジュールの検証の入口と走査の土台（TASK-1619）。crate の中だけにある。
//!
//! 入口点ごとに届く関数と宣言ごとの段の和を求め、全部の関数の本体を型づけの流れで 1 回たどる。
//! 失敗は固定の英語の句と位置で、入力の断片を載せない。panic せず、新しい再帰を持たない。

use std::cell::{Cell, RefCell};
use std::collections::HashMap;

use super::acceptance::{EnabledExtensions, missing_declaration};
use super::ast::{Declaration, FunctionDecl};
use super::check::CheckedModule;
use super::const_eval::ConstEvaluator;
use super::const_eval::ConstValue;
use super::entry::artifact_rejected;
use super::reachable::reachable_declarations;
use super::resolve::{Resolution, SemanticError};
use super::span::Span;
use super::typecheck::{Checker, LocalTypes};
use super::typecheck_stmt::{Seen, observe_bodies};
use super::validate_accept::{Acceptor, RuleFailure};
use super::validate_entry::check_entry_io;
use super::validate_flow::check_flow;
use super::validate_index::check_indices;
use super::validate_layout::{LayoutFailure, check_layouts};
use super::validate_types::check_declaration_types;
use super::validate_uniformity::check_uniformity;
use super::validate_usage::check_entry_usage;
use crate::binding::ShaderStageSet;
use crate::capability::{
    BackendKind, Capabilities, CapabilityEvidence, CapabilityLevel, CapabilityQuery, FeatureId,
    LimitsTable,
};
use crate::compile_diagnostic::{CompileDiagnostic, DiagnosticLocation, DiagnosticSeverity};
use crate::error::ContractError;
use crate::texture_format::TextureFormat;
use crate::texture_format_features::{TextureFormatFeature, TextureFormatFeatures};

/// 検証の手数の上限。
const MAX_VALIDATION_STEPS: u64 = 1_048_576;

/// 手数が上限を超えたときの固定の句。
pub(super) const TOO_MANY_STEPS: &str = "too many validation steps";

/// 検証の手数の数え。1 つの検証で共有する。
pub(super) struct Budget {
    used: Cell<u64>,
    limit: u64,
}

impl Budget {
    fn new() -> Self {
        Self::with_limit(MAX_VALIDATION_STEPS)
    }

    pub(super) fn with_limit(limit: u64) -> Self {
        Self {
            used: Cell::new(0),
            limit,
        }
    }

    /// `amount` 手を数える。上限を超えたら `span` の位置で拒否する。
    pub(super) fn tick(&self, amount: u64, span: Span) -> Result<(), SemanticError> {
        match self.used.get().checked_add(amount) {
            Some(total) if total <= self.limit => {
                self.used.set(total);
                Ok(())
            }
            _ => Err(SemanticError::new(TOO_MANY_STEPS, span)),
        }
    }
}

/// 検証の失敗。診断は重大度 `Error` の 1 件で、拒否の値と同じ内容を持つ。
/// 受けない束縛を指す `Unsupported` のときは、診断が空になる。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ValidationFailure {
    diagnostics: Vec<CompileDiagnostic>,
    rejection: ContractError,
}

impl ValidationFailure {
    /// 意味の検査の誤りから作る。拒否は診断を `artifact_rejected` に当てたもの。
    pub(super) fn semantic(error: SemanticError, source: &str) -> Self {
        let diagnostic = error.to_diagnostic(source);
        Self {
            rejection: artifact_rejected(&diagnostic),
            diagnostics: vec![diagnostic],
        }
    }

    /// 受理の規則の関数が返した拒否を、そのまま運ぶ。
    /// 診断の文言は、`reason` から `location` の前置きを除いたもの。
    pub(super) fn rejection(error: ContractError, location: Option<DiagnosticLocation>) -> Self {
        let message = match &error {
            ContractError::ArtifactRejected { reason, .. } => {
                let prefix = location.map(|l| format!("{}:{}: ", l.line, l.column));
                prefix
                    .as_deref()
                    .and_then(|p| reason.strip_prefix(p))
                    .unwrap_or(reason)
                    .to_string()
            }
            other => other.to_string(),
        };
        let diagnostic = CompileDiagnostic::new(DiagnosticSeverity::Error, message);
        let diagnostic = match location {
            Some(l) => diagnostic.with_location(l),
            None => diagnostic,
        };
        Self {
            diagnostics: vec![diagnostic],
            rejection: error,
        }
    }

    /// 位置の無い拒否に、`span` の行・列の前置きを付けて運ぶ。位置が作れなければ前置きなし。
    pub(super) fn located(error: ContractError, span: Span, source: &str) -> Self {
        let location = span.location(source);
        let error = match (error, location) {
            (ContractError::ArtifactRejected { kind, reason }, Some(l)) => {
                ContractError::ArtifactRejected {
                    kind,
                    reason: format!("{}:{}: {reason}", l.line, l.column),
                }
            }
            (other, _) => other,
        };
        Self::rejection(error, location)
    }

    /// 診断を持たない `Unsupported` の失敗。
    pub(super) fn unsupported(op: &'static str, backend: BackendKind) -> Self {
        Self {
            diagnostics: Vec::new(),
            rejection: ContractError::Unsupported { op, backend },
        }
    }

    /// 診断の一覧。
    pub fn diagnostics(&self) -> &[CompileDiagnostic] {
        &self.diagnostics
    }

    /// 診断の一覧を取り出す。
    pub fn into_diagnostics(self) -> Vec<CompileDiagnostic> {
        self.diagnostics
    }

    /// 拒否の値。
    pub fn to_contract_error(&self) -> ContractError {
        self.rejection.clone()
    }
}

impl std::fmt::Display for ValidationFailure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self.diagnostics.first() {
            Some(d) => write!(f, "wgsl validation error: {}", d.message),
            None => write!(f, "wgsl validation error: {}", self.rejection),
        }
    }
}

impl std::error::Error for ValidationFailure {}

/// 規則だけを照らすための能力の値。全部の鍵に `S6` を返す。
///
/// これで `Ok` になっても受理を意味しない。
pub(super) struct RulesOnly;

static RULES_ONLY_LIMITS: LimitsTable = LimitsTable {
    max_buffer_bytes: u64::MAX,
    max_dispatch_dims: [u32::MAX; 3],
    max_texture_size: u32::MAX,
};

impl Capabilities for RulesOnly {
    fn query(&self, _feature: FeatureId) -> CapabilityLevel {
        CapabilityLevel::S6
    }

    fn limits(&self) -> &LimitsTable {
        &RULES_ONLY_LIMITS
    }

    /// 形式によらず、全部の要素を `S6` にする（既定の実装は根拠が無く、storage の照合が全部落ちる）。
    fn texture_format_features(&self, _format: TextureFormat) -> TextureFormatFeatures {
        let all: Vec<_> = TextureFormatFeature::ALL
            .iter()
            .map(|&f| (f, RULES_ONLY_QUERY))
            .collect();
        TextureFormatFeatures::new(RULES_ONLY_QUERY, &all)
            .unwrap_or_else(|_| TextureFormatFeatures::capture_failed())
    }
}

const RULES_ONLY_QUERY: CapabilityQuery = CapabilityQuery {
    level: CapabilityLevel::S6,
    unsupported_reason: None,
    evidence: Some(CapabilityEvidence::ImplementationLedger),
};

/// 段の属性の名前から段の集合を引く。段の属性でなければ `NONE`。
fn stage_set(name: &str) -> ShaderStageSet {
    match name {
        "compute" => ShaderStageSet::COMPUTE,
        "vertex" => ShaderStageSet::VERTEX,
        "fragment" => ShaderStageSet::FRAGMENT,
        "task" => ShaderStageSet::TASK,
        "mesh" => ShaderStageSet::MESH,
        "ray_generation" => ShaderStageSet::RAY_GENERATION,
        "any_hit" => ShaderStageSet::ANY_HIT,
        "closest_hit" => ShaderStageSet::CLOSEST_HIT,
        "miss" => ShaderStageSet::MISS,
        _ => ShaderStageSet::NONE,
    }
}

/// 関数の段の属性が指す段。無ければ `NONE`。
pub(super) fn function_stage(function: &FunctionDecl, source: &str) -> ShaderStageSet {
    function
        .attributes
        .iter()
        .filter_map(|a| a.name.text(source))
        .map(stage_set)
        .find(|s| *s != ShaderStageSet::NONE)
        .unwrap_or(ShaderStageSet::NONE)
}

/// 入口点 1 件と、そこから届く関数。
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct EntryPoint {
    pub(super) declaration: u32,
    pub(super) stage: ShaderStageSet,
    /// 入口点自身を含む、届く関数の宣言の添字（昇順）。
    pub(super) functions: Vec<u32>,
    /// 届く `var` の宣言の添字（昇順）。
    pub(super) variables: Vec<u32>,
}

/// 検証を通ったモジュールの途中の結果。crate の中だけで使う。
#[derive(Debug)]
pub(super) struct Validated<'m> {
    module: &'m CheckedModule,
    entries: Vec<EntryPoint>,
    stages: Vec<ShaderStageSet>,
    enabled: EnabledExtensions,
}

impl<'m> Validated<'m> {
    /// 入口点。宣言の順。
    pub(super) fn entries(&self) -> &[EntryPoint] {
        &self.entries
    }

    /// 宣言から届く段の和。届かない宣言と範囲外は `NONE`。
    pub(super) fn stages_of(&self, declaration: u32) -> ShaderStageSet {
        usize::try_from(declaration)
            .ok()
            .and_then(|i| self.stages.get(i))
            .copied()
            .unwrap_or(ShaderStageSet::NONE)
    }

    /// `enable` の名前の集合。
    pub(super) fn enabled(&self) -> &EnabledExtensions {
        &self.enabled
    }

    /// 検査を通したモジュール。
    pub(super) fn module(&self) -> &'m CheckedModule {
        self.module
    }
}

/// 入口点と宣言ごとの段の和を求める。
fn entry_points(
    module: &CheckedModule,
    budget: &Budget,
) -> Result<(Vec<EntryPoint>, Vec<ShaderStageSet>), SemanticError> {
    let (unit, source, _) = module.parts();
    let mut stages = vec![ShaderStageSet::NONE; unit.declarations.len()];
    let mut entries = Vec::new();
    for (index, declaration) in unit.declarations.iter().enumerate() {
        let Declaration::Function(function) = declaration else {
            continue;
        };
        let stage = function_stage(function, source);
        if stage == ShaderStageSet::NONE {
            continue;
        }
        let number = u32::try_from(index)
            .map_err(|_| SemanticError::new(TOO_MANY_STEPS, function.name.span))?;
        // 走査は宣言の数だけの配列を毎回初期化するので、走査の前に入口点ごとに宣言の数を計上する。
        budget.tick(
            u64::try_from(unit.declarations.len()).unwrap_or(u64::MAX),
            function.name.span,
        )?;
        let reached = reachable_declarations(module, number);
        let count = u64::try_from(reached.len()).unwrap_or(u64::MAX);
        budget.tick(count.max(1), function.name.span)?;
        let mut functions = Vec::new();
        let mut variables = Vec::new();
        for &d in &reached {
            let Some(slot) = usize::try_from(d).ok().and_then(|i| stages.get_mut(i)) else {
                continue;
            };
            *slot |= stage;
            match usize::try_from(d)
                .ok()
                .and_then(|i| unit.declarations.get(i))
            {
                Some(Declaration::Function(_)) => functions.push(d),
                Some(Declaration::Variable(_)) => variables.push(d),
                _ => {}
            }
        }
        entries.push(EntryPoint {
            declaration: number,
            stage,
            functions,
            variables,
        });
    }
    Ok((entries, stages))
}

const CASE_NOT_INTEGER: &str = "case value is not an integer constant";
const DUPLICATE_CASE: &str = "duplicate case value in switch";
const RULE_STOP: &str = "type rule rejected";
const INTERNAL_BORROW: &str = "validation state is unavailable";
const ENABLE_BINDING_ARRAY: &str = "wgpu_binding_array";

/// 型 `binding_array` の使用に `enable wgpu_binding_array` があるか。能力は問い合わせない。
///
/// モジュールのどこにあっても、入口点から届くかに依らず照らす。拒否の位置は、ソースで最初の使用の語。
fn check_binding_array_enabled(
    resolution: &Resolution,
    enabled: &EnabledExtensions,
    source: &str,
) -> Result<(), ValidationFailure> {
    match resolution.first_binding_array() {
        Some(span) if !enabled.contains(ENABLE_BINDING_ARRAY) => Err(ValidationFailure::located(
            missing_declaration("binding_array", &[ENABLE_BINDING_ARRAY], None),
            span,
            source,
        )),
        _ => Ok(()),
    }
}

pub(super) fn validate_with<'m>(
    module: &'m CheckedModule,
    budget: &Budget,
) -> Result<Validated<'m>, ValidationFailure> {
    let (unit, source, _) = module.parts();
    let failed = |e: SemanticError| ValidationFailure::semantic(e, source);
    let (entries, stages) = entry_points(module, budget).map_err(failed)?;
    let flow = check_flow(unit, budget).map_err(failed)?;
    let case_spans = flow.case_spans;
    let (_, _, resolution) = module.parts();
    let evaluator = ConstEvaluator::new(unit, source, resolution);
    let count = |c: &Checker<'_>, e: &super::ast::Expression| evaluator.count(c, e);
    let checker = Checker::new(unit, source, resolution, &count).map_err(failed)?;
    let enabled = EnabledExtensions::from_unit(unit, source);
    check_binding_array_enabled(resolution, &enabled, source)?;
    check_declaration_types(&checker, unit, source, resolution, budget).map_err(failed)?;
    check_layouts(
        &checker,
        unit,
        source,
        resolution,
        &evaluator,
        &|_| None,
        budget,
    )
    .map_err(|e| match e {
        LayoutFailure::Semantic(e) => failed(e),
        LayoutFailure::Rule { error, span } => ValidationFailure::located(error, span, source),
    })?;
    let acceptor =
        Acceptor::new(&checker, unit, source, resolution, &enabled, budget).map_err(failed)?;
    let rule_error = |e: RuleFailure| match e {
        RuleFailure::Semantic(e) => failed(e),
        RuleFailure::Rule { error, span } => ValidationFailure::located(error, span, source),
    };
    acceptor
        .declarations(&checker, unit, &stages)
        .map_err(rule_error)?;
    acceptor
        .attributes(&checker, unit, &stages)
        .map_err(rule_error)?;
    let rule_slot: RefCell<Option<(ContractError, Span)>> = RefCell::new(None);
    let seen_cases: RefCell<HashMap<u32, HashMap<i128, Span>>> = RefCell::new(HashMap::new());
    let observer = |checker: &Checker<'_>, locals: &LocalTypes, seen: Seen<'_>| {
        let span = match seen {
            Seen::Expression(e) => e.span,
            Seen::Call(c) => c.span,
            Seen::Type(t) => t.span,
            Seen::Write { span, .. } => span,
        };
        budget.tick(1, span)?;
        check_indices(checker, locals, &seen, &evaluator, budget)?;
        match acceptor.seen(checker, locals, &seen, &stages) {
            Ok(()) => {}
            Err(RuleFailure::Semantic(e)) => return Err(e),
            Err(RuleFailure::Rule { error, span }) => {
                let mut slot = rule_slot
                    .try_borrow_mut()
                    .map_err(|_| SemanticError::new(INTERNAL_BORROW, span))?;
                *slot = Some((error, span));
                return Err(SemanticError::new(RULE_STOP, span));
            }
        }
        let (Seen::Expression(e), Some(&switch)) = (&seen, case_spans.get(&span)) else {
            return Ok(());
        };
        // 範囲は検査の段で共通の型に対して照らし済みなので、整数の値は型の変換で変わらない。
        let value = match evaluator.evaluate(checker, locals, e)? {
            Some(ConstValue::Scalar(v)) => v.as_int(),
            _ => None,
        }
        .ok_or_else(|| SemanticError::new(CASE_NOT_INTEGER, span))?;
        let mut all = seen_cases
            .try_borrow_mut()
            .map_err(|_| SemanticError::new(INTERNAL_BORROW, span))?;
        match all.entry(switch).or_default().insert(value, span) {
            Some(previous) if previous != span => Err(SemanticError::new(DUPLICATE_CASE, span)),
            _ => Ok(()),
        }
    };
    observe_bodies(&checker, unit, resolution, &observer).map_err(|e| match rule_slot.take() {
        Some((error, span)) => ValidationFailure::located(error, span, source),
        None => failed(e),
    })?;
    check_entry_usage(
        &checker,
        unit,
        source,
        &evaluator,
        &entries,
        &stages,
        &flow.discards,
        budget,
    )
    .map_err(failed)?;
    check_entry_io(
        &checker,
        (unit, source, resolution),
        &evaluator,
        &enabled,
        &entries,
        budget,
    )
    .map_err(rule_error)?;
    check_uniformity(&checker, (unit, source, resolution), budget).map_err(failed)?;
    Ok(Validated {
        module,
        entries,
        stages,
        enabled,
    })
}

/// 検査を通したモジュールを検証する入口。最初の 1 件で止める。
pub(super) fn validate(module: &CheckedModule) -> Result<Validated<'_>, ValidationFailure> {
    validate_with(module, &Budget::new())
}

#[cfg(test)]
mod tests {
    use super::super::WgslScalar;
    use super::super::check::check_source;
    use super::super::extensions::first_satisfied;
    use super::super::parser::MAX_NESTING_DEPTH;
    use super::super::type_rules::check_scalar_type;
    use super::*;
    use crate::capability_requirement::satisfies;
    use crate::feature_key::FEATURE_QUERY_KEYS;

    fn module(source: &str) -> CheckedModule {
        check_source(source).unwrap()
    }

    const SHARED: &str = "@compute @workgroup_size(1) fn c() { h(); }\n\
        @fragment fn g() -> @location(0) vec4f { h(); return vec4f(); }\n\
        fn h() {}\nfn u() {}";

    // TASK-1619: 入口点が無くても、あっても受理される。
    #[test]
    fn accepts_modules() {
        assert!(validate(&module("fn f() {}")).is_ok());
        assert!(validate(&module(SHARED)).is_ok());
    }

    // TASK-1619: 補助の関数は呼び出し元の段の和になり、届かない関数は NONE。
    #[test]
    fn stage_union() {
        let m = module(SHARED);
        let v = validate(&m).unwrap();
        assert!(std::ptr::eq(v.module(), &m));
        assert_eq!(v.stages_of(0), ShaderStageSet::COMPUTE);
        assert_eq!(v.stages_of(1), ShaderStageSet::FRAGMENT);
        assert_eq!(
            v.stages_of(2),
            ShaderStageSet::COMPUTE | ShaderStageSet::FRAGMENT
        );
        assert_eq!(v.stages_of(3), ShaderStageSet::NONE);
        assert_eq!(v.stages_of(99), ShaderStageSet::NONE);
        let e = v.entries();
        assert_eq!(e.len(), 2);
        assert_eq!((e[0].declaration, e[0].stage), (0, ShaderStageSet::COMPUTE));
        assert_eq!(e[0].functions, vec![0, 2]);
        assert_eq!(e[1].functions, vec![1, 2]);
    }

    // TASK-1619: 関数でない宣言は functions に入らない。
    #[test]
    fn functions_only() {
        let m = module(
            "const k = 1u;\nvar<private> p: u32;\n@compute @workgroup_size(k) fn e() { p = k; }",
        );
        let v = validate(&m).unwrap();
        assert_eq!(v.entries()[0].functions, vec![2]);
        assert_eq!(v.entries()[0].variables, vec![1]);
        assert_eq!(v.stages_of(0), ShaderStageSet::COMPUTE);
        assert_eq!(v.stages_of(1), ShaderStageSet::COMPUTE);
    }

    // TASK-1619: 段の名前の表。
    #[test]
    fn stage_names() {
        let table = [
            ("compute", ShaderStageSet::COMPUTE),
            ("vertex", ShaderStageSet::VERTEX),
            ("fragment", ShaderStageSet::FRAGMENT),
            ("task", ShaderStageSet::TASK),
            ("mesh", ShaderStageSet::MESH),
            ("ray_generation", ShaderStageSet::RAY_GENERATION),
            ("any_hit", ShaderStageSet::ANY_HIT),
            ("closest_hit", ShaderStageSet::CLOSEST_HIT),
            ("miss", ShaderStageSet::MISS),
        ];
        for (name, set) in table {
            assert_eq!(stage_set(name), set);
        }
        assert_eq!(stage_set("workgroup_size"), ShaderStageSet::NONE);
        assert_eq!(stage_set(""), ShaderStageSet::NONE);
    }

    // TASK-1619: override の初期値の先は段の和に入らない。
    #[test]
    fn override_initializer_not_reached() {
        let m =
            module("const k = 2u;\noverride n: u32 = k;\n@compute @workgroup_size(n) fn e() {}");
        let v = validate(&m).unwrap();
        assert_eq!(v.stages_of(1), ShaderStageSet::COMPUTE);
        assert_eq!(v.stages_of(0), ShaderStageSet::NONE);
    }

    // TASK-1619: 規則だけの能力は全部の鍵で S6 を返し、規則の違反は能力に依らず残る。
    #[test]
    fn rules_only_capabilities() {
        let caps = RulesOnly;
        for &key in FEATURE_QUERY_KEYS {
            assert_eq!(caps.query(key), CapabilityLevel::S6);
        }
        for level in [
            CapabilityLevel::S1,
            CapabilityLevel::S2,
            CapabilityLevel::S3,
            CapabilityLevel::S4,
            CapabilityLevel::S5,
            CapabilityLevel::S6,
        ] {
            assert!(satisfies(caps.query(FEATURE_QUERY_KEYS[0]), level));
        }
        assert!(first_satisfied(FEATURE_QUERY_KEYS, &caps).is_ok());
        assert_eq!(caps.limits().max_texture_size, u32::MAX);
        assert_eq!(caps.limits().max_buffer_bytes, u64::MAX);
        assert_eq!(caps.limits().max_dispatch_dims, [u32::MAX; 3]);
        let without = module("fn f() {}");
        let with = module("enable f16;\nfn f() {}");
        let enabled = |m: &CheckedModule| {
            let (unit, source, _) = m.parts();
            EnabledExtensions::from_unit(unit, source)
        };
        assert!(check_scalar_type(WgslScalar::F16, None, &enabled(&without), None, &caps).is_err());
        assert!(check_scalar_type(WgslScalar::F16, None, &enabled(&with), None, &caps).is_ok());
        let v = validate(&with).unwrap();
        assert!(check_scalar_type(WgslScalar::F16, None, v.enabled(), None, &caps).is_ok());
    }

    fn reason_of(source: &str) -> Option<String> {
        match validate(&module(source)).err()?.to_contract_error() {
            ContractError::ArtifactRejected { kind, reason } => {
                assert_eq!(kind, "wgsl");
                Some(reason)
            }
            other => panic!("unexpected {other:?}"),
        }
    }

    // TASK-1639: `enable` の無い型 `binding_array` は、使う場所に依らず、ソースで最初の語の位置で拒否する。
    #[test]
    fn binding_array_needs_its_enable() {
        let var = "@group(0) @binding(0) var t: binding_array<texture_2d<f32>, 4>;";
        let used = format!(
            "{var}\n@compute @workgroup_size(1) fn e() {{ _ = textureLoad(t[0], vec2u(0), 0); }}"
        );
        for (source, place) in [
            (used.as_str(), "1:30"),
            (var, "1:30"),
            (
                "@group(0) @binding(0) var<uniform> t: binding_array<S, 4>;\nstruct S { a: vec4f }",
                "1:39",
            ),
            ("alias A = binding_array<sampler, 4>;", "1:11"),
            (
                "@group(0) @binding(0) var t: A;\nalias A = binding_array<sampler, 4>;",
                "2:11",
            ),
            (
                "struct S { a: u32,\n  b: binding_array<sampler, 4> }",
                "2:6",
            ),
            ("fn f(a: binding_array<sampler, 4>) {}", "1:9"),
            (
                "fn f(a: ptr<function, binding_array<sampler, 4>>) {}",
                "1:23",
            ),
            (
                "fn f() -> binding_array<sampler, 4> { return f2(); }\n\
                fn f2() -> binding_array<sampler, 4> { return g; }\n\
                @group(0) @binding(0) var g: binding_array<sampler, 4>;",
                "1:11",
            ),
            // 型の規則の違反より先に返る。
            ("var<private> t: binding_array<u32, 4>;", "1:17"),
        ] {
            let expected = format!(
                "{place}: language rule not satisfied: binding_array: enable wgpu_binding_array"
            );
            assert_eq!(reason_of(source), Some(expected.clone()), "{source}");
            // 1 行目に別の名前の `enable` だけを足すと、行だけが 1 つ進む。
            let (line, rest) = expected.split_once(':').unwrap();
            let moved = format!("{}:{rest}", line.parse::<u32>().unwrap() + 1);
            let other = format!("enable f16, wgpu_ray_query;\n{source}");
            assert_eq!(reason_of(&other), Some(moved), "{other}");
        }
        let failure = validate(&module(var)).unwrap_err();
        assert_eq!(failure.diagnostics().len(), 1);
        let location = failure.diagnostics()[0].location.unwrap();
        assert_eq!((location.line, location.column), (1, 30));
        assert_eq!(
            reason_of(&format!("enable wgpu_binding_array;\n{var}")),
            None
        );
        assert_eq!(
            reason_of(&format!("enable f16;\nenable wgpu_binding_array;\n{var}")),
            None
        );
    }

    // TASK-1639: 利用者が宣言した名前 `binding_array` は、`enable` を要らない。
    #[test]
    fn declared_binding_array_name_is_not_the_type() {
        for source in [
            "struct binding_array { a: u32 }\nvar<private> p: binding_array;",
            "alias binding_array = u32;\nvar<private> p: binding_array;",
            "fn f() { let binding_array = 1u; _ = binding_array; }",
        ] {
            assert_eq!(reason_of(source), None, "{source}");
        }
    }

    // TASK-1619: 手数の上限を超えると位置つきの固定の句で拒否する。
    #[test]
    fn step_limit_rejects() {
        let m = module("fn secret_name() { let a = 1 + 2 + 3; }");
        let failure = validate_with(&m, &Budget::with_limit(0)).unwrap_err();
        let ContractError::ArtifactRejected { kind, reason } = failure.to_contract_error() else {
            panic!("not a rejection");
        };
        assert_eq!(kind, "wgsl");
        assert!(reason.ends_with(": too many validation steps"));
        assert!(reason.len() <= 128);
        assert!(!reason.contains("secret_name"));
        assert!(validate_with(&m, &Budget::with_limit(1 << 20)).is_ok());
        let entry = module("@compute @workgroup_size(1) fn e() {}");
        assert!(validate_with(&entry, &Budget::with_limit(0)).is_err());
    }

    // TASK-1619: 失敗の型の口。
    #[test]
    fn failure_shapes() {
        let source = "fn f() {}";
        let failure = ValidationFailure::semantic(
            SemanticError::new(TOO_MANY_STEPS, Span::new(0, 2)),
            source,
        );
        assert_eq!(failure.diagnostics().len(), 1);
        let d = &failure.diagnostics()[0];
        assert_eq!(d.severity, DiagnosticSeverity::Error);
        assert!(d.location.is_some());
        let ContractError::ArtifactRejected { kind, reason } = failure.to_contract_error() else {
            panic!("not a rejection");
        };
        assert_eq!(kind, "wgsl");
        assert!(reason.starts_with("1:1: "));
        assert!(failure.to_string().starts_with("wgsl validation error: "));
        assert_eq!(failure.clone().into_diagnostics(), failure.diagnostics());

        let location = DiagnosticLocation::new(3, 4, 10, 1);
        let given = ContractError::ArtifactRejected {
            kind: "wgsl",
            reason: "3:4: some fixed phrase".to_string(),
        };
        let carried = ValidationFailure::rejection(given.clone(), Some(location));
        assert_eq!(carried.to_contract_error(), given);
        assert_eq!(carried.diagnostics()[0].message, "some fixed phrase");
        assert_eq!(carried.diagnostics()[0].location, Some(location));
        let bare = ValidationFailure::rejection(
            ContractError::ArtifactRejected {
                kind: "wgsl",
                reason: "plain".to_string(),
            },
            None,
        );
        assert_eq!(bare.diagnostics()[0].message, "plain");
    }

    // TASK-1619: 深い入力でもスタックを溢れさせない。
    #[test]
    fn deep_expression_does_not_overflow() {
        let depth = MAX_NESTING_DEPTH - 8;
        let source = format!(
            "fn f() -> u32 {{ return {}1u{}; }}",
            "(".repeat(depth),
            ")".repeat(depth)
        );
        let m = check_source(&source).unwrap();
        assert!(validate(&m).is_ok());
    }
}
