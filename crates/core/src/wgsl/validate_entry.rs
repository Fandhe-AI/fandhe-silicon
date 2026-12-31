//! 入口点の入出力の検証（TASK-1619）。crate の中だけにある。
//!
//! 全部の段の入口点の仮引数と戻り値について、`@location`・`@builtin` の束縛、
//! 型、値の重なり、`@blend_src`・`@per_primitive` の置き場を照らす。
//! 頂点の入口点の `@builtin(position)` の出力の有無と、`@early_depth_test` の付いた段も照らす。
//! task・mesh では `@payload`・`@mesh` の出力の変数とその頂点・プリミティブの出力の構造体、
//! レイの段では `@incoming_payload` の指す `var` も照らす。
//! 構造体の宣言では `@blend_src` の組を照らす。
//! 失敗は固定の英語の句と位置で、入力の断片を載せない。panic せず、新しい再帰を持たない。

use std::collections::HashSet;

use super::AddressSpace;
use super::WgslScalar;
use super::acceptance::EnabledExtensions;
use super::ast::{Attribute, Declaration, ExpressionKind, TranslationUnit};
use super::const_eval::ConstEvaluator;
use super::overrides::constant_integer;
use super::resolve::{Binding, Resolution, SemanticError};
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
use super::validate_layout::{
    LayoutFailure, Mode, StructLayout, has_override_count, layout_of, struct_layouts,
};
use crate::binding::ShaderStageSet;
use crate::capability::Capabilities;
use std::cell::OnceCell;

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
const VERTEX_POSITION: &str = "vertex entry point needs a @builtin(position) output";
const EARLY_DEPTH_STAGE: &str = "@early_depth_test is only allowed on fragment entry points";
const TASK_RETURN: &str = "task entry point must return @builtin(mesh_task_size) vec3<u32>";
const MESH_RETURN: &str = "mesh entry point cannot have a return value";
const NEEDS_MESH_ENABLE: &str = "mesh shader stage needs enable wgpu_mesh_shader";
const NEEDS_RAY_ENABLE: &str = "ray tracing stage needs enable wgpu_ray_tracing_pipeline";
const PAYLOAD_STAGE: &str = "@payload is only allowed on task and mesh entry points";
const PAYLOAD_MISSING: &str = "task entry point needs @payload";
const PAYLOAD_VAR: &str = "@payload needs a task_payload variable";
const PAYLOAD_OTHER: &str = "entry point reaches a task_payload variable other than @payload";
const PAYLOAD_SIZE: &str = "task payload type is smaller than 4 bytes";
const INCOMING_OTHER: &str =
    "entry point reaches an incoming_ray_payload variable other than @incoming_payload";
const INCOMING_VAR: &str = "@incoming_payload needs an incoming_ray_payload variable";
const MESH_VAR: &str = "@mesh needs a workgroup variable";
const MESH_MEMBERS: &str =
    "mesh output needs vertices and primitives; only 4 unique builtin members allowed";
const MESH_MEMBER_TYPE: &str = "mesh output variable member has an invalid type";
const MESH_ELEMENT: &str = "mesh vertex and primitive outputs need a struct type";
const MESH_PER_PRIMITIVE: &str = "@location in a mesh primitive output needs @per_primitive";
const MESH_INDEX: &str =
    "mesh primitive output needs exactly one of point_index, line_indices or triangle_indices";
const UNAVAILABLE: &str = "declaration type is unavailable";
const VALUE_UNAVAILABLE: &str = "@location value is unavailable";

fn layout_failure(failure: LayoutFailure) -> RuleFailure {
    match failure {
        LayoutFailure::Semantic(e) => RuleFailure::Semantic(e),
        LayoutFailure::Rule { error, span } => RuleFailure::Rule { error, span },
    }
}

fn fail(message: &'static str, span: Span) -> RuleFailure {
    RuleFailure::Semantic(SemanticError::new(message, span))
}

pub(super) fn find<'x>(
    attributes: &'x [Attribute],
    source: &str,
    name: &str,
) -> Option<&'x Attribute> {
    attributes
        .iter()
        .find(|a| a.name.text(source) == Some(name))
}

/// 属性の引数が指すモジュールの `var`。宣言の添字・空間・指す先の型。
pub(super) fn module_var<'c>(
    checker: &'c Checker<'_>,
    resolution: &Resolution,
    attribute: &Attribute,
) -> Option<(u32, AddressSpace, &'c Type)> {
    let argument = attribute.arguments.as_ref()?.first()?;
    let ExpressionKind::Identifier(ident) = &argument.kind else {
        return None;
    };
    let Binding::Module(number) = resolution.binding(&ident.name)? else {
        return None;
    };
    let typed = checker.module_value(number)?;
    let Type::Reference { space, store } = &typed.ty else {
        return None;
    };
    Some((number, *space, store))
}

/// 具体の成分のスカラー・ベクトル・行列なら、その型。
pub(super) fn plain_of(ty: &Type) -> Option<PlainType> {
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
    /// 入口点の関数が `@payload` を持つか。
    has_task_payload: bool,
}

struct Cx<'c, 'a, C: Capabilities + ?Sized> {
    caps: &'c C,
    checker: &'c Checker<'a>,
    unit: &'c TranslationUnit,
    source: &'a str,
    resolution: &'c Resolution,
    evaluator: &'c ConstEvaluator<'c>,
    enabled: &'c EnabledExtensions,
    budget: &'c Budget,
    /// 構造体の配置の表。最初に要ったときに 1 回だけ作る。
    layouts: OnceCell<Vec<Option<StructLayout>>>,
}

/// 入口点の入出力と、構造体の `@blend_src` の組を、規則だけの能力で検証する。最初の 1 件で止める。
pub(super) fn check_entry_io<'a>(
    checker: &Checker<'a>,
    parts: (&TranslationUnit, &'a str, &Resolution),
    evaluator: &ConstEvaluator<'_>,
    enabled: &EnabledExtensions,
    entries: &[EntryPoint],
    budget: &Budget,
) -> Result<(), RuleFailure> {
    check_entry_io_with(
        checker, parts, evaluator, enabled, entries, budget, &RulesOnly,
    )
}

/// `check_entry_io` を `caps` の能力で照らす。
pub(super) fn check_entry_io_with<'a, C: Capabilities + ?Sized>(
    checker: &Checker<'a>,
    (unit, source, resolution): (&TranslationUnit, &'a str, &Resolution),
    evaluator: &ConstEvaluator<'_>,
    enabled: &EnabledExtensions,
    entries: &[EntryPoint],
    budget: &Budget,
    caps: &C,
) -> Result<(), RuleFailure> {
    let cx = Cx {
        caps,
        checker,
        unit,
        source,
        resolution,
        evaluator,
        enabled,
        budget,
        layouts: OnceCell::new(),
    };
    cx.structs()?;
    for entry in entries {
        cx.entry(entry)?;
    }
    Ok(())
}

impl<'a, C: Capabilities + ?Sized> Cx<'_, 'a, C> {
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
        let Some(Declaration::Function(function)) = usize::try_from(entry.declaration)
            .ok()
            .and_then(|i| self.unit.declarations.get(i))
        else {
            return Err(fail(UNAVAILABLE, Span::new(0, 0)));
        };
        self.budget.tick(1, function.name.span)?;
        let name_span = function.name.span;
        self.declared(&function.attributes)?;
        if stage != ShaderStageSet::FRAGMENT
            && let Some(a) = find(&function.attributes, self.source, "early_depth_test")
        {
            return Err(fail(EARLY_DEPTH_STAGE, a.span));
        }
        self.payload(entry, &function.attributes, name_span)?;
        let params = self
            .checker
            .function_params(entry.declaration)
            .ok_or_else(|| fail(UNAVAILABLE, name_span))?;
        let ret = self
            .checker
            .function_return(entry.declaration)
            .ok_or_else(|| fail(UNAVAILABLE, name_span))?;
        let workgroup = if [
            ShaderStageSet::COMPUTE,
            ShaderStageSet::TASK,
            ShaderStageSet::MESH,
        ]
        .contains(&stage)
        {
            self.workgroup(&function.attributes)
        } else {
            None
        };
        let has_task_payload = find(&function.attributes, self.source, "payload").is_some();
        let site = |direction| Site {
            stage,
            direction,
            workgroup,
            has_task_payload,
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
            if stage == ShaderStageSet::MESH {
                return Err(fail(MESH_RETURN, return_type.span));
            }
            let ty = ret.ok_or_else(|| fail(UNAVAILABLE, return_type.span))?;
            if stage == ShaderStageSet::TASK {
                self.task_return(&return_type.attributes, &ty, return_type.span)?;
            }
            let mut outputs = IoSet::default();
            self.item(
                &mut outputs,
                site(StageIoDirection::Output),
                &return_type.attributes,
                &ty,
                return_type.span,
            )?;
            if stage == ShaderStageSet::VERTEX && !outputs.builtins.contains("position") {
                return Err(fail(VERTEX_POSITION, return_type.span));
            }
        } else if stage == ShaderStageSet::TASK {
            return Err(fail(TASK_RETURN, name_span));
        } else if stage == ShaderStageSet::VERTEX {
            return Err(fail(VERTEX_POSITION, name_span));
        }
        if stage == ShaderStageSet::MESH {
            self.mesh_output(
                &function.attributes,
                site(StageIoDirection::Input),
                name_span,
            )?;
        }
        if let Some(a) = find(&function.attributes, self.source, "incoming_payload")
            && !matches!(
                self.module_var(a),
                Some((_, AddressSpace::IncomingRayPayload, _))
            )
        {
            return Err(fail(INCOMING_VAR, a.span));
        }
        Ok(())
    }

    /// 段・`@payload`・`@incoming_payload` の属性が要る `enable` を照らす。
    fn declared(&self, attributes: &[Attribute]) -> Result<(), RuleFailure> {
        for attribute in attributes {
            let (name, message) = match attribute.name.text(self.source) {
                Some("task" | "mesh" | "payload") => ("wgpu_mesh_shader", NEEDS_MESH_ENABLE),
                Some(
                    "ray_generation" | "any_hit" | "closest_hit" | "miss" | "incoming_payload",
                ) => ("wgpu_ray_tracing_pipeline", NEEDS_RAY_ENABLE),
                _ => continue,
            };
            if !self.enabled.contains(name) {
                return Err(fail(message, attribute.span));
            }
        }
        Ok(())
    }

    /// 属性の引数が指すモジュールの `var`。
    fn module_var(&self, attribute: &Attribute) -> Option<(u32, AddressSpace, &Type)> {
        module_var(self.checker, self.resolution, attribute)
    }

    /// `@payload` の置き場と、届く `task_payload` の `var`、受け渡しの型の大きさを照らす。
    fn payload(
        &self,
        entry: &EntryPoint,
        attributes: &[Attribute],
        name_span: Span,
    ) -> Result<(), RuleFailure> {
        let payload = find(attributes, self.source, "payload");
        let task_or_mesh = [ShaderStageSet::TASK, ShaderStageSet::MESH].contains(&entry.stage);
        if let Some(a) = payload
            && !task_or_mesh
        {
            return Err(fail(PAYLOAD_STAGE, a.span));
        }
        if payload.is_none() && entry.stage == ShaderStageSet::TASK {
            return Err(fail(PAYLOAD_MISSING, name_span));
        }
        let mut own = None;
        if let Some(a) = payload {
            let Some((number, AddressSpace::TaskPayload, store)) = self.module_var(a) else {
                return Err(fail(PAYLOAD_VAR, a.span));
            };
            own = Some(number);
            self.payload_size(store, a.span)?;
        }
        let incoming = find(attributes, self.source, "incoming_payload")
            .and_then(|a| self.module_var(a))
            .map(|(number, _, _)| number);
        for &variable in &entry.variables {
            let Some(typed) = self.checker.module_value(variable) else {
                continue;
            };
            let Type::Reference { space, .. } = &typed.ty else {
                continue;
            };
            let message = match space {
                AddressSpace::TaskPayload if task_or_mesh && own != Some(variable) => PAYLOAD_OTHER,
                AddressSpace::IncomingRayPayload if incoming != Some(variable) => INCOMING_OTHER,
                _ => continue,
            };
            {
                let span = usize::try_from(variable)
                    .ok()
                    .and_then(|i| self.unit.declarations.get(i))
                    .and_then(|d| match d {
                        Declaration::Variable(v) => Some(v.span),
                        _ => None,
                    })
                    .unwrap_or(name_span);
                return Err(fail(message, span));
            }
        }
        Ok(())
    }

    /// 受け渡しの型の大きさが 4 バイト以上であること。個数が `override` の配列を含む型は照らさない。
    fn payload_size(&self, store: &Type, span: Span) -> Result<(), RuleFailure> {
        if self.has_override(store, span)? {
            return Ok(());
        }
        if self.layouts.get().is_none() {
            let built = struct_layouts(
                self.checker,
                self.unit,
                self.source,
                self.resolution,
                self.evaluator,
                &|_| None,
                self.budget,
            )
            .map_err(layout_failure)?;
            let _ = self.layouts.set(built);
        }
        let table = self.layouts.get().ok_or_else(|| fail(UNAVAILABLE, span))?;
        let layout = layout_of(store, table, &|_| None, Mode::Any, self.budget, span)
            .map_err(layout_failure)?;
        match layout.and_then(|l| l.size()) {
            Some(size) if size < 4 => Err(fail(PAYLOAD_SIZE, span)),
            _ => Ok(()),
        }
    }

    /// 型の中（入れ子の構造体を含む）に、個数が `override` の配列があるか。作業列でたどる。
    fn has_override(&self, ty: &Type, span: Span) -> Result<bool, RuleFailure> {
        let mut pending = vec![ty];
        let mut seen: HashSet<u32> = HashSet::new();
        while let Some(current) = pending.pop() {
            self.budget.tick(1, span)?;
            if has_override_count(current) {
                return Ok(true);
            }
            let mut leaf = current;
            while let Type::Array { element, .. } = leaf {
                leaf = element;
            }
            if let Type::Struct(number) = leaf
                && seen.insert(*number)
                && let Some(types) = self.checker.struct_member_types(*number)
            {
                pending.extend(types);
            }
        }
        Ok(false)
    }

    /// task の戻り値は `@builtin(mesh_task_size)` の `vec3<u32>` だけ。
    fn task_return(
        &self,
        attributes: &[Attribute],
        ty: &Type,
        span: Span,
    ) -> Result<(), RuleFailure> {
        let named = find(attributes, self.source, "builtin")
            .and_then(|a| a.arguments.as_ref())
            .and_then(|a| a.first())
            .and_then(|a| self.checker.enumerant_text(a).ok())
            == Some("mesh_task_size");
        let vec3_u32 = matches!(
            ty,
            Type::Vector {
                size: VectorSize::Three,
                scalar: Scalar::Concrete(WgslScalar::U32),
            }
        );
        if named && vec3_u32 {
            Ok(())
        } else {
            Err(fail(TASK_RETURN, span))
        }
    }

    /// `@mesh` の出力の変数と、頂点・プリミティブの出力の構造体を照らす。
    fn mesh_output(
        &self,
        attributes: &[Attribute],
        site: Site,
        name_span: Span,
    ) -> Result<(), RuleFailure> {
        let Some(mesh) = find(attributes, self.source, "mesh") else {
            return Err(fail(MESH_VAR, name_span));
        };
        let Some((_, AddressSpace::Workgroup, Type::Struct(number))) = self.module_var(mesh) else {
            return Err(fail(MESH_VAR, mesh.span));
        };
        let decl = usize::try_from(*number)
            .ok()
            .and_then(|i| self.unit.declarations.get(i));
        let (Some(Declaration::Struct(decl)), Some(types)) =
            (decl, self.checker.struct_member_types(*number))
        else {
            return Err(fail(UNAVAILABLE, mesh.span));
        };
        let mut seen: HashSet<&str> = HashSet::new();
        let mut elements: [Option<u32>; 2] = [None, None];
        for (member, ty) in decl.members.iter().zip(types) {
            self.budget.tick(1, member.span)?;
            let name = match (
                find(&member.attributes, self.source, "builtin"),
                find(&member.attributes, self.source, "location"),
            ) {
                (Some(builtin), None) => builtin
                    .arguments
                    .as_ref()
                    .and_then(|a| a.first())
                    .and_then(|a| self.checker.enumerant_text(a).ok()),
                _ => None,
            };
            let Some(name) = name else {
                return Err(fail(MESH_MEMBERS, member.span));
            };
            if !["vertex_count", "primitive_count", "vertices", "primitives"].contains(&name)
                || !seen.insert(name)
            {
                return Err(fail(MESH_MEMBERS, member.span));
            }
            let usage = BuiltinValueUse::new(
                name,
                site.stage,
                StageIoDirection::MeshOutputVariable,
                stage_io_type(ty),
            );
            check_builtin_value(&usage, self.enabled, self.caps).map_err(|error| {
                RuleFailure::Rule {
                    error,
                    span: member.span,
                }
            })?;
            let slot = match name {
                "vertices" => 0,
                "primitives" => 1,
                _ => continue,
            };
            let Type::Array { element, count } = ty else {
                return Err(fail(MESH_MEMBER_TYPE, member.span));
            };
            if matches!(count, ArrayCount::Runtime) {
                return Err(fail(MESH_MEMBER_TYPE, member.span));
            }
            let Type::Struct(element) = element.as_ref() else {
                return Err(fail(MESH_ELEMENT, member.span));
            };
            if let Some(cell) = elements.get_mut(slot) {
                *cell = Some(*element);
            }
        }
        let [Some(vertex), Some(primitive)] = elements else {
            return Err(fail(MESH_MEMBERS, decl.name.span));
        };
        let mut vertex_set = IoSet::default();
        self.mesh_struct(
            &mut vertex_set,
            Site {
                direction: StageIoDirection::MeshVertexOutput,
                ..site
            },
            vertex,
            mesh.span,
        )?;
        let mut primitive_set = IoSet {
            locations: std::mem::take(&mut vertex_set.locations),
            builtins: HashSet::new(),
        };
        let indices = self.mesh_struct(
            &mut primitive_set,
            Site {
                direction: StageIoDirection::MeshPrimitiveOutput,
                ..site
            },
            primitive,
            mesh.span,
        )?;
        if indices != 1 {
            return Err(fail(MESH_INDEX, mesh.span));
        }
        Ok(())
    }

    /// 頂点・プリミティブの出力の構造体のメンバーを照らす。添字の組み込み値の数を返す。
    fn mesh_struct(
        &self,
        set: &mut IoSet<'a>,
        site: Site,
        number: u32,
        span: Span,
    ) -> Result<u32, RuleFailure> {
        let decl = usize::try_from(number)
            .ok()
            .and_then(|i| self.unit.declarations.get(i));
        let (Some(Declaration::Struct(decl)), Some(types)) =
            (decl, self.checker.struct_member_types(number))
        else {
            return Err(fail(UNAVAILABLE, span));
        };
        let mut indices = 0u32;
        for (member, ty) in decl.members.iter().zip(types) {
            self.budget.tick(1, member.span)?;
            if let Some(a) = find(&member.attributes, self.source, "blend_src") {
                return Err(fail(BLEND_STAGE, a.span));
            }
            if !self.bound(&member.attributes) {
                return Err(fail(MEMBER_NEEDS_BINDING, member.span));
            }
            if site.direction == StageIoDirection::MeshPrimitiveOutput
                && find(&member.attributes, self.source, "location").is_some()
                && find(&member.attributes, self.source, "per_primitive").is_none()
            {
                return Err(fail(MESH_PER_PRIMITIVE, member.span));
            }
            self.leaf(set, site, &member.attributes, ty)?;
            let builtin = find(&member.attributes, self.source, "builtin")
                .and_then(|a| a.arguments.as_ref())
                .and_then(|a| a.first())
                .and_then(|a| self.checker.enumerant_text(a).ok());
            if matches!(
                builtin,
                Some("point_index" | "line_indices" | "triangle_indices")
            ) {
                indices = indices.saturating_add(1);
            }
        }
        Ok(indices)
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
            && site.direction != StageIoDirection::MeshPrimitiveOutput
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
            if site.stage == ShaderStageSet::MESH {
                usage = usage.with_task_payload(site.has_task_payload);
            }
            return check_builtin_value(&usage, self.enabled, self.caps).map_err(|error| {
                RuleFailure::Rule {
                    error,
                    span: builtin.span,
                }
            });
        }
        let Some(location) = find(attributes, self.source, "location") else {
            return Err(fail(UNAVAILABLE, Span::new(0, 0)));
        };
        let mesh_output = matches!(
            site.direction,
            StageIoDirection::MeshVertexOutput | StageIoDirection::MeshPrimitiveOutput
        );
        if ![ShaderStageSet::VERTEX, ShaderStageSet::FRAGMENT].contains(&site.stage) && !mesh_output
        {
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
        check_interpolation(&usage, self.enabled, self.caps)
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

    // TASK-1735: 頂点の入口点は `@builtin(position)` の出力を要する。
    #[test]
    fn vertex_needs_position_output() {
        for source in [
            "@vertex fn secret_name() {}",
            "@vertex fn secret_name() -> @location(0) vec4f { return vec4f(); }",
            "struct O { @location(0) secret_name: vec4f }\n@vertex fn v() -> O { return O(); }",
        ] {
            let r = reject(source);
            assert_eq!(r, "vertex entry point needs a @builtin(position) output");
        }
        for source in [
            "@vertex fn v() -> @builtin(position) vec4f { return vec4f(); }",
            "@vertex fn v() -> @builtin(position) @invariant vec4f { return vec4f(); }",
            "struct O { @location(0) a: vec4f, @builtin(position) p: vec4f }\n@vertex fn v() -> O { return O(); }",
            "fn v() {}\n@fragment fn f() {}",
        ] {
            accept(source);
        }
    }

    // TASK-1735: `@early_depth_test` はフラグメントの入口点だけ。
    #[test]
    fn early_depth_test_stage() {
        let mesh = mesh("", "{}").replace("@mesh(o)", "@early_depth_test(force) @mesh(o)");
        let task = format!(
            "enable wgpu_mesh_shader;\nvar<task_payload> p: vec4f;\n@early_depth_test(force) {}",
            task()
        );
        for source in [
            "@vertex @early_depth_test(force) fn v() -> @builtin(position) vec4f { return vec4f(); }",
            // 位置の出力も無いときは、付け先の拒否が先。
            "@vertex @early_depth_test(force) fn v() {}",
            "@compute @workgroup_size(1) @early_depth_test(unchanged) fn c() {}",
            mesh.as_str(),
            task.as_str(),
            "enable wgpu_ray_tracing_pipeline;\n@ray_generation @early_depth_test(force) fn r() {}",
        ] {
            let r = reject(source);
            assert_eq!(
                r, "@early_depth_test is only allowed on fragment entry points",
                "{source}"
            );
        }
        for value in ["force", "greater_equal", "less_equal", "unchanged"] {
            accept(&format!("@fragment @early_depth_test({value}) fn f() {{}}"));
        }
        // 入口点でない関数の指定は照らさない。
        accept("@early_depth_test(force) fn h() {}\n@fragment fn f() { h(); }");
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

    const MESH_HEAD: &str = "enable wgpu_mesh_shader;\n\
        var<task_payload> p: vec4f;\n\
        struct V { @builtin(position) pos: vec4f, @location(0) a: vec4f }\n\
        struct P { @builtin(triangle_indices) t: vec3u, @location(1) @per_primitive b: vec4f }\n\
        struct Out { @builtin(vertex_count) vc: u32, @builtin(primitive_count) pc: u32, @builtin(vertices) v: array<V, 3>, @builtin(primitives) p: array<P, 1> }\n\
        var<workgroup> o: Out;\n";

    fn mesh(extra: &str, body: &str) -> String {
        format!("{MESH_HEAD}{extra}@mesh(o) @payload(p) @workgroup_size(1) fn m() {body}")
    }

    fn task() -> &'static str {
        "@task @payload(p) @workgroup_size(1) fn t() -> @builtin(mesh_task_size) vec3u { return vec3u(); }"
    }

    // TASK-1619: task・mesh・fragment がそろったモジュールを受理する。
    #[test]
    fn mesh_pipeline_accepted() {
        accept(&format!(
            "{}\n{}\n@fragment fn f(@location(0) a: vec4f, @location(1) @per_primitive b: vec4f) {{}}",
            mesh("", "{}"),
            task()
        ));
        accept(&mesh("", "{}"));
        accept(
            &mesh("", "{}")
                .replace("@payload(p) ", "")
                .replace("var<task_payload> p: vec4f;", ""),
        );
    }

    // TASK-1619: 同じ組み込み値は頂点の出力とプリミティブの出力の両方に置ける。
    #[test]
    fn mesh_builtin_per_struct() {
        accept(
            &mesh("", "{}")
                .replace("t: vec3u,", "t: vec3u, q: vec4f,")
                .replace(
                    "struct P { @builtin(triangle_indices) t: vec3u, q: vec4f,",
                    "struct P { @builtin(triangle_indices) t: vec3u, @builtin(position) q: vec4f,",
                ),
        );
    }

    // TASK-1619: task の戻り値と @payload。
    #[test]
    fn task_rules() {
        let head =
            "enable wgpu_mesh_shader;\nvar<task_payload> p: vec4f;\nvar<private> g: vec3u;\n";
        let r = reject(&format!(
            "{head}@task @payload(p) @workgroup_size(1) fn t() {{}}"
        ));
        assert!(r.contains("mesh_task_size"), "{r}");
        reject(&format!(
            "{head}struct S {{ @builtin(mesh_task_size) a: vec3u }}\n@task @payload(p) @workgroup_size(1) fn t() -> S {{ return S(); }}"
        ));
        reject(&format!(
            "{head}@task @payload(p) @workgroup_size(1) fn t() -> @builtin(mesh_task_size) vec3<i32> {{ return vec3<i32>(); }}"
        ));
        reject(&format!(
            "{head}@task @payload(p) @workgroup_size(1) fn t() -> @location(0) vec3u {{ return vec3u(); }}"
        ));
        reject(&format!(
            "{head}@task @workgroup_size(1) fn t() -> @builtin(mesh_task_size) vec3u {{ return vec3u(); }}"
        ));
        reject(&format!(
            "{head}@task @payload(g) @workgroup_size(1) fn t() -> @builtin(mesh_task_size) vec3u {{ return vec3u(); }}"
        ));
        reject(
            "enable wgpu_mesh_shader;\n@task @workgroup_size(1) fn t() -> @builtin(mesh_task_size) vec3u { return vec3u(); }",
        );
        reject(
            "enable wgpu_mesh_shader;\nconst c = 1;\n@task @payload(c) @workgroup_size(1) fn t() -> @builtin(mesh_task_size) vec3u { return vec3u(); }",
        );
        reject(
            "@task @workgroup_size(1) fn t() -> @builtin(mesh_task_size) vec3u { return vec3u(); }",
        );
    }

    // TASK-1619: @payload の置き場・届く var・大きさ。
    #[test]
    fn payload_rules() {
        let head = "enable wgpu_mesh_shader;\nvar<task_payload> p: vec4f;\n";
        reject(&format!(
            "{head}@compute @payload(p) @workgroup_size(1) fn c() {{}}"
        ));
        reject(&format!(
            "{head}@vertex @payload(p) fn v() -> @builtin(position) vec4f {{ return vec4f(); }}"
        ));
        reject(&format!("{head}@fragment @payload(p) fn f() {{}}"));
        reject(&mesh(
            "var<task_payload> q: f32;\nfn h() -> f32 { return q; }\n",
            "{ _ = h(); }",
        ));
        let r = reject(
            "enable f16;\nenable wgpu_mesh_shader;\nvar<task_payload> p: f16;\n@task @payload(p) @workgroup_size(1) fn t() -> @builtin(mesh_task_size) vec3u { return vec3u(); }",
        );
        assert!(r.contains("smaller than 4 bytes"), "{r}");
        accept(
            "enable wgpu_mesh_shader;\nvar<task_payload> p: array<u32, 4>;\n@task @payload(p) @workgroup_size(1) fn t() -> @builtin(mesh_task_size) vec3u { return vec3u(); }",
        );
    }

    // TASK-1619: mesh の戻り値と出力の変数。
    #[test]
    fn mesh_variable_rules() {
        let r = reject(&mesh("", "-> u32 { return 0; }"));
        assert!(r.contains("mesh entry point"), "{r}");
        let bad = |from: &str, to: &str| reject(&mesh("", "{}").replace(from, to));
        bad("var<workgroup> o: Out;", "var<private> o: Out;");
        bad("var<workgroup> o: Out;", "var<workgroup> o: u32;");
        bad("@builtin(vertex_count) vc: u32,", "pc0: u32,");
        bad(
            "@builtin(vertex_count) vc: u32,",
            "@builtin(vertex_count) vc: u32, @builtin(vertex_count) vc2: u32,",
        );
        bad(
            "@builtin(vertex_count) vc: u32",
            "@builtin(vertex_count) vc: i32",
        );
        bad("array<V, 3>", "array<V>");
        bad(
            "@builtin(primitives) p: array<P, 1>",
            "@builtin(position) p: vec4f",
        );
        bad("array<P, 1>", "array<u32, 1>");
        bad("@builtin(vertex_count) vc: u32,", "@location(0) vc: u32,");
        accept(&mesh("override k: u32 = 3;\n", "{}").replace("array<V, 3>", "array<V, k>"));
    }

    // TASK-1619: 頂点・プリミティブの出力の構造体。
    #[test]
    fn mesh_output_structs() {
        let bad = |from: &str, to: &str| reject(&mesh("", "{}").replace(from, to));
        bad("@location(0) a: vec4f }", "a: vec4f }");
        bad(
            "@location(0) a: vec4f }",
            "@location(0) @per_primitive a: vec4f }",
        );
        bad("@location(1) @per_primitive b", "@location(1) b");
        bad("@builtin(triangle_indices) t: vec3u, ", "");
        bad(
            "@builtin(triangle_indices) t: vec3u,",
            "@builtin(triangle_indices) t: vec3u, @builtin(line_indices) l: vec2u,",
        );
        bad(
            "@location(1) @per_primitive b: vec4f",
            "@location(1) @per_primitive b: vec4u",
        );
        bad("@location(1) @per_primitive", "@location(0) @per_primitive");
        accept(&mesh("", "{}").replace(
            "@location(1) @per_primitive b: vec4f",
            "@location(1) @per_primitive @interpolate(flat) b: vec4u",
        ));
    }

    // TASK-1619: mesh の入力。
    #[test]
    fn mesh_inputs() {
        let draw = |payload: bool| {
            let m = format!("enable draw_index;\n{}", mesh("", "{}"));
            let m = m.replace("fn m()", "fn m(@builtin(draw_index) d: u32)");
            if payload {
                m
            } else {
                m.replace("@payload(p) ", "")
                    .replace("var<task_payload> p: vec4f;", "")
            }
        };
        reject(&draw(true));
        accept(&draw(false));
        reject(
            "enable subgroups;\nenable wgpu_mesh_shader;\nvar<task_payload> p: vec4f;\n@task @payload(p) @workgroup_size(8, 2) fn t(@builtin(subgroup_id) i: u32) -> @builtin(mesh_task_size) vec3u { return vec3u(); }",
        );
        reject(
            &task()
                .replace("fn t()", "fn t(@location(0) a: f32)")
                .replace(
                    "@task",
                    "enable wgpu_mesh_shader;\nvar<task_payload> p: vec4f;\n@task",
                ),
        );
        reject(&mesh("", "{}").replace("fn m()", "fn m(@location(0) a: f32)"));
    }

    const RAY: &str = "enable wgpu_ray_tracing_pipeline;\nvar<incoming_ray_payload> ip: f32;\nvar<private> g: f32;\n";

    // TASK-1619: レイの入口点。
    #[test]
    fn ray_entries() {
        accept(&format!(
            "{RAY}@ray_generation fn r(@builtin(ray_invocation_id) i: vec3u) {{}}"
        ));
        accept(&format!(
            "{RAY}@miss @incoming_payload(ip) fn m(@builtin(world_ray_origin) o: vec3f) {{}}"
        ));
        accept(&format!(
            "{RAY}@closest_hit @incoming_payload(ip) fn c(@builtin(instance_index) i: u32) {{}}"
        ));
        reject(&format!(
            "{RAY}@ray_generation fn r(@builtin(world_ray_origin) o: vec3f) {{}}"
        ));
        reject(&format!(
            "{RAY}@ray_generation fn r() -> u32 {{ return 0; }}"
        ));
        reject(&format!(
            "{RAY}@ray_generation fn r(@location(0) a: f32) {{}}"
        ));
        reject(&format!("{RAY}@miss @incoming_payload(g) fn m() {{}}"));
        reject(&format!(
            "{RAY}var<incoming_ray_payload> jp: f32;\n@miss @incoming_payload(ip) fn m() {{ jp = 1.0; }}"
        ));
    }

    // TASK-1619: 段の宣言の enable。
    #[test]
    fn stage_enables() {
        reject("@ray_generation fn r() {}");
        reject(
            "@task @workgroup_size(1) fn t() -> @builtin(mesh_task_size) vec3u { return vec3u(); }",
        );
    }

    // TASK-1619: mesh のモジュールも手数の上限で拒否する。
    #[test]
    fn mesh_step_limit() {
        let m = check_source(&format!("{}\n{}", mesh("", "{}"), task())).unwrap();
        let mut failed = false;
        for n in 1..4000 {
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
