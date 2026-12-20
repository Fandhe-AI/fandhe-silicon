//! 入口点の入出力の検証（TASK-1619）。crate の中だけにある。
//!
//! compute・頂点・fragment の入口点の仮引数と戻り値について、`@location`・`@builtin` の束縛、
//! 型、値の重なり、`@blend_src`・`@per_primitive` の置き場を照らす。
//! 構造体の宣言では `@blend_src` の組を照らす。
//! 失敗は固定の英語の句と位置で、入力の断片を載せない。panic せず、新しい再帰を持たない。

use std::collections::HashSet;

use super::WgslScalar;
use super::acceptance::EnabledExtensions;
use super::ast::{Attribute, Declaration, TranslationUnit};
use super::const_eval::ConstEvaluator;
use super::overrides::constant_integer;
use super::resolve::SemanticError;
use super::span::Span;
use super::stage_io::{
    BuiltinValueUse, Interpolation, InterpolationSampling, InterpolationUse, PlainType,
    StageIoDirection, StageIoType, check_builtin_value, check_interpolation,
};
use super::typecheck::Checker;
use super::types::{ArrayCount, Scalar, Type, VectorSize};
use super::validate::Budget;
use super::validate::{EntryPoint, RulesOnly};
use super::validate_accept::RuleFailure;
use crate::binding::ShaderStageSet;

const NEEDS_BINDING: &str = "entry point input or output needs @location or @builtin";
const MEMBER_NEEDS_BINDING: &str =
    "struct member of an entry point input or output needs @location or @builtin";
const BAD_TYPE: &str = "type cannot be an entry point input or output";
const DUP_LOCATION: &str = "@location is repeated in entry point inputs or outputs";
const DUP_BUILTIN: &str = "@builtin is repeated in entry point inputs or outputs";
const COMPUTE_RETURN: &str = "compute entry point cannot have a return value";
const COMPUTE_LOCATION: &str = "@location is not allowed for this shader stage";
const BLEND_MEMBER: &str = "@blend_src needs a struct member";
const BLEND_STAGE: &str = "@blend_src needs a fragment output";
const BLEND_INDEX: &str = "@blend_src needs @location(0) and index 0 or 1";
const BLEND_REPEAT: &str = "@blend_src index is repeated";
const BLEND_BOTH: &str = "@blend_src needs both index 0 and 1";
const BLEND_TYPES: &str = "@blend_src members need the same type";
const BLEND_BESIDE: &str = "@location is not allowed beside @blend_src members";
const PER_PRIMITIVE: &str = "@per_primitive is not allowed here";
const UNAVAILABLE: &str = "declaration type is unavailable";
const VALUE_UNAVAILABLE: &str = "@location value is unavailable";

fn fail(message: &'static str, span: Span) -> RuleFailure {
    RuleFailure::Semantic(SemanticError::new(message, span))
}

fn find<'x>(attributes: &'x [Attribute], source: &str, name: &str) -> Option<&'x Attribute> {
    attributes
        .iter()
        .find(|a| a.name.text(source) == Some(name))
}

fn plain_of(ty: &Type) -> Option<PlainType> {
    let vector = |size: VectorSize| match size {
        VectorSize::Two => 2,
        VectorSize::Three => 3,
        VectorSize::Four => 4,
    };
    match ty {
        Type::Scalar(Scalar::Concrete(s)) => Some(PlainType::Scalar(*s)),
        Type::Vector {
            size,
            scalar: Scalar::Concrete(s),
        } => Some(PlainType::Vector {
            size: vector(*size),
            scalar: *s,
        }),
        Type::Matrix {
            columns,
            rows,
            scalar: Scalar::Concrete(s),
        } => Some(PlainType::Matrix {
            columns: vector(*columns),
            rows: vector(*rows),
            scalar: *s,
        }),
        _ => None,
    }
}

/// 規則の関数へ渡す型。
fn stage_io_type(ty: &Type) -> StageIoType {
    if let Some(plain) = plain_of(ty) {
        return StageIoType::Plain(plain);
    }
    if let Type::Array { element, count } = ty
        && let Some(element) = plain_of(element)
    {
        let count = match count {
            ArrayCount::Fixed(n) => Some(*n),
            ArrayCount::Override(_) | ArrayCount::Runtime => None,
        };
        return StageIoType::Array { element, count };
    }
    StageIoType::Other
}

/// `@location` に置ける型（`bool` 以外の成分のスカラー・ベクトル）。
fn location_type(ty: &Type) -> bool {
    matches!(
        plain_of(ty),
        Some(
            PlainType::Scalar(s) | PlainType::Vector { scalar: s, .. }
        ) if s != WgslScalar::Bool
    )
}

/// 入口点 1 件・向き 1 つの中で、値の重なりを見る集合。
#[derive(Default)]
struct IoSet<'a> {
    locations: HashSet<u32>,
    builtins: HashSet<&'a str>,
}

#[derive(Clone, Copy)]
struct Site {
    stage: ShaderStageSet,
    direction: StageIoDirection,
    workgroup: Option<[u32; 3]>,
}

struct Cx<'c, 'a> {
    checker: &'c Checker<'a>,
    unit: &'c TranslationUnit,
    source: &'a str,
    evaluator: &'c ConstEvaluator<'c>,
    enabled: &'c EnabledExtensions,
    budget: &'c Budget,
}

/// 入口点の入出力と、構造体の `@blend_src` の組を検証する。最初の 1 件で止める。
pub(super) fn check_entry_io<'a>(
    checker: &Checker<'a>,
    unit: &TranslationUnit,
    source: &'a str,
    evaluator: &ConstEvaluator<'_>,
    enabled: &EnabledExtensions,
    entries: &[EntryPoint],
    budget: &Budget,
) -> Result<(), RuleFailure> {
    let cx = Cx {
        checker,
        unit,
        source,
        evaluator,
        enabled,
        budget,
    };
    cx.structs()?;
    for entry in entries {
        cx.entry(entry)?;
    }
    Ok(())
}

impl<'a> Cx<'_, 'a> {
    fn value(&self, attribute: &Attribute) -> Result<Option<i128>, RuleFailure> {
        let Some(argument) = attribute.arguments.as_ref().and_then(|a| a.first()) else {
            return Ok(None);
        };
        constant_integer(self.checker, self.evaluator, argument, VALUE_UNAVAILABLE)
            .map(Some)
            .map_err(RuleFailure::Semantic)
    }

    /// 構造体の宣言ごとに `@blend_src` の組を照らす。
    fn structs(&self) -> Result<(), RuleFailure> {
        for (index, declaration) in self.unit.declarations.iter().enumerate() {
            let Declaration::Struct(decl) = declaration else {
                continue;
            };
            if !decl
                .members
                .iter()
                .any(|m| find(&m.attributes, self.source, "blend_src").is_some())
            {
                continue;
            }
            self.budget.tick(1, decl.span)?;
            let types: Vec<&Type> = u32::try_from(index)
                .ok()
                .and_then(|n| self.checker.struct_member_types(n))
                .map(Iterator::collect)
                .ok_or_else(|| fail(UNAVAILABLE, decl.span))?;
            let mut seen: [Option<&Type>; 2] = [None, None];
            for (member, ty) in decl.members.iter().zip(&types) {
                self.budget.tick(1, member.span)?;
                let location = find(&member.attributes, self.source, "location");
                let Some(blend) = find(&member.attributes, self.source, "blend_src") else {
                    if let Some(a) = location {
                        return Err(fail(BLEND_BESIDE, a.span));
                    }
                    continue;
                };
                let at_zero = match location {
                    Some(a) => self.value(a)? == Some(0),
                    None => false,
                };
                let slot = match self.value(blend)? {
                    Some(0) if at_zero => 0,
                    Some(1) if at_zero => 1,
                    _ => return Err(fail(BLEND_INDEX, blend.span)),
                };
                let Some(cell) = seen.get_mut(slot) else {
                    return Err(fail(UNAVAILABLE, blend.span));
                };
                if cell.is_some() {
                    return Err(fail(BLEND_REPEAT, blend.span));
                }
                if !location_type(ty) {
                    return Err(fail(BAD_TYPE, member.span));
                }
                *cell = Some(*ty);
            }
            match seen {
                [Some(a), Some(b)] if a == b => {}
                [Some(_), Some(_)] => return Err(fail(BLEND_TYPES, decl.name.span)),
                _ => return Err(fail(BLEND_BOTH, decl.name.span)),
            }
        }
        Ok(())
    }

    /// `@workgroup_size` の大きさ。Y・Z が `override` に依る・読めないときは `None`。
    /// X は組み込み値の規則が見ないので、依るとき・読めないときは 1 を置く。
    fn workgroup(&self, attributes: &[Attribute]) -> Option<[u32; 3]> {
        let arguments = find(attributes, self.source, "workgroup_size")?
            .arguments
            .as_deref()?;
        let mut size = [1u32; 3];
        for (index, (slot, argument)) in size.iter_mut().zip(arguments).enumerate() {
            let value = constant_integer(self.checker, self.evaluator, argument, VALUE_UNAVAILABLE)
                .ok()
                .and_then(|v| u32::try_from(v).ok());
            match value {
                Some(v) => *slot = v,
                None if index == 0 => {}
                None => return None,
            }
        }
        Some(size)
    }

    fn entry(&self, entry: &EntryPoint) -> Result<(), RuleFailure> {
        let stage = entry.stage;
        if ![
            ShaderStageSet::COMPUTE,
            ShaderStageSet::VERTEX,
            ShaderStageSet::FRAGMENT,
        ]
        .contains(&stage)
        {
            return Ok(());
        }
        let Some(Declaration::Function(function)) = usize::try_from(entry.declaration)
            .ok()
            .and_then(|i| self.unit.declarations.get(i))
        else {
            return Err(fail(UNAVAILABLE, Span::new(0, 0)));
        };
        self.budget.tick(1, function.name.span)?;
        let name_span = function.name.span;
        let params = self
            .checker
            .function_params(entry.declaration)
            .ok_or_else(|| fail(UNAVAILABLE, name_span))?;
        let ret = self
            .checker
            .function_return(entry.declaration)
            .ok_or_else(|| fail(UNAVAILABLE, name_span))?;
        let workgroup = if stage == ShaderStageSet::COMPUTE {
            self.workgroup(&function.attributes)
        } else {
            None
        };
        let site = |direction| Site {
            stage,
            direction,
            workgroup,
        };
        let mut inputs = IoSet::default();
        for (parameter, ty) in function.parameters.iter().zip(params) {
            self.item(
                &mut inputs,
                site(StageIoDirection::Input),
                &parameter.attributes,
                ty,
                parameter.span,
            )?;
        }
        if let Some(return_type) = &function.return_type {
            if stage == ShaderStageSet::COMPUTE {
                return Err(fail(COMPUTE_RETURN, return_type.span));
            }
            let ty = ret.ok_or_else(|| fail(UNAVAILABLE, return_type.span))?;
            let mut outputs = IoSet::default();
            self.item(
                &mut outputs,
                site(StageIoDirection::Output),
                &return_type.attributes,
                &ty,
                return_type.span,
            )?;
        }
        Ok(())
    }

    /// 仮引数・戻り値 1 件。束縛が無ければ構造体を 1 段だけ展開する。
    fn item(
        &self,
        set: &mut IoSet<'a>,
        site: Site,
        attributes: &[Attribute],
        ty: &Type,
        span: Span,
    ) -> Result<(), RuleFailure> {
        self.budget.tick(1, span)?;
        if let Some(a) = find(attributes, self.source, "blend_src") {
            return Err(fail(BLEND_MEMBER, a.span));
        }
        if self.bound(attributes) {
            return self.leaf(set, site, attributes, ty);
        }
        let Type::Struct(number) = ty else {
            return Err(fail(NEEDS_BINDING, span));
        };
        let decl = usize::try_from(*number)
            .ok()
            .and_then(|i| self.unit.declarations.get(i));
        let (Some(Declaration::Struct(decl)), Some(types)) =
            (decl, self.checker.struct_member_types(*number))
        else {
            return Err(fail(UNAVAILABLE, span));
        };
        let fragment_output =
            site.stage == ShaderStageSet::FRAGMENT && site.direction == StageIoDirection::Output;
        for (member, ty) in decl.members.iter().zip(types) {
            self.budget.tick(1, member.span)?;
            if !fragment_output && let Some(a) = find(&member.attributes, self.source, "blend_src")
            {
                return Err(fail(BLEND_STAGE, a.span));
            }
            if !self.bound(&member.attributes) {
                return Err(fail(MEMBER_NEEDS_BINDING, member.span));
            }
            self.leaf(set, site, &member.attributes, ty)?;
        }
        Ok(())
    }

    fn bound(&self, attributes: &[Attribute]) -> bool {
        find(attributes, self.source, "location").is_some()
            || find(attributes, self.source, "builtin").is_some()
    }

    /// 束縛を持つ値 1 件。
    fn leaf(
        &self,
        set: &mut IoSet<'a>,
        site: Site,
        attributes: &[Attribute],
        ty: &Type,
    ) -> Result<(), RuleFailure> {
        if let Some(a) = find(attributes, self.source, "per_primitive")
            && !(site.stage == ShaderStageSet::FRAGMENT
                && site.direction == StageIoDirection::Input)
        {
            return Err(fail(PER_PRIMITIVE, a.span));
        }
        let io_type = stage_io_type(ty);
        if let Some(builtin) = find(attributes, self.source, "builtin") {
            let name = builtin
                .arguments
                .as_ref()
                .and_then(|a| a.first())
                .ok_or_else(|| fail(UNAVAILABLE, builtin.span))
                .and_then(|a| {
                    self.checker
                        .enumerant_text(a)
                        .map_err(RuleFailure::Semantic)
                })?;
            let key = match name {
                "barycentric_no_perspective" => "barycentric",
                other => other,
            };
            if !set.builtins.insert(key) {
                return Err(fail(DUP_BUILTIN, builtin.span));
            }
            let mut usage = BuiltinValueUse::new(name, site.stage, site.direction, io_type);
            if let Some(size) = site.workgroup {
                usage = usage.with_workgroup_size(size);
            }
            return check_builtin_value(&usage, self.enabled, &RulesOnly).map_err(|error| {
                RuleFailure::Rule {
                    error,
                    span: builtin.span,
                }
            });
        }
        let Some(location) = find(attributes, self.source, "location") else {
            return Err(fail(UNAVAILABLE, Span::new(0, 0)));
        };
        if site.stage == ShaderStageSet::COMPUTE {
            return Err(fail(COMPUTE_LOCATION, location.span));
        }
        let interpolate = find(attributes, self.source, "interpolate");
        let mut names: [Option<&'a str>; 2] = [None, None];
        if let Some(arguments) = interpolate.and_then(|a| a.arguments.as_deref()) {
            for (slot, argument) in names.iter_mut().zip(arguments) {
                *slot = Some(
                    self.checker
                        .enumerant_text(argument)
                        .map_err(RuleFailure::Semantic)?,
                );
            }
        }
        let [kind, sampling_name] = names;
        let interpolation = kind.and_then(Interpolation::from_name);
        let sampling = sampling_name.and_then(InterpolationSampling::from_name);
        if let Some(a) = interpolate
            && (kind.is_some() != interpolation.is_some()
                || sampling_name.is_some() != sampling.is_some())
        {
            return Err(fail(UNAVAILABLE, a.span));
        }
        if interpolation != Some(Interpolation::PerVertex) && !location_type(ty) {
            return Err(fail(BAD_TYPE, location.span));
        }
        let second_of_pair = match find(attributes, self.source, "blend_src") {
            Some(blend) => self.value(blend)? == Some(1),
            None => false,
        };
        if !second_of_pair {
            let value = self
                .value(location)?
                .and_then(|v| u32::try_from(v).ok())
                .ok_or_else(|| fail(VALUE_UNAVAILABLE, location.span))?;
            if !set.locations.insert(value) {
                return Err(fail(DUP_LOCATION, location.span));
            }
        }
        let mut usage = InterpolationUse::new(site.stage, site.direction, io_type);
        if let Some(i) = interpolation {
            usage = usage.with_interpolation(i);
        }
        if let Some(s) = sampling {
            usage = usage.with_sampling(s);
        }
        let span = interpolate.map_or(location.span, |a| a.span);
        check_interpolation(&usage, self.enabled, &RulesOnly)
            .map_err(|error| RuleFailure::Rule { error, span })
    }
}

#[cfg(test)]
mod tests {
    use super::super::check::check_source;
    use super::super::validate::{Budget, validate, validate_with};
    use crate::error::ContractError;

    fn reject(source: &str) -> String {
        let m = check_source(source).unwrap();
        let failure = validate(&m).expect_err(source);
        let ContractError::ArtifactRejected { kind, reason } = failure.to_contract_error() else {
            panic!("not a rejection");
        };
        assert_eq!(kind, "wgsl");
        assert!(reason.len() <= 128, "{reason}");
        assert!(!reason.contains("secret_name"), "{reason}");
        let mut parts = reason.splitn(3, ':');
        assert!(parts.next().unwrap().parse::<u32>().is_ok(), "{reason}");
        assert!(parts.next().unwrap().parse::<u32>().is_ok(), "{reason}");
        parts.next().unwrap().trim().to_string()
    }

    fn accept(source: &str) {
        let m = check_source(source).unwrap();
        if let Err(f) = validate(&m) {
            panic!("{source}: {}", f.to_contract_error());
        }
    }

    const BLEND: &str = "enable dual_source_blending;\n";

    // TASK-1619: 束縛の無い仮引数・戻り値・構造体のメンバーを拒否する。
    #[test]
    fn missing_binding() {
        let r = reject("@fragment fn f(secret_name: vec4f) {}");
        assert!(r.contains("needs @location or @builtin"), "{r}");
        reject("@fragment fn f() -> vec4f { return vec4f(); }");
        let r = reject(
            "struct I { @location(0) a: f32, secret_name: f32 }\n\
            @fragment fn f(i: I) {}",
        );
        assert!(r.contains("struct member"), "{r}");
        reject(
            "struct In { @location(0) a: f32 }\n\
            struct O { @location(0) i: In }\n\
            @fragment fn f() -> O { return O(); }",
        );
        reject(
            "struct In { a: f32 }\n\
            struct O { b: In }\n\
            @fragment fn f(o: O) {}",
        );
    }

    // TASK-1619: @location に置けない型を拒否する。
    #[test]
    fn location_types() {
        reject("@fragment fn f(@location(0) a: bool) {}");
        reject("@fragment fn f(@location(0) a: mat2x2f) {}");
        reject("@fragment fn f(@location(0) a: array<f32, 2>) {}");
        reject("@fragment fn f(@location(0) @interpolate(bogus) a: f32) {}");
        reject("@fragment fn f(@location(0) @interpolate(linear, bogus) a: f32) {}");
        accept(
            "@fragment fn f(@location(0) a: vec3f, @location(1) @interpolate(flat) b: vec3<u32>) {}",
        );
    }

    // TASK-1619: 入力・出力それぞれで @location・@builtin の重なりを拒否する。
    #[test]
    fn overlap() {
        let r = reject("@fragment fn f(@location(0) a: f32, @location(0) b: f32) {}");
        assert!(r.contains("@location is repeated"), "{r}");
        reject(
            "struct I { @location(1) a: f32 }\n\
            @fragment fn f(@location(1) b: f32, i: I) {}",
        );
        reject(
            "@fragment fn f() -> @location(2) f32 { return 0; }\n@vertex fn v(@location(0) a: f32, @location(0) b: f32) -> @builtin(position) vec4f { return vec4f(); }",
        );
        reject("@fragment fn f(@builtin(position) a: vec4f, @builtin(position) b: vec4f) {}");
        reject(
            "enable wgpu_barycentric;\n\
            @fragment fn f(@builtin(barycentric) a: vec3f, @builtin(barycentric_no_perspective) b: vec3f) {}",
        );
        accept("@fragment fn f(@location(0) a: f32) -> @location(0) vec4f { return vec4f(); }");
    }

    // TASK-1619: 組み込み値と補間の規則は規則の関数のまま拒否する。
    #[test]
    fn rule_functions() {
        reject(
            "@vertex fn v(@builtin(position) p: vec4f) -> @builtin(position) vec4f { return p; }",
        );
        reject(
            "@vertex fn v() -> @builtin(position) vec4f { return vec4f(); }\n\
            @fragment fn f(@location(0) a: u32) {}",
        );
        reject(
            "struct O { @builtin(position) p: vec4f, @location(0) a: u32 }\n\
            @vertex fn v() -> O { return O(); }",
        );
        accept(
            "struct O { @builtin(position) p: vec4f, @location(1) @interpolate(flat) n: u32 }\n\
            @vertex fn v(@builtin(vertex_index) i: u32, @location(0) p: vec4f) -> O { return O(); }",
        );
        accept(
            "@fragment fn f(@builtin(position) p: vec4f) -> @builtin(frag_depth) f32 { return 0; }",
        );
        accept("@fragment fn f() -> @location(0) vec4f { return vec4f(); }");
    }

    // TASK-1619: compute の入出力。
    #[test]
    fn compute_io() {
        reject("@compute @workgroup_size(1) fn c(@location(0) a: f32) {}");
        let r = reject(
            "@compute @workgroup_size(1) fn c() -> @builtin(position) vec4f { return vec4f(); }",
        );
        assert!(r.contains("compute entry point"), "{r}");
        reject("@compute @workgroup_size(8, 2) fn c(@builtin(subgroup_id) i: u32) {}");
        reject(
            "override n: u32 = 1;\n\
            @compute @workgroup_size(4, n) fn c(@builtin(subgroup_id) i: u32) {}",
        );
        accept(
            "enable subgroups;\noverride n: u32 = 1;\n\
            @compute @workgroup_size(n) fn c(@builtin(subgroup_id) i: u32) {}",
        );
        accept(
            "enable subgroups;\n@compute @workgroup_size(64) fn c(@builtin(subgroup_id) i: u32, @builtin(local_invocation_id) l: vec3u) {}",
        );
    }

    // TASK-1619: @blend_src の置き場と組。
    #[test]
    fn blend_src() {
        let good = format!(
            "{BLEND}struct O {{ @location(0) @blend_src(0) a: vec4f, @location(0) @blend_src(1) b: vec4f }}\n"
        );
        accept(&format!("{good}@fragment fn f() -> O {{ return O(); }}"));
        reject(&format!(
            "{BLEND}@fragment fn f() -> @location(0) @blend_src(0) vec4f {{ return vec4f(); }}"
        ));
        reject(&format!("{good}@fragment fn f(o: O) {{}}"));
        reject(&format!("{good}@vertex fn v() -> O {{ return O(); }}"));
        reject(&format!(
            "{BLEND}struct O {{ @location(1) @blend_src(0) a: vec4f, @location(1) @blend_src(1) b: vec4f }}"
        ));
        reject(&format!(
            "{BLEND}struct O {{ @location(0) @blend_src(2) a: vec4f }}"
        ));
        reject(&format!(
            "{BLEND}struct O {{ @location(0) @blend_src(0) a: vec4f }}"
        ));
        reject(&format!(
            "{BLEND}struct O {{ @location(0) @blend_src(0) a: vec4f, @location(0) @blend_src(0) b: vec4f }}"
        ));
        reject(&format!(
            "{BLEND}struct O {{ @location(0) @blend_src(0) a: vec4f, @location(0) @blend_src(1) b: vec3f }}"
        ));
        reject(&format!(
            "{BLEND}struct O {{ @location(0) @blend_src(0) a: vec4f, @location(0) @blend_src(1) b: vec4f, @location(1) c: f32 }}"
        ));
        reject(&format!(
            "{BLEND}struct O {{ @location(0) @blend_src(0) a: bool, @location(0) @blend_src(1) b: bool }}"
        ));
        reject(&format!(
            "{good}@fragment fn f() -> O {{ return O(); }}\n\
            struct P {{ @location(0) @blend_src(0) a: vec4f, @location(0) @blend_src(1) secret_name: vec3f }}"
        ));
    }

    // TASK-1619: @per_primitive は fragment の入力だけ。
    #[test]
    fn per_primitive() {
        accept(
            "enable wgpu_mesh_shader;\n\
            @fragment fn f(@location(0) @per_primitive v: f32) {}",
        );
        reject(
            "enable wgpu_mesh_shader;\n\
            struct O { @builtin(position) p: vec4f, @location(0) @per_primitive v: f32 }\n\
            @vertex fn v() -> O { return O(); }",
        );
        reject(
            "enable wgpu_mesh_shader;\n\
            @fragment fn f() -> @location(0) @per_primitive vec4f { return vec4f(); }",
        );
    }

    // TASK-1619: 入口点でない関数・入口点の無いモジュールの束縛は見ない。順は既存の誤りが先。
    #[test]
    fn scope_and_order() {
        accept("struct S { a: f32 }\nfn h(s: S, x: f32) -> f32 { return x; }");
        let r = reject(
            "@fragment fn f(secret_name: f32) { discard; }\n\
            @compute @workgroup_size(1) fn c() { discard; }",
        );
        assert!(r.contains("discard"), "{r}");
    }

    // TASK-1619: 手数の上限は固定の句で拒否する。
    #[test]
    fn step_limit() {
        let m = check_source(
            "struct I { @location(0) a: f32 }\n\
            @fragment fn f(i: I, @builtin(position) p: vec4f) -> @location(0) vec4f { return p; }",
        )
        .unwrap();
        let mut failed = false;
        for n in 1..2000 {
            match validate_with(&m, &Budget::with_limit(n)) {
                Err(f) => {
                    let ContractError::ArtifactRejected { reason, .. } = f.to_contract_error()
                    else {
                        panic!()
                    };
                    assert!(reason.contains("too many validation steps"), "{reason}");
                    failed = true;
                }
                Ok(_) => {
                    assert!(failed);
                    return;
                }
            }
        }
        panic!("never passed");
    }
}
