//! 翻訳単位の構文木（TASK-1617）。
//!
//! 名前・式・型・ブロックはソース上の範囲を持ち、綴りは `text(source)` で引く。
//! 式と型のテンプレート引数は木にする。ブロックは中の文を [`Statement`] の列として持つ。
//! 括弧のない鎖（二項演算・前置・後置）は 1 つのノードの `Vec` に並べ、木の深さを式の長さに比例させない。

use super::lexer::NumberKind;
use super::span::Span;

/// 範囲の綴りを引く。範囲がソースの外か文字の途中なら `None`。
fn text_of(span: Span, source: &str) -> Option<&str> {
    let start = usize::try_from(span.offset).ok()?;
    let end = usize::try_from(span.end()?).ok()?;
    source.get(start..end)
}

/// 識別子。
///
/// 外から構造体式では作れない。
///
/// ```compile_fail,E0639
/// use fandhe_silicon_core::wgsl::ast::Ident;
/// use fandhe_silicon_core::wgsl::span::Span;
/// let _ = Ident { span: Span::new(0, 1) };
/// ```
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct Ident {
    /// 識別子の範囲。
    pub span: Span,
}

impl Ident {
    /// 綴り。範囲がソースの外か文字の途中なら `None`。
    pub fn text<'a>(&self, source: &'a str) -> Option<&'a str> {
        text_of(self.span, source)
    }
}

/// 式。範囲と、式の種類ごとの木を持つ。
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct Expression {
    /// 式の木。
    pub kind: ExpressionKind,
    /// 式の範囲。
    pub span: Span,
}

impl Expression {
    /// 綴り。範囲がソースの外か文字の途中なら `None`。
    pub fn text<'a>(&self, source: &'a str) -> Option<&'a str> {
        text_of(self.span, source)
    }
}

/// 式の種類。
///
/// ```
/// use fandhe_silicon_core::wgsl::ast::{Declaration, ExpressionKind};
/// use fandhe_silicon_core::wgsl::parser::parse;
/// let unit = parse("const a = 1 + 2;").unwrap();
/// let Declaration::Const(c) = &unit.declarations[0] else { panic!() };
/// assert!(matches!(c.initializer.kind, ExpressionKind::Binary(_)));
/// ```
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum ExpressionKind {
    /// リテラル。
    Literal(Literal),
    /// テンプレート引数を持ちうる識別子。
    Identifier(TemplateElaboratedIdent),
    /// 呼び出し。
    Call(CallExpression),
    /// 括弧で包んだ式。
    Paren(Box<Expression>),
    /// 前置の演算子つきの式。
    Unary(UnaryExpression),
    /// 添字・メンバーの並びが続く式。
    Postfix(PostfixExpression),
    /// 二項演算の鎖。
    Binary(BinaryExpression),
}

/// リテラル。値は評価しない。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum Literal {
    /// `true` か `false`。
    Bool(bool),
    /// 数値（種類だけ。値は綴りで引く）。
    Number(NumberKind),
}

/// 識別子と任意のテンプレート引数。
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct TemplateElaboratedIdent {
    /// 名前。
    pub name: Ident,
    /// テンプレート引数。
    pub template_list: Option<TemplateList>,
    /// 名前からテンプレート引数の終わりまでの範囲。
    pub span: Span,
}

/// 呼び出し。呼ぶ先は識別子だけ。
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct CallExpression {
    /// 呼ぶ先。
    pub callee: TemplateElaboratedIdent,
    /// 引数。
    pub arguments: Vec<Expression>,
    /// 呼ぶ先の先頭から `)` までの範囲。
    pub span: Span,
}

/// 前置の演算子。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum UnaryOperator {
    /// `-`
    Negation,
    /// `!`
    LogicalNot,
    /// `~`
    Complement,
    /// `*`
    Indirection,
    /// `&`
    AddressOf,
}

/// 前置の演算子 1 つとその範囲。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub struct UnaryOperation {
    /// 演算子。
    pub operator: UnaryOperator,
    /// 演算子の範囲。
    pub operator_span: Span,
}

/// 前置の演算子の並びと被演算子。
///
/// 式の範囲は包む `Expression` が持つ。この型と `PostfixExpression`・`BinaryExpression` は範囲を持たず、
/// 演算子の字句の範囲（`operator_span`）だけを持つ。
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct UnaryExpression {
    /// ソースの順の演算子（1 個以上）。最後のものが被演算子に先に掛かる。
    pub operators: Vec<UnaryOperation>,
    /// 被演算子。
    pub operand: Box<Expression>,
}

/// 添字かメンバーの指定。
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum Accessor {
    /// `[式]`。
    Index {
        /// 添字の式。
        index: Expression,
        /// `[` から `]` までの範囲。
        span: Span,
    },
    /// `.名前`。
    Member(Ident),
}

/// 添字・メンバーの並びが続く式。
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct PostfixExpression {
    /// 土台の式。
    pub base: Box<Expression>,
    /// ソースの順の指定（1 個以上）。
    pub accessors: Vec<Accessor>,
}

/// 二項演算子。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum BinaryOperator {
    /// `||`
    ShortCircuitOr,
    /// `&&`
    ShortCircuitAnd,
    /// `|`
    Or,
    /// `&`
    And,
    /// `^`
    Xor,
    /// `==`
    Equal,
    /// `!=`
    NotEqual,
    /// `<`
    LessThan,
    /// `<=`
    LessThanEqual,
    /// `>`
    GreaterThan,
    /// `>=`
    GreaterThanEqual,
    /// `<<`
    ShiftLeft,
    /// `>>`
    ShiftRight,
    /// `+`
    Add,
    /// `-`
    Subtract,
    /// `*`
    Multiply,
    /// `/`
    Divide,
    /// `%`
    Modulo,
}

/// 二項演算の右側の 1 項。
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct BinaryOperand {
    /// 演算子。
    pub operator: BinaryOperator,
    /// 演算子の範囲。
    pub operator_span: Span,
    /// 右の被演算子。
    pub operand: Expression,
}

/// 同じ段の二項演算の鎖。意味は左結合（`((first op1 e1) op2 e2) …`）。
///
/// 比較と shift の鎖は右の項が 1 つだけ。
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct BinaryExpression {
    /// 最初の被演算子。
    pub first: Box<Expression>,
    /// 演算子と右の項の並び（1 個以上）。
    pub rest: Vec<BinaryOperand>,
}

/// テンプレート引数の並び（`<` から `>` まで）。
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct TemplateList {
    /// 引数。
    pub arguments: Vec<Expression>,
    /// `<` から `>` までの範囲。
    pub span: Span,
}

/// 型の指定（名前と任意のテンプレート引数）。
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct TypeSpecifier {
    /// 型の名前。
    pub name: Ident,
    /// テンプレート引数。
    pub template_list: Option<TemplateList>,
    /// 型全体の範囲。
    pub span: Span,
}

impl TypeSpecifier {
    /// 型全体の綴り。範囲がソースの外か文字の途中なら `None`。
    pub fn text<'a>(&self, source: &'a str) -> Option<&'a str> {
        text_of(self.span, source)
    }
}

/// 属性（`@` に続く名前と任意の引数）。意味は検査しない。
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct Attribute {
    /// 属性の名前。
    pub name: Ident,
    /// 引数。括弧が無ければ `None`、`()` なら空の列。
    pub arguments: Option<Vec<Expression>>,
    /// `@` から終わりまでの範囲。
    pub span: Span,
}

/// 識別子の並び（`enable`・`requires` の拡張名）。
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct ExtensionList {
    /// 名前の並び。
    pub names: Vec<Ident>,
    /// 指示全体の範囲（キーワードから `;` まで）。
    pub span: Span,
}

/// `diagnostic` の指示。
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct DiagnosticControl {
    /// 重大度の名前。
    pub severity: Ident,
    /// 規則の名前。
    pub rule: Ident,
    /// `.` に続く規則の 2 つ目の名前。
    pub rule_member: Option<Ident>,
    /// 指示全体の範囲（キーワードから `;` まで）。
    pub span: Span,
}

/// 翻訳単位の先頭に並ぶ指示。
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum Directive {
    /// `enable`。
    Enable(ExtensionList),
    /// `requires`。
    Requires(ExtensionList),
    /// `diagnostic`。
    Diagnostic(DiagnosticControl),
}

/// `var` の宣言。
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct VariableDecl {
    /// 属性。
    pub attributes: Vec<Attribute>,
    /// `var<...>` のテンプレート引数。
    pub template_list: Option<TemplateList>,
    /// 名前。
    pub name: Ident,
    /// 型。
    pub ty: Option<TypeSpecifier>,
    /// 初期値。
    pub initializer: Option<Expression>,
    /// 宣言全体の範囲。
    pub span: Span,
}

/// `override` の宣言。
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct OverrideDecl {
    /// 属性。
    pub attributes: Vec<Attribute>,
    /// 名前。
    pub name: Ident,
    /// 型。
    pub ty: Option<TypeSpecifier>,
    /// 初期値。
    pub initializer: Option<Expression>,
    /// 宣言全体の範囲。
    pub span: Span,
}

/// `const` の宣言。
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct ConstDecl {
    /// 名前。
    pub name: Ident,
    /// 型。
    pub ty: Option<TypeSpecifier>,
    /// 初期値。
    pub initializer: Expression,
    /// 宣言全体の範囲。
    pub span: Span,
}

/// `alias` の宣言。
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct AliasDecl {
    /// 名前。
    pub name: Ident,
    /// 別名の先の型。
    pub ty: TypeSpecifier,
    /// 宣言全体の範囲。
    pub span: Span,
}

/// `struct` のメンバー。
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct StructMember {
    /// 属性。
    pub attributes: Vec<Attribute>,
    /// 名前。
    pub name: Ident,
    /// 型。
    pub ty: TypeSpecifier,
    /// メンバー全体の範囲。
    pub span: Span,
}

/// `struct` の宣言。
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct StructDecl {
    /// 名前。
    pub name: Ident,
    /// メンバー（1 個以上）。
    pub members: Vec<StructMember>,
    /// 宣言全体の範囲。
    pub span: Span,
}

/// 関数の仮引数。
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct Parameter {
    /// 属性。
    pub attributes: Vec<Attribute>,
    /// 名前。
    pub name: Ident,
    /// 型。
    pub ty: TypeSpecifier,
    /// 仮引数全体の範囲。
    pub span: Span,
}

/// 関数の戻り値の型。
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct ReturnType {
    /// 属性。
    pub attributes: Vec<Attribute>,
    /// 型。
    pub ty: TypeSpecifier,
    /// `->` の後から型の終わりまでの範囲。
    pub span: Span,
}

/// `{` から対応する `}` までの範囲と、中の文。
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct Block {
    /// ブロックの前に置いた属性。
    pub attributes: Vec<Attribute>,
    /// 中の文（空の `;` は含まない）。
    pub statements: Vec<Statement>,
    /// `{` から `}` までの範囲。
    pub span: Span,
}

impl Block {
    /// 綴り（`{` と `}` を含む）。範囲がソースの外か文字の途中なら `None`。
    pub fn text<'a>(&self, source: &'a str) -> Option<&'a str> {
        text_of(self.span, source)
    }
}

/// 文。範囲と種類を持つ。
///
/// ```
/// use fandhe_silicon_core::wgsl::ast::{Declaration, StatementKind};
/// use fandhe_silicon_core::wgsl::parse_source;
/// let unit = parse_source("fn f() { x += 1; return; }").unwrap();
/// let Declaration::Function(f) = &unit.declarations[0] else { panic!() };
/// assert!(matches!(f.body.statements[0].kind, StatementKind::Assignment(_)));
/// assert!(matches!(f.body.statements[1].kind, StatementKind::Return(None)));
/// ```
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct Statement {
    /// 文の種類。
    pub kind: StatementKind,
    /// 先頭の字句から末尾の字句までの範囲。
    pub span: Span,
}

/// 文の種類。
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum StatementKind {
    /// 複文。
    Block(Block),
    /// `return`。
    Return(Option<Expression>),
    /// `if`。
    If(Box<IfStatement>),
    /// `switch`。
    Switch(Box<SwitchStatement>),
    /// `loop`。
    Loop(Box<LoopStatement>),
    /// `for`。
    For(Box<ForStatement>),
    /// `while`。
    While(Box<WhileStatement>),
    /// 呼び出し文。
    Call(CallExpression),
    /// `let`。
    Let(LetDecl),
    /// `var`。
    Variable(VariableDecl),
    /// `const`。
    Const(ConstDecl),
    /// `const_assert`。
    ConstAssert(ConstAssertDecl),
    /// 代入・複合代入・`_ = e`。
    Assignment(AssignmentStatement),
    /// `x++`。
    Increment(Expression),
    /// `x--`。
    Decrement(Expression),
    /// `break`。
    Break,
    /// `continue`。
    Continue,
    /// `discard`。
    Discard,
}

/// `let` の宣言。
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct LetDecl {
    /// 名前。
    pub name: Ident,
    /// 型。
    pub ty: Option<TypeSpecifier>,
    /// 初期値。
    pub initializer: Expression,
    /// 宣言全体の範囲。
    pub span: Span,
}

/// 代入演算子。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum AssignmentOperator {
    /// `=`
    Assign,
    /// `+=`
    Add,
    /// `-=`
    Subtract,
    /// `*=`
    Multiply,
    /// `/=`
    Divide,
    /// `%=`
    Modulo,
    /// `&=`
    And,
    /// `|=`
    Or,
    /// `^=`
    Xor,
    /// `<<=`
    ShiftLeft,
    /// `>>=`
    ShiftRight,
}

/// 代入。
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct AssignmentStatement {
    /// 左辺。`_ = e` のときは `None`。
    pub target: Option<Expression>,
    /// 演算子。
    pub operator: AssignmentOperator,
    /// 演算子の範囲。
    pub operator_span: Span,
    /// 右辺。
    pub value: Expression,
}

/// `else if` の節。
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct ElseIfClause {
    /// 条件。
    pub condition: Expression,
    /// 本体。
    pub body: Block,
    /// `else` から本体の終わりまでの範囲。
    pub span: Span,
}

/// `if` 文。`else if` は鎖の長さに依らず `Vec` に並べる。
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct IfStatement {
    /// `if` の前に置いた属性。
    pub attributes: Vec<Attribute>,
    /// 条件。
    pub condition: Expression,
    /// 本体。
    pub body: Block,
    /// `else if` の節。
    pub else_ifs: Vec<ElseIfClause>,
    /// 最後の `else` の本体。
    pub otherwise: Option<Block>,
    /// 範囲。
    pub span: Span,
}

/// `case` の選択子。
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum CaseSelector {
    /// `default`（範囲）。
    Default(Span),
    /// 式。
    Expression(Expression),
}

/// `switch` の節。`default:` は選択子が `Default` だけの節。
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct SwitchClause {
    /// 選択子。
    pub selectors: Vec<CaseSelector>,
    /// 本体。
    pub body: Block,
    /// 範囲。
    pub span: Span,
}

/// `switch` 文。
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct SwitchStatement {
    /// `switch` の前に置いた属性。
    pub attributes: Vec<Attribute>,
    /// 判定する式。
    pub selector: Expression,
    /// `{` の前に置いた属性。
    pub body_attributes: Vec<Attribute>,
    /// 節。
    pub clauses: Vec<SwitchClause>,
    /// 範囲。
    pub span: Span,
}

/// `continuing` の節。
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct ContinuingStatement {
    /// 本体（`break if` を含まない）。
    pub body: Block,
    /// 末尾の `break if` の条件。
    pub break_if: Option<Expression>,
    /// 範囲。
    pub span: Span,
}

/// `loop` 文。
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct LoopStatement {
    /// `loop` の前に置いた属性。
    pub attributes: Vec<Attribute>,
    /// 本体（`continuing` を含まない）。
    pub body: Block,
    /// `continuing` の節。
    pub continuing: Option<Box<ContinuingStatement>>,
    /// 範囲。
    pub span: Span,
}

/// `for` 文。
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct ForStatement {
    /// `for` の前に置いた属性。
    pub attributes: Vec<Attribute>,
    /// 初期化。
    pub initializer: Option<Box<Statement>>,
    /// 条件。
    pub condition: Option<Expression>,
    /// 更新。
    pub update: Option<Box<Statement>>,
    /// 本体。
    pub body: Block,
    /// 範囲。
    pub span: Span,
}

/// `while` 文。
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct WhileStatement {
    /// `while` の前に置いた属性。
    pub attributes: Vec<Attribute>,
    /// 条件。
    pub condition: Expression,
    /// 本体。
    pub body: Block,
    /// 範囲。
    pub span: Span,
}

/// `fn` の宣言。
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct FunctionDecl {
    /// 属性。
    pub attributes: Vec<Attribute>,
    /// 名前。
    pub name: Ident,
    /// 仮引数。
    pub parameters: Vec<Parameter>,
    /// 戻り値の型。
    pub return_type: Option<ReturnType>,
    /// 本体。
    pub body: Block,
    /// 宣言全体の範囲。
    pub span: Span,
}

/// `const_assert` の宣言。
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct ConstAssertDecl {
    /// 式。
    pub expression: Expression,
    /// 宣言全体の範囲。
    pub span: Span,
}

/// 翻訳単位の宣言。
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum Declaration {
    /// `var`。
    Variable(VariableDecl),
    /// `override`。
    Override(OverrideDecl),
    /// `const`。
    Const(ConstDecl),
    /// `alias`。
    Alias(AliasDecl),
    /// `struct`。
    Struct(StructDecl),
    /// `fn`。
    Function(FunctionDecl),
    /// `const_assert`。
    ConstAssert(ConstAssertDecl),
}

/// 翻訳単位（指示の並びと宣言の並び。空の `;` は持たない）。
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct TranslationUnit {
    /// 先頭の指示。
    pub directives: Vec<Directive>,
    /// 宣言。
    pub declarations: Vec<Declaration>,
}
