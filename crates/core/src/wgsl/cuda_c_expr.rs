//! CUDA C への変換のうち、値と場所・演算・定数・呼び出し・組み込み関数・型の構築と変換・代入・
//! バッファの読み書き（TASK-1629）。
//!
//! 演算の結果と、書き換わりうる場所の値は `t<番号>` の一時の変数に置く。panic しない。
//! 定数の添字は個数に照らしてから出す。実行時の添字と実行時の長さの配列の添字は、
//! 出力の中で個数に照らす（`bounds_checks`）か、範囲の中へ寄せる。

use super::WgslScalar;
use super::ast::{
    Accessor, AssignmentOperator, AssignmentStatement, BinaryExpression, BinaryOperator,
    CallExpression, Declaration, Expression, ExpressionKind, Ident, PostfixExpression,
    UnaryExpression, UnaryOperator,
};
use super::const_eval::{ConstValue, ScalarValue, size_len};
use super::cuda_c::{
    FAILED, Translator, UNSUPPORTED_EXPRESSION, UNSUPPORTED_STATEMENT, UNSUPPORTED_TARGET,
    UNSUPPORTED_TYPE, failed, layout_failed, zero,
};
use super::dialect::{Aggregate, Dialect, Segment};
use super::host_layout::HostLayout;
use super::resolve::{Binding, LocalKind};
use super::span::Span;
use super::typecheck::{Stage, binary_type};
use super::types::{ArrayCount, Scalar, Type, VectorSize};
use super::validate_layout::{Mode, layout_of};

/// 出せるスカラーの型。
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Kind {
    F32,
    I32,
    U32,
    Bool,
}

impl Kind {
    /// 値の型か参照の指す型から引く。
    pub(super) fn of(ty: &Type) -> Result<Self, &'static str> {
        match ty {
            Type::Scalar(Scalar::Concrete(WgslScalar::F32)) => Ok(Self::F32),
            Type::Scalar(Scalar::Concrete(WgslScalar::I32)) => Ok(Self::I32),
            Type::Scalar(Scalar::Concrete(WgslScalar::U32)) => Ok(Self::U32),
            Type::Scalar(Scalar::Concrete(WgslScalar::Bool)) => Ok(Self::Bool),
            Type::Reference { store, .. } => Self::of(store),
            _ => Err(UNSUPPORTED_TYPE),
        }
    }

    fn wgsl(self) -> WgslScalar {
        match self {
            Self::F32 => WgslScalar::F32,
            Self::I32 => WgslScalar::I32,
            Self::U32 => WgslScalar::U32,
            Self::Bool => WgslScalar::Bool,
        }
    }

    /// 出力の型の綴り。
    pub(super) fn spelled(self, dialect: Dialect) -> &'static str {
        match self {
            Self::F32 => "float",
            Self::I32 => "int",
            Self::U32 => dialect.unsigned(),
            Self::Bool => "bool",
        }
    }

    /// 初期値の無い `var` の字句。
    pub(super) fn zero(self, dialect: Dialect) -> String {
        match self {
            Self::F32 => dialect.float_literal(0.0),
            Self::I32 => dialect.int_literal(0),
            Self::U32 => "0u".to_string(),
            Self::Bool => "false".to_string(),
        }
    }
}

/// 値の字句（リテラルか、後で書き換わらない名前の道）と型。
pub(super) struct Value {
    pub(super) text: String,
    ty: Type,
}

/// 入口点の仮引数で受ける組み込み値。
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Input {
    WorkgroupId,
    LocalInvocationId,
    NumWorkgroups,
    GlobalInvocationId,
    LocalInvocationIndex,
}

impl Input {
    pub(super) fn named(name: &str) -> Option<Self> {
        Some(match name {
            "workgroup_id" => Self::WorkgroupId,
            "local_invocation_id" => Self::LocalInvocationId,
            "num_workgroups" => Self::NumWorkgroups,
            "global_invocation_id" => Self::GlobalInvocationId,
            "local_invocation_index" => Self::LocalInvocationIndex,
            _ => return None,
        })
    }
}

/// storage のバッファ 1 つ。
pub(super) struct Buffer {
    pub(super) binding: u32,
    pub(super) ty: Type,
}

/// 書き換わりうる場所の根。
#[derive(Clone)]
enum Root {
    /// 局所の `var` と `var<private>` の道。
    Named(NamedPath),
    /// バッファの番号とバイトの位置。`dynamic` は実行時の添字の項（` + t0 * 4ull` の並び）。
    Buffer {
        binding: u32,
        offset: u32,
        dynamic: String,
    },
}

/// 局所の `var` と `var<private>` の道。`length` は [`Dialect::named_read`] の字句の長さ。
#[derive(Clone)]
struct NamedPath {
    segments: Vec<Segment>,
    length: usize,
}

impl NamedPath {
    fn new(name: String) -> Self {
        Self {
            length: name.len(),
            segments: vec![Segment::Text(name)],
        }
    }

    /// 字句 `part` を後ろへ足し、全体の長さを返す。
    fn push(&mut self, part: &str) -> usize {
        self.length = self.length.saturating_add(part.len());
        match self.segments.last_mut() {
            Some(Segment::Text(text)) => text.push_str(part),
            _ => self.segments.push(Segment::Text(part.to_string())),
        }
        self.length
    }
}

/// 読み書きする場所。添字と個数はリテラルか書き換わらない一時の変数だけなので、後で使っても同じ所を指す。
#[derive(Clone)]
pub(super) struct Place {
    root: Root,
    ty: Type,
    /// 触ってよい条件（` && ` 区切り。空なら無条件）。書き換わらない値だけで組む。
    guard: String,
}

/// 後置の式の基底。
enum Operand {
    Place(Place),
    Value(Value),
}

/// 1 段降りた先。
struct Step {
    suffix: String,
    ty: Type,
    /// 親の中のバイトの位置。求めないときは 0。
    offset: u32,
}

fn scalar_type(kind: Kind) -> Type {
    Type::Scalar(Scalar::Concrete(kind.wgsl()))
}

/// `ty` の形のまま、葉の型を `leaf` にした型。
fn retyped(ty: &Type, leaf: Scalar) -> Type {
    match ty {
        Type::Scalar(_) => Type::Scalar(leaf),
        Type::Vector { size, .. } => Type::Vector {
            size: *size,
            scalar: leaf,
        },
        Type::Matrix { columns, rows, .. } => Type::Matrix {
            columns: *columns,
            rows: *rows,
            scalar: leaf,
        },
        other => other.concretize(),
    }
}

/// ベクトル・行列の葉の道を、宣言の順に列ごとにまとめて返す。
fn leaf_paths(ty: &Type) -> Vec<Vec<String>> {
    match ty {
        Type::Vector { size, .. } => {
            vec![(0..size_len(*size)).map(|i| format!(".m{i}")).collect()]
        }
        Type::Matrix { columns, rows, .. } => (0..size_len(*columns))
            .map(|c| {
                (0..size_len(*rows))
                    .map(|r| format!(".m{c}.m{r}"))
                    .collect()
            })
            .collect(),
        _ => vec![vec![String::new()]],
    }
}

/// 成分の選択の綴りを成分の位置にする。
fn components(name: &str) -> Option<Vec<u32>> {
    name.chars()
        .map(|c| match c {
            'x' | 'r' => Some(0),
            'y' | 'g' => Some(1),
            'z' | 'b' => Some(2),
            'w' | 'a' => Some(3),
            _ => None,
        })
        .collect()
}

fn vector_of(size: usize, scalar: Scalar) -> Result<Type, &'static str> {
    let size = match size {
        2 => VectorSize::Two,
        3 => VectorSize::Three,
        4 => VectorSize::Four,
        _ => return Err(FAILED),
    };
    Ok(Type::Vector { size, scalar })
}

/// 短絡しない二項演算の、スカラー 1 組の字句。`a`・`b` は名前の道かリテラル。
///
/// 0 で割る、`i32` の最小値 ÷ -1、32 以上のずらし、符号つきのあふれを C++ に渡さない。
fn scalar_operation(
    dialect: Dialect,
    operator: BinaryOperator,
    kind: Kind,
    a: &str,
    b: &str,
) -> Result<String, &'static str> {
    use BinaryOperator as Op;
    let signed = kind == Kind::I32;
    let integer = signed || kind == Kind::U32;
    // 割れない組の条件。
    let undivided = || {
        if signed {
            format!(
                "{b} == {} || ({a} == {} && {b} == {})",
                dialect.int_literal(0),
                dialect.int_literal(i32::MIN),
                dialect.int_literal(-1),
            )
        } else {
            format!("{b} == 0u")
        }
    };
    // GLSL の `&`・`|` は整数だけ。
    let logical = kind == Kind::Bool && dialect.is_glsl();
    let symbol = match operator {
        Op::Add => "+",
        Op::Subtract => "-",
        Op::Multiply => "*",
        Op::And if logical => "&&",
        Op::Or if logical => "||",
        Op::And => "&",
        Op::Or => "|",
        Op::Xor => "^",
        Op::Divide if integer => {
            let quotient = dialect.quotient(kind, a, b);
            return Ok(format!("{} ? {a} : {quotient}", undivided()));
        }
        Op::Divide if kind == Kind::F32 => "/",
        Op::Modulo if integer => {
            let zero = kind.zero(dialect);
            let remainder = dialect.remainder(kind, a, b);
            return Ok(format!("{} ? {zero} : {remainder}", undivided()));
        }
        Op::ShiftLeft if signed => {
            let shifted = format!("({} << ({b} & 31u))", dialect.cast(Kind::U32, a));
            return Ok(dialect.cast(Kind::I32, &shifted));
        }
        Op::ShiftLeft if integer => return Ok(format!("{a} << ({b} & 31u)")),
        Op::ShiftRight if integer => return Ok(format!("{a} >> ({b} & 31u)")),
        other => compare_operator(other).ok_or(UNSUPPORTED_EXPRESSION)?,
    };
    Ok(
        if signed && matches!(operator, Op::Add | Op::Subtract | Op::Multiply) {
            let (a, b) = (dialect.cast(Kind::U32, a), dialect.cast(Kind::U32, b));
            dialect.cast(Kind::I32, &format!("({a} {symbol} {b})"))
        } else {
            format!("{a} {symbol} {b}")
        },
    )
}

/// 右の辺の葉の型。ずらしの数は `u32`。
fn right_leaf(operator: BinaryOperator, leaf: Scalar) -> Scalar {
    match operator {
        BinaryOperator::ShiftLeft | BinaryOperator::ShiftRight => Scalar::Concrete(WgslScalar::U32),
        _ => leaf,
    }
}

/// `f32` の値 `x` を整数にする 3 項の字句。上下の定数と比べてから C++ の変換をする。
fn float_to_int(dialect: Dialect, x: &str, kind: Kind) -> Result<String, &'static str> {
    Ok(match kind {
        Kind::I32 => format!(
            "{x} >= {} ? {} : {x} > {} ? {} : {} ? {} : {}",
            dialect.float_literal(2_147_483_520.0),
            dialect.int_literal(2_147_483_520),
            dialect.float_literal(-2_147_483_648.0),
            dialect.cast(Kind::I32, x),
            dialect.not_nan(x),
            dialect.int_literal(i32::MIN),
            dialect.int_literal(0),
        ),
        Kind::U32 => format!(
            "{x} >= {} ? 4294967040u : {x} > {} ? {} : 0u",
            dialect.float_literal(4_294_967_040.0),
            dialect.float_literal(0.0),
            dialect.cast(Kind::U32, x),
        ),
        _ => return Err(UNSUPPORTED_EXPRESSION),
    })
}

/// スカラーの型の変換の字句。`x` は名前の道かリテラル。
fn converted(dialect: Dialect, from: Kind, to: Kind, x: &str) -> Result<String, &'static str> {
    use Kind::{Bool, F32, I32, U32};
    Ok(match (from, to) {
        _ if from == to => x.to_string(),
        (F32, I32 | U32) => return float_to_int(dialect, x, to),
        (I32 | U32, F32) | (U32, I32) | (I32, U32) => dialect.cast(to, x),
        (Bool, F32) => format!(
            "{x} ? {} : {}",
            dialect.float_literal(1.0),
            to.zero(dialect)
        ),
        (Bool, I32) => format!("{x} ? {} : {}", dialect.int_literal(1), to.zero(dialect)),
        (Bool, U32) => format!("{x} ? 1u : {}", to.zero(dialect)),
        (F32 | I32 | U32, Bool) => format!("{x} != {}", from.zero(dialect)),
        _ => return Err(UNSUPPORTED_EXPRESSION),
    })
}

/// 32 ビットの型の間で、ビットの並びを保ったまま別の型にする字句。
fn reinterpreted(dialect: Dialect, from: Kind, to: Kind, x: &str) -> Result<String, &'static str> {
    use Kind::{Bool, F32, I32, U32};
    Ok(match (from, to) {
        (Bool, _) | (_, Bool) => return Err(UNSUPPORTED_EXPRESSION),
        _ if from == to => x.to_string(),
        (F32, U32) => dialect.float_to_bits(x),
        (F32, I32) => dialect.cast(I32, &dialect.float_to_bits(x)),
        (U32, F32) => dialect.float_from_bits(x),
        (I32, F32) => dialect.float_from_bits(&dialect.cast(U32, x)),
        (U32, I32) | (I32, U32) => dialect.cast(to, x),
        _ => return Err(UNSUPPORTED_EXPRESSION),
    })
}

/// 成分ごとの組み込み関数の、スカラー 1 組の字句。`args` は名前の道かリテラル。
///
/// 出せる語と型の組だけを並べる。出力の言語の関数の名前は、ここのリテラルからだけ出る。
fn builtin_leaf(
    dialect: Dialect,
    name: &str,
    kind: Kind,
    args: &[String],
) -> Result<String, &'static str> {
    use Kind::{F32, I32, U32};
    let (zero, one) = (dialect.float_literal(0.0), dialect.float_literal(1.0));
    let clamped = |x: &str, low: &str, high: &str| {
        let raised = dialect.math("fmax", &format!("{x}, {low}"));
        dialect.math("fmin", &format!("{raised}, {high}"))
    };
    Ok(match (name, kind, args) {
        ("abs", F32, [x]) => dialect.math("fabs", x),
        ("abs", I32, [x]) => {
            let negated = format!("(0u - {})", dialect.cast(U32, x));
            format!(
                "{x} < {} ? {} : {x}",
                dialect.int_literal(0),
                dialect.cast(I32, &negated)
            )
        }
        ("abs", U32, [x]) => x.clone(),
        ("min", F32, [x, y]) => dialect.math("fmin", &format!("{x}, {y}")),
        ("min", I32 | U32, [x, y]) => format!("{x} < {y} ? {x} : {y}"),
        ("max", F32, [x, y]) => dialect.math("fmax", &format!("{x}, {y}")),
        ("max", I32 | U32, [x, y]) => format!("{x} > {y} ? {x} : {y}"),
        ("clamp", F32, [x, low, high]) => clamped(x, low, high),
        // `min(max(x, low), high)` と同じ値。上下が逆でも変わらない。
        ("clamp", I32 | U32, [x, low, high]) => format!(
            "{x} < {low} ? ({low} < {high} ? {low} : {high}) : ({x} < {high} ? {x} : {high})"
        ),
        ("sign", F32, [x]) => format!(
            "{x} > {zero} ? {one} : {x} < {zero} ? {} : {zero}",
            dialect.float_literal(-1.0)
        ),
        ("sign", I32, [x]) => {
            let zero = dialect.int_literal(0);
            format!(
                "{x} > {zero} ? {} : {x} < {zero} ? {} : {zero}",
                dialect.int_literal(1),
                dialect.int_literal(-1)
            )
        }
        ("saturate", F32, [x]) => clamped(x, &zero, &one),
        ("step", F32, [edge, x]) => format!("{edge} <= {x} ? {one} : {zero}"),
        ("floor", F32, [x]) => dialect.math("floor", x),
        ("ceil", F32, [x]) => dialect.math("ceil", x),
        ("trunc", F32, [x]) => dialect.math("trunc", x),
        ("round", F32, [x]) => dialect.math("rint", x),
        ("fract", F32, [x]) => format!("{x} - {}", dialect.math("floor", x)),
        ("sqrt", F32, [x]) => dialect.math("sqrt", x),
        ("inverseSqrt", F32, [x]) => dialect.math("rsqrt", x),
        ("exp", F32, [x]) => dialect.math("exp", x),
        ("exp2", F32, [x]) => dialect.math("exp2", x),
        ("log", F32, [x]) => dialect.math("log", x),
        ("log2", F32, [x]) => dialect.math("log2", x),
        ("pow", F32, [x, y]) => dialect.math("pow", &format!("{x}, {y}")),
        ("sin", F32, [x]) => dialect.math("sin", x),
        ("cos", F32, [x]) => dialect.math("cos", x),
        ("tan", F32, [x]) => dialect.math("tan", x),
        ("tanh", F32, [x]) => dialect.math("tanh", x),
        ("fma", F32, [x, y, z]) if dialect.has_fma() => {
            dialect.math("fma", &format!("{x}, {y}, {z}"))
        }
        ("mix", F32, [x, y, t]) => format!("{x} * ({one} - {t}) + {y} * {t}"),
        ("select", _, [otherwise, then, condition]) => {
            format!("{condition} ? {then} : {otherwise}")
        }
        _ => return Err(UNSUPPORTED_EXPRESSION),
    })
}

/// 成分ごとの演算で使う `value` の字句。スカラーは全成分で同じ字句を使う。
fn side(value: &Value, path: &str) -> String {
    if matches!(value.ty, Type::Scalar(_)) {
        value.text.clone()
    } else {
        format!("{}{path}", value.text)
    }
}

/// `ty` の葉の型。
fn leaf_of(ty: &Type) -> Result<Kind, &'static str> {
    let leaf = ty.leaf_scalar().ok_or(UNSUPPORTED_EXPRESSION)?;
    Kind::of(&Type::Scalar(leaf))
}

/// 定数の値をたどるスタックの 1 項目。
enum Piece<'v> {
    Value(&'v ConstValue),
    Scalar(&'v ScalarValue),
    Text(&'static str),
}

fn scalar_literal(dialect: Dialect, value: &ScalarValue) -> Result<String, &'static str> {
    Ok(match value {
        ScalarValue::F32(v) => dialect.float_literal(*v),
        ScalarValue::I32(v) => dialect.int_literal(*v),
        ScalarValue::U32(v) => format!("{v}u"),
        ScalarValue::Bool(v) => v.to_string(),
        _ => return Err(UNSUPPORTED_TYPE),
    })
}

/// `items` を `, ` で区切り、後ろから積む（取り出しは前から）。
fn push_list<'v>(
    stack: &mut Vec<Piece<'v>>,
    open: &'static str,
    close: &'static str,
    items: impl DoubleEndedIterator<Item = Piece<'v>>,
) {
    stack.push(Piece::Text(close));
    let mut items = items.rev().peekable();
    while let Some(item) = items.next() {
        stack.push(item);
        if items.peek().is_some() {
            stack.push(Piece::Text(", "));
        }
    }
    stack.push(Piece::Text(open));
}

fn compare_operator(operator: BinaryOperator) -> Option<&'static str> {
    Some(match operator {
        BinaryOperator::Equal => "==",
        BinaryOperator::NotEqual => "!=",
        BinaryOperator::LessThan => "<",
        BinaryOperator::LessThanEqual => "<=",
        BinaryOperator::GreaterThan => ">",
        BinaryOperator::GreaterThanEqual => ">=",
        _ => return None,
    })
}

impl Translator<'_, '_> {
    /// 列ごとの葉の字句から、ベクトルか行列の初期化の字句を作る。スカラーはその字句のまま。
    fn assembled(&mut self, ty: &Type, columns: &[Vec<String>]) -> Result<String, &'static str> {
        if matches!(ty, Type::Scalar(_)) {
            return Ok(columns.iter().flatten().map(String::as_str).collect());
        }
        let Type::Matrix { rows, scalar, .. } = ty else {
            let parts: Vec<String> = columns.iter().map(|c| c.join(", ")).collect();
            return self.composite(ty, &parts.join(", "));
        };
        let column = Type::Vector {
            size: *rows,
            scalar: *scalar,
        };
        let mut built = Vec::with_capacity(columns.len());
        for parts in columns {
            built.push(self.composite(&column, &parts.join(", "))?);
        }
        self.composite(ty, &built.join(", "))
    }

    /// `, ` で区切った字句 `list` から、型 `ty` のまとまりの値の字句を作る。
    fn composite(&mut self, ty: &Type, list: &str) -> Result<String, &'static str> {
        let form = if matches!(ty, Type::Array { .. }) {
            Aggregate::Elements
        } else {
            Aggregate::Members
        };
        match self.dialect.composite(form, list) {
            Some(text) => Ok(text),
            None => self.constructed(ty, list),
        }
    }

    /// 式を書き、値の字句を返す。`target` は定数式の行き先の型。
    pub(super) fn value(
        &mut self,
        expression: &Expression,
        target: &Type,
    ) -> Result<Value, &'static str> {
        self.tick(expression.span)?;
        if self.stage(expression)? != Stage::Runtime {
            return match self.constant(expression, target)? {
                Some(value) => Ok(value),
                None => self.unevaluated(expression, target),
            };
        }
        match &expression.kind {
            ExpressionKind::Paren(inner) => self.value(inner, target),
            ExpressionKind::Identifier(i) => self.identifier(&i.name),
            ExpressionKind::Unary(u) => self.unary(u),
            ExpressionKind::Postfix(p) => self.postfix(expression, p),
            ExpressionKind::Binary(b) => self.binary(expression, b),
            ExpressionKind::Call(c) => self.call_value(c),
            _ => Err(UNSUPPORTED_EXPRESSION),
        }
    }

    fn stage(&self, expression: &Expression) -> Result<Stage, &'static str> {
        self.checker
            .expression(&self.locals, expression)
            .map(|t| t.stage)
            .map_err(failed)
    }

    pub(super) fn value_type(&self, expression: &Expression) -> Result<Type, &'static str> {
        self.checker
            .value(&self.locals, expression)
            .map(|t| t.ty)
            .map_err(failed)
    }

    /// 定数式と `override` の式は、評価した値のリテラルにする。まとまりの値は一時の変数に受ける。
    /// 評価が値を求めない式は `None`。
    #[inline(never)]
    fn constant(
        &mut self,
        expression: &Expression,
        target: &Type,
    ) -> Result<Option<Value>, &'static str> {
        let Some(value) = self
            .evaluator
            .evaluate(self.checker, &self.locals, expression)
            .map_err(failed)?
        else {
            return Ok(None);
        };
        let value = self
            .evaluator
            .convert(value, target, expression.span)
            .map_err(|_| UNSUPPORTED_TYPE)?;
        let ty = target.clone();
        if let ConstValue::Scalar(value) = &value {
            let text = scalar_literal(self.dialect, value)?;
            return Ok(Some(Value { text, ty }));
        }
        let spelled = self.type_name(&ty)?;
        if self.dialect.is_glsl() {
            let name = self.assigned_constant(&value, &ty, &spelled, expression.span)?;
            return Ok(Some(Value { text: name, ty }));
        }
        let literal = self.composite_literal(&value, expression.span)?;
        let name = self.temporary()?;
        let constant = self.dialect.constant();
        self.out
            .line(&format!("  {constant}{spelled} {name} = {literal};"))?;
        Ok(Some(Value { text: name, ty }))
    }

    /// 評価が値を求めない定数式（`bitcast` を含む式）は、呼び出しと括弧だけを実行時の形で書く。
    #[inline(never)]
    fn unevaluated(
        &mut self,
        expression: &Expression,
        target: &Type,
    ) -> Result<Value, &'static str> {
        let value = match &expression.kind {
            ExpressionKind::Paren(inner) => self.value(inner, target)?,
            ExpressionKind::Call(call) => self.call_value(call)?,
            _ => return Err(UNSUPPORTED_EXPRESSION),
        };
        if value.ty != *target {
            return Err(UNSUPPORTED_EXPRESSION);
        }
        Ok(value)
    }

    /// まとまりの定数の初期化の字句。明示のスタックでたどる。
    fn composite_literal(&self, value: &ConstValue, span: Span) -> Result<String, &'static str> {
        self.budget
            .tick(value.scalar_count(), span)
            .map_err(|_| super::cuda_c::TOO_MANY_STEPS)?;
        let brackets = |form| self.dialect.brackets(form).ok_or(FAILED);
        let (members_open, members_close) = brackets(Aggregate::Members)?;
        let (elements_open, elements_close) = brackets(Aggregate::Elements)?;
        let mut text = String::new();
        let mut stack = vec![Piece::Value(value)];
        while let Some(piece) = stack.pop() {
            match piece {
                Piece::Text(t) => text.push_str(t),
                Piece::Scalar(v) => text.push_str(&scalar_literal(self.dialect, v)?),
                Piece::Value(ConstValue::Scalar(v)) => {
                    text.push_str(&scalar_literal(self.dialect, v)?)
                }
                Piece::Value(ConstValue::Vector(items)) => {
                    let items = items.iter().map(Piece::Scalar);
                    push_list(&mut stack, members_open, members_close, items);
                }
                Piece::Value(ConstValue::Matrix(columns)) => {
                    stack.push(Piece::Text(members_close));
                    for (index, column) in columns.iter().enumerate().rev() {
                        let column = column.iter().map(Piece::Scalar);
                        push_list(&mut stack, members_open, members_close, column);
                        if index > 0 {
                            stack.push(Piece::Text(", "));
                        }
                    }
                    stack.push(Piece::Text(members_open));
                }
                Piece::Value(ConstValue::Array { items, .. }) => {
                    let items = items.iter().map(Piece::Value);
                    push_list(&mut stack, elements_open, elements_close, items);
                }
                Piece::Value(ConstValue::Struct { members, .. }) => {
                    let members = members.iter().map(Piece::Value);
                    push_list(&mut stack, members_open, members_close, members);
                }
                Piece::Value(ConstValue::BuiltinResult { .. }) => return Err(UNSUPPORTED_TYPE),
            }
            self.out.fits(text.len())?;
        }
        Ok(text)
    }

    /// まとまりの定数を、宣言と葉ごとの代入で一時の変数に作る（GLSL）。
    /// GLSL ES 3.10 に初期化の並びは無い。
    fn assigned_constant(
        &mut self,
        value: &ConstValue,
        ty: &Type,
        spelled: &str,
        span: Span,
    ) -> Result<String, &'static str> {
        let mut literals = self.scalar_literals(value, span)?.into_iter();
        let name = self.temporary()?;
        self.out.line(&format!("  {spelled} {name};"))?;
        self.leaves(ty, 0, false, |t, path, _, _| {
            let literal = literals.next().ok_or(FAILED)?;
            t.out.line(&format!("  {name}{path} = {literal};"))
        })?;
        // 葉と定数のスカラーは 1 対 1。
        if literals.next().is_some() {
            return Err(FAILED);
        }
        Ok(name)
    }

    /// まとまりの定数のスカラーの字句を、葉の順に並べる。明示のスタックでたどる。
    fn scalar_literals(&self, value: &ConstValue, span: Span) -> Result<Vec<String>, &'static str> {
        self.budget
            .tick(value.scalar_count(), span)
            .map_err(|_| super::cuda_c::TOO_MANY_STEPS)?;
        let mut literals = Vec::new();
        let mut length = 0usize;
        let mut stack = vec![Piece::Value(value)];
        while let Some(piece) = stack.pop() {
            let scalar = match piece {
                Piece::Scalar(v) | Piece::Value(ConstValue::Scalar(v)) => v,
                Piece::Value(ConstValue::Vector(items)) => {
                    stack.extend(items.iter().rev().map(Piece::Scalar));
                    continue;
                }
                Piece::Value(ConstValue::Matrix(columns)) => {
                    let scalars = columns.iter().rev().flat_map(|c| c.iter().rev());
                    stack.extend(scalars.map(Piece::Scalar));
                    continue;
                }
                Piece::Value(ConstValue::Array { items, .. }) => {
                    stack.extend(items.iter().rev().map(Piece::Value));
                    continue;
                }
                Piece::Value(ConstValue::Struct { members, .. }) => {
                    stack.extend(members.iter().rev().map(Piece::Value));
                    continue;
                }
                Piece::Value(ConstValue::BuiltinResult { .. }) | Piece::Text(_) => {
                    return Err(UNSUPPORTED_TYPE);
                }
            };
            let literal = scalar_literal(self.dialect, scalar)?;
            length = length.saturating_add(literal.len());
            self.out.fits(length)?;
            literals.push(literal);
        }
        Ok(literals)
    }

    /// 新しい一時の変数の名前。
    pub(super) fn temporary(&mut self) -> Result<String, &'static str> {
        let number = self.temporaries;
        self.temporaries = number.checked_add(1).ok_or(FAILED)?;
        Ok(format!("t{number}"))
    }

    /// `text` を新しい一時の変数へ受ける。
    fn bind(&mut self, ty: &Type, text: &str) -> Result<Value, &'static str> {
        let spelled = self.type_name(ty)?;
        let name = self.temporary()?;
        let constant = self.dialect.constant();
        self.out
            .line(&format!("  {constant}{spelled} {name} = {text};"))?;
        Ok(Value {
            text: name,
            ty: ty.clone(),
        })
    }

    /// 局所の宣言の番号と型。
    pub(super) fn declared(&self, name: &Ident) -> Result<(u32, Type), &'static str> {
        let local = self.resolution.declared_local(name).ok_or(FAILED)?;
        Ok((local, self.local_type(local)?))
    }

    fn local_type(&self, local: u32) -> Result<Type, &'static str> {
        match &self.locals.get(local).ok_or(FAILED)?.ty {
            Type::Reference { store, .. } => Ok((**store).clone()),
            ty => Ok(ty.clone()),
        }
    }

    /// 名前が指す、書き換わりうる場所。場所でなければ `None`。
    fn variable(&self, name: &Ident) -> Result<Option<Place>, &'static str> {
        Ok(match self.resolution.binding(name) {
            Some(Binding::Module(number)) => {
                if let Some(buffer) = self.buffers.get(&number) {
                    Some(Place {
                        root: Root::Buffer {
                            binding: buffer.binding,
                            offset: 0,
                            dynamic: String::new(),
                        },
                        ty: buffer.ty.clone(),
                        guard: String::new(),
                    })
                } else {
                    self.privates.get(&number).map(|(ty, _)| Place {
                        root: Root::Named(NamedPath::new(format!("p{number}"))),
                        ty: ty.clone(),
                        guard: String::new(),
                    })
                }
            }
            Some(Binding::Local(number))
                if self.resolution.local(number).map(|d| d.kind()) == Some(LocalKind::Var) =>
            {
                Some(Place {
                    root: Root::Named(NamedPath::new(format!("v{number}"))),
                    ty: self.local_type(number)?,
                    guard: String::new(),
                })
            }
            _ => None,
        })
    }

    /// 名前が指す組み込み値。
    fn builtin(&self, expression: &Expression) -> Option<Input> {
        let ExpressionKind::Identifier(ident) = &unparenthesized(expression).kind else {
            return None;
        };
        match self.resolution.binding(&ident.name) {
            Some(Binding::Local(number)) => self.inputs.get(&number).copied(),
            _ => None,
        }
    }

    /// ベクトルの組み込み値の成分の並び。1 成分はスカラー、ほかはベクトルを作る。
    fn builtin_vector(&mut self, input: Input, axes: &[u32]) -> Result<Value, &'static str> {
        let mut parts = Vec::with_capacity(axes.len());
        for &axis in axes {
            let axis = match axis {
                0 => 'x',
                1 => 'y',
                2 => 'z',
                _ => return Err(UNSUPPORTED_EXPRESSION),
            };
            parts.push(
                self.dialect
                    .component(input, axis)
                    .ok_or(UNSUPPORTED_EXPRESSION)?,
            );
        }
        let scalar = Scalar::Concrete(WgslScalar::U32);
        match parts.as_slice() {
            [one] => self.bind(&Type::Scalar(scalar), one),
            _ => {
                let ty = vector_of(parts.len(), scalar)?;
                let text = self.composite(&ty, &parts.join(", "))?;
                self.bind(&ty, &text)
            }
        }
    }

    /// 実行時の値を持つ名前。`var` とバッファの読み出しは一時の変数を返す。
    #[inline(never)]
    fn identifier(&mut self, name: &Ident) -> Result<Value, &'static str> {
        if let Some(place) = self.variable(name)? {
            return self.load(&place);
        }
        let Some(Binding::Local(number)) = self.resolution.binding(name) else {
            return Err(UNSUPPORTED_EXPRESSION);
        };
        // ポインタは出力の変数を持たないので、値としては使えない。
        if self.pointers.contains_key(&number) {
            return Err(UNSUPPORTED_EXPRESSION);
        }
        match self.resolution.local(number).map(|d| d.kind()) {
            Some(LocalKind::Let) => {}
            Some(LocalKind::Parameter) => match self.inputs.get(&number).copied() {
                Some(Input::LocalInvocationIndex) => {
                    return self.bind(&scalar_type(Kind::U32), self.dialect.local_index());
                }
                Some(input) => return self.builtin_vector(input, &[0, 1, 2]),
                None => {}
            },
            _ => return Err(UNSUPPORTED_EXPRESSION),
        }
        Ok(Value {
            text: format!("v{number}"),
            ty: self.local_type(number)?,
        })
    }

    /// `ty` の `index` 番目へ 1 段降りる。定数の添字・メンバー・まとめての読み書きは全部これを通る。
    ///
    /// `placed` のときは、バイトの位置も求める。
    fn descend(&self, ty: &Type, index: u32, placed: bool) -> Result<Step, &'static str> {
        self.step()?;
        let inside = |count: u32| {
            if index < count {
                Ok(())
            } else {
                Err(UNSUPPORTED_EXPRESSION)
            }
        };
        let (suffix, child, offset) = match ty {
            Type::Vector { size, scalar } => {
                inside(u32::try_from(size_len(*size)).map_err(|_| FAILED)?)?;
                let component = Type::Scalar(*scalar);
                let offset = self.element_offset(&component, index, placed)?;
                (format!(".m{index}"), component, offset)
            }
            Type::Matrix {
                columns,
                rows,
                scalar,
            } => {
                inside(u32::try_from(size_len(*columns)).map_err(|_| FAILED)?)?;
                let column = Type::Vector {
                    size: *rows,
                    scalar: *scalar,
                };
                let offset = self.element_offset(&column, index, placed)?;
                (format!(".m{index}"), column, offset)
            }
            Type::Array {
                element,
                count: ArrayCount::Fixed(count),
            } => {
                inside(*count)?;
                let offset = self.element_offset(element, index, placed)?;
                (format!(".e[{index}]"), (**element).clone(), offset)
            }
            Type::Struct(n) => {
                let entry = self.types.structs.get(n).ok_or(FAILED)?;
                let at = usize::try_from(index).map_err(|_| FAILED)?;
                let child = entry.members.get(at).ok_or(UNSUPPORTED_EXPRESSION)?;
                let offset = if placed {
                    *entry
                        .offsets
                        .as_ref()
                        .and_then(|o| o.get(at))
                        .ok_or(FAILED)?
                } else {
                    0
                };
                (format!(".m{index}"), child.clone(), offset)
            }
            _ => return Err(UNSUPPORTED_EXPRESSION),
        };
        Ok(Step {
            suffix,
            ty: child,
            offset,
        })
    }

    /// 要素の間隔に `index` を掛けた位置。間隔は [`HostLayout::array`] に任せる。
    fn element_offset(
        &self,
        element: &Type,
        index: u32,
        placed: bool,
    ) -> Result<u32, &'static str> {
        if !placed {
            return Ok(0);
        }
        let layout = layout_of(
            element,
            &self.layouts,
            self.counts,
            Mode::Any,
            &self.budget,
            Span::new(0, 0),
        )
        .map_err(layout_failed)?
        .ok_or(FAILED)?;
        HostLayout::array(&layout, Some(1))
            .ok()
            .and_then(|a| a.size())
            .and_then(|stride| stride.checked_mul(index))
            .ok_or(FAILED)
    }

    /// 場所を 1 段降りる。
    fn project_place(&self, place: Place, index: u32) -> Result<Place, &'static str> {
        let placed = matches!(place.root, Root::Buffer { .. });
        let step = self.descend(&place.ty, index, placed)?;
        let root = match place.root {
            Root::Named(mut path) => {
                self.out.fits(path.push(&step.suffix))?;
                Root::Named(path)
            }
            Root::Buffer {
                binding,
                offset,
                dynamic,
            } => Root::Buffer {
                binding,
                offset: offset.checked_add(step.offset).ok_or(FAILED)?,
                dynamic,
            },
        };
        Ok(Place {
            root,
            ty: step.ty,
            guard: place.guard,
        })
    }

    fn project(&self, operand: Operand, index: u32) -> Result<Operand, &'static str> {
        Ok(match operand {
            Operand::Place(place) => Operand::Place(self.project_place(place, index)?),
            Operand::Value(mut value) => {
                let step = self.descend(&value.ty, index, false)?;
                value.text.push_str(&step.suffix);
                self.out.fits(value.text.len())?;
                value.ty = step.ty;
                Operand::Value(value)
            }
        })
    }

    /// 定数の添字の値。実行時に決まる添字は断る。
    fn constant_index(&self, index: &Expression) -> Result<u32, &'static str> {
        if self.stage(index)? == Stage::Runtime {
            return Err(UNSUPPORTED_EXPRESSION);
        }
        let value = self
            .evaluator
            .evaluate(self.checker, &self.locals, index)
            .map_err(failed)?;
        let Some(ConstValue::Scalar(value)) = value else {
            return Err(UNSUPPORTED_EXPRESSION);
        };
        value
            .as_int()
            .and_then(|v| u32::try_from(v).ok())
            .ok_or(UNSUPPORTED_EXPRESSION)
    }

    /// [`Dialect::wide`] の型の一時の変数へ受ける。
    fn wide(&mut self, text: &str) -> Result<String, &'static str> {
        let name = self.temporary()?;
        let (constant, wide) = (self.dialect.constant(), self.dialect.wide());
        self.out
            .line(&format!("  {constant}{wide} {name} = {text};"))?;
        Ok(name)
    }

    /// 添字の値を [`Dialect::wide`] の型の字句にする。実行時の値は 1 回だけ評価して一時の変数に受ける。
    ///
    /// `i32` の負の値は範囲の外になる（[`Dialect::widened`]）。
    fn wide_index(&mut self, index: &Expression) -> Result<String, &'static str> {
        if self.stage(index)? != Stage::Runtime {
            return Ok(format!(
                "{}{}",
                self.constant_index(index)?,
                self.dialect.suffix()
            ));
        }
        let ty = self.value_type(index)?.concretize();
        let value = self.value(index, &ty)?;
        let text = self
            .dialect
            .widened(Kind::of(&value.ty)?, &value.text)
            .ok_or(UNSUPPORTED_EXPRESSION)?;
        self.wide(&text)
    }

    /// 出力の中で個数に照らす添字。実行時の添字の字句を場所へ足すのはここだけ。
    ///
    /// `index` は [`Self::wide_index`] が返した字句。
    #[inline(never)]
    fn indexed(&mut self, place: Place, index: String) -> Result<Place, &'static str> {
        let Place {
            mut root,
            ty,
            mut guard,
        } = place;
        let suffix = self.dialect.suffix();
        // (定数の個数か `None`, 子の型)
        let (fixed, child) = match &ty {
            Type::Vector { size, scalar } => (
                Some(u32::try_from(size_len(*size)).map_err(|_| FAILED)?),
                Type::Scalar(*scalar),
            ),
            Type::Matrix {
                columns,
                rows,
                scalar,
            } => (
                Some(u32::try_from(size_len(*columns)).map_err(|_| FAILED)?),
                Type::Vector {
                    size: *rows,
                    scalar: *scalar,
                },
            ),
            Type::Array { element, count } => match count {
                ArrayCount::Fixed(count) => (Some(*count), (**element).clone()),
                ArrayCount::Runtime => (None, (**element).clone()),
                _ => return Err(UNSUPPORTED_EXPRESSION),
            },
            _ => return Err(UNSUPPORTED_EXPRESSION),
        };
        let stride = match &root {
            Root::Buffer { .. } => self.element_offset(&child, 1, true)?,
            Root::Named(_) => 0,
        };
        let count = match fixed {
            Some(count) => format!("{count}{suffix}"),
            // `n<番号>` が配列の始まりより小さいときは 0 を選ぶ式を出す。
            None => match &root {
                Root::Buffer {
                    binding,
                    offset,
                    dynamic,
                } if dynamic.is_empty() && stride > 0 => {
                    let text = format!(
                        "n{binding} < {offset}{suffix} ? 0{suffix} : \
                        (n{binding} - {offset}{suffix}) / {stride}{suffix}"
                    );
                    self.wide(&text)?
                }
                _ => return Err(FAILED),
            },
        };
        let mut conditions = Vec::new();
        let used = if self.bounds_checks {
            conditions.push(format!("{index} < {count}"));
            index
        } else {
            // 個数が一時の変数のときは 0 でない条件も出し、`count - 1` を使わせない。
            let last = match fixed {
                Some(count) => format!("{}{suffix}", count.checked_sub(1).ok_or(FAILED)?),
                None => {
                    conditions.push(format!("{count} != 0{suffix}"));
                    format!("{count} - 1{suffix}")
                }
            };
            self.wide(&format!("{index} < {count} ? {index} : {last}"))?
        };
        for condition in conditions {
            if !guard.is_empty() {
                guard.push_str(" && ");
            }
            guard.push_str(&condition);
            self.out.fits(guard.len())?;
        }
        match &mut root {
            Root::Buffer { dynamic, .. } => {
                dynamic.push_str(&self.dialect.index_term(&used, stride)?);
                self.out.fits(dynamic.len())?;
            }
            Root::Named(path) => match (&ty, fixed) {
                (Type::Array { .. }, _) => {
                    self.out.fits(path.push(&format!(".e[{used}]")))?;
                }
                // ベクトルの成分と行列の列はメンバーなので、左辺値の 3 項の鎖にする。
                (_, Some(count)) => {
                    let last = count.checked_sub(1).ok_or(FAILED)?;
                    let current = self.dialect.named_read(&path.segments);
                    let mut length = self.dialect.chain_open().len();
                    for position in 0..last {
                        self.step()?;
                        let branch = self.dialect.chain_branch(&used, position, &current);
                        length = length.saturating_add(branch.len());
                        self.out.fits(length)?;
                    }
                    let tail = self.dialect.chain_last(&current, last);
                    path.length = length.saturating_add(tail.len());
                    self.out.fits(path.length)?;
                    path.segments.push(Segment::Member { index: used, last });
                    // ここの長さの数え方は `named_read` の組み立てと揃える。
                    debug_assert_eq!(path.length, self.dialect.named_read(&path.segments).len());
                }
                _ => return Err(FAILED),
            },
        }
        Ok(Place {
            root,
            ty: child,
            guard,
        })
    }

    /// 実行時の添字を当てる。値の基底は名前の道の場所にして、その場で読み出す。
    #[inline(never)]
    fn checked(&mut self, base: Operand, index: String) -> Result<Operand, &'static str> {
        match base {
            Operand::Place(place) => self.indexed(place, index).map(Operand::Place),
            Operand::Value(value) => {
                let place = Place {
                    root: Root::Named(NamedPath::new(value.text)),
                    ty: value.ty,
                    guard: String::new(),
                };
                let place = self.indexed(place, index)?;
                self.load(&place).map(Operand::Value)
            }
        }
    }

    /// ポインタの `let`。指す場所をここで 1 回だけ求め、`local` の番号で控える。ポインタの宣言は出力しない。
    ///
    /// `&` の後の根が `var` かバッファの名前である形だけを受ける。
    #[inline(never)]
    pub(super) fn pointer_let(
        &mut self,
        local: u32,
        store: &Type,
        initializer: &Expression,
    ) -> Result<(), &'static str> {
        let ExpressionKind::Unary(unary) = &unparenthesized(initializer).kind else {
            return Err(UNSUPPORTED_EXPRESSION);
        };
        if !matches!(unary.operators.as_slice(), [o] if o.operator == UnaryOperator::AddressOf) {
            return Err(UNSUPPORTED_EXPRESSION);
        }
        let mut root = &*unary.operand;
        loop {
            match &root.kind {
                ExpressionKind::Paren(inner) => root = inner,
                ExpressionKind::Postfix(p) => root = &p.base,
                ExpressionKind::Identifier(i) if self.variable(&i.name)?.is_some() => break,
                _ => return Err(UNSUPPORTED_EXPRESSION),
            }
        }
        let place = self.place(&unary.operand)?;
        if place.ty != *store {
            return Err(FAILED);
        }
        self.pointers.insert(local, place);
        Ok(())
    }

    /// 式がポインタの `let` の名前（括弧は可）なら、指す場所。
    #[inline(never)]
    fn pointee(&self, expression: &Expression) -> Option<Place> {
        let ExpressionKind::Identifier(ident) = &unparenthesized(expression).kind else {
            return None;
        };
        match self.resolution.binding(&ident.name) {
            Some(Binding::Local(number)) => self.pointers.get(&number).cloned(),
            _ => None,
        }
    }

    /// `*p` の形なら、指す場所。
    #[inline(never)]
    fn dereferenced(&self, unary: &UnaryExpression) -> Option<Place> {
        match unary.operators.as_slice() {
            [o] if o.operator == UnaryOperator::Indirection => self.pointee(&unary.operand),
            _ => None,
        }
    }

    /// ポインタの指す値を読み出す。
    #[inline(never)]
    fn load_pointee(&mut self, pointer: &Expression) -> Result<Value, &'static str> {
        let place = self.pointee(pointer).ok_or(UNSUPPORTED_EXPRESSION)?;
        self.load(&place)
    }

    /// 後置の式の基底。書き換わりうるものは、読み出さずに場所のまま返す。
    fn operand(&mut self, expression: &Expression) -> Result<Operand, &'static str> {
        self.tick(expression.span)?;
        match &expression.kind {
            ExpressionKind::Paren(inner) => self.operand(inner),
            ExpressionKind::Postfix(p) => self.accessed(p),
            ExpressionKind::Identifier(i) => match self.variable(&i.name)? {
                Some(place) => Ok(Operand::Place(place)),
                None => match self.pointee(expression) {
                    Some(place) => Ok(Operand::Place(place)),
                    None => self.operand_value(expression),
                },
            },
            ExpressionKind::Unary(u) => match self.dereferenced(u) {
                Some(place) => Ok(Operand::Place(place)),
                None => self.operand_value(expression),
            },
            _ => self.operand_value(expression),
        }
    }

    #[inline(never)]
    fn operand_value(&mut self, expression: &Expression) -> Result<Operand, &'static str> {
        let ty = self.value_type(expression)?.concretize();
        self.value(expression, &ty).map(Operand::Value)
    }

    /// 後置の指定を順に当てる。
    #[inline(never)]
    fn accessed(&mut self, postfix: &PostfixExpression) -> Result<Operand, &'static str> {
        let mut accessors = postfix.accessors.as_slice();
        // 実行時の添字は、ベクトル全体を組んでから照らす道を通す。
        let direct = match accessors.first() {
            Some(Accessor::Index { index, .. }) => self.stage(index)? != Stage::Runtime,
            _ => true,
        };
        let mut current = match (self.builtin(&postfix.base), accessors.split_first()) {
            (Some(input), Some((first, rest))) if direct => {
                let axes = match first {
                    Accessor::Member(member) => member.text(self.source).and_then(components),
                    Accessor::Index { index, .. } => Some(vec![self.constant_index(index)?]),
                };
                accessors = rest;
                Operand::Value(self.builtin_vector(input, &axes.ok_or(UNSUPPORTED_EXPRESSION)?)?)
            }
            _ => self.operand(&postfix.base)?,
        };
        for accessor in accessors {
            current = self.access(current, accessor, std::convert::identity)?;
        }
        Ok(current)
    }

    /// 後置の指定を 1 つ当てる。
    ///
    /// `refused` は、指定を当てられないときの句を呼び出し元の句に直す。添字の式そのものの
    /// エラーは通さず、そのまま返す。
    fn access(
        &mut self,
        current: Operand,
        accessor: &Accessor,
        refused: fn(&'static str) -> &'static str,
    ) -> Result<Operand, &'static str> {
        let ty = match &current {
            Operand::Place(place) => &place.ty,
            Operand::Value(value) => &value.ty,
        };
        match accessor {
            Accessor::Index { index, span } => {
                self.tick(*span)?;
                let unsized_array = matches!(
                    ty,
                    Type::Array {
                        count: ArrayCount::Runtime,
                        ..
                    }
                );
                if unsized_array || self.stage(index)? == Stage::Runtime {
                    let index = self.wide_index(index)?;
                    return self.checked(current, index).map_err(refused);
                }
                let index = self.constant_index(index)?;
                self.project(current, index).map_err(refused)
            }
            Accessor::Member(member) => {
                self.tick(member.span)?;
                let name = member.text(self.source).ok_or(FAILED)?;
                match ty {
                    Type::Struct(n) => {
                        let index = self
                            .types
                            .structs
                            .get(n)
                            .and_then(|s| s.names.get(name))
                            .copied()
                            .ok_or(FAILED)?;
                        self.project(current, index).map_err(refused)
                    }
                    Type::Vector { scalar, .. } => {
                        let scalar = *scalar;
                        let picked =
                            components(name).ok_or_else(|| refused(UNSUPPORTED_EXPRESSION))?;
                        match picked.as_slice() {
                            [one] => self.project(current, *one),
                            _ => self.swizzle(current, scalar, &picked),
                        }
                        .map_err(refused)
                    }
                    _ => Err(refused(UNSUPPORTED_EXPRESSION)),
                }
            }
        }
    }

    /// 2 成分以上の入れ替え。基底を読んでから新しい一時の変数に組む。
    fn swizzle(
        &mut self,
        current: Operand,
        scalar: Scalar,
        picked: &[u32],
    ) -> Result<Operand, &'static str> {
        let base = match current {
            Operand::Place(place) => self.load(&place)?,
            Operand::Value(value) => value,
        };
        let mut parts = Vec::with_capacity(picked.len());
        for &index in picked {
            let step = self.descend(&base.ty, index, false)?;
            parts.push(format!("{}{}", base.text, step.suffix));
        }
        let ty = vector_of(picked.len(), scalar)?;
        let text = self.composite(&ty, &parts.join(", "))?;
        self.bind(&ty, &text).map(Operand::Value)
    }

    #[inline(never)]
    fn postfix(
        &mut self,
        expression: &Expression,
        postfix: &PostfixExpression,
    ) -> Result<Value, &'static str> {
        let value = match self.accessed(postfix)? {
            Operand::Place(place) => self.load(&place)?,
            Operand::Value(value) => value,
        };
        if value.ty != self.value_type(expression)?.concretize() {
            return Err(FAILED);
        }
        Ok(value)
    }

    /// まとまりの型のスカラーの葉を順にたどり、道・型・バイトの位置を `emit` へ渡す。
    ///
    /// 持つのは深さの分のスタックと道の文字列 1 本だけで、個数の分の一覧は作らない。
    /// `placed` でないときは、バイトの位置を求めない。
    fn leaves<F>(
        &mut self,
        ty: &Type,
        offset: u32,
        placed: bool,
        mut emit: F,
    ) -> Result<(), &'static str>
    where
        F: FnMut(&mut Self, &str, Kind, u32) -> Result<(), &'static str>,
    {
        // (型, 位置, 次の子の番号, 道の長さ)
        let mut stack = vec![(ty.clone(), offset, 0u32, 0usize)];
        let mut path = String::new();
        while let Some((ty, offset, next, length)) = stack.last_mut() {
            let count = match ty {
                Type::Vector { size, .. } => size_len(*size),
                Type::Matrix { columns, .. } => size_len(*columns),
                Type::Array {
                    count: ArrayCount::Fixed(n),
                    ..
                } => usize::try_from(*n).map_err(|_| FAILED)?,
                Type::Struct(n) => self.types.structs.get(n).ok_or(FAILED)?.members.len(),
                Type::Scalar(_) => {
                    let (kind, offset, length) = (Kind::of(ty)?, *offset, *length);
                    self.step()?;
                    emit(self, &path, kind, offset)?;
                    stack.pop();
                    path.truncate(stack.last().map_or(0, |f| f.3).min(length));
                    continue;
                }
                _ => return Err(FAILED),
            };
            if usize::try_from(*next).map_err(|_| FAILED)? >= count {
                stack.pop();
                path.truncate(stack.last().map_or(0, |f| f.3));
                continue;
            }
            let step = self.descend(ty, *next, placed)?;
            *next = next.checked_add(1).ok_or(FAILED)?;
            let offset = offset.checked_add(step.offset).ok_or(FAILED)?;
            path.truncate(*length);
            path.push_str(&step.suffix);
            stack.push((step.ty, offset, 0, path.len()));
        }
        Ok(())
    }

    /// 場所を読み出す。条件があるときは 0 で始めた変数に、条件の中でだけ入れる。
    fn load(&mut self, place: &Place) -> Result<Value, &'static str> {
        let guarded = !place.guard.is_empty();
        if !guarded {
            match &place.root {
                Root::Named(path) => {
                    let read = self.dialect.named_read(&path.segments);
                    return self.bind(&place.ty, &read);
                }
                Root::Buffer {
                    binding,
                    offset,
                    dynamic,
                } => {
                    if let Ok(kind) = Kind::of(&place.ty) {
                        let access = self.dialect.buffer_load(*binding, *offset, dynamic, kind)?;
                        return self.bind(&place.ty, &access);
                    }
                }
            }
        }
        let spelled = self.type_name(&place.ty)?;
        let name = self.temporary()?;
        let initial = if guarded {
            format!(" = {}", zero(self.dialect, &place.ty, &spelled))
        } else {
            String::new()
        };
        self.out.line(&format!("  {spelled} {name}{initial};"))?;
        self.open_guard(place)?;
        match &place.root {
            Root::Named(path) => {
                let read = self.dialect.named_read(&path.segments);
                self.out.line(&format!("  {name} = {read};"))?;
            }
            Root::Buffer {
                binding,
                offset,
                dynamic,
            } => self.leaves(&place.ty, *offset, true, |t, path, kind, offset| {
                let access = t.dialect.buffer_load(*binding, offset, dynamic, kind)?;
                t.out.line(&format!("  {name}{path} = {access};"))
            })?,
        }
        self.close_guard(place)?;
        Ok(Value {
            text: name,
            ty: place.ty.clone(),
        })
    }

    /// `text` は後で書き換わらない値。条件があるときは、条件の中でだけ書く。
    fn store(&mut self, place: &Place, text: &str) -> Result<(), &'static str> {
        self.open_guard(place)?;
        match &place.root {
            Root::Named(path) => {
                for line in self.dialect.named_write(&path.segments, text) {
                    self.out.line(&format!("  {line}"))?;
                }
            }
            // バッファへは葉ごとに書き、詰め物には書かない。
            Root::Buffer {
                binding,
                offset,
                dynamic,
            } => {
                if let Ok(kind) = Kind::of(&place.ty) {
                    let statement = self
                        .dialect
                        .buffer_store(*binding, *offset, dynamic, kind, text)?;
                    self.out.line(&format!("  {statement}"))?;
                } else {
                    self.leaves(&place.ty, *offset, true, |t, path, kind, offset| {
                        let value = format!("{text}{path}");
                        let statement = t
                            .dialect
                            .buffer_store(*binding, offset, dynamic, kind, &value)?;
                        t.out.line(&format!("  {statement}"))
                    })?;
                }
            }
        }
        self.close_guard(place)
    }

    fn open_guard(&mut self, place: &Place) -> Result<(), &'static str> {
        if place.guard.is_empty() {
            return Ok(());
        }
        self.out.line(&format!("  if ({}) {{", place.guard))
    }

    fn close_guard(&mut self, place: &Place) -> Result<(), &'static str> {
        if place.guard.is_empty() {
            return Ok(());
        }
        self.out.line("  }")
    }

    /// 単項演算。内側の演算子から順に当てる。まとまりは成分ごと。
    #[inline(never)]
    fn unary(&mut self, unary: &UnaryExpression) -> Result<Value, &'static str> {
        // 一番内側が `*` のときは、ポインタの指す値を読んでから残りを当てる。
        let (operators, mut current) = match unary.operators.split_last() {
            Some((inner, rest)) if inner.operator == UnaryOperator::Indirection => {
                (rest, self.load_pointee(&unary.operand)?)
            }
            _ => {
                let ty = self.value_type(&unary.operand)?.concretize();
                let value = self.value(&unary.operand, &ty)?;
                (unary.operators.as_slice(), value)
            }
        };
        for operation in operators.iter().rev() {
            self.tick(operation.operator_span)?;
            let leaf = current.ty.leaf_scalar().ok_or(UNSUPPORTED_EXPRESSION)?;
            let kind = Kind::of(&Type::Scalar(leaf))?;
            let apply = |x: String| -> Result<String, &'static str> {
                Ok(match (operation.operator, kind) {
                    (UnaryOperator::Negation, Kind::I32) => {
                        let negated = format!("(0u - {})", self.dialect.cast(Kind::U32, &x));
                        self.dialect.cast(Kind::I32, &negated)
                    }
                    (UnaryOperator::Negation, Kind::F32) => format!("-{x}"),
                    (UnaryOperator::LogicalNot, Kind::Bool) => format!("!{x}"),
                    (UnaryOperator::Complement, Kind::I32 | Kind::U32) => format!("~{x}"),
                    _ => return Err(UNSUPPORTED_EXPRESSION),
                })
            };
            let text = if matches!(current.ty, Type::Scalar(_)) {
                apply(current.text.clone())?
            } else {
                let mut columns = leaf_paths(&current.ty);
                for path in columns.iter_mut().flatten() {
                    self.step()?;
                    *path = apply(format!("{}{path}", current.text))?;
                }
                self.assembled(&current.ty, &columns)?
            };
            current = self.bind(&current.ty, &text)?;
        }
        Ok(current)
    }

    /// 頭から続く実行時でない項をまとめた式。2 項以上あるときだけ作る。
    #[inline(never)]
    fn constant_head(
        &self,
        expression: &Expression,
        binary: &BinaryExpression,
    ) -> Result<(usize, Option<Expression>), &'static str> {
        if self.stage(&binary.first)? == Stage::Runtime {
            return Ok((0, None));
        }
        let mut count = 0;
        for operand in &binary.rest {
            if self.stage(&operand.operand)? == Stage::Runtime {
                break;
            }
            count += 1;
        }
        let head = match binary.rest.get(..count) {
            Some(rest) if !rest.is_empty() => Some(Expression {
                kind: ExpressionKind::Binary(BinaryExpression {
                    first: binary.first.clone(),
                    rest: rest.to_vec(),
                }),
                span: expression.span,
            }),
            _ => None,
        };
        Ok((count, head))
    }

    /// 二項演算の鎖を左から畳む。
    #[inline(never)]
    fn binary(
        &mut self,
        expression: &Expression,
        binary: &BinaryExpression,
    ) -> Result<Value, &'static str> {
        let (count, head) = self.constant_head(expression, binary)?;
        let head = head.as_ref().unwrap_or(&binary.first);
        let mut ty = self.value_type(head)?;
        let mut current: Option<Value> = None;
        for operand in binary.rest.iter().skip(count) {
            self.tick(operand.operator_span)?;
            let right_type = self.value_type(&operand.operand)?;
            let result_type =
                binary_type(operand.operator, &ty, &right_type).ok_or(UNSUPPORTED_EXPRESSION)?;
            // 定数の側の葉の行き先は、比較の項では左右の共通の型、ほかは結果の葉の型。
            let leaf = if compare_operator(operand.operator).is_some() {
                ty.leaf_scalar()
                    .zip(right_type.leaf_scalar())
                    .and_then(|(a, b)| a.combine(b))
            } else {
                result_type.leaf_scalar()
            }
            .ok_or(UNSUPPORTED_TYPE)?
            .concretize();
            let left = match current.take() {
                Some(value) => value,
                None => self.value(head, &retyped(&ty, leaf))?,
            };
            current = Some(match operand.operator {
                BinaryOperator::ShortCircuitAnd | BinaryOperator::ShortCircuitOr => {
                    self.short_circuit(operand.operator, &left, &operand.operand)?
                }
                operator => {
                    let side = retyped(&right_type, right_leaf(operator, leaf));
                    let right = self.value(&operand.operand, &side)?;
                    self.operation(operator, &left, &right, &result_type.concretize())?
                }
            });
            ty = result_type;
        }
        current.ok_or(FAILED)
    }

    /// `&&`・`||` を `if` の形で書く。
    #[inline(never)]
    fn short_circuit(
        &mut self,
        operator: BinaryOperator,
        left: &Value,
        right: &Expression,
    ) -> Result<Value, &'static str> {
        let name = self.temporary()?;
        self.out.line(&format!("  bool {name} = {};", left.text))?;
        let not = if operator == BinaryOperator::ShortCircuitOr {
            "!"
        } else {
            ""
        };
        self.out.line(&format!("  if ({not}{name}) {{"))?;
        let right = self.value(right, &scalar_type(Kind::Bool))?;
        self.out.line(&format!("  {name} = {};", right.text))?;
        self.out.line("  }")?;
        Ok(Value {
            text: name,
            ty: scalar_type(Kind::Bool),
        })
    }

    /// 短絡しない二項演算 1 つ。整数は C++ の未定義の動きの無い形にする（[`scalar_operation`]）。
    #[inline(never)]
    fn operation(
        &mut self,
        operator: BinaryOperator,
        left: &Value,
        right: &Value,
        result: &Type,
    ) -> Result<Value, &'static str> {
        let linear = operator == BinaryOperator::Multiply
            && matches!(
                (&left.ty, &right.ty),
                (
                    Type::Matrix { .. },
                    Type::Matrix { .. } | Type::Vector { .. }
                ) | (Type::Vector { .. }, Type::Matrix { .. })
            );
        if linear {
            return self.product(left, right, result);
        }
        let leaf = result.leaf_scalar().ok_or(UNSUPPORTED_TYPE)?;
        let kind = Kind::of(&Type::Scalar(leaf))?;
        if matches!(result, Type::Scalar(_)) {
            let text = scalar_operation(self.dialect, operator, kind, &left.text, &right.text)?;
            return self.bind(result, &text);
        }
        // 初期化の中の `bool` の `&`・`|` は `int` になるので、戻す。
        let narrows =
            kind == Kind::Bool && matches!(operator, BinaryOperator::And | BinaryOperator::Or);
        let mut columns = leaf_paths(result);
        for path in columns.iter_mut().flatten() {
            self.step()?;
            let (a, b) = (side(left, path), side(right, path));
            let text = scalar_operation(self.dialect, operator, kind, &a, &b)?;
            *path = if narrows {
                self.dialect.cast(Kind::Bool, &format!("({text})"))
            } else {
                text
            };
        }
        let text = self.assembled(result, &columns)?;
        self.bind(result, &text)
    }

    /// 行列の積。列優先の並びで、成分ごとの積和を書く。
    #[inline(never)]
    fn product(
        &mut self,
        left: &Value,
        right: &Value,
        result: &Type,
    ) -> Result<Value, &'static str> {
        // 左は `rows` 行 `inner` 列、右は `inner` 行 `columns` 列。ベクトルは 1 行か 1 列。
        let (rows, inner, row_vector) = match &left.ty {
            Type::Matrix { columns, rows, .. } => (size_len(*rows), size_len(*columns), false),
            Type::Vector { size, .. } => (1, size_len(*size), true),
            _ => return Err(FAILED),
        };
        let (columns, column_vector) = match &right.ty {
            Type::Matrix { columns, .. } => (size_len(*columns), false),
            Type::Vector { .. } => (1, true),
            _ => return Err(FAILED),
        };
        let mut built = Vec::with_capacity(columns);
        for c in 0..columns {
            let mut column = Vec::with_capacity(rows);
            for r in 0..rows {
                let mut terms = Vec::with_capacity(inner);
                for k in 0..inner {
                    self.step()?;
                    let a = if row_vector {
                        format!("{}.m{k}", left.text)
                    } else {
                        format!("{}.m{k}.m{r}", left.text)
                    };
                    let b = if column_vector {
                        format!("{}.m{k}", right.text)
                    } else {
                        format!("{}.m{c}.m{k}", right.text)
                    };
                    terms.push(format!("{a} * {b}"));
                }
                column.push(terms.join(" + "));
            }
            built.push(column);
        }
        // ベクトルの結果は、並びを 1 本にする。
        if matches!(result, Type::Vector { .. }) {
            built = vec![built.into_iter().flatten().collect()];
        }
        let text = self.assembled(result, &built)?;
        self.bind(result, &text)
    }

    /// 呼ぶ先が利用者の関数なら、その宣言の添字。
    fn user_function(&self, call: &CallExpression) -> Option<u32> {
        let Some(Binding::Module(number)) = self.resolution.binding(&call.callee.name) else {
            return None;
        };
        self.declared_function(number).then_some(number)
    }

    /// 引数を左から順に一時の変数へ受け、呼び出しの字句と返り値の型を返す。
    fn call(
        &mut self,
        number: u32,
        call: &CallExpression,
    ) -> Result<(String, Option<Type>), &'static str> {
        let checker = self.checker;
        let parameters = checker.function_params(number).ok_or(FAILED)?;
        let result = checker.function_return(number).ok_or(FAILED)?;
        let mut arguments = Vec::with_capacity(parameters.len());
        for (argument, ty) in call.arguments.iter().zip(parameters) {
            let value = self.value(argument, ty)?;
            arguments.push(self.bind(ty, &value.text)?.text);
        }
        let mut list: Vec<String> = self
            .resource_list(number)?
            .into_iter()
            .map(|(_, passed)| passed)
            .collect();
        list.append(&mut arguments);
        Ok((format!("f{number}({})", list.join(", ")), result))
    }

    /// 式の呼び出し。呼ぶ先は綴りではなく名前の解決の結果で分ける。
    #[inline(never)]
    fn call_value(&mut self, call: &CallExpression) -> Result<Value, &'static str> {
        match self.resolution.binding(&call.callee.name) {
            Some(Binding::Module(number)) if self.declared_function(number) => {
                let (text, result) = self.call(number, call)?;
                self.bind(&result.ok_or(FAILED)?, &text)
            }
            Some(Binding::BuiltinFunction) => self.builtin_function(call),
            Some(Binding::PredeclaredType | Binding::TypeGenerator | Binding::Module(_)) => {
                self.construct(call)
            }
            _ => Err(UNSUPPORTED_EXPRESSION),
        }
    }

    /// 組み込み関数か型の構築の引数 1 つを `parameter` の型の値として受ける。
    fn argument(&mut self, argument: &Expression, parameter: &Type) -> Result<Value, &'static str> {
        let value = self.value(argument, parameter)?;
        if value.ty != *parameter {
            return Err(FAILED);
        }
        Ok(value)
    }

    /// 引数を左から順に受ける。返る字句は、後で書き換わらないので何度でも使える。
    fn arguments(
        &mut self,
        call: &CallExpression,
        parameters: &[Type],
    ) -> Result<Vec<Value>, &'static str> {
        if parameters.len() != call.arguments.len() {
            return Err(FAILED);
        }
        let mut values = Vec::with_capacity(parameters.len());
        for (argument, parameter) in call.arguments.iter().zip(parameters) {
            self.step()?;
            values.push(self.argument(argument, &parameter.concretize())?);
        }
        Ok(values)
    }

    /// 組み込み関数。ここに並ぶ語と型の組の外は断る。
    #[inline(never)]
    fn builtin_function(&mut self, call: &CallExpression) -> Result<Value, &'static str> {
        let typed = self
            .checker
            .call_typed(&self.locals, call)
            .map_err(failed)?;
        let (Some(parameters), Some(result)) = (typed.parameters, typed.result) else {
            return Err(UNSUPPORTED_EXPRESSION);
        };
        let result = result.ty.concretize();
        let args = self.arguments(call, &parameters)?;
        let name = call.callee.name.text(self.source).ok_or(FAILED)?;
        let text = match name {
            "dot" => self.dot(&args)?,
            "all" => self.folded(&args, " && ")?,
            "any" => self.folded(&args, " || ")?,
            "bitcast" => self.bitcast(&args, &result)?,
            _ => self.componentwise(name, &args, &result)?,
        };
        self.bind(&result, &text)
    }

    /// 成分ごとの語。型は最初の引数の葉で分ける。
    fn componentwise(
        &mut self,
        name: &str,
        args: &[Value],
        result: &Type,
    ) -> Result<String, &'static str> {
        if !matches!(result, Type::Scalar(_) | Type::Vector { .. }) {
            return Err(UNSUPPORTED_EXPRESSION);
        }
        let kind = leaf_of(&args.first().ok_or(FAILED)?.ty)?;
        let mut columns = leaf_paths(result);
        for path in columns.iter_mut().flatten() {
            self.step()?;
            let parts: Vec<String> = args.iter().map(|a| side(a, path)).collect();
            *path = builtin_leaf(self.dialect, name, kind, &parts)?;
            self.out.fits(path.len())?;
        }
        self.assembled(result, &columns)
    }

    /// 内積。`i32` は `unsigned int` で掛けて足してから戻す。
    fn dot(&mut self, args: &[Value]) -> Result<String, &'static str> {
        let [a, b] = args else {
            return Err(FAILED);
        };
        let kind = leaf_of(&a.ty)?;
        let mut terms = Vec::new();
        for path in leaf_paths(&a.ty).iter().flatten() {
            self.step()?;
            let (x, y) = (side(a, path), side(b, path));
            terms.push(match kind {
                Kind::F32 | Kind::U32 => format!("{x} * {y}"),
                Kind::I32 => {
                    let x = self.dialect.cast(Kind::U32, &x);
                    format!("{x} * {}", self.dialect.cast(Kind::U32, &y))
                }
                Kind::Bool => return Err(UNSUPPORTED_EXPRESSION),
            });
        }
        let sum = terms.join(" + ");
        Ok(if kind == Kind::I32 {
            self.dialect.cast(Kind::I32, &format!("({sum})"))
        } else {
            sum
        })
    }

    /// `all`・`any`。`bool` の成分を `joint` でつなぐ。
    fn folded(&mut self, args: &[Value], joint: &str) -> Result<String, &'static str> {
        let [value] = args else {
            return Err(FAILED);
        };
        let mut parts = Vec::new();
        for path in leaf_paths(&value.ty).iter().flatten() {
            self.step()?;
            parts.push(side(value, path));
        }
        Ok(parts.join(joint))
    }

    /// `bitcast`。引数と同じ形の 32 ビットの型の間だけを、成分ごとに別の型にする。
    fn bitcast(&mut self, args: &[Value], result: &Type) -> Result<String, &'static str> {
        let [value] = args else {
            return Err(FAILED);
        };
        let (from, to) = (leaf_of(&value.ty)?, leaf_of(result)?);
        if retyped(&value.ty, Scalar::Concrete(to.wgsl())) != *result {
            return Err(UNSUPPORTED_EXPRESSION);
        }
        let mut columns = leaf_paths(result);
        for path in columns.iter_mut().flatten() {
            self.step()?;
            *path = reinterpreted(self.dialect, from, to, &side(value, path))?;
        }
        self.assembled(result, &columns)
    }

    /// 型を呼ぶ形。引数が仮引数の型を持てば並べて作り、持たなければ 1 つの値を変換する。
    #[inline(never)]
    fn construct(&mut self, call: &CallExpression) -> Result<Value, &'static str> {
        let typed = self
            .checker
            .call_typed(&self.locals, call)
            .map_err(failed)?;
        let result = typed.result.ok_or(FAILED)?.ty.concretize();
        match typed.parameters {
            Some(parameters) => self.compose(call, &result, &parameters),
            None => self.convert(call, &result),
        }
    }

    /// 引数 1 つの変換と複製。
    #[inline(never)]
    fn convert(&mut self, call: &CallExpression, result: &Type) -> Result<Value, &'static str> {
        let [argument] = call.arguments.as_slice() else {
            return Err(UNSUPPORTED_EXPRESSION);
        };
        let source = self.value_type(argument)?.concretize();
        let value = self.argument(argument, &source)?;
        if matches!(result, Type::Matrix { .. }) && value.ty == *result {
            return Ok(value);
        }
        if !matches!(result, Type::Scalar(_) | Type::Vector { .. }) {
            return Err(UNSUPPORTED_EXPRESSION);
        }
        let (from, to) = (leaf_of(&value.ty)?, leaf_of(result)?);
        let mut columns = leaf_paths(result);
        for path in columns.iter_mut().flatten() {
            self.step()?;
            *path = converted(self.dialect, from, to, &side(&value, path))?;
        }
        let text = self.assembled(result, &columns)?;
        self.bind(result, &text)
    }

    /// 引数の並びから、ベクトル・行列・固定長の配列・構造体を作る。
    #[inline(never)]
    fn compose(
        &mut self,
        call: &CallExpression,
        result: &Type,
        parameters: &[Type],
    ) -> Result<Value, &'static str> {
        let args = self.arguments(call, parameters)?;
        let text = match result {
            Type::Vector { .. } | Type::Matrix { .. } => {
                // ベクトルの引数は成分に開き、行列は行の数ごとに列へ区切る。
                let mut leaves = Vec::new();
                for value in &args {
                    for path in leaf_paths(&value.ty).iter().flatten() {
                        self.step()?;
                        leaves.push(side(value, path));
                    }
                }
                let height = match result {
                    Type::Matrix { rows, .. } => size_len(*rows),
                    _ => leaves.len().max(1),
                };
                let columns: Vec<Vec<String>> = leaves.chunks(height).map(<[_]>::to_vec).collect();
                self.assembled(result, &columns)?
            }
            Type::Array { .. } | Type::Struct(_) => {
                let parts: Vec<&str> = args.iter().map(|a| a.text.as_str()).collect();
                self.composite(result, &parts.join(", "))?
            }
            _ => return Err(UNSUPPORTED_EXPRESSION),
        };
        self.bind(result, &text)
    }

    /// 呼び出し文。返り値があれば一時の変数に受ける。
    #[inline(never)]
    pub(super) fn call_statement(&mut self, call: &CallExpression) -> Result<(), &'static str> {
        self.tick(call.span)?;
        let number = self.user_function(call).ok_or(UNSUPPORTED_STATEMENT)?;
        let (text, result) = self.call(number, call)?;
        match result {
            Some(ty) => self.bind(&ty, &text).map(|_| ()),
            None => self.out.line(&format!("  {text};")),
        }
    }

    /// `return 式;`。
    #[inline(never)]
    pub(super) fn return_value(&mut self, expression: &Expression) -> Result<(), &'static str> {
        let ty = self.returns.clone().ok_or(FAILED)?;
        let value = self.value(expression, &ty)?;
        self.out.line(&format!("  return {};", value.text))
    }

    /// 代入の左辺。局所の `var`・`var<private>`・バッファ（ポインタを通すものを含む）と、その成分・メンバー・添字を受ける。
    fn place(&mut self, target: &Expression) -> Result<Place, &'static str> {
        self.tick(target.span)?;
        match &target.kind {
            ExpressionKind::Paren(inner) => self.place(inner),
            ExpressionKind::Identifier(i) => self.variable(&i.name)?.ok_or(UNSUPPORTED_TARGET),
            ExpressionKind::Unary(u) => self.dereferenced(u).ok_or(UNSUPPORTED_TARGET),
            ExpressionKind::Postfix(p) => {
                let base = match self.pointee(&p.base) {
                    Some(place) => place,
                    None => self.place(&p.base)?,
                };
                let mut current = Operand::Place(base);
                for accessor in &p.accessors {
                    current = self.access(current, accessor, as_target)?;
                }
                match current {
                    Operand::Place(place) => Ok(place),
                    Operand::Value(_) => Err(UNSUPPORTED_TARGET),
                }
            }
            _ => Err(UNSUPPORTED_TARGET),
        }
    }

    /// 代入と `_ = e`。複合の代入は、左辺を読み出してから右辺を評価する。
    pub(super) fn assignment(
        &mut self,
        assignment: &AssignmentStatement,
    ) -> Result<(), &'static str> {
        let Some(target) = &assignment.target else {
            let ty = self.value_type(&assignment.value)?.concretize();
            self.type_name(&ty)?;
            return self.value(&assignment.value, &ty).map(|_| ());
        };
        let operator = match assignment.operator {
            AssignmentOperator::Assign => None,
            AssignmentOperator::Add => Some(BinaryOperator::Add),
            AssignmentOperator::Subtract => Some(BinaryOperator::Subtract),
            AssignmentOperator::Multiply => Some(BinaryOperator::Multiply),
            AssignmentOperator::Divide => Some(BinaryOperator::Divide),
            AssignmentOperator::Modulo => Some(BinaryOperator::Modulo),
            AssignmentOperator::ShiftLeft => Some(BinaryOperator::ShiftLeft),
            AssignmentOperator::ShiftRight => Some(BinaryOperator::ShiftRight),
            AssignmentOperator::And => Some(BinaryOperator::And),
            AssignmentOperator::Or => Some(BinaryOperator::Or),
            AssignmentOperator::Xor => Some(BinaryOperator::Xor),
        };
        let place = self.typed_place(target)?;
        let value = match operator {
            None => self.value(&assignment.value, &place.ty)?,
            Some(operator) => {
                let leaf = place.ty.leaf_scalar().ok_or(UNSUPPORTED_TYPE)?;
                let leaf = right_leaf(operator, leaf);
                let side = retyped(&self.value_type(&assignment.value)?, leaf);
                let left = self.load(&place)?;
                let right = self.value(&assignment.value, &side)?;
                self.operation(operator, &left, &right, &place.ty)?
            }
        };
        self.store(&place, &value.text)
    }

    /// `++`・`--`。左辺の場所は 1 回だけ求める。
    #[inline(never)]
    pub(super) fn step_by_one(
        &mut self,
        target: &Expression,
        operator: BinaryOperator,
    ) -> Result<(), &'static str> {
        let place = self.typed_place(target)?;
        let one = match Kind::of(&place.ty)? {
            Kind::I32 => self.dialect.int_literal(1),
            Kind::U32 => "1u".to_string(),
            _ => return Err(UNSUPPORTED_STATEMENT),
        };
        let one = Value {
            text: one,
            ty: place.ty.clone(),
        };
        let left = self.load(&place)?;
        let value = self.operation(operator, &left, &one, &place.ty)?;
        self.store(&place, &value.text)
    }

    /// 左辺の場所を求め、型を検査の結果と照らす。
    fn typed_place(&mut self, target: &Expression) -> Result<Place, &'static str> {
        let place = self.place(target)?;
        let declared = self
            .checker
            .expression(&self.locals, target)
            .map_err(failed)?
            .ty;
        let declared = match declared {
            Type::Reference { store, .. } => *store,
            ty => ty,
        };
        if place.ty != declared {
            return Err(FAILED);
        }
        Ok(place)
    }

    fn declared_function(&self, number: u32) -> bool {
        matches!(self.declaration(number), Some(Declaration::Function(_)))
    }
}

/// 左辺に指定を当てられないときの句。
fn as_target(phrase: &'static str) -> &'static str {
    if phrase == UNSUPPORTED_EXPRESSION {
        UNSUPPORTED_TARGET
    } else {
        phrase
    }
}

/// 外側の括弧を外す。
fn unparenthesized(mut expression: &Expression) -> &Expression {
    while let ExpressionKind::Paren(inner) = &expression.kind {
        expression = inner;
    }
    expression
}
