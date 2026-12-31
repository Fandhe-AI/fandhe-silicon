//! 翻訳単位の名前解決（TASK-1618）。
//!
//! 構文木の識別子が、関数の中の宣言・モジュールの宣言・予め宣言されたもののどれを指すかを決める。
//! 引き方は内のスコープ、モジュール、予め宣言されたものの順で、モジュールの宣言は予め宣言された名前を隠せる。
//! 宣言の参照の連鎖は深さに上限があり、循環と関数の再帰は拒否する。
//! 誤りは固定の英語の句と位置だけを持ち、識別子の綴りを載せない。panic しない。
//! 型は作らず、`enable`・能力・受理の判定も見ない。
//! crate の中だけにあり、`check_source`・`check_unit` から呼ばれる。

use std::collections::{HashMap, HashSet};

use super::ast::{
    Accessor, Attribute, Block, CallExpression, Declaration, Expression, ExpressionKind, Ident,
    Statement, StatementKind, TemplateElaboratedIdent, TemplateList, TranslationUnit,
    TypeSpecifier,
};
use super::builtin_types::numeric_builtin;
use super::builtin_types_resource::resource_builtin;
use super::span::Span;
use super::types::{TypeGenerator, predeclared_type, type_generator};
use crate::compile_diagnostic::{CompileDiagnostic, DiagnosticSeverity};

/// 宣言の参照の連鎖の深さ（辺の数）の上限。
pub(crate) const MAX_REFERENCE_DEPTH: usize = 128;

const DUPLICATE_MODULE: &str = "module-scope name is already declared";
const DUPLICATE_LOCAL: &str = "name is already declared in this scope";
const DUPLICATE_MEMBER: &str = "struct member name is already declared";
const UNKNOWN_IDENT: &str = "unknown identifier";
const UNKNOWN_TYPE: &str = "unknown type";
const UNKNOWN_FUNCTION: &str = "unknown function";
const NOT_A_TYPE: &str = "name does not denote a type";
const NOT_CALLABLE: &str = "name cannot be called";
const ENUMERANT_SHADOWED: &str = "enumerant position names a declared name";
const DECLARATION_CYCLE: &str = "declaration refers to itself through a cycle";
const FUNCTION_RECURSION: &str = "function recursion is not allowed";
const REFERENCE_TOO_DEEP: &str = "declaration reference chain is too deep";
const OUTSIDE_SOURCE: &str = "identifier is outside the source";
const TOO_MANY: &str = "too many declarations";

/// 意味の検査の誤り（固定の英語の句と位置）。入力の断片を持たない。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct SemanticError {
    message: &'static str,
    span: Span,
}

impl SemanticError {
    /// 句と位置から作る。句は 128 バイト以下の固定の句にする。
    pub(crate) fn new(message: &'static str, span: Span) -> Self {
        Self { message, span }
    }

    /// 固定の句。
    pub(crate) fn message(&self) -> &'static str {
        self.message
    }

    /// 誤りの範囲。
    #[cfg(test)]
    pub(crate) fn span(&self) -> Span {
        self.span
    }

    /// 重大度 `Error` の診断にする。位置が作れないとき（別のソースを渡したときなど）は位置を付けない。
    pub(crate) fn to_diagnostic(self, source: &str) -> CompileDiagnostic {
        let diagnostic = CompileDiagnostic::new(DiagnosticSeverity::Error, self.message);
        match self.span.location(source) {
            Some(location) => diagnostic.with_location(location),
            None => diagnostic,
        }
    }
}

/// 識別子の使用が指す先。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Binding {
    /// モジュールの宣言（`TranslationUnit::declarations` の添字）。
    Module(u32),
    /// 関数の中の宣言（`Resolution::local` の番号）。
    Local(u32),
    /// 予め宣言された型。
    PredeclaredType,
    /// 予め宣言された型の生成子。
    TypeGenerator,
    /// 組み込み関数。
    BuiltinFunction,
    /// 列挙子の位置の綴り。綴りの正しさは見ない。
    Enumerant,
}

/// 関数の中の宣言の種類。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum LocalKind {
    /// 仮引数。
    Parameter,
    /// `let`。
    Let,
    /// `var`。
    Var,
    /// `const`。
    Const,
}

/// 関数の中の宣言 1 つ。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct LocalDecl {
    kind: LocalKind,
    name: Span,
    function: u32,
}

impl LocalDecl {
    /// 宣言の種類。
    pub(crate) fn kind(&self) -> LocalKind {
        self.kind
    }

    /// 名前の範囲。
    #[cfg(test)]
    pub(crate) fn name(&self) -> Span {
        self.name
    }

    /// 属する関数の宣言の添字。
    #[cfg(test)]
    pub(crate) fn function(&self) -> u32 {
        self.function
    }
}

/// 名前解決の結果。
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Resolution {
    order: Vec<u32>,
    uses: HashMap<u32, Binding>,
    locals: Vec<LocalDecl>,
    local_of_decl: HashMap<u32, u32>,
    /// 宣言ごとの参照先の添字。重複なし・参照の出現の順。
    references: Vec<Vec<u32>>,
    /// 予め宣言された型の生成子 `binding_array` の、ソースで最初の使用の範囲。
    binding_array: Option<Span>,
}

impl Resolution {
    /// 予め宣言された型の生成子 `binding_array` の、ソースで最初の使用の範囲。使わなければ `None`。
    ///
    /// 同じ綴りの利用者の宣言を指す使用は数えない。
    pub(crate) fn first_binding_array(&self) -> Option<Span> {
        self.binding_array
    }

    /// 宣言 `declaration` が直接参照するモジュールの宣言の添字。重複なしで、出現の順。
    pub(crate) fn references(&self, declaration: u32) -> &[u32] {
        usize::try_from(declaration)
            .ok()
            .and_then(|i| self.references.get(i))
            .map_or(&[], Vec::as_slice)
    }

    /// 宣言の添字を、参照先が先になる順に並べたもの（`const_assert` を含む全宣言）。
    pub(crate) fn order(&self) -> &[u32] {
        &self.order
    }

    /// 識別子の使用が指す先。使用として記録していない識別子は `None`。
    pub(crate) fn binding(&self, ident: &Ident) -> Option<Binding> {
        self.uses.get(&ident.span.offset).copied()
    }

    /// 関数の中の宣言。
    pub(crate) fn local(&self, index: u32) -> Option<&LocalDecl> {
        self.locals.get(usize::try_from(index).ok()?)
    }

    /// 関数の中の宣言の名前の識別子から、宣言の番号を引く。
    pub(crate) fn declared_local(&self, ident: &Ident) -> Option<u32> {
        self.local_of_decl.get(&ident.span.offset).copied()
    }
}

/// 翻訳単位の識別子を解決する。最初の誤りで `Err` を返す。
pub(crate) fn resolve(unit: &TranslationUnit, source: &str) -> Result<Resolution, SemanticError> {
    let mut resolver = Resolver {
        source,
        unit,
        module: HashMap::new(),
        scopes: Vec::new(),
        resolution: Resolution {
            order: Vec::new(),
            uses: HashMap::new(),
            locals: Vec::new(),
            local_of_decl: HashMap::new(),
            references: Vec::new(),
            binding_array: None,
        },
        edges: Vec::new(),
        current: 0,
    };
    resolver.build_module_table()?;
    resolver.edges = vec![Vec::new(); unit.declarations.len()];
    for (index, declaration) in unit.declarations.iter().enumerate() {
        resolver.current = index;
        resolver.declaration(declaration)?;
    }
    resolver.resolution.order = resolver.reference_order()?;
    resolver.resolution.references = resolver.reference_targets()?;
    Ok(resolver.resolution)
}

fn index32(value: usize) -> Result<u32, SemanticError> {
    u32::try_from(value).map_err(|_| SemanticError::new(TOO_MANY, Span::new(0, 0)))
}

fn declaration_name(declaration: &Declaration) -> Option<&Ident> {
    match declaration {
        Declaration::Variable(d) => Some(&d.name),
        Declaration::Override(d) => Some(&d.name),
        Declaration::Const(d) => Some(&d.name),
        Declaration::Alias(d) => Some(&d.name),
        Declaration::Struct(d) => Some(&d.name),
        Declaration::Function(d) => Some(&d.name),
        Declaration::ConstAssert(_) => None,
    }
}

/// 予め宣言された名前を分類する。テンプレート引数つきで使う名前は生成子を先に引く。
fn predeclared(name: &str, templated: bool) -> Option<Binding> {
    let is_type = predeclared_type(name).is_some();
    let is_generator = type_generator(name).is_some();
    if templated && is_generator {
        Some(Binding::TypeGenerator)
    } else if is_type {
        Some(Binding::PredeclaredType)
    } else if is_generator {
        Some(Binding::TypeGenerator)
    } else if numeric_builtin(name).is_some() || resource_builtin(name).is_some() {
        Some(Binding::BuiltinFunction)
    } else {
        None
    }
}

/// 生成子のテンプレート引数のうち、列挙子の綴りを取る位置。
fn enumerant_positions(generator: Option<TypeGenerator>) -> &'static [usize] {
    match generator {
        Some(TypeGenerator::Pointer) => &[0, 2],
        Some(TypeGenerator::StorageTexture { .. }) => &[0, 1],
        Some(TypeGenerator::AccelerationStructure | TypeGenerator::RayQuery) => &[0],
        Some(TypeGenerator::CooperativeMatrix(_)) => &[1],
        _ => &[],
    }
}

/// 属性の引数の引き方。
enum AttributeArgs {
    /// 式として引く。
    Expression,
    /// モジュールの名前として引く。
    ModuleName,
    /// 引かない。
    None,
}

fn attribute_args(name: &str) -> AttributeArgs {
    match name {
        "align" | "binding" | "blend_src" | "group" | "id" | "location" | "size"
        | "workgroup_size" => AttributeArgs::Expression,
        "mesh" | "payload" | "incoming_payload" => AttributeArgs::ModuleName,
        _ => AttributeArgs::None,
    }
}

/// 引数を式として読む属性の名前か。
pub(super) fn attribute_takes_expressions(name: &str) -> bool {
    matches!(attribute_args(name), AttributeArgs::Expression)
}

struct Resolver<'a> {
    source: &'a str,
    unit: &'a TranslationUnit,
    module: HashMap<&'a str, u32>,
    scopes: Vec<HashMap<&'a str, u32>>,
    resolution: Resolution,
    /// 宣言ごとの、モジュールの宣言への参照（先の添字と使用の位置）。ソースの順。
    edges: Vec<Vec<(usize, Span)>>,
    current: usize,
}

impl<'a> Resolver<'a> {
    fn text(&self, ident: &Ident) -> Result<&'a str, SemanticError> {
        ident
            .text(self.source)
            .ok_or_else(|| SemanticError::new(OUTSIDE_SOURCE, ident.span))
    }

    fn build_module_table(&mut self) -> Result<(), SemanticError> {
        for (index, declaration) in self.unit.declarations.iter().enumerate() {
            let number = index32(index)?;
            let Some(name) = declaration_name(declaration) else {
                continue;
            };
            let text = self.text(name)?;
            if self.module.insert(text, number).is_some() {
                return Err(SemanticError::new(DUPLICATE_MODULE, name.span));
            }
        }
        Ok(())
    }

    fn module_declaration(&self, number: u32) -> Option<&'a Declaration> {
        self.unit.declarations.get(usize::try_from(number).ok()?)
    }

    fn lookup_declared(&self, name: &str) -> Option<Binding> {
        for scope in self.scopes.iter().rev() {
            if let Some(&index) = scope.get(name) {
                return Some(Binding::Local(index));
            }
        }
        self.module.get(name).map(|&number| Binding::Module(number))
    }

    fn lookup(&self, name: &str, templated: bool) -> Option<Binding> {
        self.lookup_declared(name)
            .or_else(|| predeclared(name, templated))
    }

    fn record(&mut self, ident: &Ident, binding: Binding) {
        let span = ident.span;
        self.resolution.uses.insert(span.offset, binding);
        if binding == Binding::TypeGenerator
            && ident.text(self.source) == Some("binding_array")
            && self
                .resolution
                .binding_array
                .is_none_or(|first| span.offset < first.offset)
        {
            self.resolution.binding_array = Some(span);
        }
        if let Binding::Module(number) = binding
            && let Ok(target) = usize::try_from(number)
            && let Some(edges) = self.edges.get_mut(self.current)
        {
            edges.push((target, span));
        }
    }

    fn declare_local(&mut self, name: &'a Ident, kind: LocalKind) -> Result<(), SemanticError> {
        let text = self.text(name)?;
        let index = index32(self.resolution.locals.len())?;
        let function = index32(self.current)?;
        let Some(scope) = self.scopes.last_mut() else {
            return Err(SemanticError::new(DUPLICATE_LOCAL, name.span));
        };
        if scope.insert(text, index).is_some() {
            return Err(SemanticError::new(DUPLICATE_LOCAL, name.span));
        }
        self.resolution.locals.push(LocalDecl {
            kind,
            name: name.span,
            function,
        });
        self.resolution
            .local_of_decl
            .insert(name.span.offset, index);
        Ok(())
    }

    fn declaration(&mut self, declaration: &'a Declaration) -> Result<(), SemanticError> {
        match declaration {
            Declaration::Variable(d) => {
                self.attributes(&d.attributes)?;
                if let Some(list) = &d.template_list {
                    for argument in &list.arguments {
                        self.enumerant(argument)?;
                    }
                }
                self.optional_type(d.ty.as_ref())?;
                self.optional_expression(d.initializer.as_ref())
            }
            Declaration::Override(d) => {
                self.attributes(&d.attributes)?;
                self.optional_type(d.ty.as_ref())?;
                self.optional_expression(d.initializer.as_ref())
            }
            Declaration::Const(d) => {
                self.optional_type(d.ty.as_ref())?;
                self.expression(&d.initializer)
            }
            Declaration::Alias(d) => self.type_specifier(&d.ty),
            Declaration::Struct(d) => {
                let mut names = HashSet::new();
                for member in &d.members {
                    if !names.insert(self.text(&member.name)?) {
                        return Err(SemanticError::new(DUPLICATE_MEMBER, member.name.span));
                    }
                    self.attributes(&member.attributes)?;
                    self.type_specifier(&member.ty)?;
                }
                Ok(())
            }
            Declaration::Function(d) => {
                self.attributes(&d.attributes)?;
                for parameter in &d.parameters {
                    self.attributes(&parameter.attributes)?;
                    self.type_specifier(&parameter.ty)?;
                }
                if let Some(return_type) = &d.return_type {
                    self.attributes(&return_type.attributes)?;
                    self.type_specifier(&return_type.ty)?;
                }
                self.scopes.push(HashMap::new());
                let result = self.function_body(d);
                self.scopes.clear();
                result
            }
            Declaration::ConstAssert(d) => self.expression(&d.expression),
        }
    }

    fn function_body(
        &mut self,
        function: &'a super::ast::FunctionDecl,
    ) -> Result<(), SemanticError> {
        for parameter in &function.parameters {
            self.declare_local(&parameter.name, LocalKind::Parameter)?;
        }
        self.block_statements(&function.body)
    }

    fn attributes(&mut self, attributes: &'a [Attribute]) -> Result<(), SemanticError> {
        for attribute in attributes {
            let Some(arguments) = &attribute.arguments else {
                continue;
            };
            match attribute_args(self.text(&attribute.name)?) {
                AttributeArgs::Expression => {
                    for argument in arguments {
                        self.expression(argument)?;
                    }
                }
                AttributeArgs::ModuleName => {
                    for argument in arguments {
                        self.module_name(argument)?;
                    }
                }
                AttributeArgs::None => {}
            }
        }
        Ok(())
    }

    fn module_name(&mut self, argument: &'a Expression) -> Result<(), SemanticError> {
        if let ExpressionKind::Identifier(ident) = &argument.kind
            && ident.template_list.is_none()
        {
            let text = self.text(&ident.name)?;
            let Some(&number) = self.module.get(text) else {
                return Err(SemanticError::new(UNKNOWN_IDENT, ident.name.span));
            };
            self.record(&ident.name, Binding::Module(number));
            return Ok(());
        }
        self.expression(argument)
    }

    fn optional_type(&mut self, ty: Option<&'a TypeSpecifier>) -> Result<(), SemanticError> {
        match ty {
            Some(ty) => self.type_specifier(ty),
            None => Ok(()),
        }
    }

    fn optional_expression(
        &mut self,
        expression: Option<&'a Expression>,
    ) -> Result<(), SemanticError> {
        match expression {
            Some(expression) => self.expression(expression),
            None => Ok(()),
        }
    }

    fn type_specifier(&mut self, ty: &'a TypeSpecifier) -> Result<(), SemanticError> {
        let name = self.text(&ty.name)?;
        let Some(binding) = self.lookup(name, ty.template_list.is_some()) else {
            return Err(SemanticError::new(UNKNOWN_TYPE, ty.name.span));
        };
        let is_type = match binding {
            Binding::Module(number) => matches!(
                self.module_declaration(number),
                Some(Declaration::Alias(_) | Declaration::Struct(_))
            ),
            Binding::PredeclaredType | Binding::TypeGenerator => true,
            Binding::Local(_) | Binding::BuiltinFunction | Binding::Enumerant => false,
        };
        if !is_type {
            return Err(SemanticError::new(NOT_A_TYPE, ty.name.span));
        }
        self.record(&ty.name, binding);
        match &ty.template_list {
            Some(list) => self.template_arguments(binding, name, list),
            None => Ok(()),
        }
    }

    fn template_arguments(
        &mut self,
        binding: Binding,
        name: &str,
        list: &'a TemplateList,
    ) -> Result<(), SemanticError> {
        let positions = if binding == Binding::TypeGenerator {
            enumerant_positions(type_generator(name))
        } else {
            &[]
        };
        for (index, argument) in list.arguments.iter().enumerate() {
            if positions.contains(&index) {
                self.enumerant(argument)?;
            } else {
                self.expression(argument)?;
            }
        }
        Ok(())
    }

    /// 列挙子の位置の引数。宣言済みの名前に当たれば誤り、当たらなければ綴りを見ずに記録する。
    fn enumerant(&mut self, argument: &'a Expression) -> Result<(), SemanticError> {
        if let ExpressionKind::Identifier(ident) = &argument.kind
            && ident.template_list.is_none()
        {
            let text = self.text(&ident.name)?;
            if self.lookup_declared(text).is_some() {
                return Err(SemanticError::new(ENUMERANT_SHADOWED, ident.name.span));
            }
            self.record(&ident.name, Binding::Enumerant);
            return Ok(());
        }
        self.expression(argument)
    }

    fn expression(&mut self, expression: &'a Expression) -> Result<(), SemanticError> {
        match &expression.kind {
            ExpressionKind::Literal(_) => Ok(()),
            ExpressionKind::Identifier(ident) => self.identifier(ident),
            ExpressionKind::Call(call) => self.call(call),
            ExpressionKind::Paren(inner) => self.expression(inner),
            ExpressionKind::Unary(unary) => self.expression(&unary.operand),
            ExpressionKind::Postfix(postfix) => {
                self.expression(&postfix.base)?;
                for accessor in &postfix.accessors {
                    if let Accessor::Index { index, .. } = accessor {
                        self.expression(index)?;
                    }
                }
                Ok(())
            }
            ExpressionKind::Binary(binary) => {
                self.expression(&binary.first)?;
                for operand in &binary.rest {
                    self.expression(&operand.operand)?;
                }
                Ok(())
            }
        }
    }

    fn identifier(&mut self, ident: &'a TemplateElaboratedIdent) -> Result<(), SemanticError> {
        let name = self.text(&ident.name)?;
        let Some(binding) = self.lookup(name, ident.template_list.is_some()) else {
            return Err(SemanticError::new(UNKNOWN_IDENT, ident.name.span));
        };
        self.record(&ident.name, binding);
        match &ident.template_list {
            Some(list) => self.template_arguments(binding, name, list),
            None => Ok(()),
        }
    }

    fn call(&mut self, call: &'a CallExpression) -> Result<(), SemanticError> {
        let callee = &call.callee;
        let name = self.text(&callee.name)?;
        let Some(binding) = self.lookup(name, callee.template_list.is_some()) else {
            return Err(SemanticError::new(UNKNOWN_FUNCTION, callee.name.span));
        };
        let callable = match binding {
            Binding::Module(number) => matches!(
                self.module_declaration(number),
                Some(Declaration::Function(_) | Declaration::Struct(_) | Declaration::Alias(_))
            ),
            Binding::PredeclaredType | Binding::TypeGenerator | Binding::BuiltinFunction => true,
            Binding::Local(_) | Binding::Enumerant => false,
        };
        if !callable {
            return Err(SemanticError::new(NOT_CALLABLE, callee.name.span));
        }
        self.record(&callee.name, binding);
        if let Some(list) = &callee.template_list {
            self.template_arguments(binding, name, list)?;
        }
        for argument in &call.arguments {
            self.expression(argument)?;
        }
        Ok(())
    }

    /// 新しいスコープを作って中の文を引く。
    fn block(&mut self, block: &'a Block) -> Result<(), SemanticError> {
        self.scopes.push(HashMap::new());
        let result = self.block_statements(block);
        self.scopes.pop();
        result
    }

    /// 現在のスコープのまま、属性と中の文を引く。
    fn block_statements(&mut self, block: &'a Block) -> Result<(), SemanticError> {
        self.attributes(&block.attributes)?;
        for statement in &block.statements {
            self.statement(statement)?;
        }
        Ok(())
    }

    /// 文 1 つの名前の引き。入れ子の文の再帰の道の上にあるので、振り分けだけを置き、
    /// 腕の本体は種類ごとの別の関数（`#[inline(never)]`）へ出して枠を重ねない。
    fn statement(&mut self, statement: &'a Statement) -> Result<(), SemanticError> {
        match &statement.kind {
            StatementKind::Block(block) => self.block(block),
            StatementKind::If(s) => self.if_statement(s),
            StatementKind::Switch(s) => self.switch_statement(s),
            StatementKind::Loop(s) => self.loop_statement(s),
            StatementKind::For(s) => self.for_statement(s),
            StatementKind::While(s) => self.while_statement(s),
            _ => self.simple_statement(statement),
        }
    }

    /// `if` 文。`statement` から呼ばれる。
    #[inline(never)]
    fn if_statement(&mut self, s: &'a super::ast::IfStatement) -> Result<(), SemanticError> {
        self.attributes(&s.attributes)?;
        self.expression(&s.condition)?;
        self.block(&s.body)?;
        for clause in &s.else_ifs {
            self.expression(&clause.condition)?;
            self.block(&clause.body)?;
        }
        match &s.otherwise {
            Some(block) => self.block(block),
            None => Ok(()),
        }
    }

    /// `switch` 文。`statement` から呼ばれる。
    #[inline(never)]
    fn switch_statement(
        &mut self,
        s: &'a super::ast::SwitchStatement,
    ) -> Result<(), SemanticError> {
        self.attributes(&s.attributes)?;
        self.expression(&s.selector)?;
        self.attributes(&s.body_attributes)?;
        for clause in &s.clauses {
            for selector in &clause.selectors {
                if let super::ast::CaseSelector::Expression(e) = selector {
                    self.expression(e)?;
                }
            }
            self.block(&clause.body)?;
        }
        Ok(())
    }

    /// `loop` 文。`statement` から呼ばれる。
    #[inline(never)]
    fn loop_statement(&mut self, s: &'a super::ast::LoopStatement) -> Result<(), SemanticError> {
        self.attributes(&s.attributes)?;
        self.scopes.push(HashMap::new());
        let result = self.loop_body(s);
        self.scopes.pop();
        result
    }

    /// `for` 文。`statement` から呼ばれる。
    #[inline(never)]
    fn for_statement(&mut self, s: &'a super::ast::ForStatement) -> Result<(), SemanticError> {
        self.attributes(&s.attributes)?;
        self.scopes.push(HashMap::new());
        let result = self.for_parts(s);
        self.scopes.pop();
        result
    }

    /// `while` 文。`statement` から呼ばれる。
    #[inline(never)]
    fn while_statement(&mut self, s: &'a super::ast::WhileStatement) -> Result<(), SemanticError> {
        self.attributes(&s.attributes)?;
        self.expression(&s.condition)?;
        self.block(&s.body)
    }

    /// 入れ子を作らない文（宣言・代入・呼び出しなど）。`statement` から呼ばれる。
    #[inline(never)]
    fn simple_statement(&mut self, statement: &'a Statement) -> Result<(), SemanticError> {
        match &statement.kind {
            StatementKind::Return(value) => self.optional_expression(value.as_ref()),
            StatementKind::Call(call) => self.call(call),
            StatementKind::Let(d) => {
                self.optional_type(d.ty.as_ref())?;
                self.expression(&d.initializer)?;
                self.declare_local(&d.name, LocalKind::Let)
            }
            StatementKind::Variable(d) => {
                self.attributes(&d.attributes)?;
                if let Some(list) = &d.template_list {
                    for argument in &list.arguments {
                        self.enumerant(argument)?;
                    }
                }
                self.optional_type(d.ty.as_ref())?;
                self.optional_expression(d.initializer.as_ref())?;
                self.declare_local(&d.name, LocalKind::Var)
            }
            StatementKind::Const(d) => {
                self.optional_type(d.ty.as_ref())?;
                self.expression(&d.initializer)?;
                self.declare_local(&d.name, LocalKind::Const)
            }
            StatementKind::ConstAssert(d) => self.expression(&d.expression),
            StatementKind::Assignment(s) => {
                self.optional_expression(s.target.as_ref())?;
                self.expression(&s.value)
            }
            StatementKind::Increment(e) | StatementKind::Decrement(e) => self.expression(e),
            _ => Ok(()),
        }
    }

    fn loop_body(&mut self, s: &'a super::ast::LoopStatement) -> Result<(), SemanticError> {
        self.block_statements(&s.body)?;
        let Some(continuing) = &s.continuing else {
            return Ok(());
        };
        self.scopes.push(HashMap::new());
        let result = self
            .block_statements(&continuing.body)
            .and_then(|()| self.optional_expression(continuing.break_if.as_ref()));
        self.scopes.pop();
        result
    }

    fn for_parts(&mut self, s: &'a super::ast::ForStatement) -> Result<(), SemanticError> {
        if let Some(initializer) = &s.initializer {
            self.statement(initializer)?;
        }
        self.optional_expression(s.condition.as_ref())?;
        if let Some(update) = &s.update {
            self.statement(update)?;
        }
        self.block(&s.body)
    }

    /// 宣言ごとの参照先の添字を、重複を除いて出現の順に並べる。
    fn reference_targets(&self) -> Result<Vec<Vec<u32>>, SemanticError> {
        let mut all = Vec::with_capacity(self.edges.len());
        for edges in &self.edges {
            let mut targets: Vec<u32> = Vec::new();
            let mut seen = std::collections::HashSet::new();
            for &(target, _) in edges {
                let target = index32(target)?;
                if seen.insert(target) {
                    targets.push(target);
                }
            }
            all.push(targets);
        }
        Ok(all)
    }

    /// 参照先が先になる順を、深さの上限と循環の検査をしながら作る。
    fn reference_order(&self) -> Result<Vec<u32>, SemanticError> {
        let count = self.edges.len();
        let mut walk = Walk {
            edges: &self.edges,
            unit: self.unit,
            state: vec![State::Fresh; count],
            height: vec![0; count],
            path: Vec::new(),
            order: Vec::with_capacity(count),
        };
        for start in 0..count {
            if walk.state.get(start) == Some(&State::Fresh) {
                walk.visit(start, 0)?;
            }
        }
        Ok(walk.order)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum State {
    Fresh,
    Active,
    Done,
}

struct Walk<'e> {
    edges: &'e [Vec<(usize, Span)>],
    unit: &'e TranslationUnit,
    state: Vec<State>,
    /// 宣言から下の最長の辺の数。
    height: Vec<usize>,
    path: Vec<usize>,
    order: Vec<u32>,
}

impl Walk<'_> {
    fn visit(&mut self, node: usize, depth: usize) -> Result<(), SemanticError> {
        if let Some(state) = self.state.get_mut(node) {
            *state = State::Active;
        }
        self.path.push(node);
        let mut tallest = 0;
        for &(target, span) in self.edges.get(node).map(Vec::as_slice).unwrap_or_default() {
            let child_height = match self.state.get(target).copied() {
                Some(State::Active) => return Err(self.cycle_error(target, span)),
                Some(State::Done) => self.height.get(target).copied().unwrap_or(0),
                _ => {
                    if depth + 1 > MAX_REFERENCE_DEPTH {
                        return Err(SemanticError::new(REFERENCE_TOO_DEEP, span));
                    }
                    self.visit(target, depth + 1)?;
                    self.height.get(target).copied().unwrap_or(0)
                }
            };
            if depth + 1 + child_height > MAX_REFERENCE_DEPTH {
                return Err(SemanticError::new(REFERENCE_TOO_DEEP, span));
            }
            tallest = tallest.max(1 + child_height);
        }
        if let Some(height) = self.height.get_mut(node) {
            *height = tallest;
        }
        if let Some(state) = self.state.get_mut(node) {
            *state = State::Done;
        }
        self.path.pop();
        self.order.push(index32(node)?);
        Ok(())
    }

    /// 循環に関数が含まれれば再帰の句、なければ宣言の循環の句にする。
    fn cycle_error(&self, target: usize, span: Span) -> SemanticError {
        let start = self.path.iter().position(|&n| n == target).unwrap_or(0);
        let recursive = self.path.get(start..).unwrap_or_default().iter().any(|&n| {
            matches!(
                self.unit.declarations.get(n),
                Some(Declaration::Function(_))
            )
        });
        let message = if recursive {
            FUNCTION_RECURSION
        } else {
            DECLARATION_CYCLE
        };
        SemanticError::new(message, span)
    }
}

#[cfg(test)]
mod tests {
    use super::super::ast::{Declaration, ExpressionKind, StatementKind};
    use super::super::parse_source;
    use super::*;

    fn run(source: &str) -> Result<(TranslationUnit, Resolution), SemanticError> {
        let unit = parse_source(source).expect("parse");
        let resolution = resolve(&unit, source)?;
        Ok((unit, resolution))
    }

    fn fail(source: &str) -> (&'static str, (u32, u32)) {
        let error = run(source).expect_err("resolve error");
        let loc = error.span().location(source).expect("location");
        (error.message(), (loc.line, loc.column))
    }

    // TASK-1618: 宣言ごとの参照先は重複なしで出現の順に引ける。
    #[test]
    fn references_are_unique_and_ordered() {
        let (_, res) = run("override c = 1;\noverride a = 2;\noverride b = a + c + a;").unwrap();
        assert_eq!(res.references(2), &[1, 0]);
        assert!(res.references(0).is_empty());
        assert!(res.references(99).is_empty());
    }

    #[test]
    fn unknown_names_are_rejected_with_position() {
        assert_eq!(fail("const a = zzq;"), (UNKNOWN_IDENT, (1, 11)));
        assert_eq!(fail("var<private> v: zzq;"), (UNKNOWN_TYPE, (1, 17)));
        assert_eq!(fail("fn f() {\n  zzq();\n}"), (UNKNOWN_FUNCTION, (2, 3)));
    }

    #[test]
    fn local_is_visible_only_after_its_declaration() {
        assert_eq!(fail("fn f() { let a = a; }").0, UNKNOWN_IDENT);
        let (unit, res) = run("const a = 1; fn f() { let a = a; let b = a; }").unwrap();
        let Declaration::Function(f) = &unit.declarations[1] else {
            panic!()
        };
        let StatementKind::Let(first) = &f.body.statements[0].kind else {
            panic!()
        };
        let StatementKind::Let(second) = &f.body.statements[1].kind else {
            panic!()
        };
        let ExpressionKind::Identifier(use_a) = &first.initializer.kind else {
            panic!()
        };
        assert_eq!(res.binding(&use_a.name), Some(Binding::Module(0)));
        let ExpressionKind::Identifier(use_b) = &second.initializer.kind else {
            panic!()
        };
        let Some(Binding::Local(i)) = res.binding(&use_b.name) else {
            panic!()
        };
        assert_eq!(res.declared_local(&first.name), Some(i));
        let local = res.local(i).unwrap();
        assert_eq!(local.kind(), LocalKind::Let);
        assert_eq!(local.name(), first.name.span);
        assert_eq!(local.function(), 1);
        assert!(res.local(99).is_none());
    }

    #[test]
    fn duplicates_are_rejected() {
        assert_eq!(
            fail("const a = 1;\nconst a = 2;"),
            (DUPLICATE_MODULE, (2, 7))
        );
        assert_eq!(fail("fn f(a: i32) { let a = 1; }").0, DUPLICATE_LOCAL);
        assert_eq!(fail("fn f() { let a = 1; var a = 2; }").0, DUPLICATE_LOCAL);
        assert_eq!(fail("struct S { a: i32, a: f32 }").0, DUPLICATE_MEMBER);
        assert_eq!(fail("fn f(a: i32, a: i32) {}").0, DUPLICATE_LOCAL);
        assert!(run("fn f() { let a = 1; { let a = 2; } }").is_ok());
        assert!(run("struct S { a: i32 } fn f() { let a = 1; }").is_ok());
    }

    #[test]
    fn cycles_and_recursion_use_different_phrases() {
        assert_eq!(fail("const a = b; const b = a;").0, DECLARATION_CYCLE);
        assert_eq!(fail("const a = a;").0, DECLARATION_CYCLE);
        assert_eq!(fail("struct S { s: S }").0, DECLARATION_CYCLE);
        assert_eq!(fail("fn f() { f(); }").0, FUNCTION_RECURSION);
        assert_eq!(
            fail("fn f() { g(); } fn g() { f(); }").0,
            FUNCTION_RECURSION
        );
    }

    #[test]
    fn shadowing_follows_scope_order() {
        assert!(run("const f32 = 1; const x = f32;").is_ok());
        let (unit, res) = run("fn max() {} const x = max;").unwrap();
        let Declaration::Const(c) = &unit.declarations[1] else {
            panic!()
        };
        let ExpressionKind::Identifier(i) = &c.initializer.kind else {
            panic!()
        };
        assert_eq!(res.binding(&i.name), Some(Binding::Module(0)));
        let (unit, res) =
            run("const a = 1; fn f() { let a = 2; { let a = 3; let b = a; } }").unwrap();
        let Declaration::Function(f) = &unit.declarations[1] else {
            panic!()
        };
        let StatementKind::Block(b) = &f.body.statements[1].kind else {
            panic!()
        };
        let StatementKind::Let(d) = &b.statements[1].kind else {
            panic!()
        };
        let ExpressionKind::Identifier(i) = &d.initializer.kind else {
            panic!()
        };
        assert_eq!(res.binding(&i.name), Some(Binding::Local(1)));
        let (unit, res) =
            run("fn f() { let x = max(1, 2); let y = f32(1); let z = array(1, 2); }").unwrap();
        let Declaration::Function(f) = &unit.declarations[0] else {
            panic!()
        };
        let kinds: Vec<_> = f
            .body
            .statements
            .iter()
            .map(|s| {
                let StatementKind::Let(d) = &s.kind else {
                    panic!()
                };
                let ExpressionKind::Call(c) = &d.initializer.kind else {
                    panic!()
                };
                res.binding(&c.callee.name).unwrap()
            })
            .collect();
        assert_eq!(
            kinds,
            [
                Binding::BuiltinFunction,
                Binding::PredeclaredType,
                Binding::TypeGenerator
            ]
        );
    }

    fn chain(count: usize) -> String {
        let mut text = String::from("const c0 = 1;\n");
        for i in 1..count {
            text.push_str(&format!("const c{i} = c{};\n", i - 1));
        }
        text
    }

    #[test]
    fn reference_depth_is_limited() {
        assert!(run(&chain(MAX_REFERENCE_DEPTH + 1)).is_ok());
        let source = chain(MAX_REFERENCE_DEPTH + 2);
        let (message, (line, _)) = fail(&source);
        assert_eq!(message, REFERENCE_TOO_DEEP);
        assert_eq!(usize::try_from(line).unwrap(), MAX_REFERENCE_DEPTH + 2);
    }

    #[test]
    fn order_puts_referents_first() {
        let (_, res) = run("const b = a + 1; const a = 1; fn f() { let x = b; }").unwrap();
        assert_eq!(res.order(), [1, 0, 2]);
        let (_, res) = run("const_assert true; fn f() { g(); } fn g() {}").unwrap();
        assert_eq!(res.order(), [0, 2, 1]);
    }

    #[test]
    fn enumerant_positions_are_not_looked_up() {
        let src = "var<storage, read_write> a: array<f32>;\nvar<private> p: ptr<function, f32>;\nvar t: texture_storage_2d<rgba8unorm, write>;";
        let (unit, res) = run(src).unwrap();
        let Declaration::Variable(v) = &unit.declarations[0] else {
            panic!()
        };
        let list = v.template_list.as_ref().unwrap();
        for argument in &list.arguments {
            let ExpressionKind::Identifier(i) = &argument.kind else {
                panic!()
            };
            assert_eq!(res.binding(&i.name), Some(Binding::Enumerant));
        }
        assert_eq!(
            fail("const function = 1; var<private> p: ptr<function, f32>;").0,
            ENUMERANT_SHADOWED
        );
        assert_eq!(
            fail("const write = 1; var t: texture_storage_2d<rgba8unorm, write>;").0,
            ENUMERANT_SHADOWED
        );
        assert_eq!(
            fail("const private = 1; var<private> v: f32;").0,
            ENUMERANT_SHADOWED
        );
        assert_eq!(
            fail("const N = zzq; var a: array<f32, N>;").0,
            UNKNOWN_IDENT
        );
    }

    #[test]
    fn attribute_arguments_follow_their_kind() {
        let (unit, res) =
            run("const N = 8; @compute @workgroup_size(N) fn main(@builtin(position) p: vec4f) {}")
                .unwrap();
        assert_eq!(res.order(), [0, 1]);
        let Declaration::Function(f) = &unit.declarations[1] else {
            panic!()
        };
        let arg = &f.attributes[1].arguments.as_ref().unwrap()[0];
        let ExpressionKind::Identifier(i) = &arg.kind else {
            panic!()
        };
        assert_eq!(res.binding(&i.name), Some(Binding::Module(0)));
        let builtin = &f.parameters[0].attributes[0].arguments.as_ref().unwrap()[0];
        let ExpressionKind::Identifier(b) = &builtin.kind else {
            panic!()
        };
        assert_eq!(res.binding(&b.name), None);
        assert_eq!(fail("@workgroup_size(zzq) fn f() {}").0, UNKNOWN_IDENT);
        assert_eq!(fail("@payload(zzq) fn f() {}").0, UNKNOWN_IDENT);
        assert!(run("struct P { a: f32 } @payload(P) fn f() {}").is_ok());
    }

    #[test]
    fn non_callable_and_non_type_names_are_rejected() {
        assert_eq!(fail("const a = 1; fn f() { a(); }").0, NOT_CALLABLE);
        assert_eq!(fail("fn f() { let a = 1; a(); }").0, NOT_CALLABLE);
        assert_eq!(fail("const a = 1; var<private> v: a;").0, NOT_A_TYPE);
        assert_eq!(fail("fn g() {} var<private> v: g;").0, NOT_A_TYPE);
        assert_eq!(fail("fn f() { let a = 1; var b: a; }").0, NOT_A_TYPE);
        assert_eq!(fail("var<private> v: max;").0, NOT_A_TYPE);
        assert!(
            run("struct S { a: f32 } alias A = S; fn f() { let s = S(1.0); let t = A(1.0); }")
                .is_ok()
        );
    }

    #[test]
    fn loop_and_for_scopes() {
        assert!(
            run("fn f() { loop { let a = 1; continuing { let b = a; break if b == 1; } } }")
                .is_ok()
        );
        assert!(run("fn f() { for (var i = 0; i < 4; i++) { let a = i; } }").is_ok());
        assert_eq!(
            fail("fn f() { for (var i = 0; i < 4; i++) {} let a = i; }").0,
            UNKNOWN_IDENT
        );
        assert_eq!(
            fail("fn f() { { let a = 1; } let b = a; }").0,
            UNKNOWN_IDENT
        );
        assert!(run("fn f() { _ = 1; switch 1 { case 1: { let a = 1; } default: {} } }").is_ok());
    }

    #[test]
    fn mismatched_source_is_an_error_not_a_panic() {
        let unit = parse_source("const long_name_here = 1; const b = long_name_here;").unwrap();
        let error = resolve(&unit, "x").unwrap_err();
        assert_eq!(error.message(), OUTSIDE_SOURCE);
        assert!(error.to_diagnostic("x").location.is_none());
    }

    #[test]
    fn messages_are_short_and_carry_no_spelling() {
        let source = "const a = zzq;";
        let error = run(source).unwrap_err();
        let diagnostic = error.to_diagnostic(source);
        assert!(diagnostic.location.is_some());
        assert!(!diagnostic.message.contains("zzq"));
        assert!(!format!("{error:?}").contains("zzq"));
        for message in [
            DUPLICATE_MODULE,
            DUPLICATE_LOCAL,
            DUPLICATE_MEMBER,
            UNKNOWN_IDENT,
            UNKNOWN_TYPE,
            UNKNOWN_FUNCTION,
            NOT_A_TYPE,
            NOT_CALLABLE,
            ENUMERANT_SHADOWED,
            DECLARATION_CYCLE,
            FUNCTION_RECURSION,
            REFERENCE_TOO_DEEP,
            OUTSIDE_SOURCE,
            TOO_MANY,
        ] {
            assert!(message.len() <= 128);
        }
    }

    #[test]
    fn parameters_are_locals_of_their_function() {
        let (unit, res) = run("fn f(a: i32) -> i32 { return a; }").unwrap();
        let Declaration::Function(f) = &unit.declarations[0] else {
            panic!()
        };
        let index = res.declared_local(&f.parameters[0].name).unwrap();
        assert_eq!(res.local(index).unwrap().kind(), LocalKind::Parameter);
        let (unit, res) = run("fn f() { var a = 1; const b = 2; }").unwrap();
        let Declaration::Function(f) = &unit.declarations[0] else {
            panic!()
        };
        let StatementKind::Variable(v) = &f.body.statements[0].kind else {
            panic!()
        };
        let StatementKind::Const(c) = &f.body.statements[1].kind else {
            panic!()
        };
        let kinds = [v.name.clone(), c.name.clone()]
            .map(|n| res.local(res.declared_local(&n).unwrap()).unwrap().kind());
        assert_eq!(kinds, [LocalKind::Var, LocalKind::Const]);
    }
}
