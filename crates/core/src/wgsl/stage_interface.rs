//! 前段の出力とフラグメントの入力の突き合わせ（TASK-1737）。
//!
//! 選んだ 2 つの入口点の値を集め、フラグメントの入力ごとに相手の出力を表から引いて比べる。
//! 引数だけで決まる純粋な関数で、信頼しないソースでも panic せず、新しい再帰を持たない。
//! 拒否の文に載せるソースの綴りは、[`is_printable_name`] を通った入力の名前だけ。

use std::collections::HashMap;

use super::ast::{Attribute, Declaration, Expression, FunctionDecl, StructMember};
use super::check::CheckedModule;
use super::const_eval::ConstEvaluator;
use super::entry::REJECTION_KIND;
use super::extensions::is_printable_name;
use super::overrides::constant_integer;
use super::render_entry::{RenderEntry, RenderStage};
use super::resolve::SemanticError;
use super::span::Span;
use super::stage_io::{Interpolation, InterpolationSampling, PlainType};
use super::typecheck::Checker;
use super::types::Type;
use super::validate::{Budget, ValidationFailure, validate};
use super::validate_entry::{find, module_var, plain_of};
use super::workgroup_size::FOREIGN_ENTRY;
use crate::error::ContractError;

/// 突き合わせの手数の上限。
const MAX_STEPS: u64 = 1_048_576;

const MISSING: &str = "fragment input has no matching output";
const INTERPOLATION: &str = "fragment input interpolation mismatch";
const SAMPLING: &str = "fragment input sampling mismatch";
const TYPE: &str = "fragment input type mismatch";
const PER_PRIMITIVE: &str = "fragment input per_primitive mismatch";
const PREVIOUS_STAGE: &str = "fragment entry point cannot be the previous stage";
const FRAGMENT_STAGE: &str = "fragment stage must be a fragment entry point";
const UNAVAILABLE: &str = "entry point interface is unavailable";

/// `@location` を持つ値 1 件。
struct Value {
    number: u32,
    /// 値の型。`per_vertex` の入力では、配列の要素の型。
    ty: PlainType,
    /// 既定を補った補間とサンプリング。`per_vertex` の入力では `None`。
    interpolation: Option<(Interpolation, InterpolationSampling)>,
    per_primitive: bool,
    /// 変数の名前の範囲。戻り値そのものでは型の範囲。
    name: Span,
}

/// 所属を確かめた入口点。
struct Selected<'m> {
    module: &'m CheckedModule,
    declaration: u32,
    stage: RenderStage,
    function: &'m FunctionDecl,
}

/// 入口点が `module` から選ばれたものなら、その関数を引く。添字を引く前に所属を見る。
fn select<'m>(
    (module, entry): (&'m CheckedModule, &RenderEntry),
) -> Result<Selected<'m>, ValidationFailure> {
    let (unit, _, _) = module.parts();
    let function = usize::try_from(entry.declaration())
        .ok()
        .filter(|_| entry.module_id() == module.id())
        .and_then(|slot| unit.declarations.get(slot));
    match function {
        Some(Declaration::Function(function)) => Ok(Selected {
            module,
            declaration: entry.declaration(),
            stage: entry.stage(),
            function,
        }),
        _ => Err(invalid(FOREIGN_ENTRY)),
    }
}

/// 呼び方の誤り。
fn invalid(message: &'static str) -> ValidationFailure {
    ValidationFailure::rejection(ContractError::InvalidArgument(message.to_string()), None)
}

fn unavailable(span: Span) -> SemanticError {
    SemanticError::new(UNAVAILABLE, span)
}

/// `@location` の値を集める材料。
struct Collector<'c, 'a> {
    selected: &'c Selected<'a>,
    checker: &'c Checker<'a>,
    evaluator: &'c ConstEvaluator<'c>,
    source: &'a str,
    budget: &'c Budget,
}

impl Collector<'_, '_> {
    /// 突き合わせる側の値。頂点と mesh は出力、フラグメントは入力で、宣言の順に並ぶ。
    fn values(&self) -> Result<Vec<Value>, SemanticError> {
        let Selected {
            declaration,
            stage,
            function,
            ..
        } = *self.selected;
        let mut values = Vec::new();
        match stage {
            RenderStage::Vertex => {
                if let Some(return_type) = &function.return_type {
                    let ty = self
                        .checker
                        .function_return(declaration)
                        .flatten()
                        .ok_or_else(|| unavailable(return_type.span))?;
                    let attributes = &return_type.attributes;
                    self.item(attributes, &ty, return_type.span, &mut values)?;
                }
            }
            RenderStage::Fragment => {
                let types = self
                    .checker
                    .function_params(declaration)
                    .ok_or_else(|| unavailable(function.name.span))?;
                for (parameter, ty) in function.parameters.iter().zip(types) {
                    self.item(&parameter.attributes, ty, parameter.name.span, &mut values)?;
                }
            }
            RenderStage::Mesh => {
                for number in self.mesh_outputs(function)? {
                    self.structure(number, function.name.span, &mut values)?;
                }
            }
        }
        Ok(values)
    }

    /// 仮引数・戻り値 1 件。束縛が無ければ構造体のメンバーに展開する。
    fn item(
        &self,
        attributes: &[Attribute],
        ty: &Type,
        name: Span,
        values: &mut Vec<Value>,
    ) -> Result<(), SemanticError> {
        self.budget.tick(1, name)?;
        match ty {
            Type::Struct(number) => self.structure(*number, name, values),
            _ => self.leaf(attributes, ty, name, values),
        }
    }

    /// `@mesh` の変数が持つ、頂点の出力とプリミティブの出力の構造体の番号。
    fn mesh_outputs(&self, function: &FunctionDecl) -> Result<[u32; 2], SemanticError> {
        let span = function.name.span;
        let (_, _, resolution) = self.selected.module.parts();
        let variable = find(&function.attributes, self.source, "mesh")
            .and_then(|mesh| module_var(self.checker, resolution, mesh));
        let Some((_, _, Type::Struct(output))) = variable else {
            return Err(unavailable(span));
        };
        let mut elements = [None; 2];
        for (member, ty) in self.members(*output, span)? {
            self.budget.tick(1, member.name.span)?;
            let builtin = find(&member.attributes, self.source, "builtin")
                .and_then(|a| a.arguments.as_deref()?.first())
                .map(|a| self.checker.enumerant_text(a))
                .transpose()?;
            let [vertices, primitives] = &mut elements;
            let slot = match builtin {
                Some("vertices") => vertices,
                Some("primitives") => primitives,
                _ => continue,
            };
            if let Type::Array { element, .. } = ty
                && let Type::Struct(number) = element.as_ref()
            {
                *slot = Some(*number);
            }
        }
        match elements {
            [Some(vertices), Some(primitives)] => Ok([vertices, primitives]),
            _ => Err(unavailable(span)),
        }
    }

    /// 構造体（宣言の添字 `number`）のメンバーと型。
    fn members(
        &self,
        number: u32,
        span: Span,
    ) -> Result<impl Iterator<Item = (&StructMember, &Type)>, SemanticError> {
        let (unit, _, _) = self.selected.module.parts();
        let declaration = usize::try_from(number)
            .ok()
            .and_then(|slot| unit.declarations.get(slot));
        let (Some(Declaration::Struct(declaration)), Some(types)) =
            (declaration, self.checker.struct_member_types(number))
        else {
            return Err(unavailable(span));
        };
        Ok(declaration.members.iter().zip(types))
    }

    /// 構造体（宣言の添字 `number`）のメンバーの値をすべて集める。
    fn structure(
        &self,
        number: u32,
        span: Span,
        values: &mut Vec<Value>,
    ) -> Result<(), SemanticError> {
        for (member, ty) in self.members(number, span)? {
            self.budget.tick(1, member.name.span)?;
            self.leaf(&member.attributes, ty, member.name.span, values)?;
        }
        Ok(())
    }

    /// 束縛を持つ値 1 件。`@location` が無ければ（組み込み値なら）何も足さない。
    fn leaf(
        &self,
        attributes: &[Attribute],
        ty: &Type,
        name: Span,
        values: &mut Vec<Value>,
    ) -> Result<(), SemanticError> {
        let Some(location) = find(attributes, self.source, "location") else {
            return Ok(());
        };
        let argument = location.arguments.as_deref().and_then(<[_]>::first);
        let argument = argument.ok_or_else(|| unavailable(location.span))?;
        let number = constant_integer(self.checker, self.evaluator, argument, UNAVAILABLE)?;
        let number = u32::try_from(number).map_err(|_| unavailable(argument.span))?;
        let interpolation = self.interpolation(attributes)?;
        let ty = match (interpolation, ty) {
            (None, Type::Array { element, .. }) => plain_of(element),
            (None, _) => None,
            (Some(_), ty) => plain_of(ty),
        };
        values.push(Value {
            number,
            ty: ty.ok_or_else(|| unavailable(name))?,
            interpolation,
            per_primitive: find(attributes, self.source, "per_primitive").is_some(),
            name,
        });
        Ok(())
    }

    /// 既定を補った補間とサンプリング。`per_vertex` なら `None`。
    fn interpolation(
        &self,
        attributes: &[Attribute],
    ) -> Result<Option<(Interpolation, InterpolationSampling)>, SemanticError> {
        let attribute = find(attributes, self.source, "interpolate");
        let mut arguments = attribute
            .and_then(|a| a.arguments.as_deref())
            .unwrap_or_default()
            .iter();
        let mut next = || -> Result<Option<(&str, Span)>, SemanticError> {
            let Some(argument) = arguments.next() else {
                return Ok(None);
            };
            Ok(Some((
                self.checker.enumerant_text(argument)?,
                argument.span,
            )))
        };
        let kind = match next()? {
            Some((text, span)) => {
                Interpolation::from_name(text).ok_or_else(|| unavailable(span))?
            }
            None => Interpolation::Perspective,
        };
        let sampling = match next()? {
            Some((text, span)) => {
                Some(InterpolationSampling::from_name(text).ok_or_else(|| unavailable(span))?)
            }
            None => None,
        };
        let default = match kind {
            Interpolation::Perspective | Interpolation::Linear => InterpolationSampling::Center,
            Interpolation::Flat => InterpolationSampling::First,
            Interpolation::PerVertex => return Ok(None),
        };
        Ok(Some((kind, sampling.unwrap_or(default))))
    }
}

/// 入口点の突き合わせる側の値を集める。失敗の位置は、その入口点のモジュールのソースを指す。
fn values_of(selected: &Selected<'_>, budget: &Budget) -> Result<Vec<Value>, ValidationFailure> {
    let (unit, source, resolution) = selected.module.parts();
    let failed = |e: SemanticError| ValidationFailure::semantic(e, source);
    let evaluator = ConstEvaluator::new(unit, source, resolution);
    let count = |c: &Checker<'_>, e: &Expression| evaluator.count(c, e);
    let checker = Checker::new(unit, source, resolution, &count).map_err(failed)?;
    Collector {
        selected,
        checker: &checker,
        evaluator: &evaluator,
        source,
        budget,
    }
    .values()
    .map_err(failed)
}

/// 同じ番号の出力と入力を比べ、最初に合わない点の句を返す。
fn compare(output: Option<&Value>, input: &Value) -> Result<(), &'static str> {
    let Some(output) = output else {
        return Err(MISSING);
    };
    if let Some((kind, sampling)) = input.interpolation {
        if output.interpolation.map(|(k, _)| k) != Some(kind) {
            return Err(INTERPOLATION);
        }
        if output.interpolation.map(|(_, s)| s) != Some(sampling) {
            return Err(SAMPLING);
        }
    }
    if output.ty != input.ty {
        return Err(TYPE);
    }
    if output.per_primitive != input.per_primitive {
        return Err(PER_PRIMITIVE);
    }
    Ok(())
}

/// 拒否の文。`name` が載せられない綴りなら、代わりに `bytes` を書く。
fn message(phrase: &'static str, number: u32, name: Option<&str>, bytes: u32) -> String {
    match name {
        Some(name) if is_printable_name(name) => format!("{phrase}: @location({number}) {name}"),
        _ => format!("{phrase}: @location({number}) {bytes} bytes"),
    }
}

/// 前段（頂点か mesh）の入口点 `previous` の出力が、フラグメントの入口点 `fragment` の入力を満たすかを確かめる。
///
/// それぞれ、モジュールとそこから選んだ入口点の組で渡す。2 つのモジュールは同じでも別でもよい。
/// `Ok` は、このモジュールをパイプラインにしてよいことを意味しない（束縛・上限・能力は見ていない）。
///
/// # Errors
///
/// 最初に見つけた 1 件だけを返す。
///
/// - `InvalidArgument`: 組にした入口点とモジュールが食い違うか、入口点の段が引数と合わない。
/// - 検証の失敗: どちらかのモジュールが検証を通らない。位置は、通らなかったモジュールのソースを指す。
/// - `ArtifactRejected`（`kind` は `"wgsl"`）: 合わない入力がある。位置は `fragment` のソースを指し、
///   診断の文は合わない点の句・`@location` の番号・入力の名前からなる 128 バイト以下の 1 行。
///   名前が 64 バイトを超えるか ASCII の英数字と `_` 以外を含むときは、名前の代わりに長さを載せる。
///
/// ```
/// use fandhe_silicon_core::wgsl::{
///     RenderStage, check_source, check_stage_interface, resolve_render_entry,
/// };
/// let vertex = check_source(
///     "struct O { @builtin(position) p: vec4f, @location(0) uv: vec2f }\n\
///      @vertex fn v() -> O { return O(); }",
/// )
/// .unwrap();
/// let v = resolve_render_entry(&vertex, RenderStage::Vertex, None).unwrap();
/// let check = |source: &str| {
///     let fragment = check_source(source).unwrap();
///     let f = resolve_render_entry(&fragment, RenderStage::Fragment, None).unwrap();
///     check_stage_interface((&vertex, &v), (&fragment, &f))
/// };
/// assert!(check("@fragment fn f(@location(0) uv: vec2f) {}").is_ok());
/// let failure = check("@fragment fn f(@location(1) uv: vec2f) {}").unwrap_err();
/// assert_eq!(
///     failure.diagnostics()[0].message,
///     "fragment input has no matching output: @location(1) uv"
/// );
/// ```
pub fn check_stage_interface(
    previous: (&CheckedModule, &RenderEntry),
    fragment: (&CheckedModule, &RenderEntry),
) -> Result<(), ValidationFailure> {
    check_with(previous, fragment, &Budget::with_limit(MAX_STEPS))
}

fn check_with(
    previous: (&CheckedModule, &RenderEntry),
    fragment: (&CheckedModule, &RenderEntry),
    budget: &Budget,
) -> Result<(), ValidationFailure> {
    let previous = select(previous)?;
    let fragment = select(fragment)?;
    if !matches!(previous.stage, RenderStage::Vertex | RenderStage::Mesh) {
        return Err(invalid(PREVIOUS_STAGE));
    }
    if fragment.stage != RenderStage::Fragment {
        return Err(invalid(FRAGMENT_STAGE));
    }
    validate(previous.module)?;
    if fragment.module.id() != previous.module.id() {
        validate(fragment.module)?;
    }
    let outputs: HashMap<u32, Value> = values_of(&previous, budget)?
        .into_iter()
        .map(|value| (value.number, value))
        .collect();
    let (_, source, _) = fragment.module.parts();
    for input in values_of(&fragment, budget)? {
        budget
            .tick(1, input.name)
            .map_err(|e| ValidationFailure::semantic(e, source))?;
        compare(outputs.get(&input.number), &input).map_err(|phrase| {
            let name = super::ast::Ident { span: input.name };
            let error = ContractError::ArtifactRejected {
                kind: REJECTION_KIND,
                reason: message(phrase, input.number, name.text(source), input.name.length),
            };
            ValidationFailure::located(error, input.name, source)
        })?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::super::validate::TOO_MANY_STEPS;
    use super::*;
    use crate::compile_diagnostic::DiagnosticSeverity;
    use crate::wgsl::{check_source, resolve_render_entry};

    fn module(source: &str) -> CheckedModule {
        check_source(source).unwrap_or_else(|e| panic!("{source}: {e}"))
    }

    fn entry(module: &CheckedModule, stage: RenderStage) -> RenderEntry {
        resolve_render_entry(module, stage, None).unwrap()
    }

    /// 出力のメンバーを足した頂点のソース。
    fn vertex(members: &str) -> String {
        format!(
            "struct O {{ @builtin(position) p: vec4f, {members} }}\n\
            @vertex fn v() -> O {{ return O(); }}\n"
        )
    }

    fn fragment(parameters: &str) -> String {
        format!(
            "enable wgpu_mesh_shader;\nenable wgpu_per_vertex;\n\
            @fragment fn f({parameters}) {{}}\n"
        )
    }

    /// 頂点の出力とプリミティブの出力にメンバーを足した mesh のソース。
    fn mesh(vertices: &str, primitives: &str) -> String {
        format!(
            "enable wgpu_mesh_shader;\n\
            struct V {{ @builtin(position) p: vec4f, {vertices} }}\n\
            struct P {{ @builtin(triangle_indices) t: vec3u, {primitives} }}\n\
            struct Out {{\n\
            @builtin(primitives) p: array<P, 1>, @builtin(primitive_count) pc: u32,\n\
            @builtin(vertices) v: array<V, 3>, @builtin(vertex_count) vc: u32,\n\
            }}\n\
            var<workgroup> o: Out;\n\
            @mesh(o) @workgroup_size(1) fn m() {{}}\n"
        )
    }

    /// 別々のソースの前段（頂点。無ければ mesh）とフラグメントを突き合わせる。
    fn run(previous: &str, fragment: &str) -> Result<(), ValidationFailure> {
        let (p, f) = (module(previous), module(fragment));
        let pe = resolve_render_entry(&p, RenderStage::Vertex, None)
            .unwrap_or_else(|_| entry(&p, RenderStage::Mesh));
        let fe = entry(&f, RenderStage::Fragment);
        check_stage_interface((&p, &pe), (&f, &fe))
    }

    fn accept(outputs: &str, inputs: &str) {
        if let Err(e) = run(&vertex(outputs), &fragment(inputs)) {
            panic!("{outputs} / {inputs}: {}", e.to_contract_error());
        }
    }

    fn reject(outputs: &str, inputs: &str, name: &str, expected: &str) {
        reject_after(&vertex(outputs), inputs, name, expected);
    }

    /// 診断の文と、入力の名前 `name` の位置を照らす。
    fn reject_after(previous: &str, inputs: &str, name: &str, expected: &str) {
        let source = fragment(inputs);
        let failure = run(previous, &source).expect_err(inputs);
        let [diagnostic] = failure.diagnostics() else {
            panic!("{inputs}: not one diagnostic");
        };
        assert_eq!(diagnostic.message, expected, "{previous} / {inputs}");
        assert!(diagnostic.message.is_ascii() && diagnostic.message.len() <= 128);
        assert_eq!(diagnostic.severity, DiagnosticSeverity::Error);
        let location = diagnostic.location.unwrap();
        let line = source.lines().nth(2).unwrap();
        let column = line.find(&format!("{name}:")).unwrap() + 1;
        assert_eq!(
            (location.line, location.column, location.length),
            (
                3,
                u32::try_from(column).unwrap(),
                u32::try_from(name.len()).unwrap()
            ),
            "{inputs}"
        );
        assert_eq!(
            failure.to_contract_error(),
            ContractError::ArtifactRejected {
                kind: "wgsl",
                reason: format!("3:{column}: {expected}"),
            }
        );
    }

    fn invalid_argument(result: Result<(), ValidationFailure>) -> String {
        match result.unwrap_err().to_contract_error() {
            ContractError::InvalidArgument(message) => message,
            other => panic!("{other:?}"),
        }
    }

    // TASK-1737: 合う組は通る。相手の無い出力と組み込み値があっても通る。
    #[test]
    fn matching_interfaces_are_accepted() {
        accept("@location(0) a: vec4f", "@location(0) zq: vec4f");
        accept(
            "@location(0) a: f32, @location(3) @interpolate(flat) b: vec2u, @location(7) c: vec3f",
            "@location(3) @interpolate(flat) zq: vec2u, @location(0) zr: f32",
        );
        accept("@location(0) a: f32", "");
        accept("@location(0) a: f32", "@builtin(position) zq: vec4f");
        accept(
            "@location(1 + 1) a: f32",
            "@builtin(front_facing) zq: bool, @location(2) zr: f32",
        );
        accept(
            "@location(1) @interpolate(linear, centroid) a: f32",
            "@location(1) @interpolate(linear, centroid) zq: f32",
        );
        assert!(
            run(
                "@vertex fn v() -> @builtin(position) vec4f { return vec4f(); }",
                "@fragment fn f(@builtin(position) p: vec4f) {}",
            )
            .is_ok()
        );
    }

    // TASK-1737: 出力に無い番号の入力を拒否する。
    #[test]
    fn missing_output() {
        reject(
            "@location(0) a: f32",
            "@location(1) zq: f32",
            "zq",
            "fragment input has no matching output: @location(1) zq",
        );
        reject(
            "@location(0) a: f32",
            "@location(4294967295) zq: f32",
            "zq",
            "fragment input has no matching output: @location(4294967295) zq",
        );
    }

    // TASK-1737: 補間の種類の違いを拒否する。
    #[test]
    fn interpolation_mismatch() {
        for (output, input) in [
            ("", "@interpolate(linear)"),
            ("@interpolate(linear)", ""),
            ("@interpolate(flat)", "@interpolate(perspective)"),
            // 種類とサンプリングの両方が違えば、種類を先に返す。
            ("@interpolate(perspective, sample)", "@interpolate(flat)"),
        ] {
            reject(
                &format!("@location(2) {output} a: f32"),
                &format!("@location(2) {input} zq: f32"),
                "zq",
                "fragment input interpolation mismatch: @location(2) zq",
            );
        }
    }

    // TASK-1737: 種類が同じでサンプリングだけが違う入力を拒否する。
    #[test]
    fn sampling_mismatch() {
        for (output, input) in [
            ("", "@interpolate(perspective, centroid)"),
            ("@interpolate(perspective, sample)", ""),
            ("@interpolate(linear, sample)", "@interpolate(linear)"),
            ("@interpolate(flat)", "@interpolate(flat, either)"),
            ("@interpolate(flat, either)", "@interpolate(flat, first)"),
        ] {
            reject(
                &format!("@location(2) {output} a: f32"),
                &format!("@location(2) {input} zq: f32"),
                "zq",
                "fragment input sampling mismatch: @location(2) zq",
            );
        }
    }

    // TASK-1737: 書き方だけが違う同じ補間は、どちらの側でも通る。
    #[test]
    fn written_defaults_equal_omitted_ones() {
        for forms in [
            &[
                "",
                "@interpolate(perspective)",
                "@interpolate(perspective, center)",
            ][..],
            &["@interpolate(linear)", "@interpolate(linear, center)"],
            &["@interpolate(flat)", "@interpolate(flat, first)"],
        ] {
            for output in forms {
                for input in forms {
                    accept(
                        &format!("@location(0) {output} a: vec2f"),
                        &format!("@location(0) {input} zq: vec2f"),
                    );
                }
            }
        }
    }

    // TASK-1737: 同じ型だけを合うとし、成分の数が少ない入力も拒否する。
    #[test]
    fn type_mismatch() {
        for (output, input) in [
            ("vec4f", "vec3f"),
            ("vec3f", "vec4f"),
            ("vec2f", "f32"),
            ("vec4u", "vec4i"),
            ("i32", "f32"),
        ] {
            reject(
                &format!("@location(0) @interpolate(flat) a: {output}"),
                &format!("@location(0) @interpolate(flat) zq: {input}"),
                "zq",
                "fragment input type mismatch: @location(0) zq",
            );
        }
    }

    // TASK-1737: 頂点の出力に対する `@per_primitive` の入力を拒否する。
    #[test]
    fn per_primitive_mismatch() {
        reject(
            "@location(0) a: f32",
            "@location(0) @per_primitive zq: f32",
            "zq",
            "fragment input per_primitive mismatch: @location(0) zq",
        );
    }

    // TASK-1737: 違いが重なった入力は、決まった順で最初の 1 点だけを返す。
    #[test]
    fn checks_run_in_order() {
        let input = "@location(0) @interpolate(linear, sample) @per_primitive zq: vec2f";
        for (output, phrase) in [
            ("@location(1) a: f32", MISSING),
            ("@location(0) a: f32", INTERPOLATION),
            ("@location(0) @interpolate(linear) a: f32", SAMPLING),
            ("@location(0) @interpolate(linear, sample) a: f32", TYPE),
            (
                "@location(0) @interpolate(linear, sample) a: vec2f",
                PER_PRIMITIVE,
            ),
        ] {
            reject(output, input, "zq", &format!("{phrase}: @location(0) zq"));
        }
    }

    // TASK-1737: 入力は番号の順ではなく宣言の順に照らし、構造体の入力はメンバーを指す。
    #[test]
    fn inputs_are_checked_in_declaration_order() {
        reject(
            "@location(0) a: f32",
            "@location(0) ok: f32, @location(9) zq: f32, @location(1) zr: f32",
            "zq",
            "fragment input has no matching output: @location(9) zq",
        );
        let source = "struct I {\n  @builtin(position) p: vec4f,\n  @location(5) zq: f32,\n}\n\
            @fragment fn f(i: I, @location(0) zr: vec2f) {}";
        let failure = run(&vertex("@location(0) a: f32"), source).unwrap_err();
        assert_eq!(
            failure.to_contract_error(),
            ContractError::ArtifactRejected {
                kind: "wgsl",
                reason: "3:16: fragment input has no matching output: @location(5) zq".to_string(),
            }
        );
    }

    // TASK-1737: `per_vertex` の入力は、どの補間の出力とも合い、ほかの点の違いは拒否する。
    #[test]
    fn per_vertex_inputs() {
        for output in ["", "@interpolate(linear, sample)", "@interpolate(flat)"] {
            accept(
                &format!("@location(0) {output} a: vec2f"),
                "@location(0) @interpolate(per_vertex) zq: array<vec2f, 3>",
            );
        }
        for (input, phrase) in [
            (
                "@location(1) @interpolate(per_vertex) zq: array<vec2f, 3>",
                "fragment input has no matching output: @location(1) zq",
            ),
            (
                "@location(0) @interpolate(per_vertex) zq: array<vec3f, 3>",
                "fragment input type mismatch: @location(0) zq",
            ),
            (
                "@location(0) @interpolate(per_vertex) @per_primitive zq: array<vec2f, 3>",
                "fragment input per_primitive mismatch: @location(0) zq",
            ),
        ] {
            reject("@location(0) a: vec2f", input, "zq", phrase);
        }
    }

    // TASK-1737: 名前は 64 バイトまでの ASCII の英数字と `_` だけを載せ、外れたらバイト数にする。
    #[test]
    fn names_are_limited() {
        let longest = "z".repeat(64);
        reject(
            "",
            &format!("@location(4294967295) {longest}: f32"),
            &longest,
            &format!("{MISSING}: @location(4294967295) {longest}"),
        );
        assert_eq!(
            message(MISSING, u32::MAX, Some(&longest), 64).len(),
            125,
            "longest message"
        );
        for (name, shown) in [("z".repeat(65), "65 bytes"), ("変数".into(), "6 bytes")] {
            reject(
                "",
                &format!("@location(3) {name}: f32"),
                &name,
                &format!("{MISSING}: @location(3) {shown}"),
            );
        }
    }

    // TASK-1737: 5 つの句は互いに違う。
    #[test]
    fn phrases_are_distinct_and_short() {
        let phrases = [MISSING, INTERPOLATION, SAMPLING, TYPE, PER_PRIMITIVE];
        for (i, phrase) in phrases.iter().enumerate() {
            assert!(phrase.is_ascii() && phrase.len() <= MISSING.len());
            assert!(!phrases[..i].contains(phrase));
        }
    }

    // TASK-1737: 別のモジュールの入口点は、段の違いより先に `InvalidArgument` にする。
    #[test]
    fn foreign_entries_are_invalid_arguments() {
        let source = format!(
            "{}@fragment fn f(@location(0) a: f32) {{}}",
            vertex("@location(0) a: f32")
        );
        let (m, other) = (module(&source), module(&source));
        let (v, f) = (
            entry(&m, RenderStage::Vertex),
            entry(&m, RenderStage::Fragment),
        );
        assert!(check_stage_interface((&m, &v), (&m, &f)).is_ok());
        for result in [
            check_stage_interface((&other, &v), (&m, &f)),
            check_stage_interface((&m, &v), (&other, &f)),
            check_stage_interface((&m, &f), (&other, &f)),
        ] {
            assert_eq!(invalid_argument(result), FOREIGN_ENTRY);
        }
        // 添字が範囲を超えるモジュールでも panic しない。
        let empty = module("");
        assert_eq!(
            invalid_argument(check_stage_interface((&empty, &v), (&empty, &f))),
            FOREIGN_ENTRY
        );
    }

    // TASK-1737: 段の合わない入口点は、モジュールの検証より先に `InvalidArgument` にする。
    #[test]
    fn wrong_stages_are_invalid_arguments() {
        let source = "@vertex fn v() -> @builtin(position) vec4f { return vec4f(); }\n\
            @fragment fn f() {}\n@fragment fn broken(a: f32) {}";
        let m = module(source);
        let v = entry(&m, RenderStage::Vertex);
        let f = resolve_render_entry(&m, RenderStage::Fragment, Some("f")).unwrap();
        assert_eq!(
            invalid_argument(check_stage_interface((&m, &f), (&m, &f))),
            "fragment entry point cannot be the previous stage"
        );
        assert_eq!(
            invalid_argument(check_stage_interface((&m, &v), (&m, &v))),
            "fragment stage must be a fragment entry point"
        );
        assert!(matches!(
            check_stage_interface((&m, &v), (&m, &f))
                .unwrap_err()
                .to_contract_error(),
            ContractError::ArtifactRejected { .. }
        ));
    }

    // TASK-1737: 検証を通らないモジュールは突き合わせの前に、前段・フラグメントの順に、検証の失敗のまま返す。
    #[test]
    fn validation_failures_come_first() {
        let good = (vertex("@location(0) a: f32"), "@location(9) zq: f32");
        let bad_vertex = vertex("@location(0) a: u32");
        let bad_fragment = "\n\n\n@fragment fn f(@location(0) a: u32) {}";
        let expected = |source: &str| validate(&module(source)).unwrap_err();
        assert_eq!(
            run(&bad_vertex, bad_fragment).unwrap_err(),
            expected(&bad_vertex)
        );
        assert_eq!(
            run(&bad_vertex, &fragment(good.1)).unwrap_err(),
            expected(&bad_vertex)
        );
        assert_eq!(
            run(&good.0, bad_fragment).unwrap_err(),
            expected(bad_fragment)
        );
    }

    // TASK-1737: mesh の頂点の出力とプリミティブの出力の、合う組は通る。
    #[test]
    fn mesh_outputs_are_accepted() {
        let previous = mesh(
            "@location(0) a: vec4f, @location(4) @interpolate(flat) b: u32",
            "@location(1) @per_primitive c: vec2f, @location(2) @per_primitive @interpolate(flat) d: i32",
        );
        for inputs in [
            "",
            "@builtin(position) p: vec4f",
            "@location(0) zq: vec4f",
            "@location(1) @per_primitive zq: vec2f",
            "@location(0) @interpolate(per_vertex) zq: array<vec4f, 3>",
            "@location(2) @per_primitive @interpolate(flat) zq: i32, \
            @location(4) @interpolate(flat, first) zr: u32, \
            @location(1) @interpolate(perspective) @per_primitive zs: vec2f, @location(0) zt: vec4f",
        ] {
            if let Err(e) = run(&previous, &fragment(inputs)) {
                panic!("{inputs}: {}", e.to_contract_error());
            }
        }
        // 同じモジュールの mesh とフラグメント。`@mesh` が指さない変数の型は見ない。
        let source = previous.replace(
            "@mesh(o)",
            "struct W { @builtin(position) p: vec4f, @location(0) a: f32 }\n\
            struct Other { @builtin(vertices) v: array<W, 3> }\n\
            var<workgroup> other: Other;\n\
            @fragment fn f(@location(0) zq: vec4f) {}\n@mesh(o)",
        );
        let m = module(&source);
        let (me, fe) = (
            entry(&m, RenderStage::Mesh),
            entry(&m, RenderStage::Fragment),
        );
        assert!(check_stage_interface((&m, &me), (&m, &fe)).is_ok());
    }

    // TASK-1737: mesh の 2 つの出力の違いを、頂点の段と同じ診断で拒否する。
    #[test]
    fn mesh_mismatches() {
        let previous = mesh(
            "@location(0) @interpolate(linear) a: vec4f",
            "@location(1) @per_primitive @interpolate(linear) b: vec4f",
        );
        for (number, own, other) in [(0, "", "@per_primitive"), (1, "@per_primitive", "")] {
            for (input, phrase) in [
                (format!("{own} @interpolate(flat) zq: vec4f"), INTERPOLATION),
                (
                    format!("{own} @interpolate(linear, centroid) zq: vec4f"),
                    SAMPLING,
                ),
                (format!("{own} @interpolate(linear) zq: vec3f"), TYPE),
                (
                    format!("{other} @interpolate(linear) zq: vec4f"),
                    PER_PRIMITIVE,
                ),
            ] {
                reject_after(
                    &previous,
                    &format!("@location({number}) {input}"),
                    "zq",
                    &format!("{phrase}: @location({number}) zq"),
                );
            }
        }
        for own in ["", "@per_primitive"] {
            reject_after(
                &previous,
                &format!("@location(2) {own} @interpolate(linear) zq: vec4f"),
                "zq",
                "fragment input has no matching output: @location(2) zq",
            );
        }
    }

    // TASK-1737: 検証を通らない mesh のモジュールは、検証の失敗のまま返す。
    #[test]
    fn invalid_mesh_modules_fail_validation() {
        for source in [
            mesh(
                "@location(0) a: vec4f",
                "@location(0) @per_primitive b: vec4f",
            ),
            mesh("", "").replace("var<workgroup> o: Out", "var<private> o: Out"),
            mesh("", "").replace("var<workgroup> o: Out", "var<workgroup> o: u32"),
            mesh("", "").replace("@builtin(vertices)", "@builtin(vertex_count)"),
        ] {
            assert_eq!(
                run(&source, &fragment("@location(9) zq: f32")).unwrap_err(),
                validate(&module(&source)).unwrap_err(),
                "{source}"
            );
        }
    }

    // TASK-1737: mesh の手数も出力の件数に比例する。
    #[test]
    fn mesh_steps_grow_with_the_number_of_outputs() {
        for count in [1u32, 1000] {
            let members = |name: &str, attribute: &str, first: u32| {
                (first..first + count)
                    .map(|i| format!("@location({i}) {attribute} {name}{i}: f32, "))
                    .collect::<String>()
            };
            let m = module(&mesh(
                &members("a", "", 0),
                &members("b", "@per_primitive", count),
            ));
            let f = module("@fragment fn f() {}");
            let (me, fe) = (
                entry(&m, RenderStage::Mesh),
                entry(&f, RenderStage::Fragment),
            );
            // 出力の変数のメンバーの分と、2 つの構造体の組み込み値の分が足される。
            let steps = u64::from(count) * 2 + 4 + 2;
            let run = |limit| check_with((&m, &me), (&f, &fe), &Budget::with_limit(limit));
            assert!(run(steps).is_ok(), "{count}");
            for limit in [0, 3, steps - 1] {
                let failure = run(limit).unwrap_err();
                assert_eq!(failure.diagnostics()[0].message, TOO_MANY_STEPS);
                assert!(failure.diagnostics()[0].location.is_some());
            }
        }
    }

    // TASK-1737: 手数は出力と入力の件数の和に比例し、超えたら位置つきの固定の句で拒否する。
    #[test]
    fn steps_grow_with_the_number_of_values() {
        for count in [1u32, 100, 2000] {
            let members = |name: &str, numbers: &mut dyn Iterator<Item = u32>| {
                numbers
                    .map(|i| format!("@location({}) {name}{i}: f32, ", u32::MAX - i))
                    .collect::<String>()
            };
            let v = module(&vertex(&members("a", &mut (0..count))));
            let source = format!(
                "struct I {{ {} }}\n@fragment fn f(i: I) {{}}",
                members("b", &mut (0..count).rev())
            );
            let f = module(&source);
            let (ve, fe) = (
                entry(&v, RenderStage::Vertex),
                entry(&f, RenderStage::Fragment),
            );
            // 出力は戻り値と `position` の分、入力は仮引数の分が足される。入力は比べる分も数える。
            let steps = u64::from(count) * 3 + 3;
            let run = |limit| check_with((&v, &ve), (&f, &fe), &Budget::with_limit(limit));
            assert!(run(steps).is_ok(), "{count}");
            for limit in [0, steps - 1] {
                let failure = run(limit).unwrap_err();
                assert_eq!(failure.diagnostics()[0].message, TOO_MANY_STEPS);
                let location = failure.diagnostics()[0].location.unwrap();
                if limit > 0 {
                    // 最後の 1 手は、フラグメントのソースの最後の入力を比べる分。
                    let last = source.find(" b0:").unwrap() + 1;
                    assert_eq!(location.offset, u32::try_from(last).unwrap());
                }
            }
            assert!(check_stage_interface((&v, &ve), (&f, &fe)).is_ok());
        }
    }
}
