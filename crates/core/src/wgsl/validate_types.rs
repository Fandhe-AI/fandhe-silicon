//! 検証の段の変数と関数の型の検査（TASK-1619）。crate の中だけにある。
//!
//! モジュールの `var` の空間・型・束縛・初期値・メモリ属性と、関数の仮引数・戻り型を照らす。
//! 構造体の性質は参照先が先の順に 1 回ずつ求めて覚え、型の入れ子は作業列でたどる。
//! 失敗は固定の英語の句と位置で、入力の断片を載せない。panic せず、新しい再帰を持たない。

use super::acceptance::AddressSpace;
use super::ast::{Attribute, Declaration, FunctionDecl, TranslationUnit, VariableDecl};
use super::resolve::{Resolution, SemanticError};
use super::span::Span;
use super::typecheck::Checker;
use super::types::{ArrayCount, NamedType, TextureClass, Type};
use super::validate::{Budget, function_stage};
use crate::binding::ShaderStageSet;

const FUNCTION_SPACE: &str = "module variable cannot be in the function address space";
const TYPE_SPACE: &str = "type is not allowed in this address space";
const RESOURCE_BINDING: &str = "resource variable needs @group and @binding";
const BINDING_NON_RESOURCE: &str = "@group and @binding need a resource variable";
const INITIALIZER_SPACE: &str = "initializer needs the private address space";
const MEMORY_DECORATION: &str = "@coherent and @volatile need the storage address space";
const POINTER_SPACE: &str = "pointer parameter has a disallowed address space";
const PARAMETER_TYPE: &str = "parameter type cannot be passed to a function";
const RETURN_TYPE: &str = "return type is not constructible";
const STAGE_IO: &str = "@location and @builtin need an entry point";
const UNAVAILABLE: &str = "declaration type is unavailable";

/// 型が持つ性質。空間の規則はこの組で決まる。
///
/// `atomic`・`bool`・16 ビットのスカラーは、空間の規則で落とさない側に数える
/// （それらの置き場は型とアドレス空間の受理の規則・メモリレイアウトの検査が持つ）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Props {
    /// データ型。
    data: bool,
    /// 大きさが決まる（`override` の個数は決まる側）。
    sized: bool,
    /// 個数が `override` の配列を含まない。
    fixed: bool,
    /// ホストと共有できる。
    host: bool,
    /// 構築できる。
    construct: bool,
}

impl Props {
    const ALL: Props = Props {
        data: true,
        sized: true,
        fixed: true,
        host: true,
        construct: true,
    };
    const NONE: Props = Props {
        data: false,
        sized: false,
        fixed: false,
        host: false,
        construct: false,
    };

    fn and(self, other: Props) -> Props {
        Props {
            data: self.data && other.data,
            sized: self.sized && other.sized,
            fixed: self.fixed && other.fixed,
            host: self.host && other.host,
            construct: self.construct && other.construct,
        }
    }

    /// 空間が型に求める性質を満たすか。
    fn fits(self, space: AddressSpace) -> bool {
        match space {
            AddressSpace::Function => false,
            AddressSpace::Private => self.data && self.construct,
            AddressSpace::Workgroup => self.data && self.sized,
            AddressSpace::Uniform => self.data && self.sized && self.fixed && self.host,
            AddressSpace::Storage(_) => self.data && self.fixed && self.host,
            AddressSpace::Immediate => self.data && self.sized && self.fixed && self.host,
            AddressSpace::TaskPayload
            | AddressSpace::RayPayload
            | AddressSpace::IncomingRayPayload => self.data && self.sized && self.fixed,
        }
    }
}

/// 構造体の性質の表。宣言の添字で引く。
type StructProps = Vec<Option<Props>>;

/// 型の性質。配列の入れ子は作業列（ループ）でたどる。
fn type_props(
    ty: &Type,
    table: &StructProps,
    budget: &Budget,
    span: Span,
) -> Result<Props, SemanticError> {
    let mut acc = Props::ALL;
    let mut current = ty;
    while let Type::Array { element, count } = current {
        budget.tick(1, span)?;
        match count {
            ArrayCount::Fixed(_) => {}
            ArrayCount::Override(_) => {
                acc.fixed = false;
                acc.construct = false;
            }
            ArrayCount::Runtime => {
                acc.sized = false;
                acc.construct = false;
            }
        }
        current = element;
    }
    budget.tick(1, span)?;
    let leaf = match current {
        Type::Scalar(_) | Type::Vector { .. } | Type::Matrix { .. } | Type::Atomic(_) => Props::ALL,
        Type::Struct(n) => usize::try_from(*n)
            .ok()
            .and_then(|i| table.get(i))
            .copied()
            .flatten()
            .unwrap_or(Props::NONE),
        Type::Named(
            NamedType::RayDesc
            | NamedType::ModfResult { .. }
            | NamedType::FrexpResult { .. }
            | NamedType::AtomicCompareExchangeResult { .. },
        ) => Props::ALL,
        // `RayIntersection` は `bool` のメンバーを持つので、ホストと共有できない。
        Type::Named(NamedType::RayIntersection | NamedType::CooperativeMatrix { .. }) => Props {
            host: false,
            ..Props::ALL
        },
        _ => Props::NONE,
    };
    Ok(acc.and(leaf))
}

/// 構造体の性質を、参照先が先の順に 1 回ずつ求める。
fn struct_props(
    checker: &Checker<'_>,
    unit: &TranslationUnit,
    resolution: &Resolution,
    budget: &Budget,
) -> Result<StructProps, SemanticError> {
    let mut table: StructProps = vec![None; unit.declarations.len()];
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
        let mut acc = Props::ALL;
        for member in members {
            acc = acc.and(type_props(member, &table, budget, decl.span)?);
        }
        if let Some(entry) = table.get_mut(slot) {
            *entry = Some(acc);
        }
    }
    Ok(table)
}

/// 資源の型。サンプラー・外部以外のテクスチャ・加速構造。レイクエリと外部テクスチャは含まない。
fn is_resource(ty: &Type) -> bool {
    match ty {
        Type::Named(NamedType::Texture { class, .. }) => !matches!(class, TextureClass::External),
        Type::Named(NamedType::Sampler { .. } | NamedType::AccelerationStructure { .. }) => true,
        _ => false,
    }
}

/// 束縛の配列の要素に置ける構造体か。空間が求める性質は見ない。
fn is_array_struct(ty: &Type) -> bool {
    matches!(
        ty,
        Type::Struct(_) | Type::Named(NamedType::RayDesc | NamedType::RayIntersection)
    )
}

fn find<'a>(attributes: &'a [Attribute], source: &str, names: &[&str]) -> Option<&'a Attribute> {
    attributes
        .iter()
        .find(|a| a.name.text(source).is_some_and(|n| names.contains(&n)))
}

/// モジュールの `var` 1 件を照らす。
fn check_variable(
    checker: &Checker<'_>,
    source: &str,
    table: &StructProps,
    budget: &Budget,
    index: u32,
    decl: &VariableDecl,
) -> Result<(), SemanticError> {
    budget.tick(1, decl.span)?;
    let Some(typed) = checker.module_value(index) else {
        return Err(SemanticError::new(UNAVAILABLE, decl.span));
    };
    let (space, ty) = match &typed.ty {
        Type::Reference { space, store } => (Some(*space), &**store),
        other => (None, other),
    };
    if space == Some(AddressSpace::Function) {
        return Err(SemanticError::new(FUNCTION_SPACE, decl.span));
    }
    let fits = match space {
        None => match ty {
            Type::BindingArray { element, .. } => is_resource(element),
            other => is_resource(other),
        },
        Some(s) => match ty {
            // 要素は構造体だけで、空間が求める性質は要素 1 つの `var` と同じ。
            Type::BindingArray { element, .. } => {
                matches!(s, AddressSpace::Uniform | AddressSpace::Storage(_))
                    && is_array_struct(element)
                    && type_props(element, table, budget, decl.span)?.fits(s)
            }
            other => type_props(other, table, budget, decl.span)?.fits(s),
        },
    };
    if !fits {
        return Err(SemanticError::new(TYPE_SPACE, decl.span));
    }
    let resource = matches!(
        space,
        None | Some(AddressSpace::Uniform | AddressSpace::Storage(_))
    );
    let group = find(&decl.attributes, source, &["group"]);
    let binding = find(&decl.attributes, source, &["binding"]);
    if resource {
        if group.is_none() || binding.is_none() {
            return Err(SemanticError::new(RESOURCE_BINDING, decl.span));
        }
    } else if let Some(a) = group.or(binding) {
        return Err(SemanticError::new(BINDING_NON_RESOURCE, a.span));
    }
    if decl.initializer.is_some() && space != Some(AddressSpace::Private) {
        return Err(SemanticError::new(INITIALIZER_SPACE, decl.span));
    }
    if !matches!(space, Some(AddressSpace::Storage(_)))
        && let Some(a) = find(&decl.attributes, source, &["coherent", "volatile"])
    {
        return Err(SemanticError::new(MEMORY_DECORATION, a.span));
    }
    Ok(())
}

/// 仮引数に渡せる型か。構築できる型・ポインタ・テクスチャ・サンプラー・加速構造。
fn passable(checker: &Checker<'_>, ty: &Type) -> bool {
    checker.constructible(ty)
        || matches!(
            ty,
            Type::Pointer { .. }
                | Type::Named(
                    NamedType::Sampler { .. }
                        | NamedType::Texture { .. }
                        | NamedType::AccelerationStructure { .. }
                )
        )
}

/// 入口点でない関数の `@location`・`@builtin` を拒否する。
fn check_stage_io(attributes: &[Attribute], source: &str) -> Result<(), SemanticError> {
    match find(attributes, source, &["location", "builtin"]) {
        Some(a) => Err(SemanticError::new(STAGE_IO, a.span)),
        None => Ok(()),
    }
}

/// 関数 1 件の仮引数と戻り型を照らす。
fn check_function(
    checker: &Checker<'_>,
    source: &str,
    budget: &Budget,
    index: u32,
    decl: &FunctionDecl,
) -> Result<(), SemanticError> {
    let entry = function_stage(decl, source) != ShaderStageSet::NONE;
    let Some(params) = checker.function_params(index) else {
        return Err(SemanticError::new(UNAVAILABLE, decl.span));
    };
    let count = u64::try_from(decl.parameters.len()).unwrap_or(u64::MAX);
    budget.tick(count.saturating_add(1), decl.span)?;
    for (parameter, ty) in decl.parameters.iter().zip(params) {
        if let Type::Pointer { space, .. } = ty
            && !matches!(space, AddressSpace::Function | AddressSpace::Private)
        {
            return Err(SemanticError::new(POINTER_SPACE, parameter.span));
        }
        if !passable(checker, ty) {
            return Err(SemanticError::new(PARAMETER_TYPE, parameter.span));
        }
        if !entry {
            check_stage_io(&parameter.attributes, source)?;
        }
    }
    if let (Some(ret), Some(Some(ty))) = (&decl.return_type, checker.function_return(index)) {
        if !checker.constructible(&ty) {
            return Err(SemanticError::new(RETURN_TYPE, ret.span));
        }
        if !entry {
            check_stage_io(&ret.attributes, source)?;
        }
    }
    Ok(())
}

/// 全部の宣言の変数と関数の型を宣言の順に照らす。最初の 1 件で止める。
pub(super) fn check_declaration_types(
    checker: &Checker<'_>,
    unit: &TranslationUnit,
    source: &str,
    resolution: &Resolution,
    budget: &Budget,
) -> Result<(), SemanticError> {
    let table = struct_props(checker, unit, resolution, budget)?;
    for (slot, declaration) in unit.declarations.iter().enumerate() {
        let index = u32::try_from(slot)
            .map_err(|_| SemanticError::new(super::validate::TOO_MANY_STEPS, Span::new(0, 0)))?;
        match declaration {
            Declaration::Variable(d) => {
                check_variable(checker, source, &table, budget, index, d)?;
            }
            Declaration::Function(d) => check_function(checker, source, budget, index, d)?,
            _ => {}
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::super::check::check_source;
    use super::super::parser::MAX_NESTING_DEPTH;
    use super::super::validate::{Budget, validate, validate_with};
    use crate::error::ContractError;

    fn reject_reason(source: &str) -> Option<String> {
        let m = check_source(source).unwrap_or_else(|e| panic!("{source}: {e:?}"));
        match validate(&m) {
            Ok(_) => None,
            Err(f) => match f.to_contract_error() {
                ContractError::ArtifactRejected { kind, reason } => {
                    assert_eq!(kind, "wgsl");
                    assert!(reason.len() <= 128, "{reason}");
                    Some(reason)
                }
                other => panic!("unexpected {other:?}"),
            },
        }
    }

    fn rejected(source: &str, phrase: &str) {
        let reason = reject_reason(source).unwrap_or_else(|| panic!("accepted: {source}"));
        assert!(reason.ends_with(phrase), "{source}\n{reason}");
    }

    fn accepted(source: &str) {
        if let Some(r) = reject_reason(source) {
            panic!("rejected: {source}\n{r}");
        }
    }

    // TASK-1619: `function` 空間のモジュールの `var` は拒否する。
    #[test]
    fn function_space_var() {
        rejected("var<function> x: u32;", super::FUNCTION_SPACE);
        accepted("var<private> x: u32;");
    }

    // TASK-1619: 空間ごとの型の規則。
    #[test]
    fn space_types() {
        for src in [
            "var<private> r: array<u32>;",
            "override n = 4;\nvar<private> r: array<u32, n>;",
            "var<workgroup> r: array<u32>;",
            "@group(0) @binding(0) var<uniform> u: array<vec4f>;",
            "override n = 4;\n@group(0) @binding(0) var<uniform> u: array<vec4f, n>;",
            "override n = 4;\n@group(0) @binding(0) var<storage> s: array<u32, n>;",
            "var<private> t: texture_2d<f32>;",
            "var<workgroup> t: sampler;",
            "var r: RayDesc;",
            "@group(0) @binding(0) var rq: ray_query;",
            "override n = 4;\nvar<immediate> i: array<u32, n>;",
            "override n = 4;\nvar<task_payload> t: array<u32, n>;",
            "override n = 4;\nvar<ray_payload> t: array<u32, n>;",
            "override n = 4;\nvar<incoming_ray_payload> t: array<u32, n>;",
            "@group(0) @binding(0) var<uniform> u: ptr<private, u32>;",
        ] {
            let source = format!("enable wgpu_ray_query;\n{src}");
            let source = if check_source(&source).is_ok() {
                source
            } else {
                src.to_string()
            };
            assert!(
                check_source(&source).is_ok(),
                "入力が構文・名前の検査を通らない: {src}"
            );
            rejected(&source, super::TYPE_SPACE);
        }
        accepted("var<private> p: array<u32, 4> = array(1u, 2u, 3u, 4u);");
        accepted("override n = 4;\nvar<workgroup> w: array<u32, n>;");
        accepted("@group(0) @binding(0) var<storage, read_write> s: array<u32>;");
        accepted(
            "struct S { a: u32, b: array<u32> }\n@group(0) @binding(0) var<storage, read_write> s: S;",
        );
        accepted("@group(0) @binding(0) var<uniform> u: vec4f;");
        accepted(
            "@group(0) @binding(0) var t: texture_2d<f32>;\n@group(0) @binding(1) var s: sampler;",
        );
        accepted("struct S { a: vec4f }\nvar<workgroup> w: array<S, 3>;");
    }

    // TASK-1619: 構造体を通した性質も空間で照らす。
    #[test]
    fn struct_props() {
        rejected(
            "struct S { a: u32, b: array<u32> }\nvar<workgroup> w: S;",
            super::TYPE_SPACE,
        );
        rejected(
            "struct S { a: u32, b: array<u32> }\n@group(0) @binding(0) var<uniform> u: S;",
            super::TYPE_SPACE,
        );
        rejected(
            "struct S { a: u32, b: array<u32> }\nvar<private> p: S;",
            super::TYPE_SPACE,
        );
        accepted("struct S { a: u32, b: vec2f }\nstruct T { s: S }\nvar<private> p: T;");
    }

    // TASK-1619: 資源の `@group`・`@binding` の欠けと、資源でないものへの付与。
    #[test]
    fn group_and_binding() {
        rejected("var<uniform> u: vec4f;", super::RESOURCE_BINDING);
        rejected("var<storage> s: array<u32>;", super::RESOURCE_BINDING);
        rejected("var t: texture_2d<f32>;", super::RESOURCE_BINDING);
        rejected(
            "@group(0) @binding(0) var t: texture_external;",
            super::TYPE_SPACE,
        );
        rejected(
            "@group(0) @binding(0) var<private> p: u32;",
            super::BINDING_NON_RESOURCE,
        );
        rejected(
            "@group(0) @binding(0) var<workgroup> p: u32;",
            super::BINDING_NON_RESOURCE,
        );
    }

    // TASK-1619: `private` 以外の初期値と、`storage` 以外のメモリ属性。
    #[test]
    fn initializer_and_decorations() {
        rejected(
            "@group(0) @binding(0) var<uniform> u: vec4f = vec4f();",
            super::INITIALIZER_SPACE,
        );
        rejected("var<workgroup> w: u32 = 1u;", super::INITIALIZER_SPACE);
        rejected("@coherent var<private> p: u32;", super::MEMORY_DECORATION);
        rejected(
            "@group(0) @binding(0) @volatile var<uniform> u: vec4f;",
            super::MEMORY_DECORATION,
        );
        accepted("@group(0) @binding(0) @coherent @volatile var<storage, read_write> s: u32;");
    }

    /// 束縛の配列の要素の型と、受ける空間（空間なし・`uniform`・`storage` の順）。
    const ARRAY_ELEMENTS: [(&str, [bool; 3]); 22] = [
        ("Sized", [false, true, true]),
        ("Tail", [false, false, true]),
        ("ByOverride", [false, false, false]),
        ("RayDesc", [false, true, true]),
        ("RayIntersection", [false, false, false]),
        ("Alias", [false, true, true]),
        ("texture_2d<f32>", [true, false, false]),
        ("texture_depth_2d", [true, false, false]),
        (
            "texture_storage_2d<rgba8unorm, write>",
            [true, false, false],
        ),
        ("texture_external", [false, false, false]),
        ("sampler", [true, false, false]),
        ("sampler_comparison", [true, false, false]),
        ("acceleration_structure", [true, false, false]),
        ("ray_query", [false, false, false]),
        ("u32", [false, false, false]),
        ("vec4f", [false, false, false]),
        ("mat4x4f", [false, false, false]),
        ("array<vec4f, 4>", [false, false, false]),
        ("array<Sized, 4>", [false, false, false]),
        ("array<u32>", [false, false, false]),
        ("atomic<u32>", [false, false, false]),
        ("binding_array<Sized, 4>", [false, false, false]),
    ];

    const ARRAY_HEAD: &str = "enable wgpu_binding_array;\nenable wgpu_ray_query;\n\
        override n = 4;\n\
        struct Sized { a: vec4f }\n\
        struct Tail { a: vec4f, b: array<vec4f> }\n\
        struct ByOverride { a: array<vec4f, n> }\n\
        alias Alias = Sized;";

    // TASK-1639: 束縛の配列の要素は、空間なしでは資源だけ、`uniform`・`storage` では構造体だけ。
    #[test]
    fn binding_array_elements_in_spaces() {
        for (element, allowed) in ARRAY_ELEMENTS {
            for (space, accept) in ["", "<uniform>", "<storage>"].into_iter().zip(allowed) {
                for count in ["", ", 4"] {
                    let source = format!(
                        "{ARRAY_HEAD}\n@group(0) @binding(0) var{space} t: binding_array<{element}{count}>;"
                    );
                    if accept {
                        accepted(&source);
                    } else {
                        rejected(&source, super::TYPE_SPACE);
                    }
                }
            }
            for space in [
                "private",
                "workgroup",
                "immediate",
                "task_payload",
                "ray_payload",
                "incoming_ray_payload",
            ] {
                rejected(
                    &format!("{ARRAY_HEAD}\nvar<{space}> t: binding_array<{element}, 4>;"),
                    super::TYPE_SPACE,
                );
            }
            rejected(
                &format!("{ARRAY_HEAD}\nvar<function> t: binding_array<{element}, 4>;"),
                super::FUNCTION_SPACE,
            );
        }
    }

    // TASK-1639: `RayIntersection` は、そのまま・配列・構造体のメンバーのどれでも、ホストと共有する空間に置けない。
    #[test]
    fn ray_intersection_is_not_host_shareable() {
        let head = "enable wgpu_ray_query;\nenable wgpu_binding_array;\n\
            struct Member { a: vec4f, r: RayIntersection }\n\
            struct Nested { m: array<Member, 2> }\n\
            struct Tail { a: vec4f, r: array<RayIntersection> }\n\
            struct Desc { a: vec4f, r: RayDesc }\n";
        for (ty, sized) in [
            ("RayIntersection", true),
            ("array<RayIntersection, 2>", true),
            ("array<RayIntersection>", false),
            ("Member", true),
            ("Nested", true),
            ("array<Member>", false),
            ("Tail", false),
        ] {
            for space in ["uniform", "storage", "storage, read_write"] {
                for ty in [ty.to_string(), format!("binding_array<{ty}, 4>")] {
                    rejected(
                        &format!("{head}@group(0) @binding(0) var<{space}> t: {ty};"),
                        super::TYPE_SPACE,
                    );
                }
            }
            rejected(&format!("{head}var<immediate> t: {ty};"), super::TYPE_SPACE);
            if sized {
                accepted(&format!("{head}var<private> t: {ty};"));
                accepted(&format!("{head}var<workgroup> t: {ty};"));
                accepted(&format!("{head}fn f() {{ var t: {ty}; }}"));
            }
        }
        for ty in ["RayDesc", "array<RayDesc>", "Desc", "array<Desc>"] {
            accepted(&format!(
                "{head}@group(0) @binding(0) var<storage> t: {ty};"
            ));
        }
        for ty in ["RayDesc", "Desc"] {
            accepted(&format!(
                "{head}@group(0) @binding(0) var<uniform> t: {ty};"
            ));
        }
    }

    // TASK-1639: 束縛の配列の構造体の要素は、同じ空間に 1 つだけ置いた `var` と同じ句で拒否する。
    #[test]
    fn binding_array_elements_follow_the_single_variable() {
        for (space, declarations, phrase) in [
            (
                "uniform",
                "struct S { a: atomic<u32> }",
                "atomic<u32>: address space",
            ),
            ("uniform", "struct S { a: array<f32, 4> }", "struct: layout"),
            (
                "uniform",
                "struct In { a: f32 }\nstruct S { a: u32, b: In }",
                "struct: layout",
            ),
            ("uniform", "struct S { a: bool }", "scalar: type"),
            ("storage", "struct S { a: bool }", "scalar: type"),
            (
                "storage",
                "struct S { a: atomic<u32> }",
                "atomic<u32>: access mode",
            ),
        ] {
            let head = format!("enable wgpu_binding_array;\n{declarations}\n");
            let binding = format!("{head}@group(0) @binding(0) var<{space}> t: ");
            let single = reject_reason(&format!("{binding}S;")).unwrap();
            assert!(single.ends_with(phrase), "{single}");
            let array = reject_reason(&format!("{binding}binding_array<S, 4>;")).unwrap();
            assert_eq!(array, single, "{space} {declarations}");
        }
        let head = "enable wgpu_binding_array;\nstruct S { a: atomic<u32>, b: array<f32, 4> }\n";
        for ty in ["S", "binding_array<S, 4>", "binding_array<S>"] {
            accepted(&format!(
                "{head}@group(0) @binding(0) var<storage, read_write> t: {ty};"
            ));
        }
    }

    // TASK-1639: 束縛の配列にも `@group`・`@binding` が要る。
    #[test]
    fn binding_arrays_need_a_binding() {
        let head = "enable wgpu_binding_array;\nstruct S { a: vec4f }\n";
        for (space, element) in [
            ("", "texture_2d<f32>"),
            ("<uniform>", "S"),
            ("<storage>", "S"),
        ] {
            rejected(
                &format!("{head}var{space} t: binding_array<{element}, 4>;"),
                super::RESOURCE_BINDING,
            );
        }
    }

    // TASK-1619: 関数のポインタの仮引数の空間。空間を先に返す。
    #[test]
    fn pointer_parameters() {
        accepted("fn f(p: ptr<function, u32>) {}");
        accepted("fn f(p: ptr<private, u32>) {}");
        rejected(
            "@group(0) @binding(0) var<storage, read_write> s: u32;\nfn f(p: ptr<storage, u32, read_write>) {}",
            super::POINTER_SPACE,
        );
        rejected("fn f(p: ptr<workgroup, u32>) {}", super::POINTER_SPACE);
    }

    // TASK-1619: 渡せない型の仮引数と、構築できない戻り型。
    #[test]
    fn parameter_and_return_types() {
        accepted("fn f(a: array<u32, 4>, t: texture_2d<f32>, s: sampler) {}");
        rejected("fn f(a: array<atomic<u32>, 4>) {}", super::PARAMETER_TYPE);
        rejected(
            "override n = 4;\nfn f(a: array<u32, n>) {}",
            super::PARAMETER_TYPE,
        );
        rejected(
            "override n = 4;\nfn f(p: ptr<function, array<u32, n>>) -> array<u32, n> { return *p; }",
            super::RETURN_TYPE,
        );
        accepted("fn f() -> array<u32, 4> { return array<u32, 4>(); }");
    }

    // TASK-1619: 入口点でない関数の `@location`・`@builtin`。
    #[test]
    fn stage_io_on_plain_functions() {
        rejected("fn f(@location(0) x: f32) {}", super::STAGE_IO);
        rejected("fn f(@builtin(position) x: vec4f) {}", super::STAGE_IO);
        rejected(
            "fn f() -> @location(0) f32 { return 0.0; }",
            super::STAGE_IO,
        );
        accepted("@fragment fn f(@location(0) x: f32) -> @location(0) f32 { return x; }");
    }

    // TASK-1619: 書き込み専用の `storage`・`atomic` の空間は、ここでは見ない。`bool` の置き場は、この関数の句では拒否しない。
    #[test]
    fn leaves_other_stages_rules_alone() {
        for source in [
            "@group(0) @binding(0) var<storage, write> s: array<u32>;",
            "var<private> a: atomic<u32>;",
        ] {
            assert!(reject_reason(source).is_some_and(|r| !r.ends_with(super::TYPE_SPACE)));
        }
        let source = "@group(0) @binding(0) var<uniform> u: bool;";
        assert!(reject_reason(source).is_some_and(|r| !r.ends_with(super::TYPE_SPACE)));
    }

    // TASK-1619: 句は位置つきで固定、入力の断片を含まない。
    #[test]
    fn reason_shape() {
        let source = "fn f() {}\nfn g(@location(0) secret_name: f32) {}";
        let reason = reject_reason(source).unwrap();
        assert!(reason.starts_with("2:6: "), "{reason}");
        assert!(reason.len() <= 128);
        assert!(!reason.contains("secret_name"));
        let source = "\n\n@coherent var<private> secret_name: u32;";
        let reason = reject_reason(source).unwrap();
        assert!(reason.starts_with("3:1: "), "{reason}");
        assert!(!reason.contains("secret_name"));
    }

    // TASK-1619: 手数の上限を超えると固定の句で拒否する。
    #[test]
    fn budget_rejects() {
        let m = check_source("var<private> a: u32;\nvar<private> b: u32;\nfn f() {}").unwrap();
        assert!(validate_with(&m, &Budget::with_limit(1 << 20)).is_ok());
        let failure = validate_with(&m, &Budget::with_limit(2)).unwrap_err();
        let ContractError::ArtifactRejected { reason, .. } = failure.to_contract_error() else {
            panic!("not a rejection");
        };
        assert!(reason.ends_with(": too many validation steps"), "{reason}");
    }

    const STACK_BYTES: usize = 1280 * 1024;

    fn on_small_stack(source: String) -> bool {
        std::thread::Builder::new()
            .stack_size(STACK_BYTES)
            .spawn(move || {
                let m = check_source(&source);
                m.map(|m| validate(&m).is_ok()).unwrap_or(false)
            })
            .expect("spawn")
            .join()
            .expect("no panic")
    }

    // TASK-1619: 深く入れ子にした配列と構造体の連鎖でもスタックを溢れさせない。
    #[test]
    fn deep_inputs() {
        let depth = MAX_NESTING_DEPTH / 2 - 4;
        let ty = format!("{}u32{}", "array<".repeat(depth), ", 2>".repeat(depth));
        let source = format!("var<private> p: {ty};");
        assert!(on_small_stack(source));
        let mut chain = String::from("struct S0 { a: u32 }\n");
        for i in 1..100 {
            chain.push_str(&format!("struct S{i} {{ a: S{} }}\n", i - 1));
        }
        chain.push_str("var<private> p: S99;");
        assert!(on_small_stack(chain));
        assert!(on_small_stack(format!("var<private> p: {};", "vec4f")));
    }
}
