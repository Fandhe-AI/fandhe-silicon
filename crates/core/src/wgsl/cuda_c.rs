//! 検証を通した compute の入口点を CUDA C の文字列にする（TASK-1629）。背後実装へは `__backend_translate_cuda_c` と
//! `__backend_translate_cuda_c_with_thread_bounds` だけを渡す。
//! 組み立ては MSL の出力（`msl`）・GLSL の出力（`glsl`）と共通で、組み立てから分けた字句は `dialect` から引く。
//!
//! 出力は型の宣言、利用者の関数（参照先が先）、入口の順に並ぶ。
//! 受ける文・式・型だけを通し、ほかは固定の英語の句で断る。
//! 出力へ入る入力の綴りは、形と予約の名前を照らした入口の名前だけ。
//! 手数と出力の大きさに上限があり、panic しない。

use std::collections::{BTreeSet, HashMap};

use super::WgslScalar;
use super::acceptance::AddressSpace;
use super::ast::{
    Attribute, BinaryOperator, Block, CaseSelector, Declaration, Expression, ForStatement,
    FunctionDecl, IfStatement, LoopStatement, Statement, StatementKind, StructDecl,
    SwitchStatement, TranslationUnit, WhileStatement,
};
use super::check::CheckedModule;
use super::const_eval::{ConstEvaluator, size_len};
use super::cuda_c_expr::{Buffer, Input, Kind, Place};
use super::dialect::Dialect;
use super::msl::reserved;
use super::reachable::reachable_declarations;
use super::resolve::{Resolution, SemanticError};
use super::span::Span;
use super::typecheck::{Checker, LocalTypes};
use super::typecheck_stmt::local_types;
use super::types::{ArrayCount, Scalar, Type};
use super::validate::{Budget, TOO_MANY_STEPS as VALIDATION_STEPS};
use super::validate_compute::ValidatedCompute;
use super::validate_layout::{
    LayoutFailure, MemberContext, OverrideCounts, StructLayout, struct_layouts, struct_offsets,
};
use super::validate_usage::variable_binding;
use super::workgroup_size::apply_override_values;

/// 変換の手数の上限。
const MAX_STEPS: u64 = 1_048_576;
/// 出力の大きさの上限（バイト）。
const MAX_SOURCE_BYTES: usize = 1_048_576;

pub(super) const FAILED: &str = "translation failed";
pub(super) const TOO_MANY_STEPS: &str = "translation step limit exceeded";
pub(super) const TOO_LARGE: &str = "translation output limit exceeded";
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

/// 型の宣言と本体を別々に 1 行ずつ積む。合計が上限を超える行は足さない。
pub(super) struct Output {
    types: String,
    text: String,
    limit: usize,
}

impl Output {
    /// 改行を含めた `length` バイトを足しても上限に収まるか。
    pub(super) fn fits(&self, length: usize) -> Result<(), &'static str> {
        let fits = self
            .types
            .len()
            .checked_add(self.text.len())
            .and_then(|n| n.checked_add(length))
            .and_then(|n| n.checked_add(1))
            .is_some_and(|n| n <= self.limit);
        if fits { Ok(()) } else { Err(TOO_LARGE) }
    }

    /// 本体の行を足す。
    pub(super) fn line(&mut self, line: &str) -> Result<(), &'static str> {
        self.fits(line.len())?;
        self.text.push_str(line);
        self.text.push('\n');
        Ok(())
    }

    /// 型の宣言の行を足す。
    pub(super) fn type_line(&mut self, line: &str) -> Result<(), &'static str> {
        self.fits(line.len())?;
        self.types.push_str(line);
        self.types.push('\n');
        Ok(())
    }
}

/// 届く構造体 1 つ。
pub(super) struct StructEntry {
    pub(super) members: Vec<Type>,
    /// メンバーの名前から位置。引くだけで、たどらない。
    pub(super) names: HashMap<String, u32>,
    /// メンバーの offset。出せないときは `None`。
    pub(super) offsets: Option<Vec<u32>>,
    /// バッファに置ける型だけでできている（末尾の実行時の長さの配列を含んでよい）。
    storable: bool,
    /// 値にできるときの型の名前。
    name: Option<String>,
    /// 葉の型が 1 種類ならその型。
    leaf: Option<Kind>,
}

/// 出力の型 1 つの中身。
pub(super) enum Shape<'a> {
    /// メンバー `m<位置>` の型の並び。
    Members(&'a [String]),
    /// 要素の型 `element` の `count` 個の配列 `e`。
    Elements { element: &'a str, count: u32 },
}

/// 出力の型の名前の表。`HashMap` は引くだけで、出力の順は登録の順。
#[derive(Default)]
pub(super) struct Types {
    pub(super) structs: HashMap<u32, StructEntry>,
    vectors: HashMap<(&'static str, usize), String>,
    matrices: HashMap<(usize, usize), String>,
    arrays: HashMap<(String, u32), String>,
    count: u32,
}

/// 関数が使うバッファの番号と `var<private>` の宣言の添字（どちらも昇順）。
#[derive(Default)]
struct Resources {
    buffers: BTreeSet<u32>,
    privates: BTreeSet<u32>,
}

/// `break`・`continue` の出し方を決める文脈。
#[derive(Default)]
pub(super) struct Jump {
    /// いまの繰り返しの印の変数（1 は抜ける、2 は `switch` の中の `continue`）。
    mark: Option<String>,
    /// 直近の飛び出し先が `switch`。
    in_switch: bool,
    /// この `switch` の中に `continue` があった。
    continued: bool,
}

/// 繰り返し 1 つの部品。`loop`・`for`・`while` はこの形にして出す。
struct Repeat<'a> {
    condition: Option<&'a Expression>,
    body: &'a Block,
    /// `loop` の `continuing` の本体。
    continuing: Option<&'a Block>,
    /// `for` の更新。
    update: Option<&'a Statement>,
    break_if: Option<&'a Expression>,
}

/// 変換の間の状態。
pub(super) struct Translator<'t, 'c> {
    pub(super) dialect: Dialect,
    pub(super) source: &'t str,
    unit: &'t TranslationUnit,
    pub(super) resolution: &'t Resolution,
    pub(super) checker: &'t Checker<'c>,
    pub(super) evaluator: &'t ConstEvaluator<'t>,
    pub(super) counts: OverrideCounts<'t>,
    /// いま書いている関数の仮引数と局所の宣言の型。
    pub(super) locals: LocalTypes,
    /// いま書いている利用者の関数の返り値の型。
    pub(super) returns: Option<Type>,
    /// 入口の仮引数の局所の番号から組み込み値。引くだけで、たどらない。
    pub(super) inputs: HashMap<u32, Input>,
    /// `var` の宣言の添字からバッファ。引くだけで、たどらない。
    pub(super) buffers: HashMap<u32, Buffer>,
    /// `var<private>` の宣言の添字から型と型の名前。引くだけで、たどらない。
    pub(super) privates: HashMap<u32, (Type, String)>,
    /// 関数の宣言の添字から使う資源。引くだけで、たどらない。
    resources: HashMap<u32, Resources>,
    pub(super) types: Types,
    /// 構造体のレイアウトの表（宣言の添字で引く）。
    pub(super) layouts: Vec<Option<StructLayout>>,
    pub(super) budget: Budget,
    pub(super) out: Output,
    /// 真なら添字の比較を `if` の条件に出し、偽なら最後の位置で頭打ちにした添字を出す。
    pub(super) bounds_checks: bool,
    /// 真なら、CUDA C の入口に総数の仮引数と、総数の外のスレッドが戻る文を足す。
    thread_bounds: bool,
    /// 総数の外のスレッドが戻る文を書いた。書いた所だけが真にする。
    skips_threads_outside: bool,
    /// 次の一時の変数の番号。
    pub(super) temporaries: u32,
    jump: Jump,
    /// 繰り返しの `do` の前で宣言した局所の番号（関数ごと）。引くだけで、たどらない。
    hoisted: BTreeSet<u32>,
    /// ポインタの `let` の局所の番号から指す場所（関数ごと）。引くだけで、たどらない。
    pub(super) pointers: HashMap<u32, Place>,
    /// `continuing` を持つ繰り返しの中。ここではポインタの `let` を受けない。
    in_continuing: bool,
}

/// 意味の検査の失敗は、位置も綴りも運ばない句にする。
pub(super) fn failed(_: SemanticError) -> &'static str {
    FAILED
}

pub(super) fn layout_failed(failure: LayoutFailure) -> &'static str {
    match failure {
        LayoutFailure::Semantic(e) if e.message() == VALIDATION_STEPS => TOO_MANY_STEPS,
        _ => FAILED,
    }
}

/// `prefix` の後が数字だけの綴り（型と関数の名前の形）。
fn numbered(name: &str, prefix: char) -> bool {
    name.strip_prefix(prefix)
        .is_some_and(|rest| !rest.is_empty() && rest.bytes().all(|b| b.is_ascii_digit()))
}

/// 入口の名前として出す綴り。
fn entry_name(dialect: Dialect, name: &str) -> &str {
    // GLSL の入口は `main` に限る。
    if dialect.is_glsl() {
        return "main";
    }
    let mut bytes = name.bytes();
    let shaped = bytes.next().is_some_and(|b| b.is_ascii_alphabetic())
        && bytes.all(|b| b.is_ascii_alphanumeric() || b == b'_');
    let taken = numbered(name, 'T')
        || numbered(name, 'f')
        || RESERVED_NAMES.contains(&name)
        || (dialect == Dialect::Msl && reserved(name));
    if shaped && !name.contains("__") && !taken {
        name
    } else {
        FALLBACK_NAME
    }
}

/// 背後実装だけが使う。検証を通した入口点を CUDA C にし、ソースと、ソースに書いた入口の名前を返す。
///
/// 仮引数は、storage のバッファのポインタ（番号の昇順）と、同じ順・同じ数の長さ（`unsigned long long` のバイト数）。
/// `bounds_checks` が `true` なら範囲の外の読みは 0、書きは捨て、`false` なら範囲の中へ寄せる。
/// 書けない語は、入力の綴りを含まない固定の句で断る。
#[doc(hidden)]
pub fn __backend_translate_cuda_c(
    validated: &ValidatedCompute,
    bounds_checks: bool,
) -> Result<(String, String), &'static str> {
    translate(validated, bounds_checks).map(|c| (c.source, c.entry_point))
}

/// `__backend_translate_cuda_c_with_thread_bounds` の返り値。背後実装だけが使う。
#[doc(hidden)]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct __BackendThreadBoundedCudaC {
    /// CUDA C のソース。
    pub source: String,
    /// `source` に書いた入口の名前。
    pub entry_point: String,
    /// 真なら、番号が総数の外のスレッドは、入口の最初の文で戻る。
    pub skips_threads_outside: bool,
}

/// 背後実装だけが使う。走らせるスレッドの数を `g0`（x）・`g1`（y）・`g2`（z）で受ける入口を持つ CUDA C にする。
///
/// 呼び出し側は `n<番号>` に続けて `g0`・`g1`・`g2` を渡す。`g0` が 5 なら、x の番号が 5 から先のスレッドは何も書かずに終わる。
/// `__backend_translate_cuda_c` の出力とは、この 3 つと `if (…) return;` の 1 行だけが違い、断るときの句は同じ。
#[doc(hidden)]
pub fn __backend_translate_cuda_c_with_thread_bounds(
    validated: &ValidatedCompute,
    bounds_checks: bool,
) -> Result<__BackendThreadBoundedCudaC, &'static str> {
    let limits = (MAX_STEPS, MAX_SOURCE_BYTES);
    translate_parts(Dialect::CudaC, &[], validated, bounds_checks, true, limits)
}

/// 検証を通した入口点を、既定の上限で CUDA C にする。
pub(super) fn translate(
    validated: &ValidatedCompute,
    bounds_checks: bool,
) -> Result<CudaCSource, &'static str> {
    translate_with_limits(validated, bounds_checks, MAX_STEPS, MAX_SOURCE_BYTES)
}

/// 手数の上限 `steps` と出力の大きさの上限 `bytes` で CUDA C にする。
pub(super) fn translate_with_limits(
    validated: &ValidatedCompute,
    bounds_checks: bool,
    steps: u64,
    bytes: usize,
) -> Result<CudaCSource, &'static str> {
    let (source, entry_point) =
        translate_limited(Dialect::CudaC, &[], validated, bounds_checks, steps, bytes)?;
    Ok(CudaCSource {
        source,
        entry_point,
    })
}

/// 検証を通した入口点を、頭の行 `header` を置いて既定の上限で `dialect` の言語にする。返すのはソースと、ソースに書いた入口の名前。
pub(super) fn translate_as(
    dialect: Dialect,
    header: &[String],
    validated: &ValidatedCompute,
    bounds_checks: bool,
) -> Result<(String, String), &'static str> {
    translate_limited(
        dialect,
        header,
        validated,
        bounds_checks,
        MAX_STEPS,
        MAX_SOURCE_BYTES,
    )
}

pub(super) fn translate_limited(
    dialect: Dialect,
    header: &[String],
    validated: &ValidatedCompute,
    bounds_checks: bool,
    steps: u64,
    bytes: usize,
) -> Result<(String, String), &'static str> {
    let limits = (steps, bytes);
    translate_parts(dialect, header, validated, bounds_checks, false, limits)
        .map(|c| (c.source, c.entry_point))
}

/// 組み立ての本体。`thread_bounds` は、CUDA C の入口に総数の仮引数と、総数の外のスレッドが戻る文を足すか。
/// `limits` は手数の上限と、出力の大きさの上限。
fn translate_parts(
    dialect: Dialect,
    header: &[String],
    validated: &ValidatedCompute,
    bounds_checks: bool,
    thread_bounds: bool,
    limits: (u64, usize),
) -> Result<__BackendThreadBoundedCudaC, &'static str> {
    let (steps, bytes) = limits;
    let program = validated.program();
    let (unit, source, resolution) = program.module.parts();
    let evaluator = ConstEvaluator::new(unit, source, resolution).with_override_values();
    apply_override_values(unit, &evaluator, program.evaluation.overrides()).map_err(|_| FAILED)?;
    let count = |c: &Checker<'_>, e: &Expression| evaluator.count(c, e);
    let checker = Checker::new(unit, source, resolution, &count).map_err(failed)?;
    let override_counts = |d: u32| program.evaluation.array_count(d);
    let mut translator = Translator {
        dialect,
        source,
        unit,
        resolution,
        checker: &checker,
        evaluator: &evaluator,
        counts: &override_counts,
        locals: LocalTypes::default(),
        returns: None,
        inputs: HashMap::new(),
        buffers: HashMap::new(),
        privates: HashMap::new(),
        resources: HashMap::new(),
        types: Types::default(),
        layouts: Vec::new(),
        budget: Budget::with_limit(steps),
        out: Output {
            types: String::new(),
            text: String::new(),
            limit: bytes,
        },
        temporaries: 0,
        bounds_checks,
        thread_bounds,
        skips_threads_outside: false,
        jump: Jump::default(),
        hoisted: BTreeSet::new(),
        pointers: HashMap::new(),
        in_continuing: false,
    };
    for line in header {
        translator.out.type_line(line)?;
    }
    translator.structs(&program.module, program.entry)?;
    translator.variables(&program.variables)?;
    let mut functions: Vec<u32> = resolution
        .order()
        .iter()
        .copied()
        .filter(|n| *n != program.entry && program.functions.binary_search(n).is_ok())
        .collect();
    for &number in functions.iter().chain([&program.entry]) {
        translator.resources(number)?;
    }
    for number in functions.drain(..) {
        translator.function(number)?;
    }
    let name = entry_name(dialect, validated.entry_point());
    translator.entry(program.entry, name, validated, &program.variables)?;
    let mut source = translator.out.types;
    source.push_str(&translator.out.text);
    Ok(__BackendThreadBoundedCudaC {
        source,
        entry_point: name.to_string(),
        skips_threads_outside: translator.skips_threads_outside,
    })
}

impl<'t> Translator<'t, '_> {
    /// 1 手を数える。
    pub(super) fn tick(&self, span: Span) -> Result<(), &'static str> {
        self.budget.tick(1, span).map_err(|_| TOO_MANY_STEPS)
    }

    /// 位置を持たない 1 手を数える。
    pub(super) fn step(&self) -> Result<(), &'static str> {
        self.tick(Span::new(0, 0))
    }

    pub(super) fn declaration(&self, number: u32) -> Option<&'t Declaration> {
        usize::try_from(number)
            .ok()
            .and_then(|i| self.unit.declarations.get(i))
    }

    fn function_declaration(&self, number: u32) -> Result<&'t FunctionDecl, &'static str> {
        match self.declaration(number) {
            Some(Declaration::Function(function)) => Ok(function),
            _ => Err(FAILED),
        }
    }

    /// 届く構造体を参照先が先の順に表へ入れ、値にできるものは型の宣言を出す。
    fn structs(&mut self, module: &CheckedModule, entry: u32) -> Result<(), &'static str> {
        let reached = reachable_declarations(module, entry);
        self.layouts = struct_layouts(
            self.checker,
            self.unit,
            self.source,
            self.resolution,
            self.evaluator,
            self.counts,
            &self.budget,
        )
        .map_err(layout_failed)?;
        for &number in self.resolution.order() {
            if reached.binary_search(&number).is_err() {
                continue;
            }
            if let Some(Declaration::Struct(decl)) = self.declaration(number) {
                self.structure(number, decl)?;
            }
        }
        Ok(())
    }

    fn structure(&mut self, number: u32, decl: &StructDecl) -> Result<(), &'static str> {
        self.tick(decl.span)?;
        let checker = self.checker;
        let members: Vec<&Type> = checker.struct_member_types(number).ok_or(FAILED)?.collect();
        let context = MemberContext {
            checker,
            source: self.source,
            evaluator: self.evaluator,
            counts: self.counts,
            budget: &self.budget,
        };
        let offsets =
            struct_offsets(context, decl, &members, &self.layouts).map_err(layout_failed)?;
        let mut names = HashMap::new();
        let mut emittable = true;
        let mut storable = true;
        for ((position, member), ty) in (0u32..).zip(&decl.members).zip(&members) {
            self.tick(member.span)?;
            let name = member.name.text(self.source).ok_or(FAILED)?;
            names.insert(name.to_string(), position);
            emittable &= self.emittable(ty);
            storable &= self.storable(ty);
        }
        let name = if emittable {
            let mut fields = Vec::new();
            let mut length = 0usize;
            for ty in &members {
                let field = self.type_name(ty)?;
                length = length.saturating_add(field.len());
                self.out.fits(length)?;
                fields.push(field);
            }
            Some(self.new_type(Shape::Members(&fields))?)
        } else {
            None
        };
        let mut leaves = members.iter().map(|m| self.single_leaf(m));
        let first = leaves.next().flatten();
        let leaf = first.filter(|kind| leaves.all(|l| l == Some(*kind)));
        let entry = StructEntry {
            members: members.into_iter().cloned().collect(),
            names,
            offsets,
            storable,
            name,
            leaf,
        };
        self.types.structs.insert(number, entry);
        Ok(())
    }

    /// `ty` の葉の型が 1 種類ならその型。
    pub(super) fn single_leaf(&self, ty: &Type) -> Option<Kind> {
        let mut current = ty;
        while let Type::Array { element, .. } = current {
            current = element;
        }
        match current {
            Type::Struct(n) => self.types.structs.get(n)?.leaf,
            _ => leaf_kind(current),
        }
    }

    /// 値にできる型か。
    fn emittable(&self, ty: &Type) -> bool {
        let mut current = ty;
        while let Type::Array {
            element,
            count: ArrayCount::Fixed(_),
        } = current
        {
            current = element;
        }
        match current {
            Type::Scalar(_) | Type::Vector { .. } => leaf_kind(current).is_some(),
            Type::Matrix { .. } => leaf_kind(current) == Some(Kind::F32),
            Type::Struct(n) => self.types.structs.get(n).is_some_and(|s| s.name.is_some()),
            _ => false,
        }
    }

    /// バッファに置ける型か。`bool` は含めない。
    fn storable(&self, ty: &Type) -> bool {
        let mut current = ty;
        while let Type::Array {
            element,
            count: ArrayCount::Fixed(_) | ArrayCount::Runtime,
        } = current
        {
            current = element;
        }
        match current {
            Type::Scalar(_) | Type::Vector { .. } => {
                leaf_kind(current).is_some_and(|k| k != Kind::Bool)
            }
            Type::Matrix { .. } => leaf_kind(current) == Some(Kind::F32),
            Type::Struct(n) => self.types.structs.get(n).is_some_and(|s| s.storable),
            _ => false,
        }
    }

    /// `struct T<n> { ... };` を出して名前を返す。
    fn new_type(&mut self, shape: Shape<'_>) -> Result<String, &'static str> {
        let number = self.types.count;
        self.types.count = number.checked_add(1).ok_or(FAILED)?;
        let name = format!("T{number}");
        let fields = match &shape {
            Shape::Members(types) => (0u32..)
                .zip(types.iter())
                .map(|(i, ty)| format!(" {ty} m{i};"))
                .collect(),
            Shape::Elements { element, count } => format!(" {element} e[{count}];"),
        };
        self.out
            .type_line(&format!("struct {name} {{{fields} }};"))?;
        if self.dialect.is_glsl() {
            self.zero_function(&name, &shape)?;
        }
        Ok(name)
    }

    /// 型の綴り。ベクトル・行列・配列の型は、最初に要ったときに宣言する。
    pub(super) fn type_name(&mut self, ty: &Type) -> Result<String, &'static str> {
        let mut counts = Vec::new();
        let mut current = ty;
        while let Type::Array {
            element,
            count: ArrayCount::Fixed(count),
        } = current
        {
            self.step()?;
            counts.push(*count);
            current = element;
        }
        let mut name = match current {
            Type::Scalar(_) => Kind::of(current)?.spelled(self.dialect).to_string(),
            Type::Vector { size, scalar } => {
                self.vector_name(Kind::of(&Type::Scalar(*scalar))?, size_len(*size))?
            }
            Type::Matrix {
                columns,
                rows,
                scalar: Scalar::Concrete(WgslScalar::F32),
            } => {
                let key = (size_len(*columns), size_len(*rows));
                if let Some(name) = self.types.matrices.get(&key) {
                    name.clone()
                } else {
                    let column = self.vector_name(Kind::F32, key.1)?;
                    let name = self.new_type(Shape::Members(&vec![column; key.0]))?;
                    self.types.matrices.insert(key, name.clone());
                    name
                }
            }
            Type::Struct(n) => self
                .types
                .structs
                .get(n)
                .and_then(|s| s.name.clone())
                .ok_or(UNSUPPORTED_TYPE)?,
            _ => return Err(UNSUPPORTED_TYPE),
        };
        for count in counts.into_iter().rev() {
            self.step()?;
            let key = (name, count);
            name = match self.types.arrays.get(&key) {
                Some(known) => known.clone(),
                None => {
                    let new = self.new_type(Shape::Elements {
                        element: &key.0,
                        count,
                    })?;
                    self.types.arrays.insert(key, new.clone());
                    new
                }
            };
        }
        Ok(name)
    }

    fn vector_name(&mut self, kind: Kind, size: usize) -> Result<String, &'static str> {
        let spelled = kind.spelled(self.dialect);
        let key = (spelled, size);
        if let Some(name) = self.types.vectors.get(&key) {
            return Ok(name.clone());
        }
        let name = self.new_type(Shape::Members(&vec![spelled.to_string(); size]))?;
        self.types.vectors.insert(key, name.clone());
        Ok(name)
    }

    /// 届く `var` を `@group(0)` の storage と `var<private>` に分けて表を作る。
    fn variables(&mut self, declarations: &[u32]) -> Result<(), &'static str> {
        for &number in declarations {
            let Some(Declaration::Variable(variable)) = self.declaration(number) else {
                return Err(FAILED);
            };
            self.tick(variable.span)?;
            let checker = self.checker;
            let Some(Type::Reference { space, store }) =
                checker.module_value(number).map(|t| &t.ty)
            else {
                return Err(UNSUPPORTED_VARIABLE);
            };
            match space {
                AddressSpace::Private => {
                    let name = self.type_name(store)?;
                    self.privates.insert(number, ((**store).clone(), name));
                }
                AddressSpace::Storage(_) if self.storable(store) => {
                    let key = variable_binding(checker, self.evaluator, variable, self.source)
                        .map_err(failed)?;
                    let Some((0, binding)) = key else {
                        return Err(UNSUPPORTED_VARIABLE);
                    };
                    let ty = (**store).clone();
                    self.buffers.insert(number, Buffer { binding, ty });
                }
                _ => return Err(UNSUPPORTED_VARIABLE),
            }
        }
        Ok(())
    }

    /// 関数 `number` が使う資源。呼ぶ関数の分は先に求めてある。
    fn resources(&mut self, number: u32) -> Result<(), &'static str> {
        let mut found = Resources::default();
        for &reference in self.resolution.references(number) {
            if let Some(buffer) = self.buffers.get(&reference) {
                self.step()?;
                found.buffers.insert(buffer.binding);
            } else if self.privates.contains_key(&reference) {
                self.step()?;
                found.privates.insert(reference);
            } else if let Some(callee) = self.resources.get(&reference) {
                for &binding in &callee.buffers {
                    self.step()?;
                    found.buffers.insert(binding);
                }
                for &private in &callee.privates {
                    self.step()?;
                    found.privates.insert(private);
                }
            }
        }
        self.resources.insert(number, found);
        Ok(())
    }

    /// 関数 `number` の資源を、宣言の仮引数と呼び出しの引数の組の並びで返す。
    pub(super) fn resource_list(&self, number: u32) -> Result<Vec<(String, String)>, &'static str> {
        let used = self.resources.get(&number).ok_or(FAILED)?;
        let mut list = Vec::new();
        // ポインタの無い言語は、バッファと長さを大域の名前で使う。
        if let Some(bytes) = self.dialect.bytes() {
            for b in &used.buffers {
                list.push((format!("{bytes} b{b}"), format!("b{b}")));
            }
            for b in &used.buffers {
                list.push((format!("{} n{b}", self.dialect.wide()), format!("n{b}")));
            }
        }
        for p in &used.privates {
            let (_, ty) = self.privates.get(p).ok_or(FAILED)?;
            list.push((
                format!("{} p{p}", self.dialect.reference(ty)),
                format!("p{p}"),
            ));
        }
        Ok(list)
    }

    /// 利用者の関数 1 つ。
    fn function(&mut self, number: u32) -> Result<(), &'static str> {
        let function = self.function_declaration(number)?;
        self.tick(function.span)?;
        let checker = self.checker;
        self.locals = local_types(checker, self.unit, self.resolution, number).map_err(failed)?;
        self.returns = checker.function_return(number).ok_or(FAILED)?;
        self.hoisted.clear();
        self.pointers.clear();
        let result = match self.returns.clone() {
            Some(ty) => self.type_name(&ty)?,
            None => "void".to_string(),
        };
        let mut parameters: Vec<String> = self
            .resource_list(number)?
            .into_iter()
            .map(|(declared, _)| declared)
            .collect();
        let types = checker.function_params(number).ok_or(FAILED)?;
        for (parameter, ty) in function.parameters.iter().zip(types) {
            self.tick(parameter.span)?;
            let local = self
                .resolution
                .declared_local(&parameter.name)
                .ok_or(FAILED)?;
            let ty = self.type_name(ty)?;
            parameters.push(format!("{}{ty} v{local}", self.dialect.constant()));
        }
        self.out.line(&format!(
            "{}{result} f{number}({}) {{",
            self.dialect.function(),
            parameters.join(", ")
        ))?;
        self.statements(&function.body.statements)?;
        // 本体の終わりに達しても値を返すように、最後が `return` でなければ 0 を返す。
        let last = function.body.statements.last().map(|s| &s.kind);
        if let Some(ty) = &self.returns
            && !matches!(last, Some(StatementKind::Return(_)))
        {
            let value = zero(self.dialect, ty, &result);
            self.out.line(&format!("  return {value};"))?;
        }
        self.out.line("}")
    }

    /// 入口の関数。`var<private>` は宣言の順に先頭で初期値を入れる。総数の外のスレッドが戻る文は、その前に置く。
    fn entry(
        &mut self,
        number: u32,
        name: &str,
        validated: &ValidatedCompute,
        variables: &[u32],
    ) -> Result<(), &'static str> {
        let function = self.function_declaration(number)?;
        self.locals =
            local_types(self.checker, self.unit, self.resolution, number).map_err(failed)?;
        self.returns = None;
        self.hoisted.clear();
        self.pointers.clear();
        self.inputs(function)?;
        self.signature(name, validated)?;
        self.return_outside_threads()?;
        for &variable in variables {
            self.private(variable)?;
        }
        self.statements(&function.body.statements)?;
        self.out.line("}")
    }

    /// `thread_bounds` のとき、番号が総数の外のスレッドが戻る文を書く。積と和は 64 ビットで計算する。
    fn return_outside_threads(&mut self) -> Result<(), &'static str> {
        if !self.thread_bounds {
            return Ok(());
        }
        let wide = self.dialect.wide();
        let outside = [('x', 0), ('y', 1), ('z', 2)]
            .map(|(a, g)| format!("({wide})blockIdx.{a} * blockDim.{a} + threadIdx.{a} >= g{g}"));
        self.out
            .line(&format!("  if ({}) return;", outside.join(" || ")))?;
        self.skips_threads_outside = true;
        Ok(())
    }

    fn private(&mut self, number: u32) -> Result<(), &'static str> {
        let Some((ty, spelled)) = self.privates.get(&number).cloned() else {
            return Ok(());
        };
        let Some(Declaration::Variable(variable)) = self.declaration(number) else {
            return Err(FAILED);
        };
        let text = match &variable.initializer {
            Some(initializer) => self.value(initializer, &ty)?.text,
            None => zero(self.dialect, &ty, &spelled),
        };
        self.out.line(&format!("  {spelled} p{number} = {text};"))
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

    /// 入口の宣言の行。CUDA C の仮引数はポインタ `b<番号>` の列と長さ `n<番号>` の列。`thread_bounds` なら軸ごとの総数 `g<軸>` が続く。
    fn signature(&mut self, name: &str, validated: &ValidatedCompute) -> Result<(), &'static str> {
        match self.dialect {
            Dialect::CudaC => {}
            Dialect::Msl => return self.msl_signature(name, validated),
            // バッファ・長さ・組み込み値は大域の名前なので、仮引数は無い。
            Dialect::Glsl { .. } => return self.out.line(&format!("void {name}() {{")),
        }
        let buffers = validated.storage_buffers();
        let bytes = self.dialect.bytes().ok_or(FAILED)?;
        let pointers = buffers
            .iter()
            .map(|b| format!("{bytes} b{}", b.binding.binding));
        let lengths = buffers
            .iter()
            .map(|b| format!("{} n{}", self.dialect.wide(), b.binding.binding));
        let axes = if self.thread_bounds { 0..3 } else { 0..0 };
        let totals = axes.map(|g| format!("{} g{g}", self.dialect.wide()));
        let parameters: Vec<String> = pointers.chain(lengths).chain(totals).collect();
        self.out.line(&format!(
            "extern \"C\" __global__ void {name}({}) {{",
            parameters.join(", ")
        ))
    }

    fn statements(&mut self, statements: &[Statement]) -> Result<(), &'static str> {
        for statement in statements {
            self.statement(statement)?;
        }
        Ok(())
    }

    /// 本体の文 1 つ。入れ子の深さだけ再帰するので、ここには振り分けだけを置く。
    fn statement(&mut self, statement: &Statement) -> Result<(), &'static str> {
        self.tick(statement.span)?;
        match &statement.kind {
            StatementKind::If(s) => self.if_statement(s),
            StatementKind::Switch(s) => self.switch_statement(s),
            StatementKind::Loop(s) => self.loop_statement(s),
            StatementKind::For(s) => self.for_statement(s),
            StatementKind::While(s) => self.while_statement(s),
            _ => self.simple_statement(statement),
        }
    }

    /// 入れ子を作らない文。ここに無い文は断る。
    #[inline(never)]
    fn simple_statement(&mut self, statement: &Statement) -> Result<(), &'static str> {
        match &statement.kind {
            StatementKind::Let(d) => {
                let (local, ty) = self.declared(&d.name)?;
                if let Type::Pointer { store, .. } = &ty
                    && !self.in_continuing
                {
                    return self.pointer_let(local, store, &d.initializer);
                }
                let spelled = self.type_name(&ty)?;
                let value = self.value(&d.initializer, &ty)?.text;
                if self.hoisted.contains(&local) {
                    self.out.line(&format!("  v{local} = {value};"))
                } else {
                    let constant = self.dialect.constant();
                    self.out
                        .line(&format!("  {constant}{spelled} v{local} = {value};"))
                }
            }
            StatementKind::Variable(d) => {
                let (local, ty) = self.declared(&d.name)?;
                let spelled = self.type_name(&ty)?;
                let hoisted = self.hoisted.contains(&local);
                let text = match &d.initializer {
                    Some(initializer) => self.value(initializer, &ty)?.text,
                    // 代入では、まとまりの 0 に型の名前が要る。
                    None if hoisted && Kind::of(&ty).is_err() => self.dialect.empty_value(&spelled),
                    None => zero(self.dialect, &ty, &spelled),
                };
                if hoisted {
                    self.out.line(&format!("  v{local} = {text};"))
                } else {
                    self.out.line(&format!("  {spelled} v{local} = {text};"))
                }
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
            StatementKind::Increment(target) => self.step_by_one(target, BinaryOperator::Add),
            StatementKind::Decrement(target) => self.step_by_one(target, BinaryOperator::Subtract),
            StatementKind::Call(call) => self.call_statement(call),
            StatementKind::Return(Some(expression)) => self.return_value(expression),
            StatementKind::Return(None) => self.out.line("  return;"),
            StatementKind::Break => self.break_statement(),
            StatementKind::Continue => self.continue_statement(),
            _ => Err(UNSUPPORTED_STATEMENT),
        }
    }

    /// 条件の式を書き、値の字句を返す。
    fn condition(&mut self, expression: &Expression) -> Result<String, &'static str> {
        let ty = Type::Scalar(Scalar::Concrete(WgslScalar::Bool));
        Ok(self.value(expression, &ty)?.text)
    }

    fn break_when(&mut self, condition: &str) -> Result<(), &'static str> {
        self.out.line(&format!("  if ({condition}) {{"))?;
        self.out.line("  break;")?;
        self.out.line("  }")
    }

    /// `if (c) { ... }`。
    fn guarded_block(&mut self, condition: &str, block: &Block) -> Result<(), &'static str> {
        self.out.line(&format!("  if ({condition}) {{"))?;
        self.statements(&block.statements)?;
        self.out.line("  }")
    }

    /// `else if` は入れ子にせず、前の条件が全部偽かを持つ変数で並べる。
    #[inline(never)]
    fn if_statement(&mut self, s: &IfStatement) -> Result<(), &'static str> {
        let first = self.condition(&s.condition)?;
        if s.else_ifs.is_empty() {
            self.out.line(&format!("  if ({first}) {{"))?;
            self.statements(&s.body.statements)?;
            if let Some(otherwise) = &s.otherwise {
                self.out.line("  } else {")?;
                self.statements(&otherwise.statements)?;
            }
            return self.out.line("  }");
        }
        let pending = self.temporary()?;
        self.out.line(&format!("  bool {pending} = !{first};"))?;
        self.guarded_block(&first, &s.body)?;
        for clause in &s.else_ifs {
            self.tick(clause.condition.span)?;
            self.out.line(&format!("  if ({pending}) {{"))?;
            let condition = self.condition(&clause.condition)?;
            self.out.line(&format!("  {pending} = !{condition};"))?;
            self.guarded_block(&condition, &clause.body)?;
            self.out.line("  }")?;
        }
        match &s.otherwise {
            Some(otherwise) => self.guarded_block(&pending, otherwise),
            None => Ok(()),
        }
    }

    /// 選択子と `case` の共通の型。`i32` か `u32` だけを受ける。
    #[inline(never)]
    fn selector_type(&mut self, s: &SwitchStatement) -> Result<Type, &'static str> {
        let mut common = self.value_type(&s.selector)?;
        for clause in &s.clauses {
            for selector in &clause.selectors {
                if let CaseSelector::Expression(e) = selector {
                    self.tick(e.span)?;
                    let ty = self.value_type(e)?;
                    common = common.combine(&ty).ok_or(UNSUPPORTED_TYPE)?;
                }
            }
        }
        let common = common.concretize();
        match Kind::of(&common)? {
            Kind::I32 | Kind::U32 => Ok(common),
            _ => Err(UNSUPPORTED_TYPE),
        }
    }

    /// 節は波括弧で囲んで `break;` で閉じ、次の節へ落とさない。
    #[inline(never)]
    fn switch_statement(&mut self, s: &SwitchStatement) -> Result<(), &'static str> {
        let ty = self.selector_type(s)?;
        let selector = self.value(&s.selector, &ty)?.text;
        self.out.line(&format!("  switch ({selector}) {{"))?;
        let inner = Jump {
            mark: self.jump.mark.clone(),
            in_switch: true,
            continued: false,
        };
        let outer = std::mem::replace(&mut self.jump, inner);
        for clause in &s.clauses {
            self.tick(clause.span)?;
            for selector in &clause.selectors {
                match selector {
                    CaseSelector::Default(at) => {
                        self.tick(*at)?;
                        self.out.line("  default:")?;
                    }
                    CaseSelector::Expression(e) => {
                        let value = self.value(e, &ty)?.text;
                        self.out.line(&format!("  case {value}:"))?;
                    }
                }
            }
            self.out.line("  {")?;
            self.statements(&clause.body.statements)?;
            self.out.line("  break;")?;
            self.out.line("  }")?;
        }
        self.out.line("  }")?;
        let inner = std::mem::replace(&mut self.jump, outer);
        if inner.continued {
            let mark = inner.mark.ok_or(FAILED)?;
            self.break_when(&format!("{mark} == 2u"))?;
            // 外も `switch` なら、その直後でも同じ印を見る。
            self.jump.continued = true;
        }
        Ok(())
    }

    fn break_statement(&mut self) -> Result<(), &'static str> {
        if !self.jump.in_switch {
            let mark = self.jump.mark.as_ref().ok_or(FAILED)?;
            self.out.line(&format!("  {mark} = 1u;"))?;
        }
        self.out.line("  break;")
    }

    fn continue_statement(&mut self) -> Result<(), &'static str> {
        let mark = self.jump.mark.as_ref().ok_or(FAILED)?;
        if self.jump.in_switch {
            self.out.line(&format!("  {mark} = 2u;"))?;
            self.jump.continued = true;
        }
        self.out.line("  break;")
    }

    #[inline(never)]
    fn loop_statement(&mut self, s: &LoopStatement) -> Result<(), &'static str> {
        let continuing = s.continuing.as_deref();
        self.repeat(&Repeat {
            condition: None,
            body: &s.body,
            continuing: continuing.map(|c| &c.body),
            update: None,
            break_if: continuing.and_then(|c| c.break_if.as_ref()),
        })
    }

    #[inline(never)]
    fn for_statement(&mut self, s: &ForStatement) -> Result<(), &'static str> {
        if let Some(initializer) = &s.initializer {
            self.statement(initializer)?;
        }
        self.repeat(&Repeat {
            condition: s.condition.as_ref(),
            body: &s.body,
            continuing: None,
            update: s.update.as_deref(),
            break_if: None,
        })
    }

    #[inline(never)]
    fn while_statement(&mut self, s: &WhileStatement) -> Result<(), &'static str> {
        self.repeat(&Repeat {
            condition: Some(&s.condition),
            body: &s.body,
            continuing: None,
            update: None,
            break_if: None,
        })
    }

    /// 繰り返しを出すのはここだけ。指定によらず、残りの回数が 0 になれば抜ける。
    ///
    /// 本体は `do { } while (false)` に入れ、そこを抜けた後に `continuing`・更新を置く。
    #[inline(never)]
    fn repeat(&mut self, parts: &Repeat<'_>) -> Result<(), &'static str> {
        let remaining = self.temporary()?;
        for line in self.dialect.counter_start(&remaining) {
            self.out.line(&format!("  {line}"))?;
        }
        self.out.line("  while (true) {")?;
        self.break_when(&self.dialect.counter_ended(&remaining))?;
        for line in self.dialect.counter_step(&remaining) {
            self.out.line(&format!("  {line}"))?;
        }
        if let Some(condition) = parts.condition {
            let condition = self.condition(condition)?;
            self.break_when(&format!("!{condition}"))?;
        }
        let mark = self.temporary()?;
        let unsigned = self.dialect.unsigned();
        self.out.line(&format!("  {unsigned} {mark} = 0u;"))?;
        let outer_continuing = self.in_continuing;
        self.in_continuing |= parts.continuing.is_some();
        if parts.continuing.is_some() {
            self.hoist(&parts.body.statements)?;
        }
        self.out.line("  do {")?;
        let inner = Jump {
            mark: Some(mark.clone()),
            in_switch: false,
            continued: false,
        };
        let outer = std::mem::replace(&mut self.jump, inner);
        self.statements(&parts.body.statements)?;
        self.jump = Jump::default();
        self.out.line("  } while (false);")?;
        self.break_when(&format!("{mark} == 1u"))?;
        if let Some(continuing) = parts.continuing {
            self.statements(&continuing.statements)?;
        }
        if let Some(update) = parts.update {
            self.statement(update)?;
        }
        if let Some(condition) = parts.break_if {
            let condition = self.condition(condition)?;
            self.break_when(&condition)?;
        }
        self.jump = outer;
        self.in_continuing = outer_continuing;
        self.out.line("  }")
    }

    /// `continuing` は本体の直下の `let`・`var` を読めるので、`do` の外で 0 にして宣言する。
    /// `continue` が宣言を飛び越えても、読み出す値が決まる。
    #[inline(never)]
    fn hoist(&mut self, statements: &[Statement]) -> Result<(), &'static str> {
        for statement in statements {
            let name = match &statement.kind {
                StatementKind::Let(d) => &d.name,
                StatementKind::Variable(d) => &d.name,
                _ => continue,
            };
            self.tick(statement.span)?;
            let (local, ty) = self.declared(name)?;
            let spelled = self.type_name(&ty)?;
            let value = zero(self.dialect, &ty, &spelled);
            self.out.line(&format!("  {spelled} v{local} = {value};"))?;
            self.hoisted.insert(local);
        }
        Ok(())
    }
}

/// スカラー・ベクトル・行列の葉の型。出せない型は `None`。
fn leaf_kind(ty: &Type) -> Option<Kind> {
    Kind::of(&Type::Scalar(ty.leaf_scalar()?)).ok()
}

/// 初期値の無い `var` の字句。`spelled` は `ty` の出力の型の名前。
pub(super) fn zero(dialect: Dialect, ty: &Type, spelled: &str) -> String {
    match Kind::of(ty) {
        Ok(kind) => kind.zero(dialect),
        Err(_) => dialect.empty(spelled),
    }
}
