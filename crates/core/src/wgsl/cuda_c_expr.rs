//! CUDA C への変換のうち、スカラーの式・定数・代入・バッファの読み書き・組み込み値（TASK-1629）。
//!
//! 演算の結果は `t<番号>` の一時の変数に置く。panic しない。

use super::WgslScalar;
use super::ast::{
    Accessor, AssignmentOperator, AssignmentStatement, BinaryExpression, BinaryOperator,
    Expression, ExpressionKind, Ident, PostfixExpression, UnaryExpression, UnaryOperator,
};
use super::const_eval::{ConstValue, ScalarValue};
use super::cuda_c::{
    FAILED, Translator, UNSUPPORTED_EXPRESSION, UNSUPPORTED_STATEMENT, UNSUPPORTED_TARGET,
    UNSUPPORTED_TYPE, failed,
};
use super::resolve::{Binding, LocalKind};
use super::typecheck::{Stage, binary_type};
use super::types::{Scalar, Type};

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

    /// CUDA C の型の綴り。
    pub(super) fn spelled(self) -> &'static str {
        match self {
            Self::F32 => "float",
            Self::I32 => "int",
            Self::U32 => "unsigned int",
            Self::Bool => "bool",
        }
    }

    /// 初期値の無い `var` の字句。
    pub(super) fn zero(self) -> String {
        match self {
            Self::F32 => float_literal(0.0),
            Self::I32 => int_literal(0),
            Self::U32 => "0u".to_string(),
            Self::Bool => "false".to_string(),
        }
    }
}

/// `f32` の値の字句（`__uint_as_float`）。
fn float_literal(value: f32) -> String {
    format!("__uint_as_float(0x{:08x}u)", value.to_bits())
}

fn int_literal(value: i32) -> String {
    format!("(int){}u", u32::from_ne_bytes(value.to_ne_bytes()))
}

/// 値の字句（リテラル・`v<n>`・`t<n>`）と型。
pub(super) struct Value {
    pub(super) text: String,
    kind: Kind,
}

/// 入口点の仮引数で受ける組み込み値。
#[derive(Clone, Copy)]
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

    /// ベクトルの組み込み値の成分 `axis`（`x`・`y`・`z`）の式。
    fn component(self, axis: char) -> Option<String> {
        Some(match self {
            Self::WorkgroupId => format!("blockIdx.{axis}"),
            Self::LocalInvocationId => format!("threadIdx.{axis}"),
            Self::NumWorkgroups => format!("gridDim.{axis}"),
            Self::GlobalInvocationId => {
                format!("blockIdx.{axis} * blockDim.{axis} + threadIdx.{axis}")
            }
            Self::LocalInvocationIndex => return None,
        })
    }
}

/// storage のスカラーのバッファ 1 つ。
#[derive(Clone, Copy)]
pub(super) struct Buffer {
    pub(super) binding: u32,
    pub(super) kind: Kind,
}

/// 読み書きする場所。
#[derive(Clone, Copy)]
enum Place {
    Local(u32, Kind),
    Buffer(Buffer),
}

/// バッファの先頭のスカラーに触る字句。バッファに触る出力はここだけで作る。
fn buffer_access(buffer: Buffer, read_only: bool) -> String {
    let qualifier = if read_only { "const " } else { "" };
    format!(
        "*({qualifier}{}*)(b{} + 0ull)",
        buffer.kind.spelled(),
        buffer.binding
    )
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
    /// 式を書き、値の字句を返す。`target` は定数式の行き先の型。
    pub(super) fn value(
        &mut self,
        expression: &Expression,
        target: Kind,
    ) -> Result<Value, &'static str> {
        self.tick(expression.span)?;
        if self.stage(expression)? != Stage::Runtime {
            return self.constant(expression, target);
        }
        match &expression.kind {
            ExpressionKind::Paren(inner) => self.value(inner, target),
            ExpressionKind::Identifier(i) => self.identifier(&i.name),
            ExpressionKind::Unary(u) => self.unary(u),
            ExpressionKind::Postfix(p) => self.component(p),
            ExpressionKind::Binary(b) => self.binary(expression, b),
            _ => Err(UNSUPPORTED_EXPRESSION),
        }
    }

    fn stage(&self, expression: &Expression) -> Result<Stage, &'static str> {
        self.checker
            .expression(&self.locals, expression)
            .map(|t| t.stage)
            .map_err(failed)
    }

    fn value_type(&self, expression: &Expression) -> Result<Type, &'static str> {
        self.checker
            .value(&self.locals, expression)
            .map(|t| t.ty)
            .map_err(failed)
    }

    /// 定数式と `override` の式は、評価した値のリテラルにする。
    #[inline(never)]
    fn constant(&self, expression: &Expression, target: Kind) -> Result<Value, &'static str> {
        let value = self
            .evaluator
            .evaluate(self.checker, &self.locals, expression)
            .map_err(failed)?
            .ok_or(UNSUPPORTED_EXPRESSION)?;
        let target = Type::Scalar(Scalar::Concrete(target.wgsl()));
        let value = self
            .evaluator
            .convert(value, &target, expression.span)
            .map_err(|_| UNSUPPORTED_TYPE)?;
        let ConstValue::Scalar(value) = value else {
            return Err(UNSUPPORTED_TYPE);
        };
        let (text, kind) = match value {
            ScalarValue::F32(v) => (float_literal(v), Kind::F32),
            ScalarValue::I32(v) => (int_literal(v), Kind::I32),
            ScalarValue::U32(v) => (format!("{v}u"), Kind::U32),
            ScalarValue::Bool(v) => (v.to_string(), Kind::Bool),
            _ => return Err(UNSUPPORTED_TYPE),
        };
        Ok(Value { text, kind })
    }

    /// 新しい一時の変数の名前。
    fn temporary(&mut self) -> Result<String, &'static str> {
        let number = self.temporaries;
        self.temporaries = number.checked_add(1).ok_or(FAILED)?;
        Ok(format!("t{number}"))
    }

    /// `text` を新しい一時の変数へ受ける。
    fn bind(&mut self, kind: Kind, text: &str) -> Result<Value, &'static str> {
        let name = self.temporary()?;
        self.out
            .line(&format!("  const {} {name} = {text};", kind.spelled()))?;
        Ok(Value { text: name, kind })
    }

    /// 局所の宣言の番号と型。
    pub(super) fn declared(&self, name: &Ident) -> Result<(u32, Kind), &'static str> {
        let local = self.resolution.declared_local(name).ok_or(FAILED)?;
        let typed = self.locals.get(local).ok_or(FAILED)?;
        Ok((local, Kind::of(&typed.ty)?))
    }

    /// 実行時の値を持つ名前。`var` とバッファの読み出しは一時の変数を返す。
    #[inline(never)]
    fn identifier(&mut self, name: &Ident) -> Result<Value, &'static str> {
        match self.resolution.binding(name) {
            Some(Binding::Module(number)) => {
                let buffer = *self.buffers.get(&number).ok_or(UNSUPPORTED_EXPRESSION)?;
                self.load(Place::Buffer(buffer))
            }
            Some(Binding::Local(number)) => {
                let kind = Kind::of(&self.locals.get(number).ok_or(FAILED)?.ty)?;
                match self.resolution.local(number).map(|d| d.kind()) {
                    Some(LocalKind::Let) => Ok(Value {
                        text: format!("v{number}"),
                        kind,
                    }),
                    Some(LocalKind::Var) => self.load(Place::Local(number, kind)),
                    Some(LocalKind::Parameter) => match self.inputs.get(&number) {
                        Some(Input::LocalInvocationIndex) => self.bind(
                            Kind::U32,
                            "threadIdx.x + blockDim.x * (threadIdx.y + blockDim.y * threadIdx.z)",
                        ),
                        _ => Err(UNSUPPORTED_EXPRESSION),
                    },
                    _ => Err(UNSUPPORTED_EXPRESSION),
                }
            }
            _ => Err(UNSUPPORTED_EXPRESSION),
        }
    }

    fn load(&mut self, place: Place) -> Result<Value, &'static str> {
        match place {
            Place::Local(number, kind) => self.bind(kind, &format!("v{number}")),
            Place::Buffer(buffer) => self.bind(buffer.kind, &buffer_access(buffer, true)),
        }
    }

    fn store(&mut self, place: Place, text: &str) -> Result<(), &'static str> {
        let target = match place {
            Place::Local(number, _) => format!("v{number}"),
            Place::Buffer(buffer) => buffer_access(buffer, false),
        };
        self.out.line(&format!("  {target} = {text};"))
    }

    /// ベクトルの組み込み値の 1 成分。仮引数を直接書いた形だけを受ける。
    #[inline(never)]
    fn component(&mut self, postfix: &PostfixExpression) -> Result<Value, &'static str> {
        let [Accessor::Member(member)] = postfix.accessors.as_slice() else {
            return Err(UNSUPPORTED_EXPRESSION);
        };
        let axis = match member.text(self.source) {
            Some("x" | "r") => 'x',
            Some("y" | "g") => 'y',
            Some("z" | "b") => 'z',
            _ => return Err(UNSUPPORTED_EXPRESSION),
        };
        let ExpressionKind::Identifier(ident) = &unparenthesized(&postfix.base).kind else {
            return Err(UNSUPPORTED_EXPRESSION);
        };
        let text = match self.resolution.binding(&ident.name) {
            Some(Binding::Local(number)) => self
                .inputs
                .get(&number)
                .and_then(|input| input.component(axis)),
            _ => None,
        };
        self.bind(Kind::U32, &text.ok_or(UNSUPPORTED_EXPRESSION)?)
    }

    /// 単項演算。内側の演算子から順に当てる。
    #[inline(never)]
    fn unary(&mut self, unary: &UnaryExpression) -> Result<Value, &'static str> {
        let kind = Kind::of(&self.value_type(&unary.operand)?)?;
        let mut current = self.value(&unary.operand, kind)?;
        for operation in unary.operators.iter().rev() {
            self.tick(operation.operator_span)?;
            let x = &current.text;
            let text = match (operation.operator, current.kind) {
                (UnaryOperator::Negation, Kind::I32) => format!("(int)(0u - (unsigned int){x})"),
                (UnaryOperator::Negation, Kind::F32) => format!("-{x}"),
                (UnaryOperator::LogicalNot, Kind::Bool) => format!("!{x}"),
                (UnaryOperator::Complement, Kind::I32 | Kind::U32) => format!("~{x}"),
                _ => return Err(UNSUPPORTED_EXPRESSION),
            };
            current = self.bind(current.kind, &text)?;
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
            let result = Kind::of(&result_type)?;
            // 比較の項の行き先は左右の共通の型、ほかは結果の型。
            let target = if compare_operator(operand.operator).is_some() {
                let common = ty
                    .leaf_scalar()
                    .zip(right_type.leaf_scalar())
                    .and_then(|(a, b)| a.combine(b))
                    .ok_or(UNSUPPORTED_TYPE)?;
                Kind::of(&Type::Scalar(common.concretize()))?
            } else {
                result
            };
            let left = match current.take() {
                Some(value) => value,
                None => self.value(head, target)?,
            };
            current = Some(match operand.operator {
                BinaryOperator::ShortCircuitAnd | BinaryOperator::ShortCircuitOr => {
                    self.short_circuit(operand.operator, &left, &operand.operand)?
                }
                operator => {
                    let right = self.value(&operand.operand, target)?;
                    self.operation(operator, &left, &right, result)?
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
        let right = self.value(right, Kind::Bool)?;
        self.out.line(&format!("  {name} = {};", right.text))?;
        self.out.line("  }")?;
        Ok(Value {
            text: name,
            kind: Kind::Bool,
        })
    }

    /// 短絡しない二項演算 1 つ。`i32` の `+ - *` は符号つきのあふれの無い形にする。
    #[inline(never)]
    fn operation(
        &mut self,
        operator: BinaryOperator,
        left: &Value,
        right: &Value,
        result: Kind,
    ) -> Result<Value, &'static str> {
        let (symbol, wraps) = match operator {
            BinaryOperator::Add => ("+", true),
            BinaryOperator::Subtract => ("-", true),
            BinaryOperator::Multiply => ("*", true),
            BinaryOperator::And => ("&", false),
            BinaryOperator::Or => ("|", false),
            BinaryOperator::Xor => ("^", false),
            other => (
                compare_operator(other).ok_or(UNSUPPORTED_EXPRESSION)?,
                false,
            ),
        };
        let (a, b) = (&left.text, &right.text);
        let text = if wraps && result == Kind::I32 {
            format!("(int)((unsigned int){a} {symbol} (unsigned int){b})")
        } else {
            format!("{a} {symbol} {b}")
        };
        self.bind(result, &text)
    }

    /// 代入の左辺。スカラーの局所の `var` とバッファだけを受ける。
    fn place(&self, target: &Expression) -> Result<Place, &'static str> {
        let ExpressionKind::Identifier(ident) = &unparenthesized(target).kind else {
            return Err(UNSUPPORTED_TARGET);
        };
        match self.resolution.binding(&ident.name) {
            Some(Binding::Module(number)) => self
                .buffers
                .get(&number)
                .map(|buffer| Place::Buffer(*buffer))
                .ok_or(UNSUPPORTED_TARGET),
            Some(Binding::Local(number))
                if self.resolution.local(number).map(|d| d.kind()) == Some(LocalKind::Var) =>
            {
                let typed = self.locals.get(number).ok_or(FAILED)?;
                Ok(Place::Local(number, Kind::of(&typed.ty)?))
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
            let kind = Kind::of(&ty)?;
            return self.value(&assignment.value, kind).map(|_| ());
        };
        let operator = match assignment.operator {
            AssignmentOperator::Assign => None,
            AssignmentOperator::Add => Some(BinaryOperator::Add),
            AssignmentOperator::Subtract => Some(BinaryOperator::Subtract),
            AssignmentOperator::Multiply => Some(BinaryOperator::Multiply),
            AssignmentOperator::And => Some(BinaryOperator::And),
            AssignmentOperator::Or => Some(BinaryOperator::Or),
            AssignmentOperator::Xor => Some(BinaryOperator::Xor),
            _ => return Err(UNSUPPORTED_STATEMENT),
        };
        let place = self.place(target)?;
        let kind = match place {
            Place::Local(_, kind) => kind,
            Place::Buffer(buffer) => buffer.kind,
        };
        let value = match operator {
            None => self.value(&assignment.value, kind)?,
            Some(operator) => {
                let left = self.load(place)?;
                let right = self.value(&assignment.value, kind)?;
                self.operation(operator, &left, &right, kind)?
            }
        };
        self.store(place, &value.text)
    }
}

/// 外側の括弧を外す。
fn unparenthesized(mut expression: &Expression) -> &Expression {
    while let ExpressionKind::Paren(inner) = &expression.kind {
        expression = inner;
    }
    expression
}
