//! compute の入口点 1 つ分の検証の入口と、検証済みの結果の型（TASK-1619）。
//!
//! 信頼しない WGSL のソースを、構文・意味・規則・入口点の解決・`override` の代入・
//! 束縛の集合・上限・能力の順に照らし、全部通ったときだけ結果を返す。
//! 失敗は固定の英語の句と位置で、入口点の名前や入力の断片を載せない。panic せず、新しい再帰を持たない。

use std::cell::RefCell;
use std::collections::HashSet;

use super::acceptance::{AddressSpace, EnabledExtensions};
use super::ast::{Declaration, Expression, FunctionDecl, VariableDecl};
use super::check::{CheckedModule, check_source};
use super::const_eval::ConstEvaluator;
use super::entry_point::{check_entry_point_name, resolve_compute_entry_located};
use super::extensions::{
    binding_array_variables, check_element_features, check_language_extensions_located,
};
use super::immediates::required_immediate_size;
use super::implicit_types::check_implicit_types_located;
use super::override_expressions::{OverrideEvaluation, resolve_override_expressions};
use super::program::EntryProgram;
use super::resolve::SemanticError;
use super::span::Span;
use super::typecheck::{Checker, LocalTypes};
use super::typecheck_stmt::{Seen, observe_bodies, observe_reached_bodies};
use super::types::Type;
use super::validate::{Budget, EntryPoint, ValidationFailure, validate};
use super::validate_accept::{Acceptor, RuleFailure};
use super::validate_entry::check_entry_io_with;
use super::validate_index::check_indices_with_counts;
use super::validate_layout::{
    LayoutFailure, Mode, OverrideCounts, StructLayout, check_reached_variable_layouts, layout_of,
    struct_layouts,
};
use super::validate_usage::variable_binding;
use super::workgroup_size::apply_override_values;
use crate::binding::ShaderStageSet;
use crate::capability::{BackendKind, Capabilities};
use crate::error::ContractError;
use crate::execution::PipelineConstant;
use crate::limit_value::LimitValue;
use crate::value_key::{
    LIMIT_MAX_COMPUTE_INVOCATIONS_PER_WORKGROUP, LIMIT_MAX_COMPUTE_WORKGROUP_SIZE_X,
    LIMIT_MAX_COMPUTE_WORKGROUP_SIZE_Y, LIMIT_MAX_COMPUTE_WORKGROUP_SIZE_Z,
};

/// 検証の手数の上限。
const MAX_STEPS: u64 = 1_048_576;

const BINDING_MISSING: &str = "resource binding is not in the provided set";
const SIZE_OVER_LIMIT: &str = "workgroup size exceeds the device limit";
const LIMIT_UNAVAILABLE: &str = "device limit value is unavailable";
const ENTRY_UNAVAILABLE: &str = "entry point is unavailable";
const RULE_STOP: &str = "type rule rejected";
const INTERNAL_BORROW: &str = "validation state is unavailable";

/// 束縛の 1 件。`@group` と `@binding` の組。
///
/// ```
/// use fandhe_silicon_core::wgsl::WgslBinding;
/// let b = WgslBinding::new(1, 2);
/// assert_eq!((b.group, b.binding), (1, 2));
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub struct WgslBinding {
    /// `@group` の値。
    pub group: u32,
    /// `@binding` の値。
    pub binding: u32,
}

impl WgslBinding {
    /// 組から作る。
    #[must_use]
    pub const fn new(group: u32, binding: u32) -> Self {
        Self { group, binding }
    }
}

/// storage のバッファに置く型の、最小の大きさと整列。[`WgslStorageBuffer::layout`] が持つ。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub struct WgslBufferLayout {
    /// 束縛に要る最小の大きさ（バイト）。長さを書かない配列は 1 要素と数える。
    pub min_size: u64,
    /// 型の整列（バイト）。2 の冪。
    pub align: u32,
}

/// 入口点から届く `var<storage>` 1 つ。[`ValidatedCompute::storage_buffers`] が返す。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub struct WgslStorageBuffer {
    /// `@group` と `@binding` の組。
    pub binding: WgslBinding,
    /// 型の最小の大きさと整列。求められない型なら `None`。
    pub layout: Option<WgslBufferLayout>,
}

/// 検証を通した compute の入口点。
///
/// 外から構造体式では作れない。[`validate_compute`] と [`validate_compute_for_slots`] が返す。
///
/// ```compile_fail,E0639
/// use fandhe_silicon_core::wgsl::ValidatedCompute;
/// let _ = ValidatedCompute { entry_point: String::new(), workgroup_size: [1, 1, 1] };
/// ```
#[derive(Clone)]
#[non_exhaustive]
pub struct ValidatedCompute {
    entry_point: String,
    workgroup_size: [u32; 3],
    storage_buffer_bindings: Vec<WgslBinding>,
    storage_buffers: Vec<WgslStorageBuffer>,
    immediate_size: u32,
    program: EntryProgram,
}

impl ValidatedCompute {
    /// CUDA C への変換の材料。
    pub(super) fn program(&self) -> &EntryProgram {
        &self.program
    }

    /// 入口点の名前。渡された名前そのまま。
    pub fn entry_point(&self) -> &str {
        &self.entry_point
    }

    /// `override` を代入した後の `@workgroup_size`。省いた次元は 1。
    pub fn workgroup_size(&self) -> [u32; 3] {
        self.workgroup_size
    }

    /// 入口点から届く `var<immediate>` の型の大きさ（バイト）。届かなければ 0。
    ///
    /// 型の間と末尾の詰め物を含む。配置との照らしは [`check_immediate_size`](super::check_immediate_size)。
    pub fn immediate_size(&self) -> u32 {
        self.immediate_size
    }

    /// 入口点から届く `var<storage>` の組。`(group, binding)` の昇順で重複なし。
    ///
    /// 要素が `binding_array` の `var<storage>` も含む。
    ///
    /// ```
    /// # use fandhe_silicon_core::capability::{
    /// #     BackendKind, Capabilities, CapabilityEvidence, CapabilityLevel, FeatureId, LimitsTable,
    /// # };
    /// # use fandhe_silicon_core::limit_value::{LimitValue, LimitValueQuery, UNLISTED_LIMIT_VALUE_QUERY};
    /// # use fandhe_silicon_core::value_key::ValueKey;
    /// use fandhe_silicon_core::wgsl::{WgslBinding, validate_compute_for_slots};
    /// # struct Caps;
    /// # static LIMITS: LimitsTable = LimitsTable {
    /// #     max_buffer_bytes: u64::MAX,
    /// #     max_dispatch_dims: [u32::MAX; 3],
    /// #     max_texture_size: u32::MAX,
    /// # };
    /// # impl Capabilities for Caps {
    /// #     fn query(&self, _: FeatureId) -> CapabilityLevel { CapabilityLevel::S2 }
    /// #     fn limits(&self) -> &LimitsTable { &LIMITS }
    /// #     fn query_value(&self, _: ValueKey) -> LimitValueQuery {
    /// #         LimitValueQuery::with_value(
    /// #             CapabilityLevel::S2,
    /// #             Some(CapabilityEvidence::RuntimeApi),
    /// #             LimitValue::Integer(1024),
    /// #         )
    /// #         .unwrap_or(UNLISTED_LIMIT_VALUE_QUERY)
    /// #     }
    /// # }
    /// let source = "@group(0) @binding(1) var<storage, read_write> a: array<u32>;\n\
    ///     @group(0) @binding(0) var<storage, read> b: array<u32>;\n\
    ///     @compute @workgroup_size(1) fn main() { a[0] = b[0]; }";
    /// let ok = validate_compute_for_slots(source, "main", &[0, 1], &[], &Caps, BackendKind::Metal)
    ///     .unwrap();
    /// assert_eq!(
    ///     ok.storage_buffer_bindings(),
    ///     [WgslBinding::new(0, 0), WgslBinding::new(0, 1)]
    /// );
    /// ```
    pub fn storage_buffer_bindings(&self) -> &[WgslBinding] {
        &self.storage_buffer_bindings
    }

    /// 入口点から届く `var<storage>` の組と、型の最小の大きさ・整列。
    ///
    /// 並びと件数は [`storage_buffer_bindings`](Self::storage_buffer_bindings) と同じ。
    /// 長さを書かない配列は 1 要素と数え、構造体の大きさは整列まで切り上げる。
    /// `binding_array` と、レイアウトを決めない組み込みの構造体（`RayDesc` など）を含む型は、`layout` が `None`。
    ///
    /// ```
    /// # use fandhe_silicon_core::capability::{
    /// #     BackendKind, Capabilities, CapabilityEvidence, CapabilityLevel, FeatureId, LimitsTable,
    /// # };
    /// # use fandhe_silicon_core::limit_value::{LimitValue, LimitValueQuery, UNLISTED_LIMIT_VALUE_QUERY};
    /// # use fandhe_silicon_core::value_key::ValueKey;
    /// use fandhe_silicon_core::wgsl::validate_compute_for_slots;
    /// # struct Caps;
    /// # static LIMITS: LimitsTable = LimitsTable {
    /// #     max_buffer_bytes: u64::MAX,
    /// #     max_dispatch_dims: [u32::MAX; 3],
    /// #     max_texture_size: u32::MAX,
    /// # };
    /// # impl Capabilities for Caps {
    /// #     fn query(&self, _: FeatureId) -> CapabilityLevel { CapabilityLevel::S2 }
    /// #     fn limits(&self) -> &LimitsTable { &LIMITS }
    /// #     fn query_value(&self, _: ValueKey) -> LimitValueQuery {
    /// #         LimitValueQuery::with_value(
    /// #             CapabilityLevel::S2,
    /// #             Some(CapabilityEvidence::RuntimeApi),
    /// #             LimitValue::Integer(1024),
    /// #         )
    /// #         .unwrap_or(UNLISTED_LIMIT_VALUE_QUERY)
    /// #     }
    /// # }
    /// let source = "struct S { n: u32, items: array<vec4f> }\n\
    ///     @group(0) @binding(0) var<storage, read_write> s: S;\n\
    ///     @compute @workgroup_size(1) fn main() { s.n = 1u; }";
    /// let ok = validate_compute_for_slots(source, "main", &[0], &[], &Caps, BackendKind::Metal)
    ///     .unwrap();
    /// let layout = ok.storage_buffers()[0].layout.unwrap();
    /// assert_eq!((layout.min_size, layout.align), (32, 16));
    /// ```
    pub fn storage_buffers(&self) -> &[WgslStorageBuffer] {
        &self.storage_buffers
    }
}

impl std::fmt::Debug for ValidatedCompute {
    /// 名前を出さない（大きさだけ）。
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ValidatedCompute")
            .field("workgroup_size", &self.workgroup_size)
            .finish_non_exhaustive()
    }
}

/// `Seen` の範囲。
fn seen_span(seen: &Seen<'_>) -> Span {
    match *seen {
        Seen::Expression(e) => e.span,
        Seen::Call(c) => c.span,
        Seen::Type(t) => t.span,
        Seen::Write { span, .. } => span,
    }
}

/// 位置の無い拒否をそのまま運ぶ。
fn carried(error: ContractError) -> ValidationFailure {
    ValidationFailure::rejection(error, None)
}

fn entry_function(module: &CheckedModule, declaration: u32) -> Option<&FunctionDecl> {
    let (unit, _, _) = module.parts();
    let slot = usize::try_from(declaration).ok()?;
    match unit.declarations.get(slot) {
        Some(Declaration::Function(f)) => Some(f),
        _ => None,
    }
}

/// 上限の鍵 1 つの値。`None` は上限なし。読めなければ `Err`。
fn limit_of<C: Capabilities + ?Sized>(
    capabilities: &C,
    key: crate::value_key::ValueKey,
) -> Result<Option<u64>, ()> {
    match capabilities.query_value(key).value() {
        Some(LimitValue::Integer(n)) => Ok(Some(n)),
        Some(LimitValue::Unlimited) => Ok(None),
        _ => Err(()),
    }
}

/// 代入した後の `@workgroup_size` を、次元ごとの上限と呼び出し数の上限に照らす。
fn check_limits<C: Capabilities + ?Sized>(
    size: [u32; 3],
    capabilities: &C,
    span: Span,
    source: &str,
) -> Result<(), ValidationFailure> {
    let fail = |message: &'static str| {
        ValidationFailure::semantic(SemanticError::new(message, span), source)
    };
    let keys = [
        LIMIT_MAX_COMPUTE_WORKGROUP_SIZE_X,
        LIMIT_MAX_COMPUTE_WORKGROUP_SIZE_Y,
        LIMIT_MAX_COMPUTE_WORKGROUP_SIZE_Z,
    ];
    for (value, key) in size.iter().zip(keys) {
        match limit_of(capabilities, key).map_err(|()| fail(LIMIT_UNAVAILABLE))? {
            Some(limit) if u64::from(*value) > limit => return Err(fail(SIZE_OVER_LIMIT)),
            _ => {}
        }
    }
    let invocations = limit_of(capabilities, LIMIT_MAX_COMPUTE_INVOCATIONS_PER_WORKGROUP)
        .map_err(|()| fail(LIMIT_UNAVAILABLE))?;
    let product = size
        .iter()
        .try_fold(1u64, |acc, &v| acc.checked_mul(u64::from(v)))
        .ok_or_else(|| fail(SIZE_OVER_LIMIT))?;
    match invocations {
        Some(limit) if product > limit => Err(fail(SIZE_OVER_LIMIT)),
        _ => Ok(()),
    }
}

/// 信頼しない WGSL のソースを、compute の入口点 1 つ分だけ検証する。
///
/// 照らす順は、入口点の名前、ソースの意味の検査、規則の検証、入口点の解決、
/// `override` の代入と評価、代入した後の添字とレイアウト、`bindings` の集合、`workgroup` の上限、
/// `capabilities` に照らした受理の規則、届く `var<immediate>` の大きさ。最初の 1 件で止め、誤りの種類は次のとおり。
/// 名前に NUL があれば `InvalidArgument`、それ以外の拒否は `ArtifactRejected`
/// （CUDA で描画の段を指したときだけ `Unsupported`）。
/// 入口点から届く `@group`・`@binding` つきの `var` は、`bindings` の集合に入っていなければならない。
/// 集合の並びと重複は結果に効かず、届かない `var` と集合だけにある組は拒否しない。
/// 上限が読めない、または超えているときは拒否する。
///
/// ```
/// use fandhe_silicon_core::capability::{BackendKind, Capabilities, CapabilityLevel, FeatureId, LimitsTable};
/// use fandhe_silicon_core::wgsl::{WgslBinding, validate_compute};
/// struct Open;
/// static LIMITS: LimitsTable = LimitsTable {
///     max_buffer_bytes: u64::MAX,
///     max_dispatch_dims: [u32::MAX; 3],
///     max_texture_size: u32::MAX,
/// };
/// impl Capabilities for Open {
///     fn query(&self, _: FeatureId) -> CapabilityLevel { CapabilityLevel::S2 }
///     fn limits(&self) -> &LimitsTable { &LIMITS }
/// }
/// let source = "@group(0) @binding(0) var<storage, read_write> a: array<u32>;\n\
///     @compute @workgroup_size(4) fn main() { a[0] = 1u; }";
/// // 上限の値を答えない能力は拒否される。
/// let missing = validate_compute(source, "main", &[WgslBinding::new(0, 0)], &[], &Open, BackendKind::Vulkan);
/// assert!(missing.is_err());
/// ```
pub fn validate_compute<C: Capabilities + ?Sized>(
    source: &str,
    entry_point: &str,
    bindings: &[WgslBinding],
    constants: &[PipelineConstant<'_>],
    capabilities: &C,
    backend: BackendKind,
) -> Result<ValidatedCompute, ValidationFailure> {
    validate_with_bindings(
        source,
        entry_point,
        BindingRule::Set(bindings),
        constants,
        capabilities,
        backend,
    )
}

/// 信頼しない WGSL の compute の入口点 1 つ分を、バッファの番号の並び `slots` に照らして検証する。
///
/// 段の順と失敗の値は [`validate_compute`] と同じで、束縛の段だけが違う。
/// 届く `var` のうち受けるのは、`var<private>`・`var<workgroup>` と、`@group(0)` の
/// `var<storage>`（`binding_array` を除く）。ほかが 1 つでもあれば診断の無い `Unsupported`。
/// ただし、受けない `var` のうち宣言の順で最初の 1 つが `binding_array`（`alias` を含む）で、
/// その要素の種類が要る機能（[`required_features`](super::BindingArrayElement::required_features)）が
/// 足りなければ、機能名を `reason` に載せた `ArtifactRejected`。
/// 全部受けるときに、`@binding(n)` の `n` が `slots` に無ければ `ArtifactRejected`。
/// `slots` の並びと重複は結果に効かず、届かない `var` と `slots` だけにある番号は拒否しない。
///
/// ```
/// use fandhe_silicon_core::capability::{BackendKind, Capabilities, CapabilityLevel, FeatureId, LimitsTable};
/// use fandhe_silicon_core::error::ContractError;
/// use fandhe_silicon_core::wgsl::validate_compute_for_slots;
/// # struct Open;
/// # static LIMITS: LimitsTable = LimitsTable {
/// #     max_buffer_bytes: u64::MAX,
/// #     max_dispatch_dims: [u32::MAX; 3],
/// #     max_texture_size: u32::MAX,
/// # };
/// # impl Capabilities for Open {
/// #     fn query(&self, _: FeatureId) -> CapabilityLevel { CapabilityLevel::S2 }
/// #     fn limits(&self) -> &LimitsTable { &LIMITS }
/// # }
/// let source = "@group(0) @binding(0) var<uniform> a: vec4f;\n\
///     @compute @workgroup_size(1) fn main() { _ = a; }";
/// let failure = validate_compute_for_slots(source, "main", &[0], &[], &Open, BackendKind::Metal)
///     .unwrap_err();
/// assert!(matches!(failure.to_contract_error(), ContractError::Unsupported { .. }));
/// assert!(failure.diagnostics().is_empty());
/// ```
pub fn validate_compute_for_slots<C: Capabilities + ?Sized>(
    source: &str,
    entry_point: &str,
    slots: &[u32],
    constants: &[PipelineConstant<'_>],
    capabilities: &C,
    backend: BackendKind,
) -> Result<ValidatedCompute, ValidationFailure> {
    validate_with_bindings(
        source,
        entry_point,
        BindingRule::Slots { slots, backend },
        constants,
        capabilities,
        backend,
    )
}

/// 束縛の段で照らす規則。
#[derive(Clone, Copy)]
pub(super) enum BindingRule<'a> {
    /// 組の集合に入っていること。
    Set(&'a [WgslBinding]),
    /// `@group(0)` の storage のバッファだけを受け、番号が列に入っていること。
    Slots {
        slots: &'a [u32],
        backend: BackendKind,
    },
}

/// 型検査の結果で決めた `var` の種類。
enum VariableKind {
    /// 束縛を持たない空間（`private`・`workgroup`）。
    Unbound,
    /// storage のバッファ。
    StorageBuffer,
    /// storage の `binding_array`。
    StorageArray,
    /// ほかの空間・参照でない型・型が引けないもの。
    Other,
}

fn variable_kind(checker: &Checker<'_>, declaration: u32) -> VariableKind {
    match checker.module_value(declaration).map(|t| &t.ty) {
        Some(Type::Reference { space, store }) => match space {
            AddressSpace::Private | AddressSpace::Workgroup => VariableKind::Unbound,
            AddressSpace::Storage(_) if matches!(**store, Type::BindingArray { .. }) => {
                VariableKind::StorageArray
            }
            AddressSpace::Storage(_) => VariableKind::StorageBuffer,
            _ => VariableKind::Other,
        },
        _ => VariableKind::Other,
    }
}

/// 束縛の段を `rule` で照らし、compute の入口点を検証する。
fn validate_with_bindings<C: Capabilities + ?Sized>(
    source: &str,
    entry_point: &str,
    rule: BindingRule<'_>,
    constants: &[PipelineConstant<'_>],
    capabilities: &C,
    backend: BackendKind,
) -> Result<ValidatedCompute, ValidationFailure> {
    let select = |module: &CheckedModule| {
        let entry = resolve_compute_entry_located(module, entry_point, backend)?;
        let evaluation =
            resolve_override_expressions(module, &entry, constants).map_err(carried)?;
        let declaration = entry.declaration();
        Ok((entry, declaration, evaluation))
    };
    let (entry, checked) =
        validate_selected_entry(source, Some(entry_point), select, rule, capabilities)?;
    Ok(ValidatedCompute {
        entry_point: entry.name().to_string(),
        workgroup_size: checked.program.evaluation.workgroup_size(),
        storage_buffer_bindings: checked.storage_buffers.iter().map(|b| b.binding).collect(),
        storage_buffers: checked.storage_buffers,
        immediate_size: checked.immediate_size,
        program: checked.program,
    })
}

/// 全部の段を通った入口点 1 つ分の、段に依らない結果。
pub(super) struct CheckedEntry {
    /// 届く storage のバッファ。組の昇順・重複なし。
    pub(super) storage_buffers: Vec<WgslStorageBuffer>,
    /// 届く `var<immediate>` の大きさ（バイト）。
    pub(super) immediate_size: u32,
    /// 変換へ渡す材料。
    pub(super) program: EntryProgram,
}

/// 入口点 1 つ分の検証の順を実行する。compute と描画が共有する。
///
/// `select` は入口点の解決と `override` の評価を行い、呼び出し側の値・入口点の宣言の添字・評価の結果を返す。
/// `entry_point` はソースを読む前に NUL を照らす名前。`@workgroup_size` の上限は compute の段だけで照らす。
pub(super) fn validate_selected_entry<C: Capabilities + ?Sized, E>(
    source: &str,
    entry_point: Option<&str>,
    select: impl FnOnce(&CheckedModule) -> Result<(E, u32, OverrideEvaluation), ValidationFailure>,
    rule: BindingRule<'_>,
    capabilities: &C,
) -> Result<(E, CheckedEntry), ValidationFailure> {
    if let Some(name) = entry_point {
        check_entry_point_name(name).map_err(carried)?;
    }
    let module = check_source(source).map_err(|f| {
        ValidationFailure::rejection(
            f.to_contract_error(),
            f.diagnostics().first().and_then(|d| d.location),
        )
    })?;
    let validated = validate(&module)?;
    let (selected, declaration, evaluation) = select(&module)?;
    let (unit, source, resolution) = module.parts();
    let failed = |e: SemanticError| ValidationFailure::semantic(e, source);
    let function = entry_function(&module, declaration)
        .ok_or_else(|| failed(SemanticError::new(ENTRY_UNAVAILABLE, Span::new(0, 0))))?;
    let reached = validated
        .entries()
        .iter()
        .find(|e| e.declaration == declaration)
        .ok_or_else(|| failed(SemanticError::new(ENTRY_UNAVAILABLE, function.name.span)))?;
    let budget = Budget::with_limit(MAX_STEPS);

    let evaluator = ConstEvaluator::new(unit, source, resolution).with_override_values();
    apply_override_values(unit, &evaluator, evaluation.overrides()).map_err(carried)?;
    let count = |c: &Checker<'_>, e: &Expression| evaluator.count(c, e);
    let checker = Checker::new(unit, source, resolution, &count).map_err(failed)?;

    let structs = check_reached(&module, &checker, &evaluator, &evaluation, reached, &budget)?;
    let storage = check_bindings(
        &checker,
        &evaluator,
        &module,
        reached,
        rule,
        capabilities,
        &budget,
    )?;
    let counts = |d: u32| evaluation.array_count(d);
    let storage_buffers = storage_buffer_layouts(&checker, source, &storage, &structs, &counts)?;
    if reached.stage == ShaderStageSet::COMPUTE {
        let size_span = function
            .attributes
            .iter()
            .find(|a| a.name.text(source) == Some("workgroup_size"))
            .map_or(function.name.span, |a| a.span);
        check_limits(evaluation.workgroup_size(), capabilities, size_span, source)?;
    }
    check_acceptance(
        &module,
        &checker,
        &validated_stages(&module, &validated),
        validated.enabled(),
        validated.entries(),
        capabilities,
        &evaluator,
        &budget,
    )?;
    let immediate_size = required_immediate_size(
        &checker,
        unit,
        &reached.variables,
        &structs,
        &counts,
        &Budget::with_limit(MAX_STEPS),
    )
    .map_err(|e| located(e, source))?;
    let (functions, variables) = (reached.functions.clone(), reached.variables.clone());
    let program = EntryProgram {
        entry: declaration,
        functions,
        variables,
        evaluation,
        module,
    };
    Ok((
        selected,
        CheckedEntry {
            storage_buffers,
            immediate_size,
            program,
        },
    ))
}

/// 宣言ごとの段の和。
fn validated_stages(
    module: &CheckedModule,
    validated: &super::validate::Validated<'_>,
) -> Vec<ShaderStageSet> {
    let (unit, _, _) = module.parts();
    (0..unit.declarations.len())
        .map(|i| validated.stages_of(u32::try_from(i).unwrap_or(u32::MAX)))
        .collect()
}

/// レイアウトの検査の失敗を、位置つきの失敗にする。
fn located(error: LayoutFailure, source: &str) -> ValidationFailure {
    match error {
        LayoutFailure::Semantic(e) => ValidationFailure::semantic(e, source),
        LayoutFailure::Rule { error, span } => ValidationFailure::located(error, span, source),
    }
}

/// 代入した後の添字とレイアウトを、選んだ入口点から届く宣言だけで見直す。
/// 返すのは代入した後の構造体のレイアウトの表。
fn check_reached(
    module: &CheckedModule,
    checker: &Checker<'_>,
    evaluator: &ConstEvaluator<'_>,
    evaluation: &OverrideEvaluation,
    reached: &EntryPoint,
    budget: &Budget,
) -> Result<Vec<Option<StructLayout>>, ValidationFailure> {
    let (unit, source, resolution) = module.parts();
    let failed = |e: SemanticError| ValidationFailure::semantic(e, source);
    let counts = |d: u32| evaluation.array_count(d);
    let located = |e: LayoutFailure| located(e, source);
    let structs = struct_layouts(
        checker, unit, source, resolution, evaluator, &counts, budget,
    )
    .map_err(located)?;
    check_reached_variable_layouts(checker, unit, &structs, &counts, &reached.variables, budget)
        .map_err(located)?;

    // 届く関数の本体だけをたどる。式ごとの通知は手数に数える。
    let observer = |checker: &Checker<'_>, locals: &LocalTypes, seen: Seen<'_>| {
        let span = seen_span(&seen);
        budget.tick(1, span)?;
        check_indices_with_counts(checker, locals, &seen, evaluator, &counts, budget)
    };
    observe_reached_bodies(checker, unit, resolution, &observer, &reached.functions)
        .map_err(failed)?;
    Ok(structs)
}

/// 届く storage の `var` 1 つ。`check_bindings` が返す。
struct StorageVariable {
    binding: WgslBinding,
    /// 宣言の添字。
    declaration: u32,
    span: Span,
}

/// 届く storage の `var` の最小の大きさと整列を求め、組の昇順・重複なしで返す。
///
/// 同じ `var` のレイアウトは `check_reached` が同じ上限の中で通しているので、ここで新しく拒むものは無い。
/// 検証の手数には足さず、別に数える。
fn storage_buffer_layouts(
    checker: &Checker<'_>,
    source: &str,
    storage: &[StorageVariable],
    structs: &[Option<StructLayout>],
    counts: OverrideCounts<'_>,
) -> Result<Vec<WgslStorageBuffer>, ValidationFailure> {
    let budget = Budget::with_limit(MAX_STEPS);
    let mut buffers = Vec::with_capacity(storage.len());
    for variable in storage {
        let layout = match checker.module_value(variable.declaration).map(|t| &t.ty) {
            Some(Type::Reference { store, .. }) => {
                layout_of(store, structs, counts, Mode::Host, &budget, variable.span)
                    .map_err(|e| located(e, source))?
            }
            _ => None,
        };
        buffers.push(WgslStorageBuffer {
            binding: variable.binding,
            layout: layout.map(|l| WgslBufferLayout {
                min_size: l.min_size(),
                align: l.align(),
            }),
        });
    }
    buffers.sort_unstable_by_key(|b| (b.binding.group, b.binding.binding));
    // 同じ組の 2 つ目は検証の段が先に拒む。残っていたら、大きさを不明にして 1 つにまとめる。
    buffers.dedup_by(|later, first| {
        let same = later.binding == first.binding;
        if same {
            first.layout = None;
        }
        same
    });
    Ok(buffers)
}

/// 届く `var` の束縛を `rule` に照らし、届く storage の `var` を宣言の順で返す。
///
/// `capabilities` を引くのは、`Slots` の規則が受けない `var` が `binding_array` のときだけ。
/// その要素の機能が足りなければ [`check_binding_array`] の拒否、足りれば `Unsupported`。
fn check_bindings<C: Capabilities + ?Sized>(
    checker: &Checker<'_>,
    evaluator: &ConstEvaluator<'_>,
    module: &CheckedModule,
    reached: &EntryPoint,
    rule: BindingRule<'_>,
    capabilities: &C,
    budget: &Budget,
) -> Result<Vec<StorageVariable>, ValidationFailure> {
    let (unit, source, _) = module.parts();
    let (set, slots): (HashSet<(u32, u32)>, HashSet<u32>) = match rule {
        BindingRule::Set(bindings) => (
            bindings.iter().map(|b| (b.group, b.binding)).collect(),
            HashSet::new(),
        ),
        BindingRule::Slots { slots, .. } => (HashSet::new(), slots.iter().copied().collect()),
    };
    let failed = |e: SemanticError| ValidationFailure::semantic(e, source);
    let missing = |span: Span| failed(SemanticError::new(BINDING_MISSING, span));
    let mut storage = Vec::new();
    // 受けない束縛を番号の不足より先に返すため、最初の不足の位置はループの後で返す。
    let mut first_missing = None;
    for &declaration in &reached.variables {
        let Some(Declaration::Variable(variable)) = usize::try_from(declaration)
            .ok()
            .and_then(|i| unit.declarations.get(i))
        else {
            continue;
        };
        budget.tick(1, variable.span).map_err(failed)?;
        let key = variable_binding(checker, evaluator, variable, source).map_err(failed)?;
        let kind = variable_kind(checker, declaration);
        if let (VariableKind::StorageBuffer | VariableKind::StorageArray, Some((group, binding))) =
            (&kind, key)
        {
            storage.push(StorageVariable {
                binding: WgslBinding::new(group, binding),
                declaration,
                span: variable.span,
            });
        }
        match rule {
            BindingRule::Set(_) => {
                if let Some(key) = key
                    && !set.contains(&key)
                {
                    return Err(missing(variable.span));
                }
            }
            BindingRule::Slots { backend, .. } => match (kind, key) {
                (VariableKind::Unbound, None) => {}
                (VariableKind::StorageBuffer, Some((0, binding))) => {
                    if !slots.contains(&binding) {
                        first_missing.get_or_insert(variable.span);
                    }
                }
                _ => {
                    check_binding_array(unit, source, variable, capabilities)?;
                    return Err(ValidationFailure::unsupported("create_pipeline", backend));
                }
            },
        }
    }
    if let Some(span) = first_missing {
        return Err(missing(span));
    }
    Ok(storage)
}

/// 束縛の段が受けない `var` が `binding_array`（`alias` を含む）なら、要素の機能を能力に照らす。
///
/// `check_bindings` が `Unsupported` を返す直前に呼ぶ。`binding_array` でない `var` と、
/// 要素の種類を決められない `var` は拒否せず、呼び出し側の `Unsupported` に任せる。
/// 見るのは渡された `var` 1 つだけで、ほかの `var` と `enable` の名前は照らさない。
/// 診断の位置は `var` の名前の行と列。
fn check_binding_array<C: Capabilities + ?Sized>(
    unit: &super::ast::TranslationUnit,
    source: &str,
    variable: &VariableDecl,
    capabilities: &C,
) -> Result<(), ValidationFailure> {
    let found = binding_array_variables(unit, source)
        .into_iter()
        .find(|v| v.name == variable.name.span);
    match found.and_then(|v| v.element.map(|element| (element, v.name))) {
        Some((element, name)) => check_element_features(element, name, source, capabilities),
        None => Ok(()),
    }
}

/// 受理の規則を本物の能力で走らせ直し、言語拡張と暗に入る型も照らす。
#[allow(clippy::too_many_arguments)]
fn check_acceptance<'a, C: Capabilities + ?Sized>(
    module: &'a CheckedModule,
    checker: &Checker<'a>,
    stages: &[ShaderStageSet],
    enabled: &EnabledExtensions,
    entries: &[EntryPoint],
    capabilities: &C,
    evaluator: &ConstEvaluator<'_>,
    budget: &Budget,
) -> Result<(), ValidationFailure> {
    let (unit, source, resolution) = module.parts();
    let failed = |e: SemanticError| ValidationFailure::semantic(e, source);
    check_language_extensions_located(unit, source, capabilities)?;
    let rule_error = |e: RuleFailure| match e {
        RuleFailure::Semantic(e) => failed(e),
        RuleFailure::Rule { error, span } => ValidationFailure::located(error, span, source),
    };
    let acceptor = Acceptor::new(checker, unit, source, resolution, enabled, budget)
        .map_err(failed)?
        .with_capabilities(capabilities);
    acceptor
        .declarations(checker, unit, stages)
        .map_err(rule_error)?;
    let rule_slot: RefCell<Option<(ContractError, Span)>> = RefCell::new(None);
    let observer = |checker: &Checker<'_>, locals: &LocalTypes, seen: Seen<'_>| {
        let span = seen_span(&seen);
        budget.tick(1, span)?;
        match acceptor.seen(checker, locals, &seen, stages) {
            Ok(()) => Ok(()),
            Err(RuleFailure::Semantic(e)) => Err(e),
            Err(RuleFailure::Rule { error, span }) => {
                let mut slot = rule_slot
                    .try_borrow_mut()
                    .map_err(|_| SemanticError::new(INTERNAL_BORROW, span))?;
                *slot = Some((error, span));
                Err(SemanticError::new(RULE_STOP, span))
            }
        }
    };
    observe_bodies(checker, unit, resolution, &observer).map_err(|e| match rule_slot.take() {
        Some((error, span)) => ValidationFailure::located(error, span, source),
        None => failed(e),
    })?;
    check_entry_io_with(
        checker,
        (unit, source, resolution),
        evaluator,
        enabled,
        entries,
        budget,
        capabilities,
    )
    .map_err(rule_error)?;
    check_implicit_types_located(module, capabilities)
}

#[cfg(test)]
mod tests {
    use super::super::parser::MAX_NESTING_DEPTH;
    use super::*;
    use crate::capability::{CapabilityEvidence, CapabilityLevel, FeatureId, LimitsTable};
    use crate::limit_value::{LimitValueQuery, UNLISTED_LIMIT_VALUE_QUERY};
    use crate::value_key::ValueKey;

    /// 上限の 4 つの鍵に整数を返す能力。`limited` が偽なら値を答えない。
    struct Caps {
        limited: bool,
    }

    static LIMITS: LimitsTable = LimitsTable {
        max_buffer_bytes: u64::MAX,
        max_dispatch_dims: [u32::MAX; 3],
        max_texture_size: u32::MAX,
    };

    impl Capabilities for Caps {
        fn query(&self, _feature: FeatureId) -> CapabilityLevel {
            CapabilityLevel::S2
        }

        fn limits(&self) -> &LimitsTable {
            &LIMITS
        }

        fn query_value(&self, _key: ValueKey) -> LimitValueQuery {
            if !self.limited {
                return UNLISTED_LIMIT_VALUE_QUERY;
            }
            LimitValueQuery::with_value(
                CapabilityLevel::S2,
                Some(CapabilityEvidence::RuntimeApi),
                LimitValue::Integer(1024),
            )
            .unwrap_or(UNLISTED_LIMIT_VALUE_QUERY)
        }
    }

    fn run(source: &str, limited: bool) -> Result<ValidatedCompute, ValidationFailure> {
        validate_compute(
            source,
            "e",
            &[],
            &[],
            &Caps { limited },
            BackendKind::Vulkan,
        )
    }

    // TASK-1619: 受理と、上限の値が読めない拒否。
    #[test]
    fn accepts_and_rejects() {
        let source = "@compute @workgroup_size(4, 2) fn e() {}";
        assert_eq!(run(source, true).unwrap().workgroup_size(), [4, 2, 1]);
        assert!(run(source, false).is_err());
    }

    // TASK-1619: 手数の上限を超える入力は、検査を終えずに拒否する。
    #[test]
    fn rejects_input_over_step_limit() {
        let body = "x = 1u;\n".repeat(600_000);
        let source = format!(
            "fn f() {{ var x = 0u; {body} }}\n@compute @workgroup_size(1) fn e() {{ f(); }}"
        );
        assert!(run(&source, true).is_err());
    }

    // TASK-1619: 深い入力でもスタックを溢れさせない。
    #[test]
    fn deep_expression_does_not_overflow() {
        let depth = MAX_NESTING_DEPTH - 8;
        let source = format!(
            "fn f() -> u32 {{ return {}1u{}; }}\n@compute @workgroup_size(1) fn e() {{}}",
            "(".repeat(depth),
            ")".repeat(depth)
        );
        assert!(run(&source, true).is_ok());
    }
}
