//! 文と関数の型検査（TASK-1618）。
//!
//! 関数の本体の文（代入・複合代入・増減・`if`・`switch`・ループ・`return`・`let`・`var`・`const`・
//! 呼び出し・`const_assert`）を、式の型検査の上で型づけする。
//! 入力は式の型検査の `Checker`・構文木・ソース・名前解決の結果で、宣言の順に最初の 1 件の誤りで返す。
//! 仮引数と戻り型は式の型検査が作った型を使う。誤りは固定の英語の句と位置で、入力の断片は載せない。
//! `enable`・能力・戻り忘れ・`break` の置き場所は見ない。定数式の値の評価は `ConstEvaluator` を渡されたときに行い、
//! 具体の型へ入る値は範囲を照らす。crate の中だけにあり、panic しない。

use std::cell::RefCell;

use super::ast::{
    AssignmentOperator, AssignmentStatement, BinaryOperator, Block, CallExpression, CaseSelector,
    Declaration, Expression, ForStatement, IfStatement, LoopStatement, OverrideDecl, Statement,
    StatementKind, SwitchStatement, TranslationUnit, TypeSpecifier, VariableDecl, WhileStatement,
};
use super::const_eval::{ConstEvaluator, ConstValue};
use super::resolve::{Binding, LocalKind, Resolution, SemanticError};
use super::span::Span;
use super::typecheck::{Checker, LocalTypes, Stage, Typed, binary_type, bool_scalar, is_integer};
use super::types::{Scalar, Type, access_of};
use super::{AccessMode, AddressSpace, WgslScalar};

const NOT_ASSIGNABLE: &str = "assignment target is not a reference";
const NOT_WRITABLE: &str = "assignment target cannot be written";
const NOT_READ_WRITE: &str = "target must be both readable and writable";
const ASSIGN_TYPE: &str = "assigned value does not convert to the target type";
const COMPOUND_TYPE: &str = "operand types are not accepted by the compound assignment";
const BAD_STEP: &str = "increment target must be a concrete integer scalar";
const NOT_BOOL: &str = "expression must be a bool scalar";
const NOT_CONST: &str = "expression must be a constant expression";
const BAD_SELECTOR: &str = "switch selector must be an integer scalar";
const BAD_CASE: &str = "case value must be an integer scalar";
const CASE_MISMATCH: &str = "case value type does not match the switch selector";
const RETURN_UNEXPECTED: &str = "function does not return a value";
const RETURN_MISSING: &str = "return needs a value";
const RETURN_TYPE: &str = "returned value does not convert to the return type";
const VAR_SPACE: &str = "variable in a function must use the function address space";
const NOT_STORABLE: &str = "variable type is not constructible";
const NOT_FUNCTION: &str = "call statement needs a function";
const NOT_LET_TYPE: &str = "let type must be constructible or a pointer";
const RUNTIME_SIZED: &str = "runtime-sized type is not allowed here";
const NO_TYPE: &str = "declaration has neither a type nor an initializer";
const MISMATCH: &str = "initializer type does not match the declared type";
const NOT_CONST_INIT: &str = "initializer is not a constant expression";
const TOO_MANY: &str = "too many declarations";
const OUTSIDE_SOURCE: &str = "identifier is outside the source";
const NO_SIGNATURE: &str = "function signature is not available";
const NOT_COLLECTED: &str = "local types are not available";

fn err<T>(message: &'static str, span: Span) -> Result<T, SemanticError> {
    Err(SemanticError::new(message, span))
}

/// 型づけを終えた式・呼び出し・型の指定の通知。
pub(super) enum Seen<'s> {
    Expression(&'s Expression),
    Call(&'s CallExpression),
    Type(&'s TypeSpecifier),
    /// 代入・増減の書き込み先の空間。`function` は含む関数の宣言の添字。
    Write {
        space: AddressSpace,
        function: u32,
        span: Span,
    },
}

/// 通知を受ける関数。その時点の局所の型の枠を渡される。
pub(super) type Observer<'o> =
    &'o dyn Fn(&Checker<'_>, &LocalTypes, Seen<'_>) -> Result<(), SemanticError>;

/// 1 つの関数の本体を検査する間の文脈。
struct Body<'c, 'a> {
    checker: &'c Checker<'a>,
    resolution: &'c Resolution,
    /// 戻り型。無ければ `None`。
    ret: Option<Type>,
    /// 定数式を評価する評価器。無ければ型だけを検査する。
    evaluator: Option<&'c ConstEvaluator<'c>>,
    /// 型づけの直後に呼ぶ通知。無ければ何もしない。
    observer: Option<Observer<'c>>,
    /// 本体を持つ関数の宣言の添字（モジュールの `const_assert` は `u32::MAX`）。
    function: u32,
    /// 宣言の型を集める先。無ければ集めない。
    collected: Option<&'c RefCell<LocalTypes>>,
}

/// 全関数の本体とモジュールの `const_assert` を型づけする。
pub(crate) fn check_bodies(
    checker: &Checker<'_>,
    unit: &TranslationUnit,
    resolution: &Resolution,
    evaluator: Option<&ConstEvaluator<'_>>,
) -> Result<(), SemanticError> {
    bodies(checker, unit, resolution, evaluator, None, None)
}

/// `declarations`（昇順の宣言の添字）に入る関数の本体だけを、`evaluator` で評価しながら型づけする。
/// モジュールの `const_assert` はたどらない。
pub(super) fn check_reached_bodies(
    checker: &Checker<'_>,
    unit: &TranslationUnit,
    resolution: &Resolution,
    evaluator: &ConstEvaluator<'_>,
    declarations: &[u32],
) -> Result<(), SemanticError> {
    bodies(
        checker,
        unit,
        resolution,
        Some(evaluator),
        None,
        Some(declarations),
    )
}

/// `check_bodies` と同じ道で型だけをたどり、型づけした式・呼び出し・型の指定を `observer` へ渡す。
pub(super) fn observe_bodies(
    checker: &Checker<'_>,
    unit: &TranslationUnit,
    resolution: &Resolution,
    observer: Observer<'_>,
) -> Result<(), SemanticError> {
    bodies(checker, unit, resolution, None, Some(observer), None)
}

/// `observe_bodies` を、`declarations`（昇順の宣言の添字）に入る関数の本体だけに絞る。
pub(super) fn observe_reached_bodies(
    checker: &Checker<'_>,
    unit: &TranslationUnit,
    resolution: &Resolution,
    observer: Observer<'_>,
    declarations: &[u32],
) -> Result<(), SemanticError> {
    bodies(
        checker,
        unit,
        resolution,
        None,
        Some(observer),
        Some(declarations),
    )
}

/// 関数 `function`（宣言の添字）の仮引数と局所の宣言の型を、本体を型づけして集める。
pub(super) fn local_types(
    checker: &Checker<'_>,
    unit: &TranslationUnit,
    resolution: &Resolution,
    function: u32,
) -> Result<LocalTypes, SemanticError> {
    let missing = || SemanticError::new(NO_SIGNATURE, Span::new(0, 0));
    let declared = usize::try_from(function)
        .ok()
        .and_then(|i| unit.declarations.get(i));
    let Some(Declaration::Function(declaration)) = declared else {
        return Err(missing());
    };
    let mut locals = checker.parameter_locals(function)?;
    let collected = RefCell::new(locals.clone());
    let body = Body {
        checker,
        resolution,
        ret: checker.function_return(function).ok_or_else(missing)?,
        evaluator: None,
        observer: None,
        function,
        collected: Some(&collected),
    };
    body.statements(&mut locals, &declaration.body)?;
    Ok(collected.into_inner())
}

fn bodies(
    checker: &Checker<'_>,
    unit: &TranslationUnit,
    resolution: &Resolution,
    evaluator: Option<&ConstEvaluator<'_>>,
    observer: Option<Observer<'_>>,
    only: Option<&[u32]>,
) -> Result<(), SemanticError> {
    for (index, declaration) in unit.declarations.iter().enumerate() {
        match declaration {
            Declaration::Function(function) => {
                let number = u32::try_from(index)
                    .map_err(|_| SemanticError::new(TOO_MANY, function.span))?;
                if only.is_some_and(|list| list.binary_search(&number).is_err()) {
                    continue;
                }
                let ret = checker
                    .function_return(number)
                    .ok_or_else(|| SemanticError::new(NO_SIGNATURE, function.span))?;
                let mut locals = checker.parameter_locals(number)?;
                let body = Body {
                    checker,
                    resolution,
                    ret,
                    evaluator,
                    observer,
                    function: number,
                    collected: None,
                };
                body.statements(&mut locals, &function.body)?;
            }
            Declaration::ConstAssert(assert) if only.is_none() => {
                let body = Body {
                    checker,
                    resolution,
                    ret: None,
                    evaluator,
                    observer,
                    function: u32::MAX,
                    collected: None,
                };
                body.const_assert(&LocalTypes::default(), &assert.expression)?;
            }
            Declaration::Variable(VariableDecl {
                ty, initializer, ..
            })
            | Declaration::Override(OverrideDecl {
                ty, initializer, ..
            }) if only.is_none() => {
                // モジュール宣言の型の指定と初期値も、関数の本体と同じく通知する。
                if let Some(observe) = observer {
                    let locals = LocalTypes::default();
                    if let Some(spec) = ty {
                        observe(checker, &locals, Seen::Type(spec))?;
                    }
                    if let Some(init) = initializer {
                        observe(checker, &locals, Seen::Expression(init))?;
                    }
                }
            }
            _ => {}
        }
    }
    Ok(())
}

fn compound_operator(operator: AssignmentOperator) -> Option<BinaryOperator> {
    Some(match operator {
        AssignmentOperator::Assign => return None,
        AssignmentOperator::Add => BinaryOperator::Add,
        AssignmentOperator::Subtract => BinaryOperator::Subtract,
        AssignmentOperator::Multiply => BinaryOperator::Multiply,
        AssignmentOperator::Divide => BinaryOperator::Divide,
        AssignmentOperator::Modulo => BinaryOperator::Modulo,
        AssignmentOperator::And => BinaryOperator::And,
        AssignmentOperator::Or => BinaryOperator::Or,
        AssignmentOperator::Xor => BinaryOperator::Xor,
        AssignmentOperator::ShiftLeft => BinaryOperator::ShiftLeft,
        AssignmentOperator::ShiftRight => BinaryOperator::ShiftRight,
    })
}

/// 整数のスカラー（抽象を含む）なら、そのスカラー。
fn integer_scalar(ty: &Type) -> Option<Scalar> {
    match ty {
        Type::Scalar(s) if is_integer(*s) => Some(*s),
        _ => None,
    }
}

impl Body<'_, '_> {
    /// 式を型づけし、評価器があれば定数の部分式の誤りも返す。
    fn value(&self, locals: &LocalTypes, e: &Expression) -> Result<Typed, SemanticError> {
        let typed = self.checker.value(locals, e)?;
        self.observe(locals, Seen::Expression(e))?;
        self.fold(locals, e)?;
        Ok(typed)
    }

    /// `value` の参照を残す版。
    fn expression(&self, locals: &LocalTypes, e: &Expression) -> Result<Typed, SemanticError> {
        let typed = self.checker.expression(locals, e)?;
        self.observe(locals, Seen::Expression(e))?;
        self.fold(locals, e)?;
        Ok(typed)
    }

    /// 評価器があれば式を評価し、値は捨てる。
    fn fold(&self, locals: &LocalTypes, e: &Expression) -> Result<(), SemanticError> {
        self.fold_value(locals, e).map(|_| ())
    }

    /// 評価器があれば式を評価して定数式の値を返す。定数式でなければ `None`。
    fn fold_value(
        &self,
        locals: &LocalTypes,
        e: &Expression,
    ) -> Result<Option<ConstValue>, SemanticError> {
        match self.evaluator {
            Some(ev) => ev.evaluate(self.checker, locals, e),
            None => Ok(None),
        }
    }

    /// `value` に加えて定数式の値も返す版。
    fn value_folded(
        &self,
        locals: &LocalTypes,
        e: &Expression,
    ) -> Result<(Typed, Option<ConstValue>), SemanticError> {
        let typed = self.checker.value(locals, e)?;
        self.observe(locals, Seen::Expression(e))?;
        let folded = self.fold_value(locals, e)?;
        Ok((typed, folded))
    }

    /// 通知があれば渡す。再帰の道の枠を増やさないよう、本体は別の関数に置く。
    #[inline(never)]
    fn observe(&self, locals: &LocalTypes, seen: Seen<'_>) -> Result<(), SemanticError> {
        match self.observer {
            Some(observer) => observer(self.checker, locals, seen),
            None => Ok(()),
        }
    }

    fn observe_write(&self, space: AddressSpace, span: Span) -> Result<(), SemanticError> {
        let function = self.function;
        self.observe(
            &LocalTypes::default(),
            Seen::Write {
                space,
                function,
                span,
            },
        )
    }

    /// 型の指定を型づけし、通知を渡す。
    fn declared_type(
        &self,
        locals: &LocalTypes,
        spec: &TypeSpecifier,
    ) -> Result<Type, SemanticError> {
        let declared = self.checker.type_spec(spec)?;
        self.observe(locals, Seen::Type(spec))?;
        Ok(declared)
    }

    /// 定数式の値があれば具体化先の型へ変換し、範囲外を拒否する。
    fn concretize_to(
        &self,
        folded: Option<ConstValue>,
        target: &Type,
        span: Span,
    ) -> Result<(), SemanticError> {
        if let (Some(ev), Some(value)) = (self.evaluator, folded) {
            ev.convert(value, target, span)?;
        }
        Ok(())
    }

    /// 入れ子のブロック。内側の宣言は外へ出さないので、複製で検査して捨てる。
    fn block(&self, locals: &mut LocalTypes, block: &Block) -> Result<(), SemanticError> {
        let mut inner = locals.clone();
        self.statements(&mut inner, block)
    }

    /// 与えられた範囲の中で文を順に検査する（範囲は呼び手が決める）。
    fn statements(&self, locals: &mut LocalTypes, block: &Block) -> Result<(), SemanticError> {
        for statement in &block.statements {
            self.statement(locals, statement)?;
        }
        Ok(())
    }

    /// 文 1 つの検査。入れ子の文の再帰の道の上にあるので、入れ子を作らない文は
    /// 枠の大きい `simple_statement` に任せ、この関数には振り分けだけを置く。
    fn statement(
        &self,
        locals: &mut LocalTypes,
        statement: &Statement,
    ) -> Result<(), SemanticError> {
        match &statement.kind {
            StatementKind::Block(block) => self.block(locals, block),
            StatementKind::If(s) => self.if_statement(locals, s),
            StatementKind::Switch(s) => self.switch_statement(locals, s),
            StatementKind::Loop(s) => self.loop_statement(locals, s),
            StatementKind::For(s) => self.for_statement(locals, s),
            StatementKind::While(s) => self.while_statement(locals, s),
            _ => self.simple_statement(locals, statement),
        }
    }

    /// 入れ子を作らない文（宣言・代入・呼び出しなど）の検査。`statement` から呼ばれる。
    #[inline(never)]
    fn simple_statement(
        &self,
        locals: &mut LocalTypes,
        statement: &Statement,
    ) -> Result<(), SemanticError> {
        match &statement.kind {
            StatementKind::Return(value) => {
                self.return_statement(locals, value.as_ref(), statement)
            }
            // 入れ子を作る文は `statement` が先に受けるので、ここへは来ない。来ても同じ検査に戻す。
            StatementKind::Block(_)
            | StatementKind::If(_)
            | StatementKind::Switch(_)
            | StatementKind::Loop(_)
            | StatementKind::For(_)
            | StatementKind::While(_) => self.statement(locals, statement),
            StatementKind::Call(call) => {
                let callable = match self.resolution.binding(&call.callee.name) {
                    Some(Binding::BuiltinFunction) => true,
                    Some(Binding::Module(n)) => self.checker.function_return(n).is_some(),
                    _ => false,
                };
                if !callable {
                    return err(NOT_FUNCTION, call.callee.name.span);
                }
                self.checker.call_typed(locals, call)?;
                self.observe(locals, Seen::Call(call))?;
                if let Some(ev) = self.evaluator {
                    // 式の位置と同じ入口で、定数の評価と引数の範囲検証を行う。
                    ev.call_statement(self.checker, locals, call)?;
                }
                Ok(())
            }
            StatementKind::Let(d) => {
                let (init, folded) = self.value_folded(locals, &d.initializer)?;
                let ty = match &d.ty {
                    Some(spec) => {
                        let declared = self.declared_type(locals, spec)?;
                        self.not_runtime_sized(&declared, d.span)?;
                        if !init.ty.converts_to(&declared) {
                            return err(MISMATCH, d.initializer.span);
                        }
                        declared
                    }
                    None => init.ty.concretize(),
                };
                self.not_runtime_sized(&ty, d.span)?;
                if !self.checker.constructible(&ty) && !matches!(ty, Type::Pointer { .. }) {
                    return err(NOT_LET_TYPE, d.span);
                }
                self.concretize_to(folded, &ty, d.initializer.span)?;
                self.declare(locals, &d.name, LocalKind::Let, ty, init.stage)
            }
            StatementKind::Variable(d) => {
                if let Some(list) = &d.template_list {
                    let only = match list.arguments.as_slice() {
                        [one] => self.checker.enumerant_text(one)? == "function",
                        _ => false,
                    };
                    if !only {
                        return err(VAR_SPACE, list.span);
                    }
                }
                let declared = match &d.ty {
                    Some(spec) => Some(self.declared_type(locals, spec)?),
                    None => None,
                };
                let init = match &d.initializer {
                    Some(e) => {
                        let (typed, folded) = self.value_folded(locals, e)?;
                        Some((typed, e.span, folded))
                    }
                    None => None,
                };
                let (ty, folded) = match (declared, init) {
                    (Some(ty), Some((typed, span, folded))) => {
                        if !typed.ty.converts_to(&ty) {
                            return err(MISMATCH, span);
                        }
                        (ty, folded)
                    }
                    (Some(ty), None) => (ty, None),
                    (None, Some((typed, _, folded))) => (typed.ty.concretize(), folded),
                    (None, None) => return err(NO_TYPE, d.span),
                };
                self.not_runtime_sized(&ty, d.span)?;
                if !self.checker.constructible(&ty) {
                    return err(NOT_STORABLE, d.span);
                }
                if let Some(e) = &d.initializer {
                    self.concretize_to(folded, &ty, e.span)?;
                }
                self.declare(locals, &d.name, LocalKind::Var, ty, Stage::Runtime)
            }
            StatementKind::Const(d) => {
                let init = self.checker.value(locals, &d.initializer)?;
                self.observe(locals, Seen::Expression(&d.initializer))?;
                if init.stage != Stage::Const {
                    return err(NOT_CONST_INIT, d.initializer.span);
                }
                let ty = match &d.ty {
                    Some(spec) => {
                        let declared = self.declared_type(locals, spec)?;
                        self.not_runtime_sized(&declared, d.span)?;
                        if !init.ty.converts_to(&declared) {
                            return err(MISMATCH, d.initializer.span);
                        }
                        declared
                    }
                    None => init.ty,
                };
                self.not_runtime_sized(&ty, d.span)?;
                self.declare(locals, &d.name, LocalKind::Const, ty, Stage::Const)?;
                if let Some(ev) = self.evaluator
                    && let Some(local) = self.resolution.declared_local(&d.name)
                {
                    ev.local_constant(self.checker, locals, local)?;
                }
                Ok(())
            }
            StatementKind::ConstAssert(d) => {
                self.const_assert(locals, &d.expression)?;
                match self.evaluator {
                    Some(ev) => ev.const_assert(self.checker, locals, &d.expression),
                    None => Ok(()),
                }
            }
            StatementKind::Assignment(a) => self.assignment(locals, a),
            StatementKind::Increment(target) | StatementKind::Decrement(target) => {
                let store = self.read_write_store(locals, target)?;
                match integer_scalar(&store) {
                    Some(Scalar::Concrete(_)) => Ok(()),
                    _ => err(BAD_STEP, target.span),
                }
            }
            StatementKind::Break | StatementKind::Continue | StatementKind::Discard => Ok(()),
        }
    }

    fn declare(
        &self,
        locals: &mut LocalTypes,
        name: &super::ast::Ident,
        kind: LocalKind,
        ty: Type,
        stage: Stage,
    ) -> Result<(), SemanticError> {
        // 宣言した名前が名前解決の結果に無いと後続の文から見えなくなるため、成功にせず拒否する。
        let local = self
            .resolution
            .declared_local(name)
            .ok_or_else(|| SemanticError::new(OUTSIDE_SOURCE, name.span))?;
        if let Some(collected) = self.collected {
            collected
                .try_borrow_mut()
                .map_err(|_| SemanticError::new(NOT_COLLECTED, name.span))?
                .declare(local, kind, ty.clone(), stage);
        }
        locals.declare(local, kind, ty, stage);
        Ok(())
    }

    fn not_runtime_sized(&self, ty: &Type, span: Span) -> Result<(), SemanticError> {
        if self.checker.type_has_runtime_array(ty) {
            return err(RUNTIME_SIZED, span);
        }
        Ok(())
    }

    /// 値の型が bool のスカラーであること。
    fn condition(&self, locals: &LocalTypes, expression: &Expression) -> Result<(), SemanticError> {
        let typed = self.value(locals, expression)?;
        if typed.ty != Type::Scalar(bool_scalar()) {
            return err(NOT_BOOL, expression.span);
        }
        Ok(())
    }

    fn const_assert(
        &self,
        locals: &LocalTypes,
        expression: &Expression,
    ) -> Result<(), SemanticError> {
        let typed = self.checker.value(locals, expression)?;
        self.observe(locals, Seen::Expression(expression))?;
        if typed.ty != Type::Scalar(bool_scalar()) {
            return err(NOT_BOOL, expression.span);
        }
        if typed.stage != Stage::Const {
            return err(NOT_CONST, expression.span);
        }
        Ok(())
    }

    /// 左辺が読み書きの両方ができる参照であること。格納する型を返す。
    fn read_write_store(
        &self,
        locals: &LocalTypes,
        target: &Expression,
    ) -> Result<Type, SemanticError> {
        let typed = self.expression(locals, target)?;
        let Type::Reference { space, store } = typed.ty else {
            return err(NOT_ASSIGNABLE, target.span);
        };
        if access_of(space) != AccessMode::ReadWrite {
            return err(NOT_READ_WRITE, target.span);
        }
        self.observe_write(space, target.span)?;
        Ok(*store)
    }

    fn assignment(
        &self,
        locals: &LocalTypes,
        a: &AssignmentStatement,
    ) -> Result<(), SemanticError> {
        let Some(target) = &a.target else {
            // `_ = e` は値を具体の型へ落とすので、抽象の定数も具体の型の範囲で照らす。
            let typed = self.expression(locals, &a.value)?;
            let folded = self.fold_value(locals, &a.value)?;
            return self.concretize_to(folded, &typed.ty.concretize(), a.value.span);
        };
        if let Some(operator) = compound_operator(a.operator) {
            let store = self.read_write_store(locals, target)?;
            let (value, folded) = self.value_folded(locals, &a.value)?;
            let converts = binary_type(operator, &store, &value.ty)
                .is_some_and(|result| result.converts_to(&store));
            if !converts {
                return err(COMPOUND_TYPE, a.operator_span);
            }
            // 抽象の右辺は、演算が要る具体の型（シフトは u32、ほかは左辺の葉）へ入る値かを照らす。
            let shift = matches!(
                operator,
                BinaryOperator::ShiftLeft | BinaryOperator::ShiftRight
            );
            let leaf = if shift {
                Some(Scalar::Concrete(WgslScalar::U32))
            } else {
                store.leaf_scalar()
            };
            if let (true, Some(leaf)) = (value.ty.is_abstract(), leaf) {
                let target = match &value.ty {
                    Type::Scalar(_) => Some(Type::Scalar(leaf)),
                    Type::Vector { size, .. } => Some(Type::Vector {
                        size: *size,
                        scalar: leaf,
                    }),
                    Type::Matrix { columns, rows, .. } => Some(Type::Matrix {
                        columns: *columns,
                        rows: *rows,
                        scalar: leaf,
                    }),
                    _ => None,
                };
                if let Some(target) = target {
                    self.concretize_to(folded, &target, a.value.span)?;
                }
            }
            return Ok(());
        }
        let typed = self.expression(locals, target)?;
        let Type::Reference { space, store } = typed.ty else {
            return err(NOT_ASSIGNABLE, target.span);
        };
        if access_of(space) == AccessMode::Read {
            return err(NOT_WRITABLE, target.span);
        }
        self.observe_write(space, target.span)?;
        let (value, folded) = self.value_folded(locals, &a.value)?;
        if !value.ty.converts_to(&store) {
            return err(ASSIGN_TYPE, a.value.span);
        }
        self.concretize_to(folded, &store, a.value.span)
    }

    fn return_statement(
        &self,
        locals: &LocalTypes,
        value: Option<&Expression>,
        statement: &Statement,
    ) -> Result<(), SemanticError> {
        match (value, &self.ret) {
            (None, None) => Ok(()),
            (None, Some(_)) => err(RETURN_MISSING, statement.span),
            (Some(e), None) => {
                self.value(locals, e)?;
                err(RETURN_UNEXPECTED, e.span)
            }
            (Some(e), Some(ret)) => {
                let (typed, folded) = self.value_folded(locals, e)?;
                if !typed.ty.converts_to(ret) {
                    return err(RETURN_TYPE, e.span);
                }
                self.concretize_to(folded, ret, e.span)
            }
        }
    }

    fn if_statement(&self, locals: &mut LocalTypes, s: &IfStatement) -> Result<(), SemanticError> {
        self.condition(locals, &s.condition)?;
        self.block(locals, &s.body)?;
        for clause in &s.else_ifs {
            self.condition(locals, &clause.condition)?;
            self.block(locals, &clause.body)?;
        }
        match &s.otherwise {
            Some(block) => self.block(locals, block),
            None => Ok(()),
        }
    }

    fn switch_statement(
        &self,
        locals: &mut LocalTypes,
        s: &SwitchStatement,
    ) -> Result<(), SemanticError> {
        let (selector, selector_folded) = self.value_folded(locals, &s.selector)?;
        if integer_scalar(&selector.ty).is_none() {
            return err(BAD_SELECTOR, s.selector.span);
        }
        let mut common = selector.ty;
        let mut cases: Vec<(Option<ConstValue>, Span)> = Vec::new();
        for clause in &s.clauses {
            for case in &clause.selectors {
                let CaseSelector::Expression(e) = case else {
                    continue;
                };
                let (typed, folded) = self.value_folded(locals, e)?;
                if integer_scalar(&typed.ty).is_none() {
                    return err(BAD_CASE, e.span);
                }
                cases.push((folded, e.span));
                if typed.stage != Stage::Const {
                    return err(NOT_CONST, e.span);
                }
                let Some(next) = common.combine(&typed.ty) else {
                    return err(CASE_MISMATCH, e.span);
                };
                common = next;
            }
        }
        // 選択子と各 case は共通の型（抽象なら具体化した型）へ変換して範囲を照らす。
        let common = common.concretize();
        self.concretize_to(selector_folded, &common, s.selector.span)?;
        for (folded, span) in cases {
            self.concretize_to(folded, &common, span)?;
        }
        for clause in &s.clauses {
            self.block(locals, &clause.body)?;
        }
        Ok(())
    }

    fn loop_statement(
        &self,
        locals: &mut LocalTypes,
        s: &LoopStatement,
    ) -> Result<(), SemanticError> {
        // continuing は loop 本体の宣言を見られるので、同じ複製の中で検査する。
        let mut inner = locals.clone();
        self.statements(&mut inner, &s.body)?;
        if let Some(continuing) = &s.continuing {
            let mut after = inner.clone();
            self.statements(&mut after, &continuing.body)?;
            if let Some(condition) = &continuing.break_if {
                self.condition(&after, condition)?;
            }
        }
        Ok(())
    }

    fn for_statement(
        &self,
        locals: &mut LocalTypes,
        s: &ForStatement,
    ) -> Result<(), SemanticError> {
        // 初期化の宣言は for の中だけで見える。
        let mut inner = locals.clone();
        if let Some(initializer) = &s.initializer {
            self.statement(&mut inner, initializer)?;
        }
        if let Some(condition) = &s.condition {
            self.condition(&inner, condition)?;
        }
        if let Some(update) = &s.update {
            self.statement(&mut inner, update)?;
        }
        self.block(&mut inner, &s.body)
    }

    fn while_statement(
        &self,
        locals: &mut LocalTypes,
        s: &WhileStatement,
    ) -> Result<(), SemanticError> {
        self.condition(locals, &s.condition)?;
        self.block(locals, &s.body)
    }
}

#[cfg(test)]
mod tests {
    use super::super::parse_source;
    use super::super::resolve::resolve;
    use super::*;

    const DECLS: &str = "struct S { a: f32, v: vec3<f32>, n: i32 }\n\
        const k = 4;\noverride ov: f32 = 1;\n\
        var<private> gp: S;\nvar<private> gv: vec4<f32>;\n\
        var<workgroup> at: atomic<u32>;\n\
        var<storage, read_write> rw: array<u32>;\n\
        var<storage, read> ro: array<u32>;\n\
        var<storage, write> wo: vec4<f32>;\n\
        fn add(a: f32, b: f32) -> f32 { return a; }\nfn nothing() {}\n";

    type Failure = (&'static str, (u32, u32));

    fn run(source: &str) -> Result<(), Failure> {
        let unit = parse_source(source).expect("parse");
        let resolution = resolve(&unit, source).expect("resolve");
        let count = |_: &Checker<'_>, e: &Expression| {
            e.text(source)
                .and_then(|t| t.parse::<u32>().ok())
                .ok_or_else(|| SemanticError::new("count is not a literal", e.span))
        };
        let to_pos = |e: SemanticError| {
            let loc = e.span().location(source).expect("location");
            (e.message(), (loc.line, loc.column))
        };
        let checker = Checker::new(&unit, source, &resolution, &count).map_err(to_pos)?;
        check_bodies(&checker, &unit, &resolution, None).map_err(to_pos)
    }

    /// 戻り型 `ret`（`-> f32` の形か空）の関数の本体を検査する。
    fn body(ret: &str, statements: &str) -> Result<(), Failure> {
        run(&format!(
            "{DECLS}fn probe(p: f32, q: i32) {ret} {{ {statements} }}\n"
        ))
    }

    fn ok(statements: &str) {
        assert_eq!(body("", statements), Ok(()), "{statements}");
    }

    fn rejected(statements: &str) -> &'static str {
        body("", statements).expect_err(statements).0
    }

    #[test]
    fn let_var_const() {
        ok("let a = 1; let b: f32 = 1; var c = 1u; var d: vec2<f32>; const e = 2; let f = a + 1;");
        ok("var x = 1; x = 2; let y = x + 1; var<function> z = 1.5;");
        ok("const c: f32 = 1; let l = c;");
        assert_eq!(rejected("let a: f32 = 1u;"), MISMATCH);
        assert_eq!(
            rejected("let a: array<u32> = array<u32, 2>(1u, 2u);"),
            RUNTIME_SIZED
        );
        assert_eq!(
            rejected("let a = ro;"),
            "runtime-sized array cannot be read as a plain value"
        );
        assert_eq!(rejected("var<private> v = 1;"), VAR_SPACE);
        assert_eq!(rejected("var<function, read_write> v = 1;"), VAR_SPACE);
        assert_eq!(rejected("var a: atomic<u32>;"), NOT_STORABLE);
        assert_eq!(rejected("var a: array<u32>;"), RUNTIME_SIZED);
        assert_eq!(
            rejected("const a: array<u32> = array<u32, 2>(1u, 2u);"),
            RUNTIME_SIZED
        );
        assert_eq!(rejected("var a;"), NO_TYPE);
        assert_eq!(rejected("var a: f32 = 1u;"), MISMATCH);
        assert_eq!(rejected("const a = p;"), NOT_CONST_INIT);
        assert_eq!(rejected("const a: u32 = 1.5;"), MISMATCH);
    }

    #[test]
    fn locals_are_typed_for_later_statements() {
        ok("let a = 1.5; var b = a; b = a + 1; let c = vec2<f32>(a, b);");
        assert_eq!(rejected("var b = 1; b = 1.5;"), ASSIGN_TYPE);
        assert_eq!(rejected("let a = 1u; var b = 1i; b = a;"), ASSIGN_TYPE);
    }

    #[test]
    fn assignment() {
        ok("gv = vec4<f32>(1.0); gv.x = 2.0; gp.a = 1; gp.v.y = 1.0; gp.n = 1;");
        ok("rw[0] = 1u; wo = vec4<f32>(); _ = p; _ = ro[0]; _ = add(1, 2);");
        assert_eq!(rejected("let a = 1; a = 2;"), NOT_ASSIGNABLE);
        assert_eq!(rejected("p = 1.0;"), NOT_ASSIGNABLE);
        assert_eq!(rejected("ro[0] = 1u;"), NOT_WRITABLE);
        assert_eq!(rejected("gp.a = 1u;"), ASSIGN_TYPE);
        assert_eq!(rejected("gv = vec3<f32>();"), ASSIGN_TYPE);
        assert_eq!(rejected("at = 1u;"), ASSIGN_TYPE);
        assert_eq!(rejected("_ = nothing();"), "call does not produce a value");
        let failure = body("", "gv = vec3<f32>();").unwrap_err();
        assert_eq!(failure.1.0, 12);
    }

    #[test]
    fn compound_assignment() {
        ok("gp.a += 1; gp.a *= 2.0; gp.n -= 1; gp.n <<= 1u; gp.n >>= 2; gp.n %= 3; gv *= 2.0;");
        ok("rw[0] |= 1u; rw[0] &= 3u; rw[0] ^= 1; gv.x /= 2.0;");
        assert_eq!(rejected("ro[0] += 1u;"), NOT_READ_WRITE);
        assert_eq!(rejected("wo += vec4<f32>();"), NOT_READ_WRITE);
        assert_eq!(rejected("let a = 1; a += 1;"), NOT_ASSIGNABLE);
        assert_eq!(rejected("gp.a += 1u;"), COMPOUND_TYPE);
        assert_eq!(rejected("gp.n <<= 1.0;"), COMPOUND_TYPE);
        assert_eq!(rejected("gp.a <<= 1u;"), COMPOUND_TYPE);
        assert_eq!(rejected("gp.a %= true;"), COMPOUND_TYPE);
    }

    #[test]
    fn increment_and_decrement() {
        ok("gp.n++; gp.n--; rw[0]++; var i = 0u; i++;");
        assert_eq!(rejected("gp.a++;"), BAD_STEP);
        assert_eq!(rejected("var f = 1.0; f--;"), BAD_STEP);
        assert_eq!(rejected("let a = 1; a++;"), NOT_ASSIGNABLE);
        assert_eq!(rejected("ro[0]++;"), NOT_READ_WRITE);
        assert_eq!(rejected("gv.x++;"), BAD_STEP);
    }

    #[test]
    fn conditions_must_be_bool() {
        ok("if p > 1.0 { } else if q == 1 { } else { }");
        ok("while q < 3 { break; } loop { break; continuing { break if true; } }");
        ok("for (var i = 0; i < 3; i++) { continue; } for (;;) { break; }");
        ok("for (var i = 0; i < 3; i += 1) { let j = i; }");
        assert_eq!(rejected("if q { }"), NOT_BOOL);
        assert_eq!(rejected("if true { } else if 1 { }"), NOT_BOOL);
        assert_eq!(rejected("while p { }"), NOT_BOOL);
        assert_eq!(rejected("for (var i = 0; i; i++) { }"), NOT_BOOL);
        assert_eq!(rejected("loop { continuing { break if 1u; } }"), NOT_BOOL);
        assert_eq!(rejected("for (var i = 0.5; ; i++) { }"), BAD_STEP);
        assert_eq!(rejected("for (; ; gp.a++) { }"), BAD_STEP);
    }

    #[test]
    fn switch_selectors() {
        ok("switch q { case 1, 2: { } case 3: { } default: { } }");
        ok("switch 1u { case 1u: { } default: { } }");
        ok("switch 1 { default: { } case 2: { } }");
        ok("switch q { case k: { } default: { } }");
        assert_eq!(rejected("switch p { default: { } }"), BAD_SELECTOR);
        assert_eq!(rejected("switch true { default: { } }"), BAD_SELECTOR);
        assert_eq!(
            rejected("switch q { case 1.5: { } default: { } }"),
            BAD_CASE
        );
        assert_eq!(rejected("switch q { case q: { } default: { } }"), NOT_CONST);
        assert_eq!(
            rejected("switch q { case 1u: { } default: { } }"),
            CASE_MISMATCH
        );
        assert_eq!(
            rejected("switch q { case 1: { } case 2u: { } default: { } }"),
            CASE_MISMATCH
        );
        assert_eq!(
            rejected("switch q { default: { let a = 1u; a++; } }"),
            NOT_ASSIGNABLE
        );
    }

    #[test]
    fn returns() {
        assert_eq!(body("-> f32", "return p;"), Ok(()));
        assert_eq!(body("-> f32", "return 1;"), Ok(()));
        assert_eq!(body("-> vec2<f32>", "return vec2(1.0, 2.0);"), Ok(()));
        assert_eq!(body("", "return;"), Ok(()));
        assert_eq!(body("-> f32", "if q > 1 { return 1.0; } return p;"), Ok(()));
        assert_eq!(body("-> f32", "return q;").unwrap_err().0, RETURN_TYPE);
        assert_eq!(body("-> f32", "return;").unwrap_err().0, RETURN_MISSING);
        assert_eq!(body("", "return p;").unwrap_err().0, RETURN_UNEXPECTED);
        assert_eq!(body("-> u32", "return 1.5;").unwrap_err().0, RETURN_TYPE);
        assert_eq!(
            body("-> f32", "return nothing();").unwrap_err().0,
            "call does not produce a value"
        );
    }

    #[test]
    fn call_statements() {
        ok("nothing(); add(1.0, 2.0); workgroupBarrier(); atomicAdd(&at, 1u);");
        assert_eq!(rejected("f32(1.0);"), "call statement needs a function");
        assert_eq!(
            rejected("vec3<f32>(1.0);"),
            "call statement needs a function"
        );
        assert_eq!(
            rejected("add(1.0);"),
            "wrong number of arguments for function"
        );
        assert_eq!(
            rejected("add(1u, 2.0);"),
            "argument type does not match the parameter"
        );
    }

    #[test]
    fn phony_assignment_takes_any_expression() {
        ok("_ = ro; _ = wo; _ = at; _ = rw;");
        ok("_ = p + 1.0;");
    }

    #[test]
    fn builtin_result_structs_are_storable() {
        ok(
            "var a = frexp(1.5); var b = modf(p); var c = atomicCompareExchangeWeak(&at, 1u, 2u); let d = modf(p);",
        );
    }

    #[test]
    fn let_types_are_limited() {
        let source = format!("{DECLS}fn g(s: sampler) {{ let a = s; }}\n");
        assert_eq!(
            run(&source).expect_err("sampler").0,
            "let type must be constructible or a pointer"
        );
        ok("let a = p; let b = &gv; let c = vec2<f32>(p, p);");
    }

    #[test]
    fn const_asserts() {
        assert_eq!(run("const_assert true;\nconst_assert 1 < 2;\n"), Ok(()));
        assert_eq!(run("const_assert 1;\n").unwrap_err().0, NOT_BOOL);
        assert_eq!(
            run("override o: f32 = 1;\nconst_assert o > 0.0;\n")
                .unwrap_err()
                .0,
            NOT_CONST
        );
        ok("const_assert true; const_assert k > 1;");
        assert_eq!(rejected("const_assert 1u;"), NOT_BOOL);
        assert_eq!(rejected("const_assert q > 1;"), NOT_CONST);
        assert_eq!(rejected("const_assert ov > 0.0;"), NOT_CONST);
    }

    #[test]
    fn nested_statements_and_blocks() {
        ok("{ let a = 1; { var b = a; b = 2; } } if true { var c = 1; if c == 1 { c = 2; } }");
        assert_eq!(rejected("{ { let a = 1; a = 2; } }"), NOT_ASSIGNABLE);
        assert_eq!(rejected("if true { loop { if 1 { } } }"), NOT_BOOL);
    }

    #[test]
    fn first_failure_in_source_order() {
        let source = format!("{DECLS}fn a() {{ let x: f32 = 1u; }}\nfn b() {{ if 1 {{ }} }}\n");
        assert_eq!(run(&source).unwrap_err().0, MISMATCH);
    }

    #[test]
    fn nested_scopes_check_and_continuing_sees_body() {
        ok("{ let a = 1; } { let a = 2.0; let b = a + 1.0; }");
        ok("if true { var a = 1; } else { var a = 2.0; }");
        ok("for (var i = 0; i < 4; i++) { let a = i; } for (var i = 0.0; i < 4.0; i += 1.0) {}");
        ok("loop { let done = true; continuing { break if done; } }");
    }

    #[test]
    fn messages_are_short_and_ascii() {
        let messages = [
            NOT_ASSIGNABLE,
            NOT_WRITABLE,
            NOT_READ_WRITE,
            ASSIGN_TYPE,
            COMPOUND_TYPE,
            BAD_STEP,
            NOT_BOOL,
            NOT_CONST,
            BAD_SELECTOR,
            BAD_CASE,
            CASE_MISMATCH,
            RETURN_UNEXPECTED,
            RETURN_MISSING,
            RETURN_TYPE,
            VAR_SPACE,
            NOT_STORABLE,
            RUNTIME_SIZED,
            NO_TYPE,
            MISMATCH,
            NOT_CONST_INIT,
            TOO_MANY,
            OUTSIDE_SOURCE,
            NO_SIGNATURE,
            NOT_FUNCTION,
            NOT_LET_TYPE,
        ];
        for message in messages {
            assert!(message.is_ascii() && message.len() <= 128, "{message}");
        }
        let failure = body("", "let secret_name: f32 = 1u;").unwrap_err();
        assert!(!failure.0.contains("secret_name"));
    }
}
