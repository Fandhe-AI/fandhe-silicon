//! `coopMultiplyAdd` の呼び出しが制御の流れの途切れの中にないかの判定（TASK-1619）。crate の中だけにある。
//!
//! 一様性の解析とは別の走査で、値が一様かを独自に分けて「途切れ」を作る。
//! 失敗は固定の英語の句と呼び出しの位置で、入力の断片を載せない。再帰は構文の入れ子の中だけ。

use std::collections::HashMap;

use super::acceptance::{AccessMode, AddressSpace};
use super::ast::{
    Attribute, BinaryExpression, BinaryOperator, Block, CallExpression, Declaration, Expression,
    ExpressionKind, FunctionDecl, IfStatement, LoopStatement, PostfixExpression, Statement,
    StatementKind, SwitchStatement, TranslationUnit,
};
use super::resolve::{Binding, LocalKind, Resolution, SemanticError};
use super::typecheck::Checker;
use super::types::Type;
use super::uniformity_flow::UNIFORMITY_VIOLATION;
use super::validate::{Budget, function_stage};
use crate::binding::ShaderStageSet;

/// 関数ごとの、呼び出し側が知るべき事実。
#[derive(Debug, Clone, Copy, Default)]
struct Facts {
    /// 結果が一様でない。
    nonuniform_result: bool,
    /// 途切れの中の `discard`（か、そういう関数の呼び出し）を持つ。
    cut_discard: bool,
    /// `coopMultiplyAdd` を直に、または呼び出し先の中に持つ。
    has_coop: bool,
    /// 途切れの外も含め、`discard` を直に、または呼び出し先の中に持つ。
    has_discard: bool,
}

/// 呼び出し先の事実が無いときは、最も保守的な側へ倒す。
const UNKNOWN_FACTS: Facts = Facts {
    nonuniform_result: true,
    cut_discard: true,
    has_coop: true,
    has_discard: true,
};

/// 全関数を呼ばれる側から先に走査し、途切れの中の `coopMultiplyAdd` を拒否する。
pub(super) fn check_coop(
    checker: &Checker<'_>,
    parts: (&TranslationUnit, &str, &Resolution),
    budget: &Budget,
) -> Result<(), SemanticError> {
    let (unit, source, resolution) = parts;
    // 綴りが無ければ組み込み関数の呼び出しも無いので、走査を省く。
    if !source.contains("coopMultiplyAdd") {
        return Ok(());
    }
    let mut facts: HashMap<u32, Facts> = HashMap::new();
    for &index in resolution.order() {
        let Some(Declaration::Function(decl)) = usize::try_from(index)
            .ok()
            .and_then(|i| unit.declarations.get(i))
        else {
            continue;
        };
        let mut walker = Walker {
            checker,
            unit,
            source,
            resolution,
            budget,
            facts: &facts,
            locals: HashMap::new(),
            region: false,
            sticky: false,
            target_loop: false,
            own: Facts::default(),
        };
        walker.function(decl)?;
        let own = walker.own;
        facts.insert(index, own);
    }
    Ok(())
}

struct Walker<'w, 'a> {
    checker: &'w Checker<'a>,
    unit: &'w TranslationUnit,
    source: &'w str,
    resolution: &'w Resolution,
    budget: &'w Budget,
    facts: &'w HashMap<u32, Facts>,
    /// 関数の中の `let`・仮引数が一様でないか。
    locals: HashMap<u32, bool>,
    /// 一様でない条件の分岐の中にいる。
    region: bool,
    /// 途切れの中の `return`・`discard` の後にいる。
    sticky: bool,
    /// `break` の行き先が（`switch` でなく）ループか。
    target_loop: bool,
    own: Facts,
}

impl Walker<'_, '_> {
    fn cut(&self) -> bool {
        self.region || self.sticky
    }

    fn function(&mut self, decl: &FunctionDecl) -> Result<(), SemanticError> {
        let entry = function_stage(decl, self.source) != ShaderStageSet::NONE;
        for parameter in &decl.parameters {
            if let Some(local) = self.resolution.declared_local(&parameter.name) {
                let uniform = entry && self.uniform_builtin(&parameter.attributes);
                self.locals.insert(local, !uniform);
            }
        }
        self.block(&decl.body)
    }

    /// 仮引数に直に付いた `workgroup_id`・`num_workgroups` か。
    fn uniform_builtin(&self, attributes: &[Attribute]) -> bool {
        let name = attributes
            .iter()
            .find(|a| a.name.text(self.source) == Some("builtin"))
            .and_then(|a| a.arguments.as_ref()?.first())
            .and_then(|e| match &e.kind {
                ExpressionKind::Identifier(id) => id.name.text(self.source),
                _ => None,
            });
        matches!(name, Some("workgroup_id" | "num_workgroups"))
    }

    fn block(&mut self, block: &Block) -> Result<(), SemanticError> {
        for statement in &block.statements {
            self.statement(statement)?;
        }
        Ok(())
    }

    fn statement(&mut self, statement: &Statement) -> Result<(), SemanticError> {
        self.budget.tick(1, statement.span)?;
        match &statement.kind {
            StatementKind::Block(b) => self.block(b),
            StatementKind::Return(value) => {
                if let Some(e) = value
                    && self.expression(e)?
                {
                    self.own.nonuniform_result = true;
                }
                if self.cut() {
                    // 途切れの中で返す値は、リテラルでも一様でない。
                    self.own.nonuniform_result = true;
                    self.sticky = true;
                }
                Ok(())
            }
            StatementKind::If(i) => self.if_statement(i),
            StatementKind::Switch(s) => self.switch_statement(s),
            StatementKind::Loop(l) => self.loop_statement(l),
            StatementKind::For(f) => {
                if let Some(init) = &f.initializer {
                    self.statement(init)?;
                }
                self.repeat(|s, base| {
                    s.region = base;
                    let nonuniform = match &f.condition {
                        Some(c) => s.expression(c)?,
                        None => false,
                    };
                    s.region = base || nonuniform;
                    s.block(&f.body)?;
                    if let Some(update) = &f.update {
                        s.statement(update)?;
                    }
                    Ok(nonuniform)
                })
            }
            StatementKind::While(w) => self.repeat(|s, base| {
                s.region = base;
                let nonuniform = s.expression(&w.condition)?;
                s.region = base || nonuniform;
                s.block(&w.body)?;
                Ok(nonuniform)
            }),
            StatementKind::Call(c) => self.call(c).map(|_| ()),
            StatementKind::Let(decl) => {
                let nonuniform = self.expression(&decl.initializer)?;
                if let Some(local) = self.resolution.declared_local(&decl.name) {
                    self.locals.insert(local, nonuniform);
                }
                Ok(())
            }
            StatementKind::Variable(decl) => match &decl.initializer {
                Some(e) => self.expression(e).map(|_| ()),
                None => Ok(()),
            },
            StatementKind::Assignment(a) => {
                if let Some(target) = &a.target {
                    self.expression(target)?;
                }
                self.expression(&a.value).map(|_| ())
            }
            StatementKind::Increment(e) | StatementKind::Decrement(e) => {
                self.expression(e).map(|_| ())
            }
            StatementKind::Discard => {
                self.own.has_discard = true;
                if self.cut() {
                    self.sticky = true;
                    self.own.cut_discard = true;
                }
                Ok(())
            }
            StatementKind::Break => {
                // ループを抜ける `break` が途切れの中にあれば、以降の反復は一部のスレッドだけが進む。
                if self.target_loop && self.cut() {
                    self.sticky = true;
                }
                Ok(())
            }
            StatementKind::Continue => {
                if self.cut() {
                    self.sticky = true;
                }
                Ok(())
            }
            StatementKind::Const(_) | StatementKind::ConstAssert(_) => Ok(()),
        }
    }

    /// 分岐の枝は互いに排他なので、枝ごとに同じ `sticky` から始め、終わりで和を取る。
    #[inline(never)]
    fn if_statement(&mut self, i: &IfStatement) -> Result<(), SemanticError> {
        let outer = self.region;
        let nonuniform = self.expression(&i.condition)?;
        let mut chain = self.sticky;
        let mut region = outer || nonuniform;
        let mut after = false;
        self.region = region;
        self.block(&i.body)?;
        after |= self.sticky;
        self.sticky = chain;
        for clause in &i.else_ifs {
            self.region = region;
            let nonuniform = self.expression(&clause.condition)?;
            chain = self.sticky;
            region |= nonuniform;
            self.region = region;
            self.block(&clause.body)?;
            after |= self.sticky;
            self.sticky = chain;
        }
        if let Some(otherwise) = &i.otherwise {
            self.region = region;
            self.block(otherwise)?;
            after |= self.sticky;
            self.sticky = chain;
        }
        self.region = outer;
        self.sticky = chain || after;
        Ok(())
    }

    #[inline(never)]
    fn switch_statement(&mut self, s: &SwitchStatement) -> Result<(), SemanticError> {
        let outer = self.region;
        let nonuniform = self.expression(&s.selector)?;
        let chain = self.sticky;
        let mut after = false;
        for clause in &s.clauses {
            self.region = outer || nonuniform;
            self.sticky = chain;
            let target = std::mem::replace(&mut self.target_loop, false);
            let result = self.block(&clause.body);
            self.target_loop = target;
            result?;
            after |= self.sticky;
        }
        self.region = outer;
        self.sticky = chain || after;
        Ok(())
    }

    #[inline(never)]
    fn loop_statement(&mut self, l: &LoopStatement) -> Result<(), SemanticError> {
        self.repeat(|s, base| {
            s.region = base;
            s.block(&l.body)?;
            let mut nonuniform = false;
            if let Some(continuing) = &l.continuing {
                s.block(&continuing.body)?;
                if let Some(condition) = &continuing.break_if {
                    nonuniform = s.expression(condition)?;
                }
            }
            Ok(nonuniform)
        })
    }

    /// ループを走査する。`pass(自身, 基底の region)` は、反復の回数が一様でないかを返す。
    /// 後半で立った `sticky` と一様でない反復回数は先頭にも及ぶので、その場合はもう 1 回走査する。
    fn repeat(
        &mut self,
        mut pass: impl FnMut(&mut Self, bool) -> Result<bool, SemanticError>,
    ) -> Result<(), SemanticError> {
        let outer = self.region;
        let before = self.sticky;
        let target = std::mem::replace(&mut self.target_loop, true);
        let mut result = pass(self, outer);
        if let Ok(nonuniform) = result
            && ((!before && self.sticky) || (nonuniform && !outer))
        {
            result = pass(self, outer || nonuniform);
        }
        self.region = outer;
        self.target_loop = target;
        result.map(|_| ())
    }

    /// 式を走査し、値が一様でないかを返す。
    fn expression(&mut self, e: &Expression) -> Result<bool, SemanticError> {
        self.budget.tick(1, e.span)?;
        match &e.kind {
            ExpressionKind::Literal(_) => Ok(false),
            ExpressionKind::Identifier(id) => Ok(self.identifier(&id.name)),
            ExpressionKind::Call(c) => self.call(c),
            ExpressionKind::Paren(inner) => self.expression(inner),
            ExpressionKind::Unary(u) => self.expression(&u.operand),
            ExpressionKind::Postfix(p) => self.postfix(p),
            ExpressionKind::Binary(b) => self.binary(b),
        }
    }

    #[inline(never)]
    fn postfix(&mut self, p: &PostfixExpression) -> Result<bool, SemanticError> {
        let mut nonuniform = self.expression(&p.base)?;
        for accessor in &p.accessors {
            if let super::ast::Accessor::Index { index, .. } = accessor {
                nonuniform |= self.expression(index)?;
            }
        }
        Ok(nonuniform)
    }

    /// 短絡する演算の右辺は、左辺が一様でなければ途切れの中で評価する。結果は一様でない。
    #[inline(never)]
    fn binary(&mut self, b: &BinaryExpression) -> Result<bool, SemanticError> {
        let mut nonuniform = self.expression(&b.first)?;
        let mut short = false;
        for rest in &b.rest {
            if matches!(
                rest.operator,
                BinaryOperator::ShortCircuitAnd | BinaryOperator::ShortCircuitOr
            ) {
                short = true;
                let outer = self.region;
                self.region = outer || nonuniform;
                let right = self.expression(&rest.operand);
                self.region = outer;
                nonuniform |= right?;
            } else {
                nonuniform |= self.expression(&rest.operand)?;
            }
        }
        Ok(nonuniform || short)
    }

    fn identifier(&self, name: &super::ast::Ident) -> bool {
        match self.resolution.binding(name) {
            Some(Binding::Local(i)) => match self.resolution.local(i).map(|l| l.kind()) {
                Some(LocalKind::Const) => false,
                Some(LocalKind::Parameter | LocalKind::Let) => {
                    self.locals.get(&i).copied().unwrap_or(true)
                }
                Some(LocalKind::Var) | None => true,
            },
            Some(Binding::Module(n)) => {
                match usize::try_from(n)
                    .ok()
                    .and_then(|i| self.unit.declarations.get(i))
                {
                    Some(Declaration::Variable(_)) => !self.module_var_uniform(n),
                    _ => false,
                }
            }
            Some(_) => false,
            None => true,
        }
    }

    /// 一様なのは、`workgroup`・`task_payload`・`uniform`・`immediate`・読むだけの `storage` の変数だけ。
    fn module_var_uniform(&self, number: u32) -> bool {
        match self.checker.module_value(number).map(|t| &t.ty) {
            Some(Type::Reference { space, .. }) => matches!(
                space,
                AddressSpace::Workgroup
                    | AddressSpace::TaskPayload
                    | AddressSpace::Uniform
                    | AddressSpace::Immediate
                    | AddressSpace::Storage(AccessMode::Read)
            ),
            _ => false,
        }
    }

    #[inline(never)]
    fn call(&mut self, call: &CallExpression) -> Result<bool, SemanticError> {
        self.budget.tick(1, call.span)?;
        let mut nonuniform = false;
        for argument in &call.arguments {
            nonuniform |= self.expression(argument)?;
        }
        match self.resolution.binding(&call.callee.name) {
            Some(Binding::BuiltinFunction) => {
                let word = call.callee.name.text(self.source).unwrap_or("");
                if word == "coopMultiplyAdd" {
                    self.own.has_coop = true;
                    if self.cut() {
                        return Err(SemanticError::new(UNIFORMITY_VIOLATION, call.span));
                    }
                }
                Ok(match word {
                    "workgroupUniformLoad" => false,
                    w if w.starts_with("atomic")
                        || w.starts_with("subgroup")
                        || w.starts_with("quad")
                        || w.starts_with("rayQuery") =>
                    {
                        true
                    }
                    _ => nonuniform,
                })
            }
            Some(Binding::Module(n))
                if matches!(
                    usize::try_from(n)
                        .ok()
                        .and_then(|i| self.unit.declarations.get(i)),
                    Some(Declaration::Function(_))
                ) =>
            {
                let facts = self.facts.get(&n).copied().unwrap_or(UNKNOWN_FACTS);
                if facts.has_coop {
                    self.own.has_coop = true;
                    if self.cut() {
                        return Err(SemanticError::new(UNIFORMITY_VIOLATION, call.span));
                    }
                }
                if facts.has_discard {
                    self.own.has_discard = true;
                }
                if facts.cut_discard || (self.cut() && facts.has_discard) {
                    self.sticky = true;
                    self.own.cut_discard = true;
                }
                Ok(facts.nonuniform_result)
            }
            _ => Ok(nonuniform),
        }
    }
}
