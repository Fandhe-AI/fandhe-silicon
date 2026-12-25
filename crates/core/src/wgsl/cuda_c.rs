//! 検証を通した compute の入口点を CUDA C の文字列にする（TASK-1629）。crate の中だけ。
//!
//! 受ける文・式・型だけを通し、ほかは固定の英語の句で断る。
//! 出力へ入る入力の綴りは、形と予約の名前を照らした入口の名前だけ。
//! 手数と出力の大きさに上限があり、panic しない。

use std::collections::HashMap;

use super::acceptance::AddressSpace;
use super::ast::{
    Attribute, Declaration, Expression, FunctionDecl, Statement, StatementKind, TranslationUnit,
};
use super::check::CheckedModule;
use super::const_eval::ConstEvaluator;
use super::cuda_c_expr::{Buffer, Input, Kind};
use super::resolve::{Resolution, SemanticError};
use super::span::Span;
use super::typecheck::{Checker, LocalTypes};
use super::typecheck_stmt::local_types;
use super::types::Type;
use super::validate::Budget;
use super::validate_compute::ValidatedCompute;
use super::validate_usage::variable_binding;
use super::workgroup_size::apply_override_values;

/// 変換の手数の上限。
const MAX_STEPS: u64 = 1_048_576;
/// 出力の大きさの上限（バイト）。
const MAX_SOURCE_BYTES: usize = 1_048_576;

pub(super) const FAILED: &str = "translation failed";
pub(super) const TOO_MANY_STEPS: &str = "translation step limit exceeded";
pub(super) const TOO_LARGE: &str = "translation output limit exceeded";
pub(super) const UNSUPPORTED_FUNCTION: &str = "user-defined function is not supported";
pub(super) const UNSUPPORTED_VARIABLE: &str = "module variable is not supported";
pub(super) const UNSUPPORTED_INPUT: &str = "entry point input is not supported";
pub(super) const UNSUPPORTED_STATEMENT: &str = "statement is not supported";
pub(super) const UNSUPPORTED_EXPRESSION: &str = "expression is not supported";
pub(super) const UNSUPPORTED_TARGET: &str = "assignment target is not supported";
pub(super) const UNSUPPORTED_TYPE: &str = "type is not supported";

/// 入口の名前をそのまま使えないときの名前。
const FALLBACK_NAME: &str = "wgsl_entry";

/// 入口の名前にしない綴り（C++ の語、CUDA C の組み込みの名前、宣言されうる型と関数の名前）。
#[rustfmt::skip]
const RESERVED_NAMES: &[&str] = &[
    "alignas", "alignof", "and", "and_eq", "asm", "auto", "bitand", "bitor", "bool", "break",
    "case", "catch", "char", "char8_t", "char16_t", "char32_t", "class", "compl", "concept",
    "const", "consteval", "constexpr", "constinit", "const_cast", "continue", "co_await",
    "co_return", "co_yield", "decltype", "default", "delete", "do", "double", "dynamic_cast",
    "else", "enum", "explicit", "export", "extern", "false", "float", "for", "friend", "goto",
    "if", "inline", "int", "long", "mutable", "namespace", "new", "noexcept", "not", "not_eq",
    "nullptr", "operator", "or", "or_eq", "private", "protected", "public", "register",
    "reinterpret_cast", "requires", "restrict", "return", "short", "signed", "sizeof", "static",
    "static_assert", "static_cast", "struct", "switch", "template", "this", "thread_local",
    "throw", "true", "try", "typedef", "typeid", "typename", "typeof", "union", "unsigned",
    "using", "virtual", "void", "volatile", "wchar_t", "while", "xor", "xor_eq", "main",
    "NULL", "NAN", "INFINITY",
    "blockIdx", "blockDim", "threadIdx", "gridDim", "warpSize", "dim3",
    "char1", "char2", "char3", "char4", "uchar1", "uchar2", "uchar3", "uchar4",
    "short1", "short2", "short3", "short4", "ushort1", "ushort2", "ushort3", "ushort4",
    "int1", "int2", "int3", "int4", "uint1", "uint2", "uint3", "uint4",
    "long1", "long2", "long3", "long4", "ulong1", "ulong2", "ulong3", "ulong4",
    "longlong1", "longlong2", "longlong3", "longlong4",
    "ulonglong1", "ulonglong2", "ulonglong3", "ulonglong4",
    "float1", "float2", "float3", "float4", "double1", "double2", "double3", "double4",
    "uint", "ushort", "uchar", "ulong", "size_t", "ptrdiff_t", "printf", "malloc", "free",
    "memcpy", "memset", "memcmp", "alloca", "clock", "clock64", "vprintf", "strlen", "strcmp",
    "strncmp", "strcpy", "strncpy", "strcat", "strncat",
    "abort", "exit", "assert", "abs", "labs", "llabs", "fabs", "fabsf",
    "min", "max", "fmin", "fminf", "fmax", "fmaxf", "sin", "sinf", "cos", "cosf", "tan", "tanf",
    "asin", "asinf", "acos", "acosf", "atan", "atanf", "atan2", "atan2f", "sinh", "sinhf",
    "cosh", "coshf", "tanh", "tanhf", "asinh", "asinhf", "acosh", "acoshf", "atanh", "atanhf",
    "sinpi", "sinpif", "cospi", "cospif", "sincos", "sincosf", "sincospi", "sincospif",
    "exp", "expf", "exp2", "exp2f", "exp10", "exp10f", "expm1", "expm1f", "log", "logf",
    "log2", "log2f", "log10", "log10f", "log1p", "log1pf", "logb", "logbf", "ilogb", "ilogbf",
    "pow", "powf", "sqrt", "sqrtf", "rsqrt", "rsqrtf", "cbrt", "cbrtf", "rcbrt", "rcbrtf",
    "hypot", "hypotf", "erf", "erff", "erfc", "erfcf", "erfinv", "erfinvf", "erfcinv",
    "erfcinvf", "erfcx", "erfcxf", "normcdf", "normcdff", "normcdfinv", "normcdfinvf",
    "tgamma", "tgammaf", "lgamma", "lgammaf", "floor", "floorf", "ceil", "ceilf", "trunc",
    "truncf", "round", "roundf", "rint", "rintf", "nearbyint", "nearbyintf", "lrint", "lrintf",
    "llrint", "llrintf", "lround", "lroundf", "llround", "llroundf", "fmod", "fmodf",
    "remainder", "remainderf", "remquo", "remquof", "modf", "modff", "frexp", "frexpf",
    "ldexp", "ldexpf", "scalbn", "scalbnf", "scalbln", "scalblnf", "fdim", "fdimf", "fma",
    "fmaf", "copysign", "copysignf", "nan", "nanf", "nextafter", "nextafterf", "isfinite",
    "isinf", "isnan", "signbit", "j0", "j0f", "j1", "j1f", "jn", "jnf", "y0", "y0f", "y1",
    "y1f", "yn", "ynf", "cyl_bessel_i0", "cyl_bessel_i0f", "cyl_bessel_i1", "cyl_bessel_i1f",
];

/// 変換の結果。
pub(super) struct CudaCSource {
    /// CUDA C のソース。
    pub(super) source: String,
    /// `source` に書いた入口の名前。
    pub(super) entry_point: String,
}

/// 出力を 1 行ずつ積む。上限を超える行は足さない。
pub(super) struct Output {
    text: String,
    limit: usize,
}

impl Output {
    /// 行を足す。改行を含めた大きさが上限を超えるなら `Err`。
    pub(super) fn line(&mut self, line: &str) -> Result<(), &'static str> {
        let fits = self
            .text
            .len()
            .checked_add(line.len())
            .and_then(|n| n.checked_add(1))
            .is_some_and(|n| n <= self.limit);
        if !fits {
            return Err(TOO_LARGE);
        }
        self.text.push_str(line);
        self.text.push('\n');
        Ok(())
    }
}

/// 入口点の本体を書く間の状態。
pub(super) struct Translator<'t, 'c> {
    pub(super) source: &'t str,
    pub(super) resolution: &'t Resolution,
    pub(super) checker: &'t Checker<'c>,
    pub(super) evaluator: &'t ConstEvaluator<'t>,
    /// 入口点の仮引数と局所の宣言の型。
    pub(super) locals: LocalTypes,
    /// 仮引数の局所の番号から組み込み値。引くだけで、たどらない。
    pub(super) inputs: HashMap<u32, Input>,
    /// `var` の宣言の添字からバッファ。引くだけで、たどらない。
    pub(super) buffers: HashMap<u32, Buffer>,
    pub(super) budget: Budget,
    pub(super) out: Output,
    /// 次の一時の変数の番号。
    pub(super) temporaries: u32,
}

/// 意味の検査の失敗は、位置も綴りも運ばない句にする。
pub(super) fn failed(_: SemanticError) -> &'static str {
    FAILED
}

/// 入口の名前として出す綴り。
fn entry_name(name: &str) -> &str {
    let mut bytes = name.bytes();
    let shaped = bytes.next().is_some_and(|b| b.is_ascii_alphabetic())
        && bytes.all(|b| b.is_ascii_alphanumeric() || b == b'_');
    if shaped && !name.contains("__") && !RESERVED_NAMES.contains(&name) {
        name
    } else {
        FALLBACK_NAME
    }
}

/// 検証を通した入口点を、既定の上限で CUDA C にする。
pub(super) fn translate(validated: &ValidatedCompute) -> Result<CudaCSource, &'static str> {
    translate_with_limits(validated, MAX_STEPS, MAX_SOURCE_BYTES)
}

/// 手数の上限 `steps` と出力の大きさの上限 `bytes` で CUDA C にする。
pub(super) fn translate_with_limits(
    validated: &ValidatedCompute,
    steps: u64,
    bytes: usize,
) -> Result<CudaCSource, &'static str> {
    let program = validated.program();
    let (unit, source, resolution) = program.module.parts();
    if program.functions != [program.entry] {
        return Err(UNSUPPORTED_FUNCTION);
    }
    let evaluator = ConstEvaluator::new(unit, source, resolution).with_override_values();
    apply_override_values(unit, &evaluator, program.evaluation.overrides()).map_err(|_| FAILED)?;
    let count = |c: &Checker<'_>, e: &Expression| evaluator.count(c, e);
    let checker = Checker::new(unit, source, resolution, &count).map_err(failed)?;
    let function = declared_function(&program.module, program.entry)?;
    let mut translator = Translator {
        source,
        resolution,
        checker: &checker,
        evaluator: &evaluator,
        locals: local_types(&checker, unit, resolution, program.entry).map_err(failed)?,
        inputs: HashMap::new(),
        buffers: HashMap::new(),
        budget: Budget::with_limit(steps),
        out: Output {
            text: String::new(),
            limit: bytes,
        },
        temporaries: 0,
    };
    translator.variables(unit, &program.variables)?;
    translator.inputs(function)?;
    let name = entry_name(validated.entry_point());
    translator.signature(name, validated)?;
    for statement in &function.body.statements {
        translator.statement(statement)?;
    }
    translator.out.line("}")?;
    Ok(CudaCSource {
        source: translator.out.text,
        entry_point: name.to_string(),
    })
}

fn declared_function(module: &CheckedModule, entry: u32) -> Result<&FunctionDecl, &'static str> {
    let (unit, _, _) = module.parts();
    match usize::try_from(entry)
        .ok()
        .and_then(|i| unit.declarations.get(i))
    {
        Some(Declaration::Function(function)) => Ok(function),
        _ => Err(FAILED),
    }
}

impl Translator<'_, '_> {
    /// 1 手を数える。
    pub(super) fn tick(&self, span: Span) -> Result<(), &'static str> {
        self.budget.tick(1, span).map_err(|_| TOO_MANY_STEPS)
    }

    /// 届く `var` が `@group(0)` のスカラーの storage だけであることを照らし、表を作る。
    fn variables(
        &mut self,
        unit: &TranslationUnit,
        declarations: &[u32],
    ) -> Result<(), &'static str> {
        for &number in declarations {
            let Some(Declaration::Variable(variable)) = usize::try_from(number)
                .ok()
                .and_then(|i| unit.declarations.get(i))
            else {
                return Err(FAILED);
            };
            self.tick(variable.span)?;
            let kind = match self.checker.module_value(number).map(|t| &t.ty) {
                Some(Type::Reference {
                    space: AddressSpace::Storage(_),
                    store,
                }) => Kind::of(store).ok().filter(|k| *k != Kind::Bool),
                _ => None,
            };
            let key = variable_binding(self.checker, self.evaluator, variable, self.source)
                .map_err(failed)?;
            let (Some(kind), Some((0, binding))) = (kind, key) else {
                return Err(UNSUPPORTED_VARIABLE);
            };
            self.buffers.insert(number, Buffer { binding, kind });
        }
        Ok(())
    }

    /// 仮引数が、受ける組み込み値だけであることを照らし、表を作る。
    fn inputs(&mut self, function: &FunctionDecl) -> Result<(), &'static str> {
        for parameter in &function.parameters {
            self.tick(parameter.span)?;
            let input = self.input(&parameter.attributes)?;
            let local = self
                .resolution
                .declared_local(&parameter.name)
                .ok_or(FAILED)?;
            self.inputs.insert(local, input);
        }
        Ok(())
    }

    fn input(&self, attributes: &[Attribute]) -> Result<Input, &'static str> {
        let builtin = attributes
            .iter()
            .find(|a| a.name.text(self.source) == Some("builtin"));
        let Some([argument]) = builtin.and_then(|a| a.arguments.as_deref()) else {
            return Err(UNSUPPORTED_INPUT);
        };
        let name = self.checker.enumerant_text(argument).map_err(failed)?;
        Input::named(name).ok_or(UNSUPPORTED_INPUT)
    }

    /// 入口の宣言の行。仮引数はポインタ `b<番号>` の列と長さ `n<番号>` の列。
    fn signature(&mut self, name: &str, validated: &ValidatedCompute) -> Result<(), &'static str> {
        let buffers = validated.storage_buffers();
        let pointers = buffers
            .iter()
            .map(|b| format!("unsigned char* b{}", b.binding.binding));
        let lengths = buffers
            .iter()
            .map(|b| format!("unsigned long long n{}", b.binding.binding));
        let parameters: Vec<String> = pointers.chain(lengths).collect();
        self.out.line(&format!(
            "extern \"C\" __global__ void {name}({}) {{",
            parameters.join(", ")
        ))
    }

    /// 本体の文 1 つ。入れ子を作る文は受けないので、再帰しない。
    fn statement(&mut self, statement: &Statement) -> Result<(), &'static str> {
        self.tick(statement.span)?;
        match &statement.kind {
            StatementKind::Let(d) => {
                let (local, kind) = self.declared(&d.name)?;
                let value = self.value(&d.initializer, kind)?;
                self.out.line(&format!(
                    "  const {} v{local} = {};",
                    kind.spelled(),
                    value.text
                ))
            }
            StatementKind::Variable(d) => {
                let (local, kind) = self.declared(&d.name)?;
                let text = match &d.initializer {
                    Some(initializer) => self.value(initializer, kind)?.text,
                    None => kind.zero(),
                };
                self.out
                    .line(&format!("  {} v{local} = {text};", kind.spelled()))
            }
            // 出力は無い。後の参照が深くならないよう、宣言の順に評価して控える。
            StatementKind::Const(d) => {
                let local = self.resolution.declared_local(&d.name).ok_or(FAILED)?;
                self.evaluator
                    .local_constant(self.checker, &self.locals, local)
                    .map(|_| ())
                    .map_err(failed)
            }
            StatementKind::ConstAssert(_) => Ok(()),
            StatementKind::Assignment(a) => self.assignment(a),
            _ => Err(UNSUPPORTED_STATEMENT),
        }
    }
}
