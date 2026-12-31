//! 検証の段の型・アドレス空間・テクスチャ・`atomic` の受理の規則の呼び出し（TASK-1619）。crate の中だけにある。
//!
//! 宣言の型と、関数の本体に現れる型・リテラル・呼び出しの結果の型を、型の木の走査で規則の関数へ渡す。
//! 能力は規則だけを照らす値を使う。構造体の中身は参照先が先の順に 1 回だけ要約し、型の木は作業列でたどる。
//! 位置は呼び手が付ける。失敗は規則の関数の句か固定の英語の句で、入力の断片を載せない。
//! panic せず、新しい再帰を持たない。

use super::acceptance::{AddressSpace, EnabledExtensions, Rule, rule_violation};
use super::ast::{
    Accessor, Attribute, CallExpression, Declaration, Expression, ExpressionKind, Literal,
};
use super::ast::{TemplateList, TranslationUnit, TypeSpecifier};
use super::builtin_function::{
    check_atomic_type, check_cooperative_matrix_type, check_ray_struct_type,
};
use super::resolve::{Binding, Resolution, SemanticError, attribute_takes_expressions};
use super::span::Span;
use super::type_rules::{
    check_address_space, check_opaque_type, check_scalar_type, check_storage_texture_type,
    check_texture_type,
};
use super::typecheck::{Checker, LocalTypes, Typed};
use super::typecheck_stmt::Seen;
use super::types::{ArrayCount, NamedType, Scalar, TextureClass, TextureDim, Type};
use super::validate::{Budget, RulesOnly};
use super::validate_builtin::check_call;
use super::{CooperativeMatrixSize, WgslScalar};
use crate::binding::ShaderStageSet;
use crate::capability::Capabilities;
use crate::error::ContractError;

const UNAVAILABLE: &str = "declaration type is unavailable";

/// 協調行列の形の一覧。規則だけを照らすので、全部の組を持つ側に置く。
const ALL_SHAPES: [(CooperativeMatrixSize, WgslScalar); 20] = {
    const SIZES: [CooperativeMatrixSize; 2] = [
        CooperativeMatrixSize::Size8x8,
        CooperativeMatrixSize::Size16x16,
    ];
    const SCALARS: [WgslScalar; 10] = [
        WgslScalar::Bool,
        WgslScalar::I32,
        WgslScalar::U32,
        WgslScalar::F32,
        WgslScalar::F16,
        WgslScalar::F64,
        WgslScalar::I16,
        WgslScalar::U16,
        WgslScalar::I64,
        WgslScalar::U64,
    ];
    let mut out = [(CooperativeMatrixSize::Size8x8, WgslScalar::Bool); 20];
    let mut i = 0;
    while i < 20 {
        out[i] = (SIZES[i / 10], SCALARS[i % 10]);
        i += 1;
    }
    out
};

/// 受理の規則の検証の失敗。
#[derive(Debug)]
pub(super) enum RuleFailure {
    /// 型づけ・手数の誤り。
    Semantic(SemanticError),
    /// 規則の関数が返した拒否。位置は呼び手が付ける。
    Rule { error: ContractError, span: Span },
}

impl From<SemanticError> for RuleFailure {
    fn from(error: SemanticError) -> Self {
        RuleFailure::Semantic(error)
    }
}

/// 構造体の木に現れる、空間に依る葉の数値型（重複なし）。
#[derive(Debug, Default, Clone)]
struct Summary {
    scalars: Vec<WgslScalar>,
    atomics: Vec<WgslScalar>,
    /// 個数が `override` の配列を含む。
    override_sized: bool,
    /// 個数の無い配列を含む。
    runtime_sized: bool,
}

fn push_unique(list: &mut Vec<WgslScalar>, value: WgslScalar) {
    if !list.contains(&value) {
        list.push(value);
    }
}

/// テクスチャの型の綴り。表に無い組は空（規則の関数が未知の名前として拒否する）。
fn texture_spelling(dim: TextureDim, arrayed: bool, class: &TextureClass) -> &'static str {
    use TextureDim::{Cube, D1, D2, D3};
    match (class, dim, arrayed) {
        (
            TextureClass::Sampled {
                multisampled: false,
                ..
            },
            D1,
            false,
        ) => "texture_1d",
        (
            TextureClass::Sampled {
                multisampled: false,
                ..
            },
            D2,
            false,
        ) => "texture_2d",
        (
            TextureClass::Sampled {
                multisampled: false,
                ..
            },
            D2,
            true,
        ) => "texture_2d_array",
        (
            TextureClass::Sampled {
                multisampled: false,
                ..
            },
            D3,
            false,
        ) => "texture_3d",
        (
            TextureClass::Sampled {
                multisampled: false,
                ..
            },
            Cube,
            false,
        ) => "texture_cube",
        (
            TextureClass::Sampled {
                multisampled: false,
                ..
            },
            Cube,
            true,
        ) => "texture_cube_array",
        (
            TextureClass::Sampled {
                multisampled: true, ..
            },
            D2,
            false,
        ) => "texture_multisampled_2d",
        (
            TextureClass::Depth {
                multisampled: false,
            },
            D2,
            false,
        ) => "texture_depth_2d",
        (
            TextureClass::Depth {
                multisampled: false,
            },
            D2,
            true,
        ) => "texture_depth_2d_array",
        (
            TextureClass::Depth {
                multisampled: false,
            },
            Cube,
            false,
        ) => "texture_depth_cube",
        (
            TextureClass::Depth {
                multisampled: false,
            },
            Cube,
            true,
        ) => "texture_depth_cube_array",
        (TextureClass::Depth { multisampled: true }, D2, false) => "texture_depth_multisampled_2d",
        (TextureClass::Storage { .. }, D1, false) => "texture_storage_1d",
        (TextureClass::Storage { .. }, D2, false) => "texture_storage_2d",
        (TextureClass::Storage { .. }, D2, true) => "texture_storage_2d_array",
        (TextureClass::Storage { .. }, D3, false) => "texture_storage_3d",
        (TextureClass::External, _, _) => "texture_external",
        _ => "",
    }
}

/// 型の木を規則の関数に照らす走査。
pub(super) struct Acceptor<'c, C: Capabilities + ?Sized = RulesOnly> {
    caps: &'c C,
    enabled: &'c EnabledExtensions,
    budget: &'c Budget,
    resolution: &'c Resolution,
    source: &'c str,
    summaries: Vec<Option<Summary>>,
    /// 関数の宣言の範囲（先頭・終わり・宣言の添字）。宣言の順で、重ならない。
    functions: Vec<(u32, u32, usize)>,
}

/// 呼び出しの式を照らすときの文脈。
#[derive(Clone, Copy)]
struct Context<'a> {
    /// 宣言ごとの段の和。
    stages: &'a [ShaderStageSet],
    /// 構文の上で定数式になる位置か。
    constant: bool,
}

impl<'c> Acceptor<'c, RulesOnly> {
    /// 構造体の要約を参照先が先の順に 1 回ずつ作る。
    pub(super) fn new(
        checker: &Checker<'_>,
        unit: &TranslationUnit,
        source: &'c str,
        resolution: &'c Resolution,
        enabled: &'c EnabledExtensions,
        budget: &'c Budget,
    ) -> Result<Self, SemanticError> {
        let mut summaries: Vec<Option<Summary>> = vec![None; unit.declarations.len()];
        for &index in resolution.order() {
            let Some(slot) = usize::try_from(index).ok() else {
                continue;
            };
            let Some(Declaration::Struct(decl)) = unit.declarations.get(slot) else {
                continue;
            };
            let Some(members) = checker.struct_member_types(index) else {
                continue;
            };
            let mut summary = Summary::default();
            let mut pending: Vec<&Type> = members.collect();
            while let Some(ty) = pending.pop() {
                budget.tick(1, decl.span)?;
                match ty {
                    Type::Scalar(Scalar::Concrete(s))
                    | Type::Vector {
                        scalar: Scalar::Concrete(s),
                        ..
                    }
                    | Type::Matrix {
                        scalar: Scalar::Concrete(s),
                        ..
                    } => push_unique(&mut summary.scalars, *s),
                    Type::Atomic(s) => push_unique(&mut summary.atomics, *s),
                    Type::Array { element, count } => {
                        summary.override_sized |= matches!(count, ArrayCount::Override(_));
                        summary.runtime_sized |= matches!(count, ArrayCount::Runtime);
                        pending.push(element);
                    }
                    Type::BindingArray { element, .. } => pending.push(element),
                    Type::Struct(n) => {
                        let inner = usize::try_from(*n)
                            .ok()
                            .and_then(|i| summaries.get(i))
                            .and_then(Option::as_ref);
                        if let Some(inner) = inner {
                            budget.tick(1, decl.span)?;
                            for &s in &inner.scalars {
                                push_unique(&mut summary.scalars, s);
                            }
                            for &s in &inner.atomics {
                                push_unique(&mut summary.atomics, s);
                            }
                            summary.override_sized |= inner.override_sized;
                            summary.runtime_sized |= inner.runtime_sized;
                        }
                    }
                    _ => {}
                }
            }
            if let Some(entry) = summaries.get_mut(slot) {
                *entry = Some(summary);
            }
        }
        let mut functions = Vec::new();
        for (slot, declaration) in unit.declarations.iter().enumerate() {
            if let Declaration::Function(d) = declaration
                && let Some(end) = d.span.end()
            {
                budget.tick(1, d.span)?;
                functions.push((d.span.offset, end, slot));
            }
        }
        Ok(Self {
            caps: &RulesOnly,
            enabled,
            budget,
            resolution,
            source,
            summaries,
            functions,
        })
    }

    /// 能力を差し替える。以降の規則の関数は渡した能力で照らす。
    pub(super) fn with_capabilities<D: Capabilities + ?Sized>(
        self,
        caps: &'c D,
    ) -> Acceptor<'c, D> {
        Acceptor {
            caps,
            enabled: self.enabled,
            budget: self.budget,
            resolution: self.resolution,
            source: self.source,
            summaries: self.summaries,
            functions: self.functions,
        }
    }
}

impl<'c, C: Capabilities + ?Sized> Acceptor<'c, C> {
    fn rule(result: Result<(), ContractError>, span: Span) -> Result<(), RuleFailure> {
        result.map_err(|error| RuleFailure::Rule { error, span })
    }

    fn scalar(
        &self,
        s: WgslScalar,
        space: Option<AddressSpace>,
        span: Span,
    ) -> Result<(), RuleFailure> {
        Self::rule(
            check_scalar_type(s, space, self.enabled, None, self.caps),
            span,
        )
    }

    fn atomic(&self, s: WgslScalar, space: AddressSpace, span: Span) -> Result<(), RuleFailure> {
        Self::rule(check_atomic_type(s, space, None, self.caps), span)?;
        self.scalar(s, Some(space), span)
    }

    fn named(
        &self,
        named: &NamedType,
        stages: ShaderStageSet,
        span: Span,
    ) -> Result<(), RuleFailure> {
        let enabled = self.enabled;
        let caps = self.caps;
        let opaque = |name: &str, vertex_return: bool| {
            Self::rule(
                check_opaque_type(name, vertex_return, enabled, None, caps),
                span,
            )
        };
        match named {
            NamedType::Sampler { comparison } => opaque(
                if *comparison {
                    "sampler_comparison"
                } else {
                    "sampler"
                },
                false,
            ),
            NamedType::AccelerationStructure { vertex_return } => {
                opaque("acceleration_structure", *vertex_return)
            }
            NamedType::RayQuery { vertex_return } => opaque("ray_query", *vertex_return),
            NamedType::Texture {
                dim,
                arrayed,
                class,
            } => {
                let name = texture_spelling(*dim, *arrayed, class);
                match class {
                    TextureClass::Storage { format, access } => Self::rule(
                        check_storage_texture_type(name, *format, *access, stages, None, caps),
                        span,
                    ),
                    TextureClass::Sampled { scalar, .. } => {
                        Self::rule(check_texture_type(name, None, caps), span)?;
                        self.scalar(*scalar, None, span)
                    }
                    _ => Self::rule(check_texture_type(name, None, caps), span),
                }
            }
            NamedType::RayDesc => {
                Self::rule(check_ray_struct_type("RayDesc", enabled, None, caps), span)
            }
            NamedType::RayIntersection => Self::rule(
                check_ray_struct_type("RayIntersection", enabled, None, caps),
                span,
            ),
            NamedType::CooperativeMatrix { size, scalar } => {
                Self::rule(
                    check_cooperative_matrix_type(*size, *scalar, &ALL_SHAPES, enabled, None, caps),
                    span,
                )?;
                self.scalar(*scalar, None, span)
            }
            NamedType::ModfResult { .. }
            | NamedType::FrexpResult { .. }
            | NamedType::AtomicCompareExchangeResult { .. } => Ok(()),
        }
    }

    /// 構造体の要約。無ければ `None`。
    fn summary(&self, declaration: u32) -> Option<&Summary> {
        usize::try_from(declaration)
            .ok()
            .and_then(|i| self.summaries.get(i))
            .and_then(Option::as_ref)
    }

    /// 型として書ける束縛の配列の要素か。空間によらない規則だけを見て、`var` に置けるかは決めない。
    ///
    /// 構造体（個数が `override` の配列を含まない物）と、データでない型（外部以外のテクスチャ・
    /// サンプラー・加速構造・ポインタ・束縛の配列）を受ける。
    fn array_element(&self, element: &Type) -> bool {
        match element {
            Type::Struct(n) => self.summary(*n).is_some_and(|s| !s.override_sized),
            Type::Named(named) => match named {
                NamedType::RayDesc
                | NamedType::RayIntersection
                | NamedType::Sampler { .. }
                | NamedType::AccelerationStructure { .. } => true,
                NamedType::Texture { class, .. } => !matches!(class, TextureClass::External),
                NamedType::RayQuery { .. }
                | NamedType::CooperativeMatrix { .. }
                | NamedType::ModfResult { .. }
                | NamedType::FrexpResult { .. }
                | NamedType::AtomicCompareExchangeResult { .. } => false,
            },
            Type::Pointer { .. } | Type::BindingArray { .. } => true,
            _ => false,
        }
    }

    /// 変数・メンバー・配列の要素に値として置ける型か。
    ///
    /// テクスチャ・サンプラー・加速構造・束縛の配列・ポインタは置けない。
    fn storable(ty: &Type) -> bool {
        !matches!(
            ty,
            Type::BindingArray { .. }
                | Type::Pointer { .. }
                | Type::Reference { .. }
                | Type::Named(
                    NamedType::Sampler { .. }
                        | NamedType::Texture { .. }
                        | NamedType::AccelerationStructure { .. }
                )
        )
    }

    /// `space` のポインタが指せる型か。実行時に大きさの決まる型は `storage` だけで指せる。
    fn pointee(&self, store: &Type, space: AddressSpace) -> bool {
        let runtime = match store {
            Type::Array { count, .. } => matches!(count, ArrayCount::Runtime),
            Type::Struct(n) => self.summary(*n).is_some_and(|s| s.runtime_sized),
            _ => false,
        };
        Self::storable(store) && (!runtime || matches!(space, AddressSpace::Storage(_)))
    }

    /// 型の木をたどり、葉ごとに規則の関数へ渡す。`space` は変数の空間（無ければ `None`）。
    fn walk(
        &self,
        root: &Type,
        space: Option<AddressSpace>,
        stages: ShaderStageSet,
        span: Span,
    ) -> Result<(), RuleFailure> {
        let mut pending: Vec<(&Type, Option<AddressSpace>)> = vec![(root, space)];
        // 指す先の中の誤りを先に返すので、指せない型は覚えておき、たどり終えてから拒否する。
        let mut bad_pointer = false;
        while let Some((ty, space)) = pending.pop() {
            self.budget.tick(1, span)?;
            match ty {
                Type::Scalar(Scalar::Concrete(s))
                | Type::Vector {
                    scalar: Scalar::Concrete(s),
                    ..
                }
                | Type::Matrix {
                    scalar: Scalar::Concrete(s),
                    ..
                } => self.scalar(*s, space, span)?,
                Type::Scalar(_) | Type::Vector { .. } | Type::Matrix { .. } => {}
                Type::Array { element, .. } => pending.push((element, space)),
                Type::BindingArray { element, .. } => {
                    if !self.array_element(element) {
                        let error = rule_violation("binding_array", Rule::Type, None);
                        return Err(RuleFailure::Rule { error, span });
                    }
                    pending.push((element, space));
                }
                Type::Atomic(s) => match space {
                    Some(sp) => self.atomic(*s, sp, span)?,
                    None => self.scalar(*s, None, span)?,
                },
                Type::Pointer { space: p, store } => {
                    Self::rule(
                        check_address_space(*p, stages, false, self.enabled, None, self.caps),
                        span,
                    )?;
                    bad_pointer |= !self.pointee(store, *p);
                    pending.push((store, Some(*p)));
                }
                Type::Reference { space: p, store } => pending.push((store, Some(*p))),
                Type::Named(named) => self.named(named, stages, span)?,
                Type::Struct(n) => {
                    let (Some(sp), Some(summary)) = (space, self.summary(*n)) else {
                        continue;
                    };
                    for &s in &summary.scalars {
                        self.scalar(s, Some(sp), span)?;
                    }
                    for &s in &summary.atomics {
                        self.atomic(s, sp, span)?;
                    }
                }
            }
        }
        if bad_pointer {
            let error = rule_violation("ptr", Rule::Type, None);
            return Err(RuleFailure::Rule { error, span });
        }
        Ok(())
    }

    /// 全部の宣言の型を宣言の順に照らす。最初の 1 件で止める。`stages` は宣言ごとの段の和。
    pub(super) fn declarations(
        &self,
        checker: &Checker<'_>,
        unit: &TranslationUnit,
        stages: &[ShaderStageSet],
    ) -> Result<(), RuleFailure> {
        for (slot, declaration) in unit.declarations.iter().enumerate() {
            let index = u32::try_from(slot).map_err(|_| {
                SemanticError::new(super::validate::TOO_MANY_STEPS, Span::new(0, 0))
            })?;
            let of = stages.get(slot).copied().unwrap_or(ShaderStageSet::NONE);
            let unavailable = |span| RuleFailure::from(SemanticError::new(UNAVAILABLE, span));
            let none = LocalTypes::default();
            let context = Context {
                stages,
                constant: false,
            };
            let args = |spec: &TypeSpecifier| self.template_args(checker, &none, spec, context);
            match declaration {
                Declaration::Variable(d) => {
                    if let Some(t) = &d.ty {
                        args(t)?;
                    }
                    let span = d.ty.as_ref().map_or(d.span, |t| t.span);
                    let typed = checker
                        .module_value(index)
                        .ok_or_else(|| unavailable(d.span))?;
                    match &typed.ty {
                        Type::Reference { space, store } => {
                            Self::rule(
                                check_address_space(
                                    *space,
                                    of,
                                    false,
                                    self.enabled,
                                    None,
                                    self.caps,
                                ),
                                span,
                            )?;
                            self.walk(store, Some(*space), of, span)?;
                        }
                        other => self.walk(other, None, of, span)?,
                    }
                }
                Declaration::Override(d) => {
                    if let Some(t) = &d.ty {
                        args(t)?;
                    }
                    let span = d.ty.as_ref().map_or(d.span, |t| t.span);
                    let typed = checker
                        .module_value(index)
                        .ok_or_else(|| unavailable(d.span))?;
                    self.walk(&typed.ty, None, ShaderStageSet::NONE, span)?;
                }
                Declaration::Const(d) => {
                    if let Some(t) = &d.ty {
                        args(t)?;
                    }
                    let span = d.ty.as_ref().map_or(d.span, |t| t.span);
                    let typed = checker
                        .module_value(index)
                        .ok_or_else(|| unavailable(d.span))?;
                    self.walk(&typed.ty, None, ShaderStageSet::NONE, span)?;
                    let context = Context {
                        stages,
                        constant: true,
                    };
                    self.expressions(
                        checker,
                        &LocalTypes::default(),
                        vec![&d.initializer],
                        None,
                        context,
                    )?;
                }
                Declaration::Alias(d) => {
                    args(&d.ty)?;
                    let ty = checker.type_spec(&d.ty)?;
                    self.walk(&ty, None, ShaderStageSet::NONE, d.ty.span)?;
                }
                Declaration::Struct(d) => {
                    let members = checker
                        .struct_member_types(index)
                        .ok_or_else(|| unavailable(d.span))?;
                    for (member, ty) in d.members.iter().zip(members) {
                        args(&member.ty)?;
                        self.walk(ty, None, ShaderStageSet::NONE, member.ty.span)?;
                        if !Self::storable(ty) {
                            let error = rule_violation("struct", Rule::Type, None);
                            let span = member.ty.span;
                            return Err(RuleFailure::Rule { error, span });
                        }
                    }
                }
                Declaration::Function(d) => {
                    let params = checker
                        .function_params(index)
                        .ok_or_else(|| unavailable(d.span))?;
                    for (parameter, ty) in d.parameters.iter().zip(params) {
                        args(&parameter.ty)?;
                        self.walk(ty, None, of, parameter.ty.span)?;
                    }
                    if let Some(ret) = &d.return_type {
                        args(&ret.ty)?;
                    }
                    if let (Some(ret), Some(Some(ty))) =
                        (&d.return_type, checker.function_return(index))
                    {
                        self.walk(&ty, None, of, ret.ty.span)?;
                    }
                }
                Declaration::ConstAssert(_) => {}
            }
        }
        Ok(())
    }

    /// 宣言・仮引数・戻り値・メンバーの属性の引数の式を、リテラルと呼び出しの規則へ渡す。
    ///
    /// 呼ぶのは規則だけを照らす段（`validate`）で、能力を渡した段からは呼ばない。
    /// 式の値は変換の前に決まり、式の中の型は変換の出力に出ないので、device の能力を要しない。
    /// 名前を引数に取る属性（`@builtin` など）は見ない。
    pub(super) fn attributes(
        &self,
        checker: &Checker<'_>,
        unit: &TranslationUnit,
        stages: &[ShaderStageSet],
    ) -> Result<(), RuleFailure> {
        let context = Context {
            stages,
            constant: false,
        };
        let check = |attributes: &[Attribute]| {
            for attribute in attributes {
                let (Some(name), Some(arguments)) =
                    (attribute.name.text(self.source), &attribute.arguments)
                else {
                    continue;
                };
                if attribute_takes_expressions(name) {
                    let locals = LocalTypes::default();
                    for argument in arguments {
                        self.expressions(checker, &locals, vec![argument], None, context)?;
                    }
                }
            }
            Ok::<(), RuleFailure>(())
        };
        for declaration in &unit.declarations {
            match declaration {
                Declaration::Variable(d) => check(&d.attributes)?,
                Declaration::Override(d) => check(&d.attributes)?,
                Declaration::Struct(d) => {
                    for member in &d.members {
                        check(&member.attributes)?;
                    }
                }
                Declaration::Function(d) => {
                    check(&d.attributes)?;
                    for parameter in &d.parameters {
                        check(&parameter.attributes)?;
                    }
                    if let Some(ret) = &d.return_type {
                        check(&ret.attributes)?;
                    }
                }
                Declaration::Const(_) | Declaration::Alias(_) | Declaration::ConstAssert(_) => {}
            }
        }
        Ok(())
    }

    /// 本体の通知 1 件を照らす。
    pub(super) fn seen(
        &self,
        checker: &Checker<'_>,
        locals: &LocalTypes,
        seen: &Seen<'_>,
        stages: &[ShaderStageSet],
    ) -> Result<(), RuleFailure> {
        let context = Context {
            stages,
            constant: false,
        };
        match *seen {
            Seen::Type(spec) => self.type_spec(checker, locals, spec, context),
            Seen::Write {
                space,
                function,
                span,
            } => {
                let of = usize::try_from(function)
                    .ok()
                    .and_then(|i| stages.get(i))
                    .copied()
                    .unwrap_or(ShaderStageSet::NONE);
                Self::rule(
                    check_address_space(space, of, true, self.enabled, None, self.caps),
                    span,
                )
            }
            Seen::Expression(e) => self.expressions(checker, locals, vec![e], None, context),
            Seen::Call(call) => self.expressions(checker, locals, Vec::new(), Some(call), context),
        }
    }

    fn type_spec(
        &self,
        checker: &Checker<'_>,
        locals: &LocalTypes,
        spec: &TypeSpecifier,
        context: Context<'_>,
    ) -> Result<(), RuleFailure> {
        let ty = checker.type_spec(spec)?;
        self.walk(&ty, None, ShaderStageSet::NONE, spec.span)?;
        self.template_args(checker, locals, spec, context)
    }

    /// 型の指定のテンプレート引数の式を、リテラルと呼び出しの規則へ渡す。
    fn template_args(
        &self,
        checker: &Checker<'_>,
        locals: &LocalTypes,
        spec: &TypeSpecifier,
        context: Context<'_>,
    ) -> Result<(), RuleFailure> {
        match &spec.template_list {
            Some(list) => self.expressions(
                checker,
                locals,
                list.arguments.iter().collect(),
                None,
                context,
            ),
            None => Ok(()),
        }
    }

    /// 呼び出しを型づけし、組み込み関数なら受理の規則へ渡す。結果を返す。
    fn call(
        &self,
        checker: &Checker<'_>,
        locals: &LocalTypes,
        call: &CallExpression,
        result_used: bool,
        context: Context<'_>,
    ) -> Result<Option<Typed>, RuleFailure> {
        let typed = checker.call_typed(locals, call)?;
        if self.resolution.binding(&call.callee.name) == Some(Binding::BuiltinFunction) {
            self.budget.tick(1, call.span)?;
            let word = call
                .callee
                .name
                .text(self.source)
                .ok_or_else(|| SemanticError::new(UNAVAILABLE, call.span))?;
            check_call(
                self.enabled,
                self.caps,
                word,
                self.stages_at(call.span, context.stages),
                typed.parameters.as_deref(),
                result_used,
                context.constant,
                call.span,
            )?;
        }
        Ok(typed.result)
    }

    /// 位置を含む関数が届く段の和。どの関数にも入らない位置は空。
    fn stages_at(&self, span: Span, stages: &[ShaderStageSet]) -> ShaderStageSet {
        let at = self
            .functions
            .partition_point(|&(start, _, _)| start <= span.offset);
        at.checked_sub(1)
            .and_then(|i| self.functions.get(i))
            .filter(|&&(_, end, _)| span.offset < end)
            .and_then(|&(_, _, slot)| stages.get(slot))
            .copied()
            .unwrap_or(ShaderStageSet::NONE)
    }

    /// 式の木を作業列でたどり、リテラルと呼び出しの結果の型を照らす。
    ///
    /// 型づけし直す手間は部分木の大きさだけ数える。`call` は文の位置の呼び出し。
    fn expressions<'x>(
        &self,
        checker: &Checker<'_>,
        locals: &LocalTypes,
        roots: Vec<&'x Expression>,
        call: Option<&'x CallExpression>,
        context: Context<'_>,
    ) -> Result<(), RuleFailure> {
        enum Node<'x> {
            Expr(&'x Expression),
            Statement(&'x CallExpression),
        }
        let mut nodes: Vec<(Node<'x>, usize)> = Vec::new();
        let mut pending: Vec<(Node<'x>, usize)> = roots
            .into_iter()
            .map(|e| (Node::Expr(e), usize::MAX))
            .collect();
        if let Some(c) = call {
            pending.push((Node::Statement(c), usize::MAX));
        }
        while let Some((node, parent)) = pending.pop() {
            let (span, call) = match &node {
                Node::Expr(e) => (
                    e.span,
                    match &e.kind {
                        ExpressionKind::Call(c) => Some(c),
                        _ => None,
                    },
                ),
                Node::Statement(c) => (c.span, Some(*c)),
            };
            self.budget.tick(1, span)?;
            let me = nodes.len();
            let mut children: Vec<&'x Expression> = Vec::new();
            let push_template = |list: Option<&'x TemplateList>, out: &mut Vec<&'x Expression>| {
                if let Some(list) = list {
                    out.extend(list.arguments.iter());
                }
            };
            if let Some(c) = call {
                children.extend(c.arguments.iter());
                push_template(c.callee.template_list.as_ref(), &mut children);
            } else if let Node::Expr(e) = &node {
                match &e.kind {
                    ExpressionKind::Literal(_) | ExpressionKind::Call(_) => {}
                    ExpressionKind::Identifier(i) => {
                        push_template(i.template_list.as_ref(), &mut children);
                    }
                    ExpressionKind::Paren(inner) => children.push(inner),
                    ExpressionKind::Unary(u) => children.push(&u.operand),
                    ExpressionKind::Binary(b) => {
                        children.push(&b.first);
                        children.extend(b.rest.iter().map(|r| &r.operand));
                    }
                    ExpressionKind::Postfix(p) => {
                        children.push(&p.base);
                        for accessor in &p.accessors {
                            if let Accessor::Index { index, .. } = accessor {
                                children.push(index);
                            }
                        }
                    }
                }
            }
            nodes.push((node, parent));
            pending.extend(children.into_iter().map(|e| (Node::Expr(e), me)));
        }
        let mut sizes = vec![1u64; nodes.len()];
        for i in (0..nodes.len()).rev() {
            let parent = nodes.get(i).map_or(usize::MAX, |n| n.1);
            let own = sizes.get(i).copied().unwrap_or(1);
            if let Some(slot) = sizes.get_mut(parent) {
                *slot = slot.saturating_add(own);
            }
        }
        for (i, (node, _)) in nodes.iter().enumerate() {
            let size = sizes.get(i).copied().unwrap_or(1);
            let typed = match node {
                Node::Expr(e) => match &e.kind {
                    ExpressionKind::Literal(Literal::Number(_) | Literal::Bool(_)) => {
                        self.budget.tick(size, e.span)?;
                        Some((checker.expression(locals, e)?, e.span))
                    }
                    ExpressionKind::Call(c) => {
                        self.budget.tick(size, e.span)?;
                        self.call(checker, locals, c, true, context)?
                            .map(|t| (t, e.span))
                    }
                    _ => None,
                },
                Node::Statement(c) => {
                    self.budget.tick(size, c.span)?;
                    self.call(checker, locals, c, false, context)?
                        .map(|t| (t, c.span))
                }
            };
            if let Some((typed, span)) = typed {
                self.walk(&typed.ty, None, ShaderStageSet::NONE, span)?;
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::super::check::check_source;
    use super::super::parser::MAX_NESTING_DEPTH;
    use super::super::validate::{Budget, validate, validate_with};
    use super::*;
    use crate::capability::{Capabilities, CapabilityLevel};
    use crate::capability_requirement::satisfies;
    use crate::texture::StorageTextureAccess;
    use crate::texture_format::TextureFormat;
    use crate::texture_format_features::TextureFormatFeature;

    fn reason(source: &str) -> Option<String> {
        let m = check_source(source).unwrap_or_else(|e| panic!("{source}: {e:?}"));
        match validate(&m) {
            Ok(_) => None,
            Err(f) => match f.to_contract_error() {
                ContractError::ArtifactRejected { kind, reason } => {
                    assert_eq!(kind, "wgsl");
                    assert!(reason.len() <= 128, "{reason}");
                    assert!(!reason.contains("secret_name"), "{reason}");
                    Some(reason)
                }
                other => panic!("unexpected {other:?}"),
            },
        }
    }

    fn rejects(source: &str) {
        let r = reason(source).unwrap_or_else(|| panic!("accepted: {source}"));
        let (head, _) = r.split_once(": ").unwrap_or(("", ""));
        assert!(head.contains(':'), "no position: {r}");
    }

    fn accepts(source: &str) {
        if let Some(r) = reason(source) {
            panic!("rejected: {source}\n{r}");
        }
    }

    // TASK-1619: 数値型の宣言の規則は、宣言と本体の式の両方に効く。
    #[test]
    fn scalar_rules() {
        for source in [
            "var<private> v: f16;",
            "struct S { a: f16 }",
            "fn f() { let a: f16 = 1h; }",
            "fn f() { let a = 1.0h; }",
            "fn f() { let a = vec2h(); }",
            "const c = 1.0h;",
            "fn f(a: f16) {}",
            "fn f() -> f16 { return 1h; }",
            "alias A = vec2<f16>;",
            "enable f16;\nvar<immediate> i: f16;",
        ] {
            rejects(source);
        }
        accepts("enable f16;\nvar<private> v: f16;\nfn f() { let a = vec2h(1h); }");
    }

    // TASK-1619: 不透明な型・レイの構造体・協調行列は宣言の `enable` を要る。
    #[test]
    fn template_argument_expressions() {
        for source in [
            "alias A = array<u32, u32(1h)>;",
            "alias A = array<u32, u32(1.0h)>;",
            "var<private> v: array<u32, u32(1h)>;",
            "fn f(a: array<u32, u32(1h)>) {}",
            "struct S { a: array<u32, u32(1h)> }",
            "fn f() { var a: array<u32, u32(1h)>; }",
        ] {
            rejects(source);
        }
        accepts("enable f16;\nalias A = array<u32, u32(1h)>;");
    }

    // TASK-1639: 属性の引数の式の 16 ビットの値も、`enable` が無ければ最初の語の位置で拒否する。
    #[test]
    fn attribute_expressions_need_the_enable() {
        // `#` を式へ置き換える。式は 4 か 8 で、どの属性でも値の範囲に入る。
        for owner in [
            "struct S { @size(#) a: u32 }",
            "struct S { @align(#) a: u32 }",
            "struct S { a: u32, @location(#) b: f32 }",
            "@group(#) @binding(0) var<uniform> u: u32;",
            "@group(0) @binding(#) var<uniform> u: u32;",
            "@id(#) override o: u32 = 1;",
            "@compute @workgroup_size(#) fn e() {}",
            "@compute @workgroup_size(1, #) fn e() {}",
            "@compute @workgroup_size(1, 1, #) fn e() {}",
            "@fragment fn e(@location(#) a: f32) {}",
            "@fragment fn e() -> @location(#) vec4f { return vec4f(); }",
        ] {
            let start = owner.find('#').unwrap();
            for (expression, word, enable) in [
                ("u32(4h)", "4h", "f16"),
                ("u32(4.0h)", "4.0h", "f16"),
                ("u32(f16(4))", "f16(", "f16"),
                ("u32(vec2h(4).x)", "vec2h(", "f16"),
                ("u32(vec2<f16>(4).x)", "vec2<", "f16"),
                ("u32(max(4.0, 2.0h))", "max(", "f16"),
                ("u32(i16(4))", "i16(", "wgpu_int16"),
                ("u32(u16(4))", "u16(", "wgpu_int16"),
                ("u32(vec2<u16>(4).y)", "vec2<", "wgpu_int16"),
            ] {
                let source = owner.replace('#', expression);
                let scalar = match (enable, expression.contains("i16")) {
                    ("f16", _) => "f16",
                    (_, true) => "i16",
                    _ => "u16",
                };
                let column = start + expression.find(word).unwrap() + 1;
                assert_eq!(
                    reason(&source),
                    Some(format!(
                        "1:{column}: language rule not satisfied: {scalar}: enable {enable}"
                    )),
                    "{source}"
                );
                accepts(&format!("enable {enable};\n{source}"));
            }
            for expression in [
                "4",
                "4u",
                "(2 + 2)",
                "u32(4.0)",
                "u32(u64(4))",
                "u32(pow(2.0, 2.0))",
                "max(2, 4)",
                "K",
                "vec2u(4).x",
                "u32(select(8, 4, true))",
            ] {
                accepts(&format!("{}\nconst K = 4;", owner.replace('#', expression)));
            }
        }
        let blend = |index: &str| {
            format!(
                "struct S {{ @location(0) @blend_src({index}) a: vec4f, @location(0) @blend_src(1) b: vec4f }}"
            )
        };
        assert_eq!(
            reason(&blend("u32(0h)")),
            Some("1:40: language rule not satisfied: f16: enable f16".to_string())
        );
        accepts(&blend("0"));
        accepts(&format!("enable f16;\n{}", blend("u32(0h)")));
        // 名前を取る属性の引数は、式として見ない。
        accepts("@fragment fn e(@builtin(position) @invariant a: vec4f) {}");
        accepts("@fragment fn e(@location(0) @interpolate(flat, either) a: u32) {}");
    }

    // TASK-1639: 束縛の配列の要素は、`var` に使わない型・入れ子・メンバー・ポインタの先でも型ごとに照らす。
    #[test]
    fn binding_array_elements_in_types() {
        let head = "enable wgpu_binding_array;\nenable wgpu_ray_query;\n\
            enable wgpu_cooperative_matrix;\noverride n = 4;\n\
            struct Plain { a: vec4f }\n\
            struct Shared { a: atomic<u32>, b: bool, c: array<u32> }\n\
            struct ByOverride { a: array<vec4f, n> }\n\
            struct Outer { a: ByOverride }\n";
        let line = head.lines().count() + 1;
        for (element, accept) in [
            ("Plain", true),
            ("Shared", true),
            ("RayDesc", true),
            ("RayIntersection", true),
            ("sampler", true),
            ("sampler_comparison", true),
            ("texture_2d<f32>", true),
            ("texture_depth_2d", true),
            ("texture_storage_2d<rgba8unorm, write>", true),
            ("acceleration_structure", true),
            ("ptr<function, u32>", true),
            ("binding_array<Plain>", true),
            ("binding_array<sampler, 2>", true),
            ("ByOverride", false),
            ("Outer", false),
            ("texture_external", false),
            ("ray_query", false),
            ("coop_mat8x8<f32, A>", false),
            ("u32", false),
            ("bool", false),
            ("vec4f", false),
            ("mat4x4f", false),
            ("atomic<u32>", false),
            ("array<Plain, 4>", false),
            ("array<u32>", false),
            ("binding_array<u32>", false),
            ("binding_array<array<Plain, 4>, 2>", false),
        ] {
            for count in ["", ", 4"] {
                let ty = format!("binding_array<{element}{count}>");
                let aliases = [
                    (format!("alias T = {ty};"), 11),
                    (format!("alias T = binding_array<{ty}, 2>;"), 11),
                ];
                let others = [
                    (format!("struct M {{ a: u32, m: {ty} }}"), 23),
                    (format!("fn f(p: ptr<function, {ty}>) {{}}"), 9),
                ];
                // メンバーとポインタの先は、要素を受けないときだけ照らす。
                let others = others.into_iter().filter(|_| !accept);
                for (declaration, column) in aliases.into_iter().chain(others) {
                    let source = format!("{head}{declaration}");
                    let expected = (!accept).then(|| {
                        format!("{line}:{column}: language rule not satisfied: binding_array: type")
                    });
                    assert_eq!(reason(&source), expected, "{source}");
                }
            }
        }
    }

    // TASK-1639: 値として置けない型は、使わない構造体のメンバーでも型の位置で拒否する。
    #[test]
    fn struct_members_are_storable() {
        let head = "enable wgpu_binding_array;\nenable wgpu_ray_query;\n\
            enable wgpu_cooperative_matrix;\nstruct Inner { a: vec4f }\n";
        for (ty, accept) in [
            ("texture_2d<f32>", false),
            ("texture_depth_2d", false),
            ("texture_storage_2d<rgba8unorm, write>", false),
            ("texture_external", false),
            ("sampler", false),
            ("sampler_comparison", false),
            ("acceleration_structure", false),
            ("ptr<function, u32>", false),
            ("ptr<storage, array<u32>>", false),
            ("binding_array<sampler, 4>", false),
            ("binding_array<Inner>", false),
            ("u32", true),
            ("vec3f", true),
            ("mat2x2f", true),
            ("atomic<u32>", true),
            ("array<Inner, 4>", true),
            ("array<u32>", true),
            ("Inner", true),
            ("RayDesc", true),
            ("RayIntersection", true),
            ("ray_query", true),
            ("coop_mat8x8<f32, A>", true),
        ] {
            let source = format!("{head}struct S {{ a: u32, b: {ty} }}");
            let expected =
                (!accept).then(|| "5:23: language rule not satisfied: struct: type".to_string());
            assert_eq!(reason(&source), expected, "{source}");
        }
        // `enable` の不足は先に返る。
        assert_eq!(
            reason("struct S { a: acceleration_structure }").as_deref(),
            Some(
                "1:15: language rule not satisfied: acceleration_structure: \
                enable wgpu_ray_query or wgpu_ray_tracing_pipeline"
            )
        );
    }

    // TASK-1639: 値として置けない型と、`storage` のほかでの実行時の長さの型は、ポインタの先に書けない。
    #[test]
    fn pointer_targets_are_storable() {
        let head = "enable wgpu_binding_array;\nenable wgpu_ray_query;\n\
            enable wgpu_cooperative_matrix;\noverride n = 4;\nstruct Inner { a: vec4f }\n\
            struct Tail { a: vec4f, b: array<vec4f> }\n";
        let phrase = "language rule not satisfied: ptr: type";
        let check = |declaration: &str, column: Option<usize>| {
            let source = format!("{head}{declaration}");
            let expected = column.map(|c| format!("7:{c}: {phrase}"));
            assert_eq!(reason(&source), expected, "{source}");
        };
        for ty in [
            "texture_2d<f32>",
            "texture_depth_2d",
            "texture_external",
            "sampler",
            "sampler_comparison",
            "acceleration_structure",
            "binding_array<sampler, 4>",
            "binding_array<Inner>",
        ] {
            for space in ["function", "private"] {
                check(&format!("fn f(p: ptr<{space}, {ty}>) {{}}"), Some(9));
            }
            for space in ["function", "private", "workgroup", "uniform", "storage"] {
                check(&format!("alias P = ptr<{space}, {ty}>;"), Some(11));
            }
        }
        for ty in ["array<vec4f>", "Tail"] {
            for space in ["function", "private"] {
                check(&format!("fn f(p: ptr<{space}, {ty}>) {{}}"), Some(9));
            }
            for space in ["function", "private", "workgroup", "uniform"] {
                check(&format!("alias P = ptr<{space}, {ty}>;"), Some(11));
            }
            check(&format!("alias P = ptr<storage, {ty}>;"), None);
            check(&format!("alias P = ptr<storage, {ty}, read_write>;"), None);
        }
        for ty in [
            "u32",
            "vec3f",
            "mat2x2f",
            "Inner",
            "array<Inner, 4>",
            "array<u32, n>",
            "RayDesc",
            "RayIntersection",
            "ray_query",
            "coop_mat8x8<f32, A>",
        ] {
            for space in ["function", "private"] {
                check(&format!("fn f(p: ptr<{space}, {ty}>) {{}}"), None);
            }
        }
        check("alias P = ptr<workgroup, array<u32, n>>;", None);
        // `enable` の不足は先に返る。
        assert_eq!(
            reason("fn f(p: ptr<function, acceleration_structure>) {}").as_deref(),
            Some(
                "1:9: language rule not satisfied: acceleration_structure: \
                enable wgpu_ray_query or wgpu_ray_tracing_pipeline"
            )
        );
    }

    #[test]
    fn task_payload_write_from_mesh() {
        let head = "enable wgpu_mesh_shader;\nvar<task_payload> t: u32;\n";
        rejects(&format!(
            "{head}@mesh(t) @workgroup_size(1) fn m() {{ t = 1u; }}"
        ));
        rejects(&format!(
            "{head}@mesh(t) @workgroup_size(1) fn m() {{ t += 1u; }}"
        ));
    }

    #[test]
    fn opaque_and_cooperative() {
        rejects("@group(0) @binding(0) var q: acceleration_structure;");
        rejects("fn f() { var r: RayDesc; }");
        rejects("alias M = coop_mat8x8<f32, A>;");
        accepts("enable wgpu_ray_query;\n@group(0) @binding(0) var q: acceleration_structure;");
        accepts("enable wgpu_ray_query;\nfn f() { var r: RayDesc; }");
        accepts("enable wgpu_cooperative_matrix;\nalias M = coop_mat8x8<f32, A>;");
    }

    // TASK-1619: テクスチャは規則だけの能力で受理する。
    #[test]
    fn textures_accepted() {
        accepts(
            &[
                "@group(0) @binding(0) var a: texture_cube_array<f32>;",
                "fn g(e: texture_external) {}",
                "@group(0) @binding(2) var c: texture_storage_2d<rgba8unorm, write>;",
                "@group(0) @binding(3) var d: texture_depth_multisampled_2d;",
                "@group(0) @binding(4) var e: sampler_comparison;",
                "@group(0) @binding(5) var<storage, read_write> z: array<u32>;",
            ]
            .join("\n"),
        );
    }

    // TASK-1619: 綴りの表は 17 個を覆い、表に無い組は空を返す。
    #[test]
    fn texture_spellings() {
        use TextureDim::{Cube, D1, D2, D3};
        let sampled = TextureClass::Sampled {
            scalar: WgslScalar::F32,
            multisampled: false,
        };
        assert_eq!(texture_spelling(D2, true, &sampled), "texture_2d_array");
        assert_eq!(texture_spelling(D3, true, &sampled), "");
        assert_eq!(
            texture_spelling(Cube, true, &TextureClass::External),
            "texture_external"
        );
        let depth = TextureClass::Depth { multisampled: true };
        assert_eq!(
            texture_spelling(D2, false, &depth),
            "texture_depth_multisampled_2d"
        );
        assert_eq!(texture_spelling(D1, false, &depth), "");
    }

    // TASK-1619: `atomic` は workgroup と書き込める storage だけ。構造体を通しても同じ。
    #[test]
    fn atomic_spaces() {
        rejects("var<private> a: atomic<u32>;");
        rejects("@group(0) @binding(0) var<storage> a: atomic<u32>;");
        rejects("struct S { a: atomic<u32> }\nvar<private> s: S;");
        accepts("var<workgroup> a: atomic<u32>;");
        accepts("@group(0) @binding(0) var<storage, read_write> a: atomic<u32>;");
        accepts("struct S { a: atomic<u32> }\nvar<workgroup> s: S;");
    }

    // TASK-1619: アドレス空間の段と宣言の規則。
    #[test]
    fn address_spaces() {
        rejects("var<workgroup> w: u32;\n@fragment fn f() { _ = w; }");
        rejects("@group(0) @binding(0) var<storage, write> s: array<u32>;");
        rejects("var<task_payload> t: u32;");
        rejects("var<ray_payload> t: u32;");
        accepts("var<workgroup> w: u32;\n@compute @workgroup_size(1) fn f() { _ = w; }");
    }

    // TASK-1619: 規則だけの能力は形式ごとの値を全部 S6 で返す。
    #[test]
    fn rules_only_formats() {
        let v = RulesOnly.texture_format_features(TextureFormat::Rgba8Unorm);
        for &f in TextureFormatFeature::ALL {
            assert!(satisfies(v.feature(f).level, CapabilityLevel::S2));
        }
        let ok = check_storage_texture_type(
            "texture_storage_2d",
            TextureFormat::Rgba8Unorm,
            StorageTextureAccess::WriteOnly,
            ShaderStageSet::COMPUTE | ShaderStageSet::VERTEX | ShaderStageSet::FRAGMENT,
            None,
            &RulesOnly,
        );
        assert!(ok.is_ok());
    }

    // TASK-1619: 手数の上限を超えると固定の句で拒否する。
    #[test]
    fn budget_rejects() {
        let m = check_source(
            "enable f16;\nstruct S { a: f16 }\nvar<private> p: S;\nfn f() { let a = vec2h(1h); }",
        )
        .unwrap();
        assert!(validate_with(&m, &Budget::with_limit(1 << 20)).is_ok());
        for limit in [0, 3, 8, 12] {
            let failure = validate_with(&m, &Budget::with_limit(limit)).unwrap_err();
            let ContractError::ArtifactRejected { reason, .. } = failure.to_contract_error() else {
                panic!("not a rejection");
            };
            assert!(
                reason.ends_with(": too many validation steps"),
                "{limit}: {reason}"
            );
        }
    }

    fn on_small_stack(source: String) -> bool {
        std::thread::Builder::new()
            .stack_size(1280 * 1024)
            .spawn(move || {
                check_source(&source)
                    .map(|m| validate(&m).is_ok())
                    .unwrap_or(false)
            })
            .unwrap()
            .join()
            .unwrap()
    }

    // TASK-1619: 深い型・構造体の連鎖・互いを 2 回含む鎖でも溢れず、指数にならない。
    #[test]
    fn deep_inputs() {
        let depth = MAX_NESTING_DEPTH / 2 - 4;
        let ty = format!("{}u32{}", "array<".repeat(depth), ", 2>".repeat(depth));
        assert!(on_small_stack(format!("var<private> p: {ty};")));
        let mut chain = String::from("struct S0 { a: u32 }\n");
        for i in 1..100 {
            chain.push_str(&format!("struct S{i} {{ a: S{}, b: S{} }}\n", i - 1, i - 1));
        }
        chain.push_str("var<private> p: S99;");
        // 配置の検査が先に拒否するので結果は問わず、指数の展開なしに終わることだけを見る。
        let _ = on_small_stack(chain);
    }
}
