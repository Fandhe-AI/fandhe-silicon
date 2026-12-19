//! 数値の組み込み関数（数学・整数とビット・pack と unpack・`select`・`all`・`any`・`bitcast`）の型づけ（TASK-1618）。
//!
//! 語の綴りから [`NumericBuiltin`] を引き、引数の型の組から使う形（引数ごとの変換先の型と結果の型）を選ぶ。
//! 候補は一般的な順に並べ、前の引数から順に絞り込み、最初に残ったものを選ぶ。
//! 受理の判定の関数・`enable`・能力を見ない。入力の文字列を保持せず、panic しない。
//! 本番の経路からはまだ呼ばれていない（配線は後の段）。受理表は型づけの部品で、解析の結果には反映されない。

use super::WgslScalar;
use super::types::{NamedType, Scalar, Type, VectorSize};

/// 候補の並べ方に使うスカラーの順。
const GENERAL_ORDER: [Scalar; 12] = [
    Scalar::AbstractInt,
    Scalar::AbstractFloat,
    Scalar::Concrete(WgslScalar::I32),
    Scalar::Concrete(WgslScalar::I16),
    Scalar::Concrete(WgslScalar::I64),
    Scalar::Concrete(WgslScalar::U32),
    Scalar::Concrete(WgslScalar::U16),
    Scalar::Concrete(WgslScalar::U64),
    Scalar::Concrete(WgslScalar::F32),
    Scalar::Concrete(WgslScalar::F16),
    Scalar::Concrete(WgslScalar::F64),
    Scalar::Concrete(WgslScalar::Bool),
];

const SIZES: [VectorSize; 3] = [VectorSize::Two, VectorSize::Three, VectorSize::Four];

/// 引数が取れる形。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Form {
    Scalar,
    Vec(VectorSize),
    Mat(VectorSize, VectorSize),
}

impl Form {
    /// 要素の型 `scalar` でこの形の型を作る。
    fn make(self, scalar: Scalar) -> Type {
        match self {
            Form::Scalar => Type::Scalar(scalar),
            Form::Vec(size) => Type::Vector { size, scalar },
            Form::Mat(columns, rows) => Type::Matrix {
                columns,
                rows,
                scalar,
            },
        }
    }
}

/// 一様な語が受ける形の範囲。
#[derive(Debug, Clone, Copy)]
enum Forms {
    /// スカラーと 2〜4 のベクトル。
    ScalarOrVec,
    /// 2〜4 のベクトル。
    Vec,
    /// 要素数が決まったベクトル。
    VecOf(VectorSize),
    /// スカラーだけ。
    Scalar,
    /// 正方行列。
    SquareMat,
}

impl Forms {
    fn list(self) -> Vec<Form> {
        match self {
            Forms::ScalarOrVec => scalar_or_vec(),
            Forms::Vec => SIZES.iter().map(|s| Form::Vec(*s)).collect(),
            Forms::VecOf(size) => vec![Form::Vec(size)],
            Forms::Scalar => vec![Form::Scalar],
            Forms::SquareMat => SIZES.iter().map(|s| Form::Mat(*s, *s)).collect(),
        }
    }
}

fn scalar_or_vec() -> Vec<Form> {
    let mut forms = vec![Form::Scalar];
    forms.extend(SIZES.iter().map(|s| Form::Vec(*s)));
    forms
}

/// 一様な語の要素の型の集合。
#[derive(Debug, Clone, Copy)]
enum Set {
    /// 抽象を含む全部の数値。
    Num,
    /// 抽象の浮動小数と具体の浮動小数。
    Flt,
    /// 抽象を含む符号付き整数と浮動小数（符号なしを除く）。
    Signed,
    /// 具体の整数。
    ConcreteInt,
    /// 1 つだけ。
    One(WgslScalar),
}

impl Set {
    /// 一般的な順に並べた要素の型。`all_constant` が偽なら抽象を除く。
    fn members(self, all_constant: bool) -> Vec<Scalar> {
        GENERAL_ORDER
            .iter()
            .copied()
            .filter(|s| all_constant || !s.is_abstract())
            .filter(|s| self.contains(*s))
            .collect()
    }

    fn contains(self, scalar: Scalar) -> bool {
        let Scalar::Concrete(w) = scalar else {
            return matches!(self, Set::Num | Set::Signed)
                || (matches!(self, Set::Flt) && scalar == Scalar::AbstractFloat);
        };
        match self {
            Set::Num => w != WgslScalar::Bool,
            Set::Flt => is_float(w),
            Set::ConcreteInt => is_int(w),
            Set::Signed => is_float(w) || kind_width(w).0 == Kind::Signed,
            Set::One(one) => one == w,
        }
    }
}

fn is_float(w: WgslScalar) -> bool {
    matches!(w, WgslScalar::F16 | WgslScalar::F32 | WgslScalar::F64)
}

fn is_int(w: WgslScalar) -> bool {
    matches!(
        w,
        WgslScalar::I16
            | WgslScalar::U16
            | WgslScalar::I32
            | WgslScalar::U32
            | WgslScalar::I64
            | WgslScalar::U64
    )
}

/// 一様な語の結果の型。
#[derive(Debug, Clone, Copy)]
enum Res {
    /// 引数と同じ型。
    Same,
    /// 引数の要素の型のスカラー。
    Element,
    /// 固定のスカラー。
    Scalar(WgslScalar),
    /// 固定のベクトル。
    Vec(VectorSize, WgslScalar),
    /// `modf` の結果の型。
    Modf,
    /// `frexp` の結果の型。
    Frexp,
}

/// 引数が全部同じ形・同じ要素の型に揃う語の規則。
#[derive(Debug, Clone, Copy)]
struct Uniform {
    arity: usize,
    forms: Forms,
    set: Set,
    result: Res,
}

#[derive(Debug, Clone, Copy)]
enum Rule {
    Uniform(Uniform),
    Ldexp,
    Refract,
    Mix,
    Transpose,
    ExtractBits,
    InsertBits,
    AllAny,
    Select,
    Bitcast,
}

const fn u(arity: usize, forms: Forms, set: Set, result: Res) -> Rule {
    Rule::Uniform(Uniform {
        arity,
        forms,
        set,
        result,
    })
}

const NUM1: Rule = u(1, Forms::ScalarOrVec, Set::Num, Res::Same);
const NUM2: Rule = u(2, Forms::ScalarOrVec, Set::Num, Res::Same);
const NUM3: Rule = u(3, Forms::ScalarOrVec, Set::Num, Res::Same);
const FLT1: Rule = u(1, Forms::ScalarOrVec, Set::Flt, Res::Same);
const FLT2: Rule = u(2, Forms::ScalarOrVec, Set::Flt, Res::Same);
const FLT3: Rule = u(3, Forms::ScalarOrVec, Set::Flt, Res::Same);
/// 具体の整数の scalar・vector を 1 つ受け、結果は引数と同じ型 T。
/// `firstTrailingBit`・`firstLeadingBit` も同じで、i32 引数なら i32、u32 引数なら u32 を返す（常に i32 ではない）。
const INT1: Rule = u(1, Forms::ScalarOrVec, Set::ConcreteInt, Res::Same);
const F32: WgslScalar = WgslScalar::F32;
const I32: WgslScalar = WgslScalar::I32;
const U32: WgslScalar = WgslScalar::U32;
const PACK_V4_F32: Rule = u(
    1,
    Forms::VecOf(VectorSize::Four),
    Set::One(F32),
    Res::Scalar(U32),
);
const PACK_V2_F32: Rule = u(
    1,
    Forms::VecOf(VectorSize::Two),
    Set::One(F32),
    Res::Scalar(U32),
);
const PACK_V4_I32: Rule = u(
    1,
    Forms::VecOf(VectorSize::Four),
    Set::One(I32),
    Res::Scalar(U32),
);
const PACK_V4_U32: Rule = u(
    1,
    Forms::VecOf(VectorSize::Four),
    Set::One(U32),
    Res::Scalar(U32),
);
const UNPACK_V4_F32: Rule = u(
    1,
    Forms::Scalar,
    Set::One(U32),
    Res::Vec(VectorSize::Four, F32),
);
const UNPACK_V2_F32: Rule = u(
    1,
    Forms::Scalar,
    Set::One(U32),
    Res::Vec(VectorSize::Two, F32),
);

/// 数値の語の表。
const WORDS: &[(&str, Rule)] = &[
    ("abs", NUM1),
    ("sign", u(1, Forms::ScalarOrVec, Set::Signed, Res::Same)),
    ("min", NUM2),
    ("max", NUM2),
    ("clamp", NUM3),
    ("sin", FLT1),
    ("cos", FLT1),
    ("tan", FLT1),
    ("asin", FLT1),
    ("acos", FLT1),
    ("atan", FLT1),
    ("sinh", FLT1),
    ("cosh", FLT1),
    ("tanh", FLT1),
    ("asinh", FLT1),
    ("acosh", FLT1),
    ("atanh", FLT1),
    ("saturate", FLT1),
    ("radians", FLT1),
    ("degrees", FLT1),
    ("ceil", FLT1),
    ("floor", FLT1),
    ("round", FLT1),
    ("fract", FLT1),
    ("trunc", FLT1),
    ("exp", FLT1),
    ("exp2", FLT1),
    ("log", FLT1),
    ("log2", FLT1),
    ("sqrt", FLT1),
    ("inverseSqrt", FLT1),
    ("atan2", FLT2),
    ("pow", FLT2),
    ("step", FLT2),
    ("fma", FLT3),
    ("smoothstep", FLT3),
    ("countTrailingZeros", INT1),
    ("countLeadingZeros", INT1),
    ("countOneBits", INT1),
    ("reverseBits", INT1),
    ("firstTrailingBit", INT1),
    ("firstLeadingBit", INT1),
    ("pack4x8snorm", PACK_V4_F32),
    ("pack4x8unorm", PACK_V4_F32),
    ("pack2x16snorm", PACK_V2_F32),
    ("pack2x16unorm", PACK_V2_F32),
    ("pack2x16float", PACK_V2_F32),
    ("pack4xI8", PACK_V4_I32),
    ("pack4xI8Clamp", PACK_V4_I32),
    ("pack4xU8", PACK_V4_U32),
    ("pack4xU8Clamp", PACK_V4_U32),
    ("unpack4x8snorm", UNPACK_V4_F32),
    ("unpack4x8unorm", UNPACK_V4_F32),
    ("unpack2x16snorm", UNPACK_V2_F32),
    ("unpack2x16unorm", UNPACK_V2_F32),
    ("unpack2x16float", UNPACK_V2_F32),
    (
        "unpack4xI8",
        u(
            1,
            Forms::Scalar,
            Set::One(U32),
            Res::Vec(VectorSize::Four, I32),
        ),
    ),
    (
        "unpack4xU8",
        u(
            1,
            Forms::Scalar,
            Set::One(U32),
            Res::Vec(VectorSize::Four, U32),
        ),
    ),
    (
        "dot4I8Packed",
        u(2, Forms::Scalar, Set::One(U32), Res::Scalar(I32)),
    ),
    (
        "dot4U8Packed",
        u(2, Forms::Scalar, Set::One(U32), Res::Scalar(U32)),
    ),
    ("dot", u(2, Forms::Vec, Set::Num, Res::Element)),
    (
        "cross",
        u(2, Forms::VecOf(VectorSize::Three), Set::Flt, Res::Same),
    ),
    // length・distance は WGSL でスカラーも受理する（結果は要素の型）。
    ("length", u(1, Forms::ScalarOrVec, Set::Flt, Res::Element)),
    ("distance", u(2, Forms::ScalarOrVec, Set::Flt, Res::Element)),
    ("normalize", u(1, Forms::Vec, Set::Flt, Res::Same)),
    ("faceForward", u(3, Forms::Vec, Set::Flt, Res::Same)),
    ("reflect", u(2, Forms::Vec, Set::Flt, Res::Same)),
    (
        "determinant",
        u(1, Forms::SquareMat, Set::Flt, Res::Element),
    ),
    (
        "quantizeToF16",
        u(1, Forms::ScalarOrVec, Set::One(F32), Res::Same),
    ),
    // `modf`・`frexp` は具体の浮動小数だけを受ける。抽象の浮動小数の引数は
    // f32 に具体化した版（`fract`・`whole` は f32、`exp` は i32）に解決される。
    ("modf", u(1, Forms::ScalarOrVec, Set::Flt, Res::Modf)),
    ("frexp", u(1, Forms::ScalarOrVec, Set::Flt, Res::Frexp)),
    ("ldexp", Rule::Ldexp),
    ("refract", Rule::Refract),
    ("mix", Rule::Mix),
    ("transpose", Rule::Transpose),
    ("extractBits", Rule::ExtractBits),
    ("insertBits", Rule::InsertBits),
    ("all", Rule::AllAny),
    ("any", Rule::AllAny),
    ("select", Rule::Select),
    ("bitcast", Rule::Bitcast),
];

/// 数値の組み込み関数の語。
#[derive(Debug, Clone, Copy)]
pub(crate) struct NumericBuiltin(Rule);

/// 綴りから語を引く。大文字と小文字を区別し、数値の語でなければ `None`。
pub(crate) fn numeric_builtin(name: &str) -> Option<NumericBuiltin> {
    WORDS
        .iter()
        .find(|(word, _)| *word == name)
        .map(|(_, rule)| NumericBuiltin(*rule))
}

/// 選んだ形。
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct BuiltinOverload {
    /// 引数ごとの変換先の型。引数と同じ数。
    pub(crate) parameters: Vec<Type>,
    /// 結果の型。
    pub(crate) result: Type,
}

/// 型づけの誤りの種類。位置は呼び手が付ける。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum BuiltinTypeError {
    /// 引数の数が違う。
    ArgumentCount,
    /// 候補が尽きた最初の引数。
    ArgumentType { index: usize },
    /// 型の引数が要る語に無い。
    MissingTemplate,
    /// 型の引数を取らない語にある。
    UnexpectedTemplate,
}

impl BuiltinTypeError {
    /// 固定の英語の句。入力の断片を含めない。
    pub(crate) fn message(self) -> &'static str {
        match self {
            BuiltinTypeError::ArgumentCount => "wrong number of arguments for builtin function",
            BuiltinTypeError::ArgumentType { .. } => {
                "argument type is not accepted by builtin function"
            }
            BuiltinTypeError::MissingTemplate => "builtin function requires a template type",
            BuiltinTypeError::UnexpectedTemplate => {
                "builtin function does not take template arguments"
            }
        }
    }
}

fn overload(parameters: Vec<Type>, result: Type) -> BuiltinOverload {
    BuiltinOverload { parameters, result }
}

fn concrete(w: WgslScalar) -> Scalar {
    Scalar::Concrete(w)
}

impl NumericBuiltin {
    /// 引数の型の組から使う形を選ぶ。
    ///
    /// `template` は `<...>` の型（`bitcast` だけが取る）、`args` は参照を読み出した後の引数の型。
    /// `all_constant` が偽なら、抽象の型の候補を除く。
    pub(crate) fn resolve(
        self,
        template: Option<&Type>,
        args: &[Type],
        all_constant: bool,
    ) -> Result<BuiltinOverload, BuiltinTypeError> {
        let is_bitcast = matches!(self.0, Rule::Bitcast);
        match (is_bitcast, template) {
            (true, None) => return Err(BuiltinTypeError::MissingTemplate),
            (false, Some(_)) => return Err(BuiltinTypeError::UnexpectedTemplate),
            _ => {}
        }
        if args.len() != self.arity() {
            return Err(BuiltinTypeError::ArgumentCount);
        }
        match self.0 {
            Rule::Select => select(args, all_constant),
            Rule::Bitcast => {
                template.map_or(Err(BuiltinTypeError::MissingTemplate), |t| bitcast(t, args))
            }
            rule => narrow(candidates(rule, all_constant), args),
        }
    }

    fn arity(self) -> usize {
        match self.0 {
            Rule::Uniform(rule) => rule.arity,
            Rule::Ldexp => 2,
            Rule::Refract | Rule::Mix | Rule::ExtractBits | Rule::Select => 3,
            Rule::AllAny | Rule::Transpose | Rule::Bitcast => 1,
            Rule::InsertBits => 4,
        }
    }
}

/// 前の引数から順に候補を絞り、最初に残ったものを返す。
fn narrow(
    mut cands: Vec<BuiltinOverload>,
    args: &[Type],
) -> Result<BuiltinOverload, BuiltinTypeError> {
    for (index, arg) in args.iter().enumerate() {
        cands.retain(|c| c.parameters.get(index).is_some_and(|p| arg.converts_to(p)));
        if cands.is_empty() {
            return Err(BuiltinTypeError::ArgumentType { index });
        }
    }
    cands
        .into_iter()
        .next()
        .ok_or(BuiltinTypeError::ArgumentType { index: 0 })
}

/// `select` 以外・`bitcast` 以外の語の候補を一般的な順に並べる。
fn candidates(rule: Rule, all_constant: bool) -> Vec<BuiltinOverload> {
    let u32_ty = Type::Scalar(concrete(U32));
    let mut out = Vec::new();
    match rule {
        Rule::Uniform(uniform) => {
            for s in uniform.set.members(all_constant) {
                // `modf`・`frexp` に抽象の版は無い（抽象の引数は f32 の版に収まる）。
                if s.is_abstract() && matches!(uniform.result, Res::Modf | Res::Frexp) {
                    continue;
                }
                for form in uniform.forms.list() {
                    let ty = form.make(s);
                    if let Some(result) = uniform_result(uniform.result, form, s, &ty) {
                        out.push(overload(vec![ty; uniform.arity], result));
                    }
                }
            }
        }
        Rule::Ldexp => {
            for s in float_with_abstract(all_constant) {
                // 第 2 引数は、抽象の浮動小数の版だけ抽象の整数になる。
                let exp = if s.is_abstract() {
                    Scalar::AbstractInt
                } else {
                    concrete(I32)
                };
                for form in scalar_or_vec() {
                    let ty = form.make(s);
                    out.push(overload(vec![ty.clone(), form.make(exp)], ty));
                }
            }
        }
        Rule::Refract => {
            for s in float_with_abstract(all_constant) {
                for size in SIZES {
                    let v = Form::Vec(size).make(s);
                    out.push(overload(vec![v.clone(), v.clone(), Type::Scalar(s)], v));
                }
            }
        }
        Rule::Mix => {
            for s in float_with_abstract(all_constant) {
                for form in scalar_or_vec() {
                    let t = form.make(s);
                    out.push(overload(vec![t.clone(), t.clone(), t.clone()], t.clone()));
                    out.push(overload(vec![t.clone(), t.clone(), Type::Scalar(s)], t));
                }
            }
        }
        Rule::Transpose => {
            for s in float_with_abstract(all_constant) {
                for c in SIZES {
                    for r in SIZES {
                        out.push(overload(
                            vec![Form::Mat(c, r).make(s)],
                            Form::Mat(r, c).make(s),
                        ));
                    }
                }
            }
        }
        Rule::ExtractBits | Rule::InsertBits => {
            let insert = matches!(rule, Rule::InsertBits);
            for w in [
                I32,
                U32,
                WgslScalar::I16,
                WgslScalar::U16,
                WgslScalar::I64,
                WgslScalar::U64,
            ] {
                for form in scalar_or_vec() {
                    let t = form.make(concrete(w));
                    let mut params = vec![t.clone()];
                    if insert {
                        params.push(t.clone());
                    }
                    params.push(u32_ty.clone());
                    params.push(u32_ty.clone());
                    out.push(overload(params, t));
                }
            }
        }
        Rule::AllAny => {
            let b = concrete(WgslScalar::Bool);
            out.push(overload(vec![Type::Scalar(b)], Type::Scalar(b)));
            for size in SIZES {
                out.push(overload(vec![Form::Vec(size).make(b)], Type::Scalar(b)));
            }
        }
        Rule::Select | Rule::Bitcast => {}
    }
    out
}

fn float_with_abstract(all_constant: bool) -> Vec<Scalar> {
    let mut v = Vec::new();
    if all_constant {
        v.push(Scalar::AbstractFloat);
    }
    v.extend([
        concrete(F32),
        concrete(WgslScalar::F16),
        concrete(WgslScalar::F64),
    ]);
    v
}

fn uniform_result(res: Res, form: Form, s: Scalar, ty: &Type) -> Option<Type> {
    let named = |make: fn(Option<VectorSize>, Scalar) -> NamedType| {
        let size = match form {
            Form::Vec(size) => Some(size),
            _ => None,
        };
        Some(Type::Named(make(size, s)))
    };
    match res {
        Res::Same => Some(ty.clone()),
        Res::Element => Some(Type::Scalar(s)),
        Res::Scalar(w) => Some(Type::Scalar(concrete(w))),
        Res::Vec(size, w) => Some(Type::Vector {
            size,
            scalar: concrete(w),
        }),
        Res::Modf => named(|size, scalar| NamedType::ModfResult { size, scalar }),
        Res::Frexp => named(|size, scalar| NamedType::FrexpResult { size, scalar }),
    }
}

/// `select(f, t, cond)`。
fn select(args: &[Type], all_constant: bool) -> Result<BuiltinOverload, BuiltinTypeError> {
    let [f, t, cond] = args else {
        return Err(BuiltinTypeError::ArgumentCount);
    };
    let value = |ty: &Type| matches!(ty, Type::Scalar(_) | Type::Vector { .. });
    if !value(f) {
        return Err(BuiltinTypeError::ArgumentType { index: 0 });
    }
    if !value(t) {
        return Err(BuiltinTypeError::ArgumentType { index: 1 });
    }
    let mut common = f
        .combine(t)
        .ok_or(BuiltinTypeError::ArgumentType { index: 1 })?;
    if !all_constant {
        common = common.concretize();
    }
    let bool_scalar = concrete(WgslScalar::Bool);
    let cond_ok = match (cond, &common) {
        (Type::Scalar(s), _) => *s == bool_scalar,
        (
            Type::Vector {
                size: cs,
                scalar: bool_s,
            },
            Type::Vector { size, .. },
        ) => *bool_s == bool_scalar && cs == size,
        _ => false,
    };
    if !cond_ok {
        return Err(BuiltinTypeError::ArgumentType { index: 2 });
    }
    Ok(overload(
        vec![common.clone(), common.clone(), cond.clone()],
        common,
    ))
}

/// 要素の種類。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    Signed,
    Unsigned,
    Float,
    Bool,
}

fn kind_width(w: WgslScalar) -> (Kind, u8) {
    match w {
        WgslScalar::I16 => (Kind::Signed, 2),
        WgslScalar::I32 => (Kind::Signed, 4),
        WgslScalar::I64 => (Kind::Signed, 8),
        WgslScalar::U16 => (Kind::Unsigned, 2),
        WgslScalar::U32 => (Kind::Unsigned, 4),
        WgslScalar::U64 => (Kind::Unsigned, 8),
        WgslScalar::F16 => (Kind::Float, 2),
        WgslScalar::F32 => (Kind::Float, 4),
        WgslScalar::F64 => (Kind::Float, 8),
        WgslScalar::Bool => (Kind::Bool, 1),
    }
}

/// `bitcast<T>(e)`。結果は `T`。`e` は行列でなく、`T` と全体の幅が同じで、形が同じか
/// 16 ビット要素の詰め替え（32 ビットのスカラー ↔ 2 要素の 16 ビット、2 要素の 32 ビット ↔ 4 要素の 16 ビット）でなければならない。
fn bitcast(template: &Type, args: &[Type]) -> Result<BuiltinOverload, BuiltinTypeError> {
    let bad = BuiltinTypeError::ArgumentType { index: 0 };
    let [arg] = args else {
        return Err(BuiltinTypeError::ArgumentCount);
    };
    // (要素数, 要素の幅, ベクトルか)。ブールと抽象と行列は除く。
    let layout = |t: &Type| -> Option<(u8, u8, bool)> {
        let (count, w, is_vec) = match t {
            Type::Scalar(Scalar::Concrete(w)) => (1, *w, false),
            Type::Vector {
                size,
                scalar: Scalar::Concrete(w),
            } => (
                match size {
                    VectorSize::Two => 2,
                    VectorSize::Three => 3,
                    VectorSize::Four => 4,
                },
                *w,
                true,
            ),
            _ => return None,
        };
        let (kind, width) = kind_width(w);
        (kind != Kind::Bool).then_some((count, width, is_vec))
    };
    let ok = |source: &Type| -> bool {
        let (Some((tc, tw, tv)), Some((sc, sw, sv))) = (layout(template), layout(source)) else {
            return false;
        };
        let same_shape = tv == sv && tc == sc && tw == sw;
        let packed = tc * tw == sc * sw && matches!((tw, sw), (2, 4) | (4, 2));
        same_shape || packed
    };
    // 抽象の引数は、変換できる具体型の候補（既定の型を先頭に）のうち、`T` の幅と形に合う最初のものを採る。
    let source = if arg.is_abstract() {
        let default = arg.concretize();
        let mut candidates = vec![default.clone()];
        // `T` の要素と同じ型が変換できるなら、それを既定の型の次に試す。
        let own = match (template, arg) {
            (Type::Scalar(Scalar::Concrete(w)), Type::Scalar(_)) => {
                Some(Type::Scalar(Scalar::Concrete(*w)))
            }
            (
                Type::Vector {
                    scalar: Scalar::Concrete(w),
                    ..
                },
                Type::Vector { size, .. },
            ) => Some(Type::Vector {
                size: *size,
                scalar: Scalar::Concrete(*w),
            }),
            _ => None,
        };
        if let Some(own) = own.filter(|c| arg.converts_to(c) && !candidates.contains(c)) {
            candidates.push(own);
        }
        for w in [
            WgslScalar::I32,
            WgslScalar::U32,
            WgslScalar::F32,
            WgslScalar::I16,
            WgslScalar::U16,
            WgslScalar::F16,
            WgslScalar::I64,
            WgslScalar::U64,
            WgslScalar::F64,
        ] {
            let candidate = match arg {
                Type::Scalar(_) => Type::Scalar(Scalar::Concrete(w)),
                Type::Vector { size, .. } => Type::Vector {
                    size: *size,
                    scalar: Scalar::Concrete(w),
                },
                _ => continue,
            };
            if arg.converts_to(&candidate) && !candidates.contains(&candidate) {
                candidates.push(candidate);
            }
        }
        candidates.into_iter().find(|c| ok(c)).ok_or(bad)?
    } else if ok(arg) {
        arg.clone()
    } else {
        return Err(bad);
    };
    Ok(overload(vec![source], template.clone()))
}

/// `modf`・`frexp` の結果の型のメンバーの型。ほかの型・知らないメンバーは `None`。
pub(crate) fn result_member(named: NamedType, member: &str) -> Option<Type> {
    let (size, scalar, frexp) = match named {
        NamedType::ModfResult { size, scalar } => (size, scalar, false),
        NamedType::FrexpResult { size, scalar } => (size, scalar, true),
        _ => return None,
    };
    let shape = |s: Scalar| match size {
        Some(size) => Type::Vector { size, scalar: s },
        None => Type::Scalar(s),
    };
    match (member, frexp) {
        ("fract", _) | ("whole", false) => Some(shape(scalar)),
        // メンバー名は `fract` と `exp`（`exponent` ではない）。
        // `exp` は要素の浮動小数と同じ幅の符号付き整数（f16 は i16・f32 は i32・f64 は i64）。
        // 抽象の浮動小数は組み込み関数からは出ないが、f32 に具体化した版の i32 にそろえる。
        ("exp", true) => Some(shape(concrete(match scalar {
            Scalar::Concrete(WgslScalar::F16) => WgslScalar::I16,
            Scalar::Concrete(WgslScalar::F64) => WgslScalar::I64,
            _ => WgslScalar::I32,
        }))),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use VectorSize::{Four, Three, Two};
    use WgslScalar as W;

    const AI: Scalar = Scalar::AbstractInt;
    const AF: Scalar = Scalar::AbstractFloat;

    fn c(w: W) -> Scalar {
        Scalar::Concrete(w)
    }
    fn s(w: W) -> Type {
        Type::Scalar(c(w))
    }
    fn v(n: VectorSize, w: W) -> Type {
        Type::Vector {
            size: n,
            scalar: c(w),
        }
    }
    fn avec2() -> Type {
        Type::Vector {
            size: Two,
            scalar: AF,
        }
    }
    fn ai() -> Type {
        Type::Scalar(AI)
    }
    fn af() -> Type {
        Type::Scalar(AF)
    }
    fn mat(cols: VectorSize, rows: VectorSize, w: W) -> Type {
        Type::Matrix {
            columns: cols,
            rows,
            scalar: c(w),
        }
    }

    fn run(name: &str, args: &[Type]) -> Result<BuiltinOverload, BuiltinTypeError> {
        let word = numeric_builtin(name).expect("known word");
        word.resolve(None, args, true)
    }

    fn ok(name: &str, args: &[Type], params: &[Type], result: Type) {
        let got = run(name, args).unwrap_or_else(|e| panic!("{name}: {e:?}"));
        assert_eq!(got.parameters, params, "{name} parameters");
        assert_eq!(got.result, result, "{name} result");
    }

    fn err(name: &str, args: &[Type], index: usize) {
        assert_eq!(
            run(name, args),
            Err(BuiltinTypeError::ArgumentType { index }),
            "{name}"
        );
    }

    /// 通る形 1 つと、通らない形 1 つ（引数の番号）を語ごとに持つ表。
    type Row = (&'static str, Vec<Type>, Vec<Type>, Type, Vec<Type>, usize);

    fn table() -> Vec<Row> {
        let mut t = Vec::new();
        for n in ["abs", "sign"] {
            t.push((
                n,
                vec![s(W::I32)],
                vec![s(W::I32)],
                s(W::I32),
                vec![s(W::Bool)],
                0,
            ));
        }
        for n in ["min", "max"] {
            let a = vec![v(Two, W::U32), v(Two, W::U32)];
            t.push((
                n,
                a.clone(),
                a,
                v(Two, W::U32),
                vec![s(W::I32), s(W::U32)],
                1,
            ));
        }
        t.push((
            "clamp",
            vec![s(W::F16); 3],
            vec![s(W::F16); 3],
            s(W::F16),
            vec![s(W::F32), s(W::F32), v(Two, W::F32)],
            2,
        ));
        for n in [
            "sin",
            "cos",
            "tan",
            "asin",
            "acos",
            "atan",
            "sinh",
            "cosh",
            "tanh",
            "asinh",
            "acosh",
            "atanh",
            "saturate",
            "radians",
            "degrees",
            "ceil",
            "floor",
            "round",
            "fract",
            "trunc",
            "exp",
            "exp2",
            "log",
            "log2",
            "sqrt",
            "inverseSqrt",
        ] {
            t.push((
                n,
                vec![v(Three, W::F32)],
                vec![v(Three, W::F32)],
                v(Three, W::F32),
                vec![s(W::I32)],
                0,
            ));
        }
        for n in ["atan2", "pow", "step"] {
            t.push((
                n,
                vec![s(W::F32); 2],
                vec![s(W::F32); 2],
                s(W::F32),
                vec![s(W::F32), s(W::F16)],
                1,
            ));
        }
        for n in ["fma", "smoothstep"] {
            t.push((
                n,
                vec![s(W::F32); 3],
                vec![s(W::F32); 3],
                s(W::F32),
                vec![s(W::F32), s(W::F32), s(W::U32)],
                2,
            ));
        }
        for n in [
            "countTrailingZeros",
            "countLeadingZeros",
            "countOneBits",
            "reverseBits",
            "firstTrailingBit",
            "firstLeadingBit",
        ] {
            t.push((
                n,
                vec![s(W::U32)],
                vec![s(W::U32)],
                s(W::U32),
                vec![s(W::F32)],
                0,
            ));
        }
        for n in ["pack4x8snorm", "pack4x8unorm"] {
            t.push((
                n,
                vec![v(Four, W::F32)],
                vec![v(Four, W::F32)],
                s(W::U32),
                vec![v(Two, W::F32)],
                0,
            ));
        }
        for n in ["pack2x16snorm", "pack2x16unorm", "pack2x16float"] {
            t.push((
                n,
                vec![v(Two, W::F32)],
                vec![v(Two, W::F32)],
                s(W::U32),
                vec![v(Four, W::F32)],
                0,
            ));
        }
        for n in ["pack4xI8", "pack4xI8Clamp"] {
            t.push((
                n,
                vec![v(Four, W::I32)],
                vec![v(Four, W::I32)],
                s(W::U32),
                vec![v(Four, W::U32)],
                0,
            ));
        }
        for n in ["pack4xU8", "pack4xU8Clamp"] {
            t.push((
                n,
                vec![v(Four, W::U32)],
                vec![v(Four, W::U32)],
                s(W::U32),
                vec![v(Four, W::I32)],
                0,
            ));
        }
        for n in ["unpack4x8snorm", "unpack4x8unorm"] {
            t.push((
                n,
                vec![s(W::U32)],
                vec![s(W::U32)],
                v(Four, W::F32),
                vec![s(W::I32)],
                0,
            ));
        }
        for n in ["unpack2x16snorm", "unpack2x16unorm", "unpack2x16float"] {
            t.push((
                n,
                vec![s(W::U32)],
                vec![s(W::U32)],
                v(Two, W::F32),
                vec![v(Two, W::U32)],
                0,
            ));
        }
        t.push((
            "unpack4xI8",
            vec![s(W::U32)],
            vec![s(W::U32)],
            v(Four, W::I32),
            vec![s(W::F32)],
            0,
        ));
        t.push((
            "unpack4xU8",
            vec![s(W::U32)],
            vec![s(W::U32)],
            v(Four, W::U32),
            vec![s(W::F32)],
            0,
        ));
        t.push((
            "dot4I8Packed",
            vec![s(W::U32); 2],
            vec![s(W::U32); 2],
            s(W::I32),
            vec![s(W::U32), s(W::I32)],
            1,
        ));
        t.push((
            "dot4U8Packed",
            vec![s(W::U32); 2],
            vec![s(W::U32); 2],
            s(W::U32),
            vec![s(W::U32), s(W::I32)],
            1,
        ));
        t.push((
            "dot",
            vec![v(Three, W::I32); 2],
            vec![v(Three, W::I32); 2],
            s(W::I32),
            vec![s(W::F32); 2],
            0,
        ));
        t.push((
            "cross",
            vec![v(Three, W::F32); 2],
            vec![v(Three, W::F32); 2],
            v(Three, W::F32),
            vec![v(Two, W::F32); 2],
            0,
        ));
        t.push((
            "length",
            vec![v(Four, W::F16)],
            vec![v(Four, W::F16)],
            s(W::F16),
            vec![v(Four, W::I32)],
            0,
        ));
        t.push((
            "distance",
            vec![s(W::F32); 2],
            vec![s(W::F32); 2],
            s(W::F32),
            vec![s(W::F32), v(Two, W::F32)],
            1,
        ));
        t.push((
            "normalize",
            vec![v(Two, W::F32)],
            vec![v(Two, W::F32)],
            v(Two, W::F32),
            vec![s(W::F32)],
            0,
        ));
        t.push((
            "faceForward",
            vec![v(Two, W::F32); 3],
            vec![v(Two, W::F32); 3],
            v(Two, W::F32),
            vec![v(Two, W::F32), v(Two, W::F32), v(Three, W::F32)],
            2,
        ));
        t.push((
            "reflect",
            vec![v(Two, W::F32); 2],
            vec![v(Two, W::F32); 2],
            v(Two, W::F32),
            vec![s(W::F32); 2],
            0,
        ));
        t.push((
            "determinant",
            vec![mat(Three, Three, W::F32)],
            vec![mat(Three, Three, W::F32)],
            s(W::F32),
            vec![mat(Two, Three, W::F32)],
            0,
        ));
        t.push((
            "quantizeToF16",
            vec![v(Two, W::F32)],
            vec![v(Two, W::F32)],
            v(Two, W::F32),
            vec![s(W::F16)],
            0,
        ));
        t.push((
            "modf",
            vec![s(W::F32)],
            vec![s(W::F32)],
            Type::Named(NamedType::ModfResult {
                size: None,
                scalar: concrete(W::F32),
            }),
            vec![s(W::I32)],
            0,
        ));
        t.push((
            "frexp",
            vec![v(Two, W::F16)],
            vec![v(Two, W::F16)],
            Type::Named(NamedType::FrexpResult {
                size: Some(Two),
                scalar: concrete(W::F16),
            }),
            vec![s(W::U32)],
            0,
        ));
        t.push((
            "ldexp",
            vec![v(Two, W::F32), v(Two, W::I32)],
            vec![v(Two, W::F32), v(Two, W::I32)],
            v(Two, W::F32),
            vec![v(Two, W::F32), v(Two, W::U32)],
            1,
        ));
        t.push((
            "refract",
            vec![v(Three, W::F32), v(Three, W::F32), s(W::F32)],
            vec![v(Three, W::F32), v(Three, W::F32), s(W::F32)],
            v(Three, W::F32),
            vec![v(Three, W::F32), v(Three, W::F32), v(Three, W::F32)],
            2,
        ));
        t.push((
            "mix",
            vec![v(Two, W::F32), v(Two, W::F32), s(W::F32)],
            vec![v(Two, W::F32), v(Two, W::F32), s(W::F32)],
            v(Two, W::F32),
            vec![v(Two, W::F32), v(Two, W::F32), v(Three, W::F32)],
            2,
        ));
        t.push((
            "transpose",
            vec![mat(Two, Four, W::F32)],
            vec![mat(Two, Four, W::F32)],
            mat(Four, Two, W::F32),
            vec![v(Two, W::F32)],
            0,
        ));
        t.push((
            "extractBits",
            vec![v(Two, W::I32), s(W::U32), s(W::U32)],
            vec![v(Two, W::I32), s(W::U32), s(W::U32)],
            v(Two, W::I32),
            vec![s(W::F32), s(W::U32), s(W::U32)],
            0,
        ));
        t.push((
            "insertBits",
            vec![s(W::U32), s(W::U32), s(W::U32), s(W::U32)],
            vec![s(W::U32), s(W::U32), s(W::U32), s(W::U32)],
            s(W::U32),
            vec![s(W::U32), s(W::I32), s(W::U32), s(W::U32)],
            1,
        ));
        for n in ["all", "any"] {
            t.push((
                n,
                vec![v(Three, W::Bool)],
                vec![v(Three, W::Bool)],
                s(W::Bool),
                vec![v(Two, W::F32)],
                0,
            ));
        }
        t.push((
            "select",
            vec![s(W::F32), s(W::F32), s(W::Bool)],
            vec![s(W::F32), s(W::F32), s(W::Bool)],
            s(W::F32),
            vec![s(W::F32), s(W::F32), s(W::I32)],
            2,
        ));
        t
    }

    #[test]
    fn every_word_has_accepted_and_rejected_forms() {
        let mut seen = Vec::new();
        for (name, args, params, result, bad, index) in table() {
            ok(name, &args, &params, result);
            err(name, &bad, index);
            seen.push(name);
        }
        for (name, _) in WORDS {
            if *name != "bitcast" {
                assert!(seen.contains(name), "missing {name}");
            }
        }
        assert_eq!(seen.len() + 1, WORDS.len());
        let mut names: Vec<&str> = WORDS.iter().map(|(n, _)| *n).collect();
        names.sort_unstable();
        names.dedup();
        assert_eq!(names.len(), 81);
        assert!(names.iter().all(|n| numeric_builtin(n).is_some()));
    }

    #[test]
    fn first_bit_words_keep_the_argument_type() {
        for name in ["firstTrailingBit", "firstLeadingBit"] {
            ok(name, &[s(W::U32)], &[s(W::U32)], s(W::U32));
            ok(name, &[s(W::I32)], &[s(W::I32)], s(W::I32));
        }
    }

    #[test]
    fn abstract_arguments_pick_the_first_candidate() {
        ok("abs", &[ai()], &[ai()], ai());
        ok("sin", &[ai()], &[af()], af());
        ok("countOneBits", &[ai()], &[s(W::I32)], s(W::I32));
        ok(
            "max",
            &[ai(), s(W::U32)],
            &[s(W::U32), s(W::U32)],
            s(W::U32),
        );
        err("max", &[s(W::I32), s(W::U32)], 1);
        ok(
            "modf",
            &[af()],
            &[s(W::F32)],
            Type::Named(NamedType::ModfResult {
                size: None,
                scalar: concrete(W::F32),
            }),
        );
        ok(
            "frexp",
            &[af()],
            &[s(W::F32)],
            Type::Named(NamedType::FrexpResult {
                size: None,
                scalar: concrete(W::F32),
            }),
        );
        ok(
            "frexp",
            &[avec2()],
            &[v(Two, W::F32)],
            Type::Named(NamedType::FrexpResult {
                size: Some(Two),
                scalar: concrete(W::F32),
            }),
        );
        ok("ldexp", &[af(), ai()], &[af(), ai()], af());
        ok(
            "ldexp",
            &[s(W::F32), ai()],
            &[s(W::F32), s(W::I32)],
            s(W::F32),
        );
        ok(
            "refract",
            &[avec2(), avec2(), af()],
            &[avec2(), avec2(), af()],
            avec2(),
        );
        let ldexp = numeric_builtin("ldexp").unwrap();
        let abstract_args = [af(), ai()];
        assert_eq!(
            ldexp.resolve(None, &abstract_args, false).unwrap().result,
            s(W::F32)
        );
        ok(
            "clamp",
            &[ai(), af(), s(W::F16)],
            &[s(W::F16), s(W::F16), s(W::F16)],
            s(W::F16),
        );
        let sel = [ai(), ai(), s(W::Bool)];
        let word = numeric_builtin("select").unwrap();
        assert_eq!(word.resolve(None, &sel, true).unwrap().result, ai());
        assert_eq!(word.resolve(None, &sel, false).unwrap().result, s(W::I32));
        let abs = numeric_builtin("abs").unwrap();
        assert_eq!(abs.resolve(None, &[ai()], false).unwrap().result, s(W::I32));
    }

    #[test]
    fn shape_errors_name_the_first_exhausted_argument() {
        err(
            "select",
            &[v(Three, W::F32), v(Three, W::F32), v(Two, W::Bool)],
            2,
        );
        err("select", &[s(W::F32), v(Two, W::F32), s(W::Bool)], 1);
        err("select", &[Type::Struct(0), s(W::F32), s(W::Bool)], 0);
        ok(
            "select",
            &[v(Two, W::F32), v(Two, W::F32), v(Two, W::Bool)],
            &[v(Two, W::F32), v(Two, W::F32), v(Two, W::Bool)],
            v(Two, W::F32),
        );
        err("all", &[v(Two, W::F32)], 0);
        err("abs", &[Type::Struct(1)], 0);
        assert_eq!(run("abs", &[]), Err(BuiltinTypeError::ArgumentCount));
        assert_eq!(
            run("clamp", &[s(W::I32), s(W::I32)]),
            Err(BuiltinTypeError::ArgumentCount)
        );
    }

    #[test]
    fn templates_are_required_only_by_bitcast() {
        let bitcast = numeric_builtin("bitcast").unwrap();
        let abs = numeric_builtin("abs").unwrap();
        let u = s(W::U32);
        assert_eq!(
            bitcast.resolve(None, &[s(W::F32)], true),
            Err(BuiltinTypeError::MissingTemplate)
        );
        assert_eq!(
            abs.resolve(Some(&u), &[s(W::F32)], true),
            Err(BuiltinTypeError::UnexpectedTemplate)
        );
        let bc = |t: Type, a: Type| bitcast.resolve(Some(&t), &[a], true);
        let bad_arg = || Err(BuiltinTypeError::ArgumentType { index: 0 });
        let r = bc(s(W::U32), s(W::F32)).unwrap();
        assert_eq!((r.parameters, r.result), (vec![s(W::F32)], s(W::U32)));
        assert_eq!(
            bc(v(Four, W::F32), v(Four, W::I32)).unwrap().result,
            v(Four, W::F32)
        );
        let r = bc(s(W::U32), ai()).unwrap();
        assert_eq!((r.parameters, r.result), (vec![s(W::I32)], s(W::U32)));
        // 抽象の引数は、既定の型で合わなければ変換できる別の具体型を採る。
        let r = bc(s(W::F16), ai()).unwrap();
        assert_eq!((r.parameters, r.result), (vec![s(W::F16)], s(W::F16)));
        // 同じ幅なら整数を浮動小数より先に採る。
        for w in [W::I16, W::U16] {
            let r = bc(s(w), ai()).unwrap();
            assert_eq!((r.parameters, r.result), (vec![s(w)], s(w)));
        }
        let r = bc(s(W::I64), ai()).unwrap();
        assert_eq!((r.parameters, r.result), (vec![s(W::I64)], s(W::I64)));
        // 結果は T そのもの。幅や形の違う変換・行列は拒否する。
        assert_eq!(bc(s(W::F32), s(W::F16)), bad_arg());
        assert_eq!(bc(v(Two, W::F32), s(W::U32)), bad_arg());
        assert_eq!(bc(s(W::F32), mat(Two, Two, W::F32)), bad_arg());
        assert_eq!(bc(s(W::U32), v(Two, W::F16)).unwrap().result, s(W::U32));
        assert_eq!(
            bc(v(Four, W::F16), v(Two, W::U32)).unwrap().result,
            v(Four, W::F16)
        );
        assert_eq!(bc(v(Three, W::F32), v(Four, W::F32)), bad_arg());
        // 64 ビットと 16 ビットの詰め替えは拒否する。
        assert_eq!(bc(s(W::F64), v(Four, W::F16)), bad_arg());
        assert_eq!(bc(v(Four, W::F16), s(W::F64)), bad_arg());
        let bad = Err(BuiltinTypeError::ArgumentType { index: 0 });
        let sign = numeric_builtin("sign").unwrap();
        assert_eq!(sign.resolve(None, &[s(W::U32)], true), bad);
        assert_eq!(bc(s(W::Bool), s(W::U32)), bad);
        assert_eq!(bc(s(W::U32), Type::Struct(0)), bad);
        assert_eq!(bc(Type::Struct(0), s(W::U32)), bad);
        assert_eq!(
            bitcast.resolve(Some(&u), &[], true),
            Err(BuiltinTypeError::ArgumentCount)
        );
    }

    #[test]
    fn result_members_follow_the_shape() {
        let modf = NamedType::ModfResult {
            size: Some(Three),
            scalar: concrete(W::F32),
        };
        assert_eq!(result_member(modf, "fract"), Some(v(Three, W::F32)));
        assert_eq!(result_member(modf, "whole"), Some(v(Three, W::F32)));
        assert_eq!(result_member(modf, "exp"), None);
        let frexp = NamedType::FrexpResult {
            size: None,
            scalar: concrete(W::F16),
        };
        assert_eq!(result_member(frexp, "fract"), Some(s(W::F16)));
        assert_eq!(result_member(frexp, "exp"), Some(s(W::I16)));
        assert_eq!(result_member(frexp, "whole"), None);
        let frexp64 = NamedType::FrexpResult {
            size: Some(Two),
            scalar: concrete(W::F64),
        };
        assert_eq!(result_member(frexp64, "exp"), Some(v(Two, W::I64)));
        let frexp3 = NamedType::FrexpResult {
            size: Some(Three),
            scalar: concrete(W::F32),
        };
        assert_eq!(result_member(frexp3, "exp"), Some(v(Three, W::I32)));
        let abstract_frexp = NamedType::FrexpResult {
            size: None,
            scalar: Scalar::AbstractFloat,
        };
        assert_eq!(result_member(abstract_frexp, "fract"), Some(af()));
        assert_eq!(result_member(abstract_frexp, "exp"), Some(s(W::I32)));
        assert_eq!(result_member(NamedType::RayDesc, "fract"), None);
    }

    #[test]
    fn unknown_words_are_none() {
        for n in ["textureSample", "Abs", "inverse", "outer", ""] {
            assert!(numeric_builtin(n).is_none(), "{n}");
        }
    }

    #[test]
    fn messages_are_short_ascii() {
        for e in [
            BuiltinTypeError::ArgumentCount,
            BuiltinTypeError::ArgumentType { index: 0 },
            BuiltinTypeError::MissingTemplate,
            BuiltinTypeError::UnexpectedTemplate,
        ] {
            let m = e.message();
            assert!(!m.is_empty() && m.len() <= 128 && m.is_ascii());
        }
    }

    #[test]
    fn odd_arguments_never_panic() {
        let odd = [
            s(W::F32),
            ai(),
            Type::Struct(3),
            Type::Atomic(W::U32),
            Type::Array {
                element: Box::new(s(W::F32)),
                count: super::super::types::ArrayCount::Fixed(2),
            },
            Type::Pointer {
                space: super::super::AddressSpace::Function,
                store: Box::new(s(W::F32)),
            },
            Type::Reference {
                space: super::super::AddressSpace::Function,
                store: Box::new(s(W::F32)),
            },
            Type::Named(NamedType::RayDesc),
            mat(Two, Three, W::F32),
        ];
        for (name, _) in WORDS {
            let word = numeric_builtin(name).unwrap();
            for n in 0..=5 {
                let args: Vec<Type> = (0..n).map(|i| odd[i % odd.len()].clone()).collect();
                for template in [None, Some(&odd[0])] {
                    for all_constant in [true, false] {
                        let _ = word.resolve(template, &args, all_constant);
                    }
                }
            }
        }
    }
}
