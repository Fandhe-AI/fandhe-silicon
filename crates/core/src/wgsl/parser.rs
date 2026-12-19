//! 指示・属性・宣言・型・式の構文の解析（TASK-1617）。
//!
//! [`parse`] は [`tokenize`] の結果から空白とコメントを外した列を読み、翻訳単位を作る。
//! 式は演算子の優先順位どおりの木にする。括弧のない鎖はループで読み、1 つのノードに並べる。
//! 再帰は `(`・`[`・テンプレート引数・`{` に入るときだけで、深さは [`MAX_NESTING_DEPTH`] で抑える。
//! 関数の本体は文の列にする。最初の誤りで止まり、文言は入力の断片を含まない固定の句。

use super::ast::{
    Accessor, AliasDecl, AssignmentOperator, AssignmentStatement, Attribute, BinaryExpression,
    BinaryOperand, BinaryOperator, Block, CallExpression, CaseSelector, ConstAssertDecl, ConstDecl,
    ContinuingStatement, Declaration, DiagnosticControl, Directive, ElseIfClause, Expression,
    ExpressionKind, ExtensionList, ForStatement, FunctionDecl, Ident, IfStatement, LetDecl,
    Literal, LoopStatement, OverrideDecl, Parameter, PostfixExpression, ReturnType, Statement,
    StatementKind, StructDecl, StructMember, SwitchClause, SwitchStatement,
    TemplateElaboratedIdent, TemplateList, TranslationUnit, TypeSpecifier, UnaryExpression,
    UnaryOperation, UnaryOperator, VariableDecl, WhileStatement,
};
use super::error::SyntaxError;
use super::lexer::{Symbol, Token, TokenKind, tokenize};
use super::span::Span;

/// 括弧・添字・テンプレート引数・ブロックの入れ子の深さの上限。超えると `nesting too deep`。
pub const MAX_NESTING_DEPTH: usize = 128;

type ForHeader = (
    Option<Box<Statement>>,
    Option<Expression>,
    Option<Box<Statement>>,
);

type ElseClauses = (Vec<ElseIfClause>, Option<Block>);

type PResult<T> = Result<T, SyntaxError>;

/// WGSL のソースから翻訳単位を作る。
///
/// 純粋関数で、最初の誤りで `Err` を返す。
///
/// ```
/// use fandhe_silicon_core::wgsl::parser::parse;
/// let src = "enable f16;\n@compute @workgroup_size(8) fn main() {}";
/// let unit = parse(src).unwrap();
/// assert_eq!((unit.directives.len(), unit.declarations.len()), (1, 1));
/// let err = parse("const a = 1").unwrap_err();
/// assert_eq!(err.message(), "expected ';'");
/// ```
pub fn parse(source: &str) -> Result<TranslationUnit, SyntaxError> {
    let tokens: Vec<Token> = tokenize(source)?
        .into_iter()
        .filter(|t| !t.is_trivia())
        .collect();
    Parser {
        source,
        tokens,
        pos: 0,
        depth: 0,
    }
    .translation_unit()
}

/// `?` の代わりに `match` で誤りを返す。debug のビルドでは `?` が `ControlFlow` の一時値の分だけ枠を余分に使うので、
/// 入れ子の式・文の再帰の道の上の関数（スタックの余裕を測る試験 `wgsl_stack_depth` が見ている）だけで使う。
macro_rules! bubble {
    ($result:expr) => {
        match $result {
            Ok(value) => value,
            Err(error) => return Err(error),
        }
    };
}

/// 前置の演算子の字句ならその演算子。`Parser::unary` が使う。
fn unary_operator_of(token: Token) -> Option<UnaryOperator> {
    match token.kind {
        TokenKind::Symbol(Symbol::Minus) => Some(UnaryOperator::Negation),
        TokenKind::Symbol(Symbol::Bang) => Some(UnaryOperator::LogicalNot),
        TokenKind::Symbol(Symbol::Tilde) => Some(UnaryOperator::Complement),
        TokenKind::Symbol(Symbol::Star) => Some(UnaryOperator::Indirection),
        TokenKind::Symbol(Symbol::And) => Some(UnaryOperator::AddressOf),
        _ => None,
    }
}

/// 鎖で使う二項演算子に当たる字句の種類。
fn symbol_of(operator: BinaryOperator) -> Option<TokenKind> {
    let symbol = match operator {
        BinaryOperator::And => Symbol::And,
        BinaryOperator::Or => Symbol::Or,
        BinaryOperator::Xor => Symbol::Xor,
        BinaryOperator::ShortCircuitOr => Symbol::OrOr,
        BinaryOperator::ShortCircuitAnd => Symbol::AndAnd,
        _ => return None,
    };
    Some(TokenKind::Symbol(symbol))
}

struct Parser<'a> {
    source: &'a str,
    tokens: Vec<Token>,
    pos: usize,
    /// 開いている `(`・`[`・テンプレート引数・`{` の数。
    depth: usize,
}

impl<'a> Parser<'a> {
    fn peek(&self) -> Option<Token> {
        self.tokens.get(self.pos).copied()
    }

    fn peek_symbol(&self) -> Option<Symbol> {
        match self.peek()?.kind {
            TokenKind::Symbol(s) => Some(s),
            _ => None,
        }
    }

    fn at_symbol(&self, symbol: Symbol) -> bool {
        self.peek_symbol() == Some(symbol)
    }

    /// 次の字句が識別子ならその綴り。
    fn peek_word(&self) -> Option<&'a str> {
        let token = self.peek()?;
        if token.kind == TokenKind::Identifier {
            token.text(self.source)
        } else {
            None
        }
    }

    fn advance(&mut self) {
        self.pos = self.pos.saturating_add(1);
    }

    /// 次の字句（無ければソースの終わり）の範囲での誤り。
    fn error_here(&self, message: &'static str) -> SyntaxError {
        let span = match self.peek() {
            Some(t) => t.span,
            None => Span::end_of_source(self.source).unwrap_or_else(|| Span::new(0, 0)),
        };
        SyntaxError::new(message, span)
    }

    fn expect_symbol(&mut self, symbol: Symbol, message: &'static str) -> PResult<Token> {
        match self.peek() {
            Some(t) if t.kind == TokenKind::Symbol(symbol) => {
                self.advance();
                Ok(t)
            }
            _ => Err(self.error_here(message)),
        }
    }

    fn expect_ident(&mut self) -> PResult<Ident> {
        match self.peek() {
            Some(t) if t.kind == TokenKind::Identifier => {
                self.advance();
                Ok(Ident { span: t.span })
            }
            _ => Err(self.error_here("expected identifier")),
        }
    }

    fn expect_word(&mut self, word: &str) -> PResult<Token> {
        match self.peek() {
            Some(t) if self.peek_word() == Some(word) => {
                self.advance();
                Ok(t)
            }
            _ => Err(self.error_here("unexpected token")),
        }
    }

    /// `start` から直前に読んだ字句の終わりまでの範囲。
    fn span_from(&self, start: u32) -> Span {
        let end = self
            .pos
            .checked_sub(1)
            .and_then(|i| self.tokens.get(i))
            .and_then(|t| t.span.end())
            .unwrap_or(start);
        Span::new(start, end.saturating_sub(start))
    }

    fn translation_unit(mut self) -> PResult<TranslationUnit> {
        let mut directives = Vec::new();
        while let Some(word) = self.peek_word() {
            match word {
                "enable" | "requires" | "diagnostic" => directives.push(self.directive(word)?),
                _ => break,
            }
        }
        let mut declarations = Vec::new();
        while let Some(token) = self.peek() {
            if token.kind == TokenKind::Symbol(Symbol::Semicolon) {
                self.advance();
                continue;
            }
            if matches!(self.peek_word(), Some("enable" | "requires" | "diagnostic")) {
                return Err(self.error_here("directive after declaration"));
            }
            declarations.push(self.declaration()?);
        }
        Ok(TranslationUnit {
            directives,
            declarations,
        })
    }

    fn directive(&mut self, word: &str) -> PResult<Directive> {
        let keyword = self.expect_word(word)?;
        let start = keyword.span.offset;
        if word == "diagnostic" {
            self.expect_symbol(Symbol::ParenLeft, "expected '('")?;
            let severity = self.expect_ident()?;
            self.expect_symbol(Symbol::Comma, "expected ','")?;
            let rule = self.expect_ident()?;
            let rule_member = if self.at_symbol(Symbol::Period) {
                self.advance();
                Some(self.expect_ident()?)
            } else {
                None
            };
            if self.at_symbol(Symbol::Comma) {
                self.advance();
            }
            self.expect_symbol(Symbol::ParenRight, "expected ')'")?;
            self.expect_symbol(Symbol::Semicolon, "expected ';'")?;
            return Ok(Directive::Diagnostic(DiagnosticControl {
                severity,
                rule,
                rule_member,
                span: self.span_from(start),
            }));
        }
        let mut names = vec![self.expect_ident()?];
        loop {
            if self.at_symbol(Symbol::Comma) {
                self.advance();
                if self.at_symbol(Symbol::Semicolon) {
                    break;
                }
                names.push(self.expect_ident()?);
            } else {
                break;
            }
        }
        self.expect_symbol(Symbol::Semicolon, "expected ';'")?;
        let list = ExtensionList {
            names,
            span: self.span_from(start),
        };
        Ok(if word == "enable" {
            Directive::Enable(list)
        } else {
            Directive::Requires(list)
        })
    }

    fn attributes(&mut self) -> PResult<Vec<Attribute>> {
        let mut out = Vec::new();
        while let Some(at) = self
            .peek()
            .filter(|t| t.kind == TokenKind::Symbol(Symbol::At))
        {
            self.advance();
            let name = self.expect_ident()?;
            let arguments = if self.at_symbol(Symbol::ParenLeft) {
                self.advance();
                let mut args = Vec::new();
                while !self.at_symbol(Symbol::ParenRight) {
                    args.push(self.expression()?);
                    if self.at_symbol(Symbol::Comma) {
                        self.advance();
                    } else {
                        break;
                    }
                }
                self.expect_symbol(Symbol::ParenRight, "expected ')'")?;
                Some(args)
            } else {
                None
            };
            out.push(Attribute {
                name,
                arguments,
                span: self.span_from(at.span.offset),
            });
        }
        Ok(out)
    }

    /// 開きの字句 `open` に入る前に深さを照らし、入ったら 1 つ増やす。
    fn enter(&mut self, open: Token) -> PResult<()> {
        if self.depth >= MAX_NESTING_DEPTH {
            return Err(SyntaxError::new("nesting too deep", open.span));
        }
        self.depth = self.depth.saturating_add(1);
        Ok(())
    }

    fn leave(&mut self) {
        self.depth = self.depth.saturating_sub(1);
    }

    /// 次の字句の先頭の offset（無ければ 0。式の先頭が無い誤りは `primary` が返す）。
    fn next_offset(&self) -> u32 {
        self.peek().map_or(0, |t| t.span.offset)
    }

    fn binary(&self, start: u32, first: Expression, rest: Vec<BinaryOperand>) -> Expression {
        if rest.is_empty() {
            return first;
        }
        Expression {
            kind: ExpressionKind::Binary(BinaryExpression {
                first: Box::new(first),
                rest,
            }),
            span: self.span_from(start),
        }
    }

    /// 式。bitwise の鎖・`||`/`&&` の鎖・比較のいずれか 1 つの形を読む。
    /// 入れ子の式は必ずここを通る再帰なので、枠を小さく保つため先頭の単項式だけを読み、続きは `expression_after` へ渡す。
    fn expression(&mut self) -> PResult<Expression> {
        let start = self.next_offset();
        let first = bubble!(self.unary());
        self.expression_after(start, first)
    }

    /// 先頭の単項式 `first` の後ろを読む。`expression` から呼ばれる。
    /// 再帰の道の上にあるので、鎖を読む loop は `bitwise_chain` に出して枠を重ねない。
    #[inline(never)]
    fn expression_after(&mut self, start: u32, first: Expression) -> PResult<Expression> {
        let bitwise = match self.peek_symbol() {
            Some(Symbol::And) => Some(BinaryOperator::And),
            Some(Symbol::Or) => Some(BinaryOperator::Or),
            Some(Symbol::Xor) => Some(BinaryOperator::Xor),
            _ => None,
        };
        if let Some(operator) = bitwise {
            return self.bitwise_chain(start, first, operator);
        }
        let shift = bubble!(self.shift_from(start, first));
        self.comparison_from(start, shift)
    }

    /// shift・加減算の式 `shift` の後ろの比較と `||`/`&&` の鎖を読む。`expression_after` から呼ばれる。
    #[inline(never)]
    fn comparison_from(&mut self, start: u32, shift: Expression) -> PResult<Expression> {
        let relational = bubble!(self.relational_from(start, shift));
        self.logical_from(start, relational)
    }

    /// 同じ bitwise 演算子（`&`・`|`・`^`）の鎖。`expression_after` から呼ばれる。
    #[inline(never)]
    fn bitwise_chain(
        &mut self,
        start: u32,
        first: Expression,
        operator: BinaryOperator,
    ) -> PResult<Expression> {
        let mut rest = Vec::new();
        while let Some(token) = self.peek().filter(|t| Some(t.kind) == symbol_of(operator)) {
            self.advance();
            let operand = self.unary()?;
            rest.push(BinaryOperand {
                operator,
                operator_span: token.span,
                operand,
            });
        }
        Ok(self.binary(start, first, rest))
    }

    /// `||` か `&&` の同じ演算子の鎖。
    fn logical_from(&mut self, start: u32, first: Expression) -> PResult<Expression> {
        let operator = match self.peek_symbol() {
            Some(Symbol::OrOr) => BinaryOperator::ShortCircuitOr,
            Some(Symbol::AndAnd) => BinaryOperator::ShortCircuitAnd,
            _ => return Ok(first),
        };
        let mut rest = Vec::new();
        while let Some(token) = self.peek().filter(|t| Some(t.kind) == symbol_of(operator)) {
            self.advance();
            let operand_start = self.next_offset();
            let shift = self.shift_expression()?;
            let operand = self.relational_from(operand_start, shift)?;
            rest.push(BinaryOperand {
                operator,
                operator_span: token.span,
                operand,
            });
        }
        Ok(self.binary(start, first, rest))
    }

    /// 比較演算子 1 回まで。
    fn relational_from(&mut self, start: u32, left: Expression) -> PResult<Expression> {
        let operator = match self.peek_symbol() {
            Some(Symbol::EqualEqual) => BinaryOperator::Equal,
            Some(Symbol::NotEqual) => BinaryOperator::NotEqual,
            Some(Symbol::LessThan) => BinaryOperator::LessThan,
            Some(Symbol::LessThanEqual) => BinaryOperator::LessThanEqual,
            Some(Symbol::GreaterThan) => BinaryOperator::GreaterThan,
            Some(Symbol::GreaterThanEqual) => BinaryOperator::GreaterThanEqual,
            _ => return Ok(left),
        };
        let Some(token) = self.peek() else {
            return Ok(left);
        };
        self.advance();
        let operand = self.shift_expression()?;
        let rest = vec![BinaryOperand {
            operator,
            operator_span: token.span,
            operand,
        }];
        Ok(self.binary(start, left, rest))
    }

    fn shift_expression(&mut self) -> PResult<Expression> {
        let start = self.next_offset();
        let first = self.unary()?;
        self.shift_from(start, first)
    }

    /// `<<`・`>>` 1 回、なければ加減算の鎖。
    /// WGSL の文法は shift の両辺を単項式に限る（`a + b << c` は括弧が要り、拒否が正しい）。
    /// 再帰の道の上にあるので、2 つの形は別の関数へ出し、ここには分岐だけを置く。
    fn shift_from(&mut self, start: u32, first: Expression) -> PResult<Expression> {
        let operator = match self.peek_symbol() {
            Some(Symbol::ShiftLeft) => Some(BinaryOperator::ShiftLeft),
            Some(Symbol::ShiftRight) => Some(BinaryOperator::ShiftRight),
            _ => None,
        };
        if let (Some(operator), Some(token)) = (operator, self.peek()) {
            return self.shift_operation(start, first, operator, token);
        }
        self.additive_from(start, first)
    }

    /// `<<`・`>>` 1 回の形。`shift_from` から呼ばれる。
    #[inline(never)]
    fn shift_operation(
        &mut self,
        start: u32,
        first: Expression,
        operator: BinaryOperator,
        token: Token,
    ) -> PResult<Expression> {
        self.advance();
        let operand = bubble!(self.unary());
        let rest = vec![BinaryOperand {
            operator,
            operator_span: token.span,
            operand,
        }];
        Ok(self.binary(start, first, rest))
    }

    /// 加減算の鎖。`shift_from` から呼ばれる。
    /// 右の項の読みと `rest` への追加は `additive_step` に出し、再帰の道の上のこの枠を小さく保つ。
    #[inline(never)]
    fn additive_from(&mut self, start: u32, first: Expression) -> PResult<Expression> {
        let mut term = bubble!(self.multiplicative_from(start, first));
        let mut rest = Vec::new();
        while bubble!(self.additive_step(&mut rest)) {}
        if !rest.is_empty() {
            term = self.binary(start, term, rest);
        }
        Ok(term)
    }

    /// 次が `+`・`-` ならその右の項（単項式と、続く乗除の鎖）を読んで `rest` へ足し、`true` を返す。
    /// どちらでもなければ何も読まず `false`。`additive_from` から呼ばれる。
    #[inline(never)]
    fn additive_step(&mut self, rest: &mut Vec<BinaryOperand>) -> PResult<bool> {
        let operator = match self.peek_symbol() {
            Some(Symbol::Plus) => BinaryOperator::Add,
            Some(Symbol::Minus) => BinaryOperator::Subtract,
            _ => return Ok(false),
        };
        let Some(token) = self.peek() else {
            return Ok(false);
        };
        self.advance();
        let operand_start = self.next_offset();
        let unary = bubble!(self.unary());
        let operand = bubble!(self.multiplicative_from(operand_start, unary));
        rest.push(BinaryOperand {
            operator,
            operator_span: token.span,
            operand,
        });
        Ok(true)
    }

    /// `*`・`/`・`%` の鎖。
    fn multiplicative_from(&mut self, start: u32, first: Expression) -> PResult<Expression> {
        let mut rest = Vec::new();
        loop {
            let operator = match self.peek_symbol() {
                Some(Symbol::Star) => BinaryOperator::Multiply,
                Some(Symbol::ForwardSlash) => BinaryOperator::Divide,
                Some(Symbol::Modulo) => BinaryOperator::Modulo,
                _ => break,
            };
            let Some(token) = self.peek() else { break };
            self.advance();
            let operand = bubble!(self.unary());
            rest.push(BinaryOperand {
                operator,
                operator_span: token.span,
                operand,
            });
        }
        Ok(self.binary(start, first, rest))
    }

    /// 前置の演算子の並び（ループで読む）と、後置つきの基本の式。
    /// 入れ子の式の再帰の道の上にある。前置の演算子が無いときは `singular` へ直に進み、
    /// 演算子を溜める処理の枠を道に載せない。
    fn unary(&mut self) -> PResult<Expression> {
        if self.peek().is_some_and(|t| unary_operator_of(t).is_some()) {
            return self.unary_with_operators();
        }
        self.singular()
    }

    /// 前置の演算子が 1 つ以上ある単項式。`unary` から呼ばれる。
    /// 演算子を溜める loop は `prefix_operators` に出し、再帰の道の上のこの枠を小さく保つ。
    #[inline(never)]
    fn unary_with_operators(&mut self) -> PResult<Expression> {
        let start = self.next_offset();
        let operators = self.prefix_operators();
        let operand = bubble!(self.singular());
        Ok(self.wrap_unary(start, operators, operand))
    }

    /// 並んだ前置の演算子を読み切る。`unary_with_operators` から呼ばれる。
    #[inline(never)]
    fn prefix_operators(&mut self) -> Vec<UnaryOperation> {
        let mut operators = Vec::new();
        while let Some(token) = self.peek() {
            let Some(operator) = unary_operator_of(token) else {
                break;
            };
            self.advance();
            operators.push(UnaryOperation {
                operator,
                operator_span: token.span,
            });
        }
        operators
    }

    fn wrap_unary(
        &self,
        start: u32,
        operators: Vec<UnaryOperation>,
        operand: Expression,
    ) -> Expression {
        if operators.is_empty() {
            return operand;
        }
        Expression {
            kind: ExpressionKind::Unary(UnaryExpression {
                operators,
                operand: Box::new(operand),
            }),
            span: self.span_from(start),
        }
    }

    /// 基本の式に続く `[式]`・`.名前` の並び。
    fn singular(&mut self) -> PResult<Expression> {
        let start = self.next_offset();
        let base = bubble!(self.primary());
        self.postfix_from(start, base)
    }

    fn postfix_from(&mut self, start: u32, base: Expression) -> PResult<Expression> {
        let mut accessors = Vec::new();
        loop {
            match self.peek() {
                Some(open) if open.kind == TokenKind::Symbol(Symbol::BracketLeft) => {
                    self.enter(open)?;
                    self.advance();
                    let index = self.expression()?;
                    self.expect_symbol(Symbol::BracketRight, "expected ']'")?;
                    self.leave();
                    accessors.push(Accessor::Index {
                        index,
                        span: self.span_from(open.span.offset),
                    });
                }
                Some(dot) if dot.kind == TokenKind::Symbol(Symbol::Period) => {
                    self.advance();
                    accessors.push(Accessor::Member(self.expect_ident()?));
                }
                _ => break,
            }
        }
        if accessors.is_empty() {
            return Ok(base);
        }
        Ok(Expression {
            kind: ExpressionKind::Postfix(PostfixExpression {
                base: Box::new(base),
                accessors,
            }),
            span: self.span_from(start),
        })
    }

    /// 基本の式。入れ子の式の再帰の道の上にあるので、腕ごとに別の関数へ分け、ここには振り分けだけを置く。
    fn primary(&mut self) -> PResult<Expression> {
        let Some(token) = self.peek() else {
            return Err(self.error_here("expected expression"));
        };
        match token.kind {
            TokenKind::Number(kind) => {
                self.advance();
                Ok(Expression {
                    kind: ExpressionKind::Literal(Literal::Number(kind)),
                    span: token.span,
                })
            }
            TokenKind::Identifier => self.primary_word(token),
            TokenKind::Symbol(Symbol::ParenLeft) => self.primary_paren(token),
            _ => Err(self.error_here("expected expression")),
        }
    }

    /// `true`・`false`・名前・呼び出し。`primary` から呼ばれる。
    #[inline(never)]
    fn primary_word(&mut self, token: Token) -> PResult<Expression> {
        let word = self.peek_word();
        if matches!(word, Some("true" | "false")) {
            self.advance();
            return Ok(Expression {
                kind: ExpressionKind::Literal(Literal::Bool(word == Some("true"))),
                span: token.span,
            });
        }
        let callee = bubble!(self.template_elaborated_ident());
        if self.at_symbol(Symbol::ParenLeft) {
            let arguments = bubble!(self.call_arguments());
            let span = self.span_from(token.span.offset);
            return Ok(Expression {
                kind: ExpressionKind::Call(CallExpression {
                    callee,
                    arguments,
                    span,
                }),
                span,
            });
        }
        let span = callee.span;
        Ok(Expression {
            kind: ExpressionKind::Identifier(callee),
            span,
        })
    }

    /// 括弧の式。`primary` から呼ばれる。
    #[inline(never)]
    fn primary_paren(&mut self, token: Token) -> PResult<Expression> {
        bubble!(self.enter(token));
        self.advance();
        let inner = Box::new(bubble!(self.expression()));
        self.expect_symbol(Symbol::ParenRight, "expected ')'")?;
        self.leave();
        Ok(Expression {
            kind: ExpressionKind::Paren(inner),
            span: self.span_from(token.span.offset),
        })
    }

    /// `(` から `)` までの引数の並び。
    fn call_arguments(&mut self) -> PResult<Vec<Expression>> {
        let open = self.expect_symbol(Symbol::ParenLeft, "expected '('")?;
        bubble!(self.enter(open));
        let mut arguments = Vec::new();
        while !self.at_symbol(Symbol::ParenRight) {
            arguments.push(bubble!(self.expression()));
            if self.at_symbol(Symbol::Comma) {
                self.advance();
            } else {
                break;
            }
        }
        self.expect_symbol(Symbol::ParenRight, "expected ')'")?;
        self.leave();
        Ok(arguments)
    }

    fn template_elaborated_ident(&mut self) -> PResult<TemplateElaboratedIdent> {
        let name = self.expect_ident()?;
        let template_list = if self.at_symbol(Symbol::TemplateArgsStart) {
            Some(self.template_list()?)
        } else {
            None
        };
        Ok(TemplateElaboratedIdent {
            span: self.span_from(name.span.offset),
            name,
            template_list,
        })
    }

    fn template_list(&mut self) -> PResult<TemplateList> {
        let open = self.expect_symbol(Symbol::TemplateArgsStart, "expected '<'")?;
        self.enter(open)?;
        let mut arguments = Vec::new();
        loop {
            arguments.push(self.expression()?);
            if self.at_symbol(Symbol::Comma) {
                self.advance();
                if self.at_symbol(Symbol::TemplateArgsEnd) {
                    break;
                }
            } else {
                break;
            }
        }
        self.expect_symbol(Symbol::TemplateArgsEnd, "unexpected token")?;
        self.leave();
        Ok(TemplateList {
            arguments,
            span: self.span_from(open.span.offset),
        })
    }

    fn type_specifier(&mut self) -> PResult<TypeSpecifier> {
        let name = match self.peek() {
            Some(t) if t.kind == TokenKind::Identifier => {
                self.advance();
                Ident { span: t.span }
            }
            _ => return Err(self.error_here("expected type")),
        };
        let template_list = if self.at_symbol(Symbol::TemplateArgsStart) {
            Some(self.template_list()?)
        } else {
            None
        };
        Ok(TypeSpecifier {
            span: self.span_from(name.span.offset),
            name,
            template_list,
        })
    }

    /// `{` から `}` までの複文。中の文を読む。
    fn block(&mut self, attributes: Vec<Attribute>) -> PResult<Block> {
        let open = self.expect_symbol(Symbol::BraceLeft, "expected '{'")?;
        bubble!(self.enter(open));
        let mut statements = Vec::new();
        while bubble!(self.next_statement_start()) {
            statements.push(bubble!(self.statement()));
        }
        Ok(self.close_block(attributes, statements, open))
    }

    /// 本体の `{` の前の属性を読んでから複文を読む。
    fn attributed_block(&mut self) -> PResult<Block> {
        let attributes = bubble!(self.attributes());
        self.block(attributes)
    }

    /// 文を読む位置なら `true`、`}` なら `false`。空の `;` は読み捨てる。
    fn next_statement_start(&mut self) -> PResult<bool> {
        loop {
            if self.peek().is_none() {
                return Err(self.error_here("unexpected end of source"));
            }
            if self.at_symbol(Symbol::BraceRight) {
                return Ok(false);
            }
            if !self.at_symbol(Symbol::Semicolon) {
                return Ok(true);
            }
            self.advance();
        }
    }

    /// `}` を読んで深さを戻し、ブロックを組む。
    fn close_block(
        &mut self,
        attributes: Vec<Attribute>,
        statements: Vec<Statement>,
        open: Token,
    ) -> Block {
        self.advance();
        self.leave();
        Block {
            attributes,
            statements,
            span: self.span_from(open.span.offset),
        }
    }

    /// `loop` の本体。`continuing` を許す。
    fn loop_body(
        &mut self,
        attributes: Vec<Attribute>,
    ) -> PResult<(Block, Option<Box<ContinuingStatement>>)> {
        let open = self.expect_symbol(Symbol::BraceLeft, "expected '{'")?;
        self.enter(open)?;
        let mut statements = Vec::new();
        let mut continuing = None;
        while self.next_statement_start()? {
            if self.peek_word() == Some("continuing") {
                continuing = Some(Box::new(self.continuing_statement()?));
                self.expect_closing_brace()?;
                break;
            }
            statements.push(self.statement()?);
        }
        Ok((self.close_block(attributes, statements, open), continuing))
    }

    fn continuing_statement(&mut self) -> PResult<ContinuingStatement> {
        let start = self.next_offset();
        self.advance();
        let attributes = self.attributes()?;
        let open = self.expect_symbol(Symbol::BraceLeft, "expected '{'")?;
        self.enter(open)?;
        let mut statements = Vec::new();
        let mut break_if = None;
        while self.next_statement_start()? {
            if self.peek_word() == Some("break") && self.word_after(1) == Some("if") {
                self.advance();
                self.advance();
                break_if = Some(self.expression()?);
                self.expect_symbol(Symbol::Semicolon, "expected ';'")?;
                self.expect_closing_brace()?;
                break;
            }
            statements.push(self.statement()?);
        }
        let body = self.close_block(attributes, statements, open);
        Ok(ContinuingStatement {
            body,
            break_if,
            span: self.span_from(start),
        })
    }

    /// 次が `}` であることを確かめる（読み進めない）。
    fn expect_closing_brace(&self) -> PResult<()> {
        if self.peek().is_none() {
            return Err(self.error_here("unexpected end of source"));
        }
        if self.at_symbol(Symbol::BraceRight) {
            Ok(())
        } else {
            Err(self.error_here("expected '}'"))
        }
    }

    /// `n` 字句先が識別子ならその綴り。
    fn word_after(&self, n: usize) -> Option<&'a str> {
        let token = self.tokens.get(self.pos.checked_add(n)?).copied()?;
        if token.kind == TokenKind::Identifier {
            token.text(self.source)
        } else {
            None
        }
    }

    fn statement(&mut self) -> PResult<Statement> {
        let attributes = bubble!(self.attributes());
        let start = match attributes.first() {
            Some(a) => a.span.offset,
            None => self.next_offset(),
        };
        let kind = bubble!(self.statement_kind(attributes, start));
        Ok(Statement {
            kind,
            span: self.span_from(start),
        })
    }

    /// 先頭の字句で文の種類を振り分ける。入れ子の経路の枠を小さく保つため、各枝は値をそのまま返す。
    fn statement_kind(&mut self, attributes: Vec<Attribute>, start: u32) -> PResult<StatementKind> {
        if self.peek().is_none() {
            return Err(self.error_here("unexpected end of source"));
        }
        let word = self.peek_word();
        let attributed = matches!(word, Some("if" | "switch" | "loop" | "for" | "while"))
            || self.at_symbol(Symbol::BraceLeft);
        if !attributes.is_empty() && !attributed {
            return Err(self.error_here("attributes are not allowed here"));
        }
        if self.at_symbol(Symbol::BraceLeft) {
            return self.block(attributes).map(StatementKind::Block);
        }
        match word {
            Some("if") => self.if_statement(attributes, start),
            Some("switch") => self.switch_statement(attributes, start),
            Some("loop") => self.loop_statement(attributes, start),
            Some("for") => self.for_statement(attributes, start),
            Some("while") => self.while_statement(attributes, start),
            Some("continuing" | "case" | "default" | "else") => {
                Err(self.error_here("unexpected token"))
            }
            _ => self.terminated_statement(word, start),
        }
    }

    /// `;` で終わる単文（入れ子を作らないもの）。
    fn terminated_statement(&mut self, word: Option<&str>, start: u32) -> PResult<StatementKind> {
        let kind = match word {
            Some("return") => {
                self.advance();
                let value = if self.at_symbol(Symbol::Semicolon) {
                    None
                } else {
                    Some(self.expression()?)
                };
                StatementKind::Return(value)
            }
            Some("discard") => {
                self.advance();
                StatementKind::Discard
            }
            Some("break") => {
                self.advance();
                StatementKind::Break
            }
            Some("continue") => {
                self.advance();
                StatementKind::Continue
            }
            Some("const_assert") => {
                self.advance();
                let expression = self.expression()?;
                StatementKind::ConstAssert(ConstAssertDecl {
                    expression,
                    span: self.span_from(start),
                })
            }
            _ => self.simple_kind(true)?,
        };
        self.expect_symbol(Symbol::Semicolon, "expected ';'")?;
        let end = self.span_from(start);
        Ok(match kind {
            StatementKind::Let(mut d) => {
                d.span = end;
                StatementKind::Let(d)
            }
            StatementKind::Const(mut d) => {
                d.span = end;
                StatementKind::Const(d)
            }
            StatementKind::Variable(mut d) => {
                d.span = end;
                StatementKind::Variable(d)
            }
            StatementKind::ConstAssert(mut d) => {
                d.span = end;
                StatementKind::ConstAssert(d)
            }
            other => other,
        })
    }

    fn while_statement(
        &mut self,
        attributes: Vec<Attribute>,
        start: u32,
    ) -> PResult<StatementKind> {
        self.advance();
        let condition = self.expression()?;
        let body = self.attributed_block()?;
        Ok(StatementKind::While(Box::new(WhileStatement {
            attributes,
            condition,
            body,
            span: self.span_from(start),
        })))
    }

    fn if_statement(&mut self, attributes: Vec<Attribute>, start: u32) -> PResult<StatementKind> {
        self.advance();
        let condition = bubble!(self.expression());
        let body = bubble!(self.attributed_block());
        self.if_rest(attributes, start, condition, body)
    }

    /// `if` の条件と本体の後ろの `else` の鎖を読んで文を組む。`if_statement` から呼ばれる。
    /// 入れ子の文の再帰の道の上の `if_statement` の枠を小さく保つため、組み立ては別の関数に出す。
    #[inline(never)]
    fn if_rest(
        &mut self,
        attributes: Vec<Attribute>,
        start: u32,
        condition: Expression,
        body: Block,
    ) -> PResult<StatementKind> {
        let (else_ifs, otherwise) = bubble!(self.else_clauses());
        Ok(StatementKind::If(Box::new(IfStatement {
            attributes,
            condition,
            body,
            else_ifs,
            otherwise,
            span: self.span_from(start),
        })))
    }

    /// `else if` の鎖（ループで読む）と最後の `else`。
    /// 入れ子の文の再帰の道の上にあるので、`else if` 1 つ分の読みは `else_if_into` に出して枠を小さく保つ。
    fn else_clauses(&mut self) -> PResult<ElseClauses> {
        let mut else_ifs = Vec::new();
        while self.peek_word() == Some("else") {
            if !bubble!(self.else_if_into(&mut else_ifs)) {
                return Ok((else_ifs, Some(bubble!(self.attributed_block()))));
            }
        }
        Ok((else_ifs, None))
    }

    /// `else` を読み、続きが `if` なら `else if` の節を `out` へ足して `true` を返す。
    /// 続きが `if` でなければ `else` だけを読んで `false` を返す（`{` からは呼び手が読む）。
    /// `else_clauses` から呼ばれる。
    #[inline(never)]
    fn else_if_into(&mut self, out: &mut Vec<ElseIfClause>) -> PResult<bool> {
        let else_start = self.next_offset();
        self.advance();
        if self.peek_word() != Some("if") {
            return Ok(false);
        }
        self.advance();
        let condition = bubble!(self.expression());
        let body = bubble!(self.attributed_block());
        out.push(ElseIfClause {
            condition,
            body,
            span: self.span_from(else_start),
        });
        Ok(true)
    }

    fn switch_statement(
        &mut self,
        attributes: Vec<Attribute>,
        start: u32,
    ) -> PResult<StatementKind> {
        self.advance();
        let selector = self.expression()?;
        let body_attributes = self.attributes()?;
        let open = self.expect_symbol(Symbol::BraceLeft, "expected '{'")?;
        self.enter(open)?;
        let mut clauses = Vec::new();
        loop {
            let clause_start = self.next_offset();
            let mut selectors = Vec::new();
            match self.peek_word() {
                Some("case") => {
                    self.advance();
                    loop {
                        selectors.push(self.case_selector()?);
                        if self.at_symbol(Symbol::Comma) {
                            self.advance();
                            if self.at_symbol(Symbol::Colon)
                                || self.at_symbol(Symbol::BraceLeft)
                                || self.at_symbol(Symbol::At)
                            {
                                break;
                            }
                        } else {
                            break;
                        }
                    }
                }
                Some("default") => selectors.push(self.case_selector()?),
                _ => break,
            }
            if self.at_symbol(Symbol::Colon) {
                self.advance();
            }
            let body = self.attributed_block()?;
            clauses.push(SwitchClause {
                selectors,
                body,
                span: self.span_from(clause_start),
            });
        }
        if clauses.is_empty() {
            return Err(self.error_here("expected 'case' or 'default'"));
        }
        self.expect_symbol(Symbol::BraceRight, "expected '}'")?;
        self.leave();
        Ok(StatementKind::Switch(Box::new(SwitchStatement {
            attributes,
            selector,
            body_attributes,
            clauses,
            span: self.span_from(start),
        })))
    }

    fn case_selector(&mut self) -> PResult<CaseSelector> {
        match self.peek() {
            Some(t) if self.peek_word() == Some("default") => {
                self.advance();
                Ok(CaseSelector::Default(t.span))
            }
            _ => Ok(CaseSelector::Expression(self.expression()?)),
        }
    }

    fn loop_statement(&mut self, attributes: Vec<Attribute>, start: u32) -> PResult<StatementKind> {
        self.advance();
        let body_attributes = self.attributes()?;
        let (body, continuing) = self.loop_body(body_attributes)?;
        Ok(StatementKind::Loop(Box::new(LoopStatement {
            attributes,
            body,
            continuing,
            span: self.span_from(start),
        })))
    }

    fn for_statement(&mut self, attributes: Vec<Attribute>, start: u32) -> PResult<StatementKind> {
        let header = self.for_header()?;
        let body = self.attributed_block()?;
        Ok(StatementKind::For(Box::new(ForStatement {
            attributes,
            initializer: header.0,
            condition: header.1,
            update: header.2,
            body,
            span: self.span_from(start),
        })))
    }

    /// `for (初期化?; 条件?; 更新?)`。`(` は深さに数えない。
    fn for_header(&mut self) -> PResult<ForHeader> {
        self.advance();
        self.expect_symbol(Symbol::ParenLeft, "expected '('")?;
        let initializer = if self.at_symbol(Symbol::Semicolon) {
            None
        } else {
            Some(Box::new(self.for_part(true)?))
        };
        self.expect_symbol(Symbol::Semicolon, "expected ';'")?;
        let condition = if self.at_symbol(Symbol::Semicolon) {
            None
        } else {
            Some(self.expression()?)
        };
        self.expect_symbol(Symbol::Semicolon, "expected ';'")?;
        let update = if self.at_symbol(Symbol::ParenRight) {
            None
        } else {
            Some(Box::new(self.for_part(false)?))
        };
        self.expect_symbol(Symbol::ParenRight, "expected ')'")?;
        Ok((initializer, condition, update))
    }

    fn for_part(&mut self, allow_decl: bool) -> PResult<Statement> {
        let start = self.next_offset();
        let kind = self.simple_kind(allow_decl)?;
        Ok(Statement {
            kind,
            span: self.span_from(start),
        })
    }

    /// `;` を含まない単文。宣言・代入・増減・呼び出し。
    fn simple_kind(&mut self, allow_decl: bool) -> PResult<StatementKind> {
        let start = self.next_offset();
        match self.peek_symbol() {
            Some(Symbol::Underscore) => {
                self.advance();
                let equal = self.expect_symbol(Symbol::Equal, "expected '='")?;
                let value = self.expression()?;
                return Ok(StatementKind::Assignment(AssignmentStatement {
                    target: None,
                    operator: AssignmentOperator::Assign,
                    operator_span: equal.span,
                    value,
                }));
            }
            Some(Symbol::Star | Symbol::And | Symbol::ParenLeft) => {
                return self.assignment_or_step();
            }
            _ => {}
        }
        let Some(word) = self.peek_word() else {
            return Err(self.error_here("expected statement"));
        };
        match word {
            "let" | "var" | "const" if !allow_decl => Err(self.error_here("expected statement")),
            "let" => {
                self.advance();
                let name = self.expect_ident()?;
                let ty = self.optional_type()?;
                self.expect_symbol(Symbol::Equal, "expected '='")?;
                let initializer = self.expression()?;
                Ok(StatementKind::Let(LetDecl {
                    name,
                    ty,
                    initializer,
                    span: self.span_from(start),
                }))
            }
            "var" => {
                self.advance();
                let template_list = if self.at_symbol(Symbol::TemplateArgsStart) {
                    Some(self.template_list()?)
                } else {
                    None
                };
                let name = self.expect_ident()?;
                let ty = self.optional_type()?;
                let initializer = self.optional_initializer()?;
                Ok(StatementKind::Variable(VariableDecl {
                    attributes: Vec::new(),
                    template_list,
                    name,
                    ty,
                    initializer,
                    span: self.span_from(start),
                }))
            }
            "const" => {
                self.advance();
                let name = self.expect_ident()?;
                let ty = self.optional_type()?;
                self.expect_symbol(Symbol::Equal, "expected '='")?;
                let initializer = self.expression()?;
                Ok(StatementKind::Const(ConstDecl {
                    name,
                    ty,
                    initializer,
                    span: self.span_from(start),
                }))
            }
            _ => {
                let next = self.tokens.get(self.pos.saturating_add(1)).map(|t| t.kind);
                if matches!(
                    next,
                    Some(TokenKind::Symbol(
                        Symbol::ParenLeft | Symbol::TemplateArgsStart
                    ))
                ) {
                    let callee = self.template_elaborated_ident()?;
                    let arguments = self.call_arguments()?;
                    Ok(StatementKind::Call(CallExpression {
                        callee,
                        arguments,
                        span: self.span_from(start),
                    }))
                } else {
                    self.assignment_or_step()
                }
            }
        }
    }

    /// 左辺に続く代入演算子か `++`・`--`。
    fn assignment_or_step(&mut self) -> PResult<StatementKind> {
        let target = self.lhs_expression()?;
        let Some(token) = self.peek() else {
            return Err(self.error_here("expected assignment operator"));
        };
        let operator = match token.kind {
            TokenKind::Symbol(Symbol::PlusPlus) => {
                self.advance();
                return Ok(StatementKind::Increment(target));
            }
            TokenKind::Symbol(Symbol::MinusMinus) => {
                self.advance();
                return Ok(StatementKind::Decrement(target));
            }
            TokenKind::Symbol(Symbol::Equal) => AssignmentOperator::Assign,
            TokenKind::Symbol(Symbol::PlusEqual) => AssignmentOperator::Add,
            TokenKind::Symbol(Symbol::MinusEqual) => AssignmentOperator::Subtract,
            TokenKind::Symbol(Symbol::TimesEqual) => AssignmentOperator::Multiply,
            TokenKind::Symbol(Symbol::DivisionEqual) => AssignmentOperator::Divide,
            TokenKind::Symbol(Symbol::ModuloEqual) => AssignmentOperator::Modulo,
            TokenKind::Symbol(Symbol::AndEqual) => AssignmentOperator::And,
            TokenKind::Symbol(Symbol::OrEqual) => AssignmentOperator::Or,
            TokenKind::Symbol(Symbol::XorEqual) => AssignmentOperator::Xor,
            TokenKind::Symbol(Symbol::ShiftLeftAssign) => AssignmentOperator::ShiftLeft,
            TokenKind::Symbol(Symbol::ShiftRightAssign) => AssignmentOperator::ShiftRight,
            _ => return Err(self.error_here("expected assignment operator")),
        };
        self.advance();
        let value = self.expression()?;
        Ok(StatementKind::Assignment(AssignmentStatement {
            target: Some(target),
            operator,
            operator_span: token.span,
            value,
        }))
    }

    /// 代入の左辺。前置の `*`・`&`、識別子か括弧つきの左辺、後置の `[式]`・`.名前`。
    fn lhs_expression(&mut self) -> PResult<Expression> {
        let start = self.next_offset();
        let mut operators = Vec::new();
        while let Some(token) = self.peek() {
            let operator = match token.kind {
                TokenKind::Symbol(Symbol::Star) => UnaryOperator::Indirection,
                TokenKind::Symbol(Symbol::And) => UnaryOperator::AddressOf,
                _ => break,
            };
            self.advance();
            operators.push(UnaryOperation {
                operator,
                operator_span: token.span,
            });
        }
        let core_start = self.next_offset();
        let core = match self.peek() {
            Some(t) if t.kind == TokenKind::Identifier => {
                self.advance();
                Expression {
                    kind: ExpressionKind::Identifier(TemplateElaboratedIdent {
                        name: Ident { span: t.span },
                        template_list: None,
                        span: t.span,
                    }),
                    span: t.span,
                }
            }
            Some(t) if t.kind == TokenKind::Symbol(Symbol::ParenLeft) => {
                self.enter(t)?;
                self.advance();
                let inner = self.lhs_expression()?;
                self.expect_symbol(Symbol::ParenRight, "expected ')'")?;
                self.leave();
                Expression {
                    kind: ExpressionKind::Paren(Box::new(inner)),
                    span: self.span_from(t.span.offset),
                }
            }
            _ => return Err(self.error_here("unexpected token")),
        };
        let operand = self.postfix_from(core_start, core)?;
        Ok(self.wrap_unary(start, operators, operand))
    }

    fn optional_type(&mut self) -> PResult<Option<TypeSpecifier>> {
        if self.at_symbol(Symbol::Colon) {
            self.advance();
            Ok(Some(self.type_specifier()?))
        } else {
            Ok(None)
        }
    }

    fn optional_initializer(&mut self) -> PResult<Option<Expression>> {
        if self.at_symbol(Symbol::Equal) {
            self.advance();
            Ok(Some(self.expression()?))
        } else {
            Ok(None)
        }
    }

    fn declaration(&mut self) -> PResult<Declaration> {
        let attributes = self.attributes()?;
        let start = match attributes.first() {
            Some(a) => a.span.offset,
            None => match self.peek() {
                Some(t) => t.span.offset,
                None => return Err(self.error_here("unexpected end of source")),
            },
        };
        let Some(word) = self.peek_word() else {
            return Err(self.error_here(if self.peek().is_some() {
                "expected declaration"
            } else {
                "unexpected end of source"
            }));
        };
        match word {
            "var" => {
                self.advance();
                let template_list = if self.at_symbol(Symbol::TemplateArgsStart) {
                    Some(self.template_list()?)
                } else {
                    None
                };
                let name = self.expect_ident()?;
                let ty = self.optional_type()?;
                let initializer = self.optional_initializer()?;
                self.expect_symbol(Symbol::Semicolon, "expected ';'")?;
                Ok(Declaration::Variable(VariableDecl {
                    attributes,
                    template_list,
                    name,
                    ty,
                    initializer,
                    span: self.span_from(start),
                }))
            }
            "override" => {
                self.advance();
                let name = self.expect_ident()?;
                let ty = self.optional_type()?;
                let initializer = self.optional_initializer()?;
                self.expect_symbol(Symbol::Semicolon, "expected ';'")?;
                Ok(Declaration::Override(OverrideDecl {
                    attributes,
                    name,
                    ty,
                    initializer,
                    span: self.span_from(start),
                }))
            }
            "fn" => {
                self.advance();
                self.function(attributes, start)
            }
            "const" | "alias" | "struct" | "const_assert" => {
                if !attributes.is_empty() {
                    return Err(self.error_here("attributes are not allowed here"));
                }
                self.advance();
                match word {
                    "const" => {
                        let name = self.expect_ident()?;
                        let ty = self.optional_type()?;
                        self.expect_symbol(Symbol::Equal, "expected '='")?;
                        let initializer = self.expression()?;
                        self.expect_symbol(Symbol::Semicolon, "expected ';'")?;
                        Ok(Declaration::Const(ConstDecl {
                            name,
                            ty,
                            initializer,
                            span: self.span_from(start),
                        }))
                    }
                    "alias" => {
                        let name = self.expect_ident()?;
                        self.expect_symbol(Symbol::Equal, "expected '='")?;
                        let ty = self.type_specifier()?;
                        self.expect_symbol(Symbol::Semicolon, "expected ';'")?;
                        Ok(Declaration::Alias(AliasDecl {
                            name,
                            ty,
                            span: self.span_from(start),
                        }))
                    }
                    "struct" => self.structure(start),
                    _ => {
                        let expression = self.expression()?;
                        self.expect_symbol(Symbol::Semicolon, "expected ';'")?;
                        Ok(Declaration::ConstAssert(ConstAssertDecl {
                            expression,
                            span: self.span_from(start),
                        }))
                    }
                }
            }
            _ => Err(self.error_here("expected declaration")),
        }
    }

    fn structure(&mut self, start: u32) -> PResult<Declaration> {
        let name = self.expect_ident()?;
        self.expect_symbol(Symbol::BraceLeft, "expected '{'")?;
        let mut members = Vec::new();
        loop {
            let attributes = self.attributes()?;
            let member_start = match attributes.first() {
                Some(a) => a.span.offset,
                None => self.peek().map_or(start, |t| t.span.offset),
            };
            let member_name = self.expect_ident()?;
            self.expect_symbol(Symbol::Colon, "expected ':'")?;
            let ty = self.type_specifier()?;
            members.push(StructMember {
                attributes,
                name: member_name,
                ty,
                span: self.span_from(member_start),
            });
            if self.at_symbol(Symbol::Comma) {
                self.advance();
                if self.at_symbol(Symbol::BraceRight) {
                    break;
                }
            } else {
                break;
            }
        }
        self.expect_symbol(Symbol::BraceRight, "expected '}'")?;
        Ok(Declaration::Struct(StructDecl {
            name,
            members,
            span: self.span_from(start),
        }))
    }

    fn function(&mut self, attributes: Vec<Attribute>, start: u32) -> PResult<Declaration> {
        let name = self.expect_ident()?;
        self.expect_symbol(Symbol::ParenLeft, "expected '('")?;
        let mut parameters = Vec::new();
        while !self.at_symbol(Symbol::ParenRight) {
            let param_attributes = self.attributes()?;
            let param_start = match param_attributes.first() {
                Some(a) => a.span.offset,
                None => self.peek().map_or(start, |t| t.span.offset),
            };
            let param_name = self.expect_ident()?;
            self.expect_symbol(Symbol::Colon, "expected ':'")?;
            let ty = self.type_specifier()?;
            parameters.push(Parameter {
                attributes: param_attributes,
                name: param_name,
                ty,
                span: self.span_from(param_start),
            });
            if self.at_symbol(Symbol::Comma) {
                self.advance();
            } else {
                break;
            }
        }
        self.expect_symbol(Symbol::ParenRight, "expected ')'")?;
        let return_type = if self.at_symbol(Symbol::Arrow) {
            self.advance();
            let ty_start = self.peek().map_or(start, |t| t.span.offset);
            let return_attributes = self.attributes()?;
            let ty = self.type_specifier()?;
            Some(ReturnType {
                attributes: return_attributes,
                ty,
                span: self.span_from(ty_start),
            })
        } else {
            None
        };
        let body_attributes = self.attributes()?;
        let body = self.block(body_attributes)?;
        Ok(Declaration::Function(FunctionDecl {
            attributes,
            name,
            parameters,
            return_type,
            body,
            span: self.span_from(start),
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn unit(src: &str) -> TranslationUnit {
        parse(src).unwrap_or_else(|e| panic!("{src:?}: {e}"))
    }

    fn err(src: &str) -> (&'static str, u32, u32, u32, u32) {
        let e = parse(src).expect_err(src);
        let d = e.to_diagnostic(src);
        let l = d.location.expect("location");
        (e.message(), l.line, l.column, l.offset, l.length)
    }

    fn only_fn(src: &str) -> FunctionDecl {
        match unit(src).declarations.into_iter().next() {
            Some(Declaration::Function(f)) => f,
            other => panic!("not a function: {other:?}"),
        }
    }

    #[test]
    fn enable_and_requires() {
        let src = "enable f16;\nenable f16, clip_distances,;\nrequires readonly_and_readwrite_storage_textures;";
        let u = unit(src);
        assert_eq!(u.directives.len(), 3);
        match (&u.directives[0], &u.directives[1], &u.directives[2]) {
            (Directive::Enable(a), Directive::Enable(b), Directive::Requires(c)) => {
                assert_eq!(a.names[0].text(src), Some("f16"));
                assert_eq!(b.names.len(), 2);
                assert_eq!(b.names[1].text(src), Some("clip_distances"));
                assert_eq!(c.names.len(), 1);
                assert_eq!(
                    c.names[0].text(src),
                    Some("readonly_and_readwrite_storage_textures")
                );
                assert_eq!(a.span, Span::new(0, 11));
            }
            other => panic!("{other:?}"),
        }
        assert!(u.declarations.is_empty());
    }

    #[test]
    fn diagnostic_directive() {
        let src = "diagnostic(off, derivative_uniformity);\ndiagnostic(warning, a.b,);";
        let u = unit(src);
        match (&u.directives[0], &u.directives[1]) {
            (Directive::Diagnostic(a), Directive::Diagnostic(b)) => {
                assert_eq!(a.severity.text(src), Some("off"));
                assert_eq!(a.rule.text(src), Some("derivative_uniformity"));
                assert!(a.rule_member.is_none());
                assert_eq!(b.rule.text(src), Some("a"));
                assert_eq!(b.rule_member.as_ref().and_then(|m| m.text(src)), Some("b"));
            }
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn attribute_kinds_on_functions() {
        let src = [
            "@compute @workgroup_size(8, 8, 1) fn main() {}\n",
            "@vertex fn v(@builtin(vertex_index) i: u32) -> @builtin(position) vec4<f32> { return vec4<f32>(0.0); }\n",
            "@fragment fn f(@location(0) @interpolate(flat) c: vec4<f32>) -> @location(0) @blend_src(0) vec4<f32> { }\n",
            "@task fn t() {}\n@mesh fn m() {}",
        ]
        .concat();
        let src = src.as_str();
        let u = unit(src);
        assert_eq!(u.declarations.len(), 5);
        let fns: Vec<&FunctionDecl> = u
            .declarations
            .iter()
            .map(|d| match d {
                Declaration::Function(f) => f,
                other => panic!("{other:?}"),
            })
            .collect();
        let names: Vec<_> = fns
            .iter()
            .map(|f| f.attributes[0].name.text(src).unwrap())
            .collect();
        assert_eq!(names, ["compute", "vertex", "fragment", "task", "mesh"]);
        let wg = fns[0].attributes[1].arguments.as_ref().unwrap();
        assert_eq!(wg.len(), 3);
        assert_eq!(wg[1].text(src), Some("8"));
        assert_eq!(fns[0].body.text(src), Some("{}"));
        let p = &fns[1].parameters[0];
        assert_eq!(p.attributes[0].name.text(src), Some("builtin"));
        assert_eq!(p.name.text(src), Some("i"));
        assert_eq!(p.ty.text(src), Some("u32"));
        let ret = fns[1].return_type.as_ref().unwrap();
        assert_eq!(ret.attributes[0].name.text(src), Some("builtin"));
        assert_eq!(ret.ty.text(src), Some("vec4<f32>"));
        assert!(ret.ty.template_list.is_some());
        assert_eq!(fns[1].body.text(src), Some("{ return vec4<f32>(0.0); }"));
        let frag = &fns[2].parameters[0];
        assert_eq!(frag.attributes.len(), 2);
        let ret = fns[2].return_type.as_ref().unwrap();
        assert_eq!(ret.attributes.len(), 2);
        assert!(fns[3].return_type.is_none() && fns[3].parameters.is_empty());
    }

    #[test]
    fn attribute_without_and_with_empty_arguments() {
        let src = "@a @b() @c(x) fn f() {}";
        let f = only_fn(src);
        assert!(f.attributes[0].arguments.is_none());
        assert_eq!(f.attributes[1].arguments.as_ref().map(Vec::len), Some(0));
        assert_eq!(f.attributes[2].arguments.as_ref().map(Vec::len), Some(1));
    }

    #[test]
    fn attribute_arguments_hold_expressions() {
        let src = "@workgroup_size(N * 2, (1 + 1)) @diagnostic(off, a.b) fn f() {}";
        let f = only_fn(src);
        let args = f.attributes[0].arguments.as_ref().unwrap();
        assert_eq!(args[0].text(src), Some("N * 2"));
        assert_eq!(args[1].text(src), Some("(1 + 1)"));
        let d = f.attributes[1].arguments.as_ref().unwrap();
        assert_eq!(d[1].text(src), Some("a.b"));
    }

    #[test]
    fn variables_and_overrides() {
        let src = [
            "@group(0) @binding(0) var<storage, read_write> buf: array<f32>;\n",
            "var<private> x = 1;\nvar y: i32 = 2 + 3;\nvar z;\n",
            "@id(1) override o: f32;\noverride p = 4;",
        ]
        .concat();
        let src = src.as_str();
        let u = unit(src);
        match &u.declarations[0] {
            Declaration::Variable(v) => {
                assert_eq!(v.attributes.len(), 2);
                let t = v.template_list.as_ref().unwrap();
                assert_eq!(t.arguments.len(), 2);
                assert_eq!(t.arguments[1].text(src), Some("read_write"));
                assert_eq!(t.span.length, 21);
                assert_eq!(v.name.text(src), Some("buf"));
                assert_eq!(v.ty.as_ref().and_then(|t| t.text(src)), Some("array<f32>"));
                assert!(v.initializer.is_none());
            }
            other => panic!("{other:?}"),
        }
        match &u.declarations[2] {
            Declaration::Variable(v) => {
                assert!(v.template_list.is_none());
                assert_eq!(
                    v.initializer.as_ref().and_then(|e| e.text(src)),
                    Some("2 + 3")
                );
            }
            other => panic!("{other:?}"),
        }
        assert!(
            matches!(&u.declarations[3], Declaration::Variable(v) if v.ty.is_none() && v.initializer.is_none())
        );
        match (&u.declarations[4], &u.declarations[5]) {
            (Declaration::Override(a), Declaration::Override(b)) => {
                assert_eq!(a.attributes.len(), 1);
                assert!(a.initializer.is_none());
                assert!(b.ty.is_none() && b.initializer.is_some());
            }
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn const_alias_struct_assert() {
        let src = [
            "const a: i32 = 1;\nconst b = a * 2;\nalias V = vec3<f32>;\n",
            "struct S { @align(16) @size(32) a: vec4<f32>, b: array<i32, 4>, }\n",
            "struct T { x: f32 }\nconst_assert 1 < 2;;",
        ]
        .concat();
        let src = src.as_str();
        let u = unit(src);
        assert_eq!(u.declarations.len(), 6);
        match &u.declarations[2] {
            Declaration::Alias(a) => {
                assert_eq!(a.name.text(src), Some("V"));
                assert_eq!(a.ty.text(src), Some("vec3<f32>"));
            }
            other => panic!("{other:?}"),
        }
        match &u.declarations[3] {
            Declaration::Struct(s) => {
                assert_eq!(s.members.len(), 2);
                assert_eq!(s.members[0].attributes.len(), 2);
                assert_eq!(s.members[1].ty.text(src), Some("array<i32, 4>"));
                assert_eq!(
                    s.members[0].span.offset,
                    s.members[0].attributes[0].span.offset
                );
            }
            other => panic!("{other:?}"),
        }
        match &u.declarations[5] {
            Declaration::ConstAssert(c) => assert_eq!(c.expression.text(src), Some("1 < 2")),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn body_range_follows_braces_and_attributes() {
        let src = "fn f() @diagnostic(off, x.y) { if (a) { b(); } let c = array<i32, 2>(1, 2); }";
        let f = only_fn(src);
        assert_eq!(f.body.attributes.len(), 1);
        assert_eq!(
            f.body.text(src),
            Some("{ if (a) { b(); } let c = array<i32, 2>(1, 2); }")
        );
    }

    #[test]
    fn empty_and_comment_only_sources() {
        assert!(unit("").declarations.is_empty());
        let u = unit(" // c\n /* x */ ;");
        assert!(u.directives.is_empty() && u.declarations.is_empty());
    }

    #[test]
    fn error_positions_and_messages() {
        assert_eq!(err("const a = 1"), ("expected ';'", 1, 12, 11, 0));
        assert_eq!(err("var x\nfn"), ("expected ';'", 2, 1, 6, 2));
        assert_eq!(err("const = 1;"), ("expected identifier", 1, 7, 6, 1));
        assert_eq!(err("const a 1;"), ("expected '='", 1, 9, 8, 1));
        assert_eq!(err("enable ;"), ("expected identifier", 1, 8, 7, 1));
        assert_eq!(err("enable a b;"), ("expected ';'", 1, 10, 9, 1));
        assert_eq!(err("diagnostic off;"), ("expected '('", 1, 12, 11, 3));
        assert_eq!(err("fn f( {}"), ("expected identifier", 1, 7, 6, 1));
        assert_eq!(err("fn f() "), ("expected '{'", 1, 8, 7, 0));
        assert_eq!(err("fn f() { "), ("unexpected end of source", 1, 10, 9, 0));
        assert_eq!(err("struct S {}"), ("expected identifier", 1, 11, 10, 1));
        assert_eq!(err("struct S { a }"), ("expected ':'", 1, 14, 13, 1));
        assert_eq!(err("alias A = ;"), ("expected type", 1, 11, 10, 1));
        assert_eq!(err("const a = ;"), ("expected expression", 1, 11, 10, 1));
        assert_eq!(err("@a(,) fn f() {}"), ("expected expression", 1, 4, 3, 1));
        assert_eq!(err("123"), ("expected declaration", 1, 1, 0, 3));
        assert_eq!(err("@a"), ("unexpected end of source", 1, 3, 2, 0));
    }

    #[test]
    fn directive_after_declaration_and_misplaced_attributes() {
        assert_eq!(
            err("const a = 1;\nenable f16;"),
            ("directive after declaration", 2, 1, 13, 6)
        );
        assert_eq!(
            err("@a const b = 1;"),
            ("attributes are not allowed here", 1, 4, 3, 5)
        );
        assert_eq!(
            err("@a alias A = i32;"),
            ("attributes are not allowed here", 1, 4, 3, 5)
        );
        assert_eq!(
            err("@a struct S { a: i32 }"),
            ("attributes are not allowed here", 1, 4, 3, 6)
        );
        assert_eq!(
            err("@a const_assert true;"),
            ("attributes are not allowed here", 1, 4, 3, 12)
        );
    }

    #[test]
    fn mismatched_brackets_are_errors() {
        assert_eq!(err("@a((]) fn f() {}"), ("expected expression", 1, 5, 4, 1));
        assert_eq!(err("const a = (1;"), ("expected ')'", 1, 13, 12, 1));
        assert_eq!(err("fn f() { ( }"), ("unexpected token", 1, 12, 11, 1));
        assert_eq!(err("const a = (1"), ("expected ')'", 1, 13, 12, 0));
    }

    #[test]
    fn commas_inside_brackets_are_part_of_expression() {
        for src in [
            "const x = vec2<f32>(1.0, 2.0);",
            "const x = f(a, b);",
            "@a(f(1,2)) fn f() {}",
        ] {
            assert!(parse(src).is_ok(), "{src}");
        }
    }

    #[test]
    fn commas_are_not_part_of_parenthesized_or_index_expressions() {
        assert_eq!(err("const y = (a, b);"), ("expected ')'", 1, 13, 12, 1));
        assert_eq!(err("const x = a[1,2];"), ("expected ']'", 1, 14, 13, 1));
    }

    #[test]
    fn lexical_errors_pass_through() {
        assert_eq!(
            err("const a = /* x"),
            ("unterminated block comment", 1, 11, 10, 2)
        );
        assert_eq!(err("const a = $;"), ("unexpected character", 1, 11, 10, 1));
    }

    fn nested_attribute(depth: usize) -> String {
        format!(
            "@a({}1{}) fn f() {{}}",
            "(".repeat(depth),
            ")".repeat(depth)
        )
    }

    #[test]
    fn nesting_limit_in_expressions() {
        assert!(parse(&nested_attribute(MAX_NESTING_DEPTH)).is_ok());
        let e = parse(&nested_attribute(MAX_NESTING_DEPTH + 1)).unwrap_err();
        assert_eq!(e.message(), "nesting too deep");
        let open_only = format!("@a({}", "(".repeat(100_000));
        let e = parse(&open_only).unwrap_err();
        assert_eq!(e.message(), "nesting too deep");
        let at = u32::try_from(3 + MAX_NESTING_DEPTH).unwrap();
        assert_eq!(e.span(), Span::new(at, 1));
    }

    #[test]
    fn nesting_limit_in_blocks() {
        let ok = format!(
            "fn f() {}{}",
            "{".repeat(MAX_NESTING_DEPTH),
            "}".repeat(MAX_NESTING_DEPTH)
        );
        assert!(parse(&ok).is_ok());
        let too = format!("fn f() {}", "{".repeat(MAX_NESTING_DEPTH + 1));
        assert_eq!(parse(&too).unwrap_err().message(), "nesting too deep");
        let huge = format!("fn f() {}", "{".repeat(100_000));
        assert_eq!(parse(&huge).unwrap_err().message(), "nesting too deep");
        let mixed = format!("fn f() {{ _ = a{}", "[a".repeat(100_000));
        assert_eq!(parse(&mixed).unwrap_err().message(), "nesting too deep");
    }

    #[test]
    fn messages_never_echo_input() {
        let mark = "zqxmarker";
        let inputs = [
            format!("fn {mark}("),
            format!("var {mark} : ;"),
            format!("const {mark};"),
            format!("struct {mark} {{}}"),
            format!("@{mark} const a = 1;"),
            format!("enable {mark} {mark};"),
            mark.to_string(),
            format!("alias {mark} = ;"),
            format!("const a = ({mark};"),
            format!("const a = 1;\nenable {mark};"),
            format!("fn f() {{ {mark} ]"),
        ];
        for src in &inputs {
            let e = parse(src).expect_err(src);
            assert!(e.message().len() <= 128);
            assert!(!e.message().contains(mark), "{src}");
            let d = e.to_diagnostic(src);
            assert!(!d.message.contains(mark));
        }
    }

    #[test]
    fn pseudo_random_inputs_hold_invariants() {
        let alphabet: Vec<&str> = vec![
            "@",
            "(",
            ")",
            "{",
            "}",
            "[",
            "]",
            "<",
            ">",
            ",",
            ";",
            ":",
            "=",
            "->",
            ".",
            "fn",
            "var",
            "struct",
            "const",
            "alias",
            "override",
            "enable",
            "requires",
            "diagnostic",
            "const_assert",
            "a",
            "b",
            "f32",
            "1",
            " ",
            "\n",
            "$",
            "変",
            "/*",
            "//",
        ];
        let mut state: u64 = 0x0fed_cba9_8765_4321;
        let mut next = || {
            state = state
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407);
            usize::try_from(state >> 33).unwrap()
        };
        let (mut ok, mut bad) = (0, 0);
        for _ in 0..6000 {
            let n = next() % 20;
            let src: String = (0..n).map(|_| alphabet[next() % alphabet.len()]).collect();
            match parse(&src) {
                Ok(_) => ok += 1,
                Err(e) => {
                    bad += 1;
                    assert!(e.message().len() <= 128);
                    let end = e.span().end().unwrap();
                    assert!(usize::try_from(end).unwrap() <= src.len(), "{src:?}");
                    assert!(e.to_diagnostic(&src).location.is_some(), "{src:?}");
                }
            }
        }
        assert!(ok > 50 && bad > 50, "ok={ok} bad={bad}");
    }

    /// 木の形を括弧つきの文字列にする（試験用）。
    fn show(e: &Expression, src: &str) -> String {
        match &e.kind {
            ExpressionKind::Literal(Literal::Bool(b)) => b.to_string(),
            ExpressionKind::Literal(Literal::Number(k)) => {
                format!("{}:{k:?}", e.text(src).unwrap())
            }
            ExpressionKind::Identifier(i) => show_ident(i, src),
            ExpressionKind::Call(c) => {
                let args: Vec<String> = c.arguments.iter().map(|a| show(a, src)).collect();
                format!("call({} [{}])", show_ident(&c.callee, src), args.join(" "))
            }
            ExpressionKind::Paren(inner) => format!("paren({})", show(inner, src)),
            ExpressionKind::Unary(u) => {
                let ops: Vec<String> = u
                    .operators
                    .iter()
                    .map(|o| format!("{:?}", o.operator))
                    .collect();
                format!("unary([{}] {})", ops.join(" "), show(&u.operand, src))
            }
            ExpressionKind::Postfix(p) => {
                let acc: Vec<String> = p
                    .accessors
                    .iter()
                    .map(|a| match a {
                        Accessor::Index { index, .. } => format!("[{}]", show(index, src)),
                        Accessor::Member(m) => format!(".{}", m.text(src).unwrap()),
                    })
                    .collect();
                format!("post({} {})", show(&p.base, src), acc.join(""))
            }
            ExpressionKind::Binary(b) => {
                let rest: Vec<String> = b
                    .rest
                    .iter()
                    .map(|r| format!("{:?} {}", r.operator, show(&r.operand, src)))
                    .collect();
                format!("bin({} | {})", show(&b.first, src), rest.join(" | "))
            }
        }
    }

    fn show_ident(i: &TemplateElaboratedIdent, src: &str) -> String {
        let name = i.name.text(src).unwrap();
        match &i.template_list {
            Some(t) => {
                let args: Vec<String> = t.arguments.iter().map(|a| show(a, src)).collect();
                format!("{name}<{}>", args.join(" "))
            }
            None => name.to_string(),
        }
    }

    /// `const x = <expr>;` の式の形。
    fn shape(expr: &str) -> String {
        let src = format!("const x = {expr};");
        match unit(&src).declarations.into_iter().next() {
            Some(Declaration::Const(c)) => show(&c.initializer, &src),
            other => panic!("{other:?}"),
        }
    }

    // TASK-1617: 優先順位と左結合
    #[test]
    fn precedence_and_associativity() {
        assert_eq!(
            shape("a + b * c - d"),
            "bin(a | Add bin(b | Multiply c) | Subtract d)"
        );
        assert_eq!(shape("a * b / c"), "bin(a | Multiply b | Divide c)");
        assert_eq!(shape("a % b"), "bin(a | Modulo b)");
        assert_eq!(shape("-a * b"), "bin(unary([Negation] a) | Multiply b)");
        assert_eq!(shape("!a == b"), "bin(unary([LogicalNot] a) | Equal b)");
        assert_eq!(
            shape("(a << b) + c"),
            "bin(paren(bin(a | ShiftLeft b)) | Add c)"
        );
        assert_eq!(
            shape("a + b < c * d"),
            "bin(bin(a | Add b) | LessThan bin(c | Multiply d))"
        );
        assert_eq!(shape("a >> 1"), "bin(a | ShiftRight 1:AbstractInt)");
    }

    // TASK-1617: 組み合わせの制限
    #[test]
    fn combination_restrictions() {
        for ok in [
            "const x = a & b & c;",
            "const x = a | b | c;",
            "const x = a ^ b ^ c;",
            "const x = a && b && c;",
            "const x = a || b || c;",
            "const x = a < b;",
            "const x = a << b;",
            "const x = a < b && c > d;",
        ] {
            assert!(parse(ok).is_ok(), "{ok}");
        }
        assert_eq!(err("const x = a & b | c;"), ("expected ';'", 1, 17, 16, 1));
        assert_eq!(
            err("const x = a && b || c;"),
            ("expected ';'", 1, 18, 17, 2)
        );
        assert_eq!(
            err("const x = a || b && c;"),
            ("expected ';'", 1, 18, 17, 2)
        );
        assert_eq!(err("const x = a < b < c;"), ("expected ';'", 1, 17, 16, 1));
        assert_eq!(err("const x = a & b + c;"), ("expected ';'", 1, 17, 16, 1));
        assert_eq!(err("const x = a + b & c;"), ("expected ';'", 1, 17, 16, 1));
        assert_eq!(
            err("const x = a << b << c;"),
            ("expected ';'", 1, 18, 17, 2)
        );
        assert_eq!(err("const x = a << b + c;"), ("expected ';'", 1, 18, 17, 1));
        // WGSL の文法では shift の両辺は単項式。加減算・乗算と混ぜる形は括弧が要り拒否が正しい。
        assert_eq!(err("const x = a + b << c;"), ("expected ';'", 1, 17, 16, 2));
        assert_eq!(err("const x = a << b * c;"), ("expected ';'", 1, 18, 17, 1));
        assert_eq!(
            err("const x = a == b == c;"),
            ("expected ';'", 1, 18, 17, 2)
        );
    }

    // TASK-1617: 前置・後置の並び
    #[test]
    fn unary_and_postfix_sequences() {
        assert_eq!(
            shape("-!~*&a"),
            "unary([Negation LogicalNot Complement Indirection AddressOf] a)"
        );
        assert_eq!(shape("a.b[0].c"), "post(a .b[0:AbstractInt].c)");
        assert_eq!(shape("-a.b"), "unary([Negation] post(a .b))");
        assert_eq!(shape("(a)[1]"), "post(paren(a) [1:AbstractInt])");
        assert_eq!(shape("f(x).y"), "post(call(f [x]) .y)");
    }

    // TASK-1617: 呼び出し
    #[test]
    fn calls() {
        assert_eq!(shape("f()"), "call(f [])");
        assert_eq!(shape("f(a, b,)"), "call(f [a b])");
        assert_eq!(
            shape("vec4<f32>(1.0)"),
            "call(vec4<f32> [1.0:AbstractFloat])"
        );
        assert_eq!(err("const x = (a)(b);"), ("expected ';'", 1, 14, 13, 1));
        assert_eq!(err("const x = f(x)(y);"), ("expected ';'", 1, 15, 14, 1));
        assert_eq!(err("const x = f(a b);"), ("expected ')'", 1, 15, 14, 1));
        assert_eq!(err("const x = f(a"), ("expected ')'", 1, 14, 13, 0));
    }

    // TASK-1617: リテラル
    #[test]
    fn literals() {
        assert_eq!(shape("true"), "true");
        assert_eq!(shape("false"), "false");
        for (src, kind) in [
            ("1", "AbstractInt"),
            ("1i", "I32"),
            ("1u", "U32"),
            ("1.5", "AbstractFloat"),
            ("1f", "F32"),
            ("1h", "F16"),
        ] {
            assert_eq!(shape(src), format!("{src}:{kind}"));
        }
    }

    // TASK-1617: テンプレート引数と比較の区別
    #[test]
    fn template_arguments_versus_comparison() {
        assert_eq!(shape("a<b>(c)"), "call(a<b> [c])");
        assert_eq!(
            shape("a < b || c > d"),
            "bin(bin(a | LessThan b) | ShortCircuitOr bin(c | GreaterThan d))"
        );
        assert_eq!(
            shape("(a < b) > c"),
            "bin(paren(bin(a | LessThan b)) | GreaterThan c)"
        );
        assert_eq!(
            shape("array<vec4<f32>, 4>(a)"),
            "call(array<vec4<f32> 4:AbstractInt> [a])"
        );
    }

    // TASK-1617: 型のテンプレート引数が式の木になる
    #[test]
    fn types_hold_expression_trees() {
        let src = "var<private> a: array<vec4<f32>, 4>;\nalias P = ptr<function, i32>;\nstruct S { x: atomic<u32>, y: array<i32, N * 2> }";
        let u = unit(src);
        let Declaration::Variable(v) = &u.declarations[0] else {
            panic!()
        };
        let args = &v
            .ty
            .as_ref()
            .unwrap()
            .template_list
            .as_ref()
            .unwrap()
            .arguments;
        assert_eq!(show(&args[0], src), "vec4<f32>");
        assert_eq!(show(&args[1], src), "4:AbstractInt");
        let Declaration::Alias(a) = &u.declarations[1] else {
            panic!()
        };
        let args = &a.ty.template_list.as_ref().unwrap().arguments;
        assert_eq!(show(&args[0], src), "function");
        assert_eq!(show(&args[1], src), "i32");
        let Declaration::Struct(s) = &u.declarations[2] else {
            panic!()
        };
        let args = &s.members[0].ty.template_list.as_ref().unwrap().arguments;
        assert_eq!(show(&args[0], src), "u32");
        let args = &s.members[1].ty.template_list.as_ref().unwrap().arguments;
        assert_eq!(show(&args[1], src), "bin(N | Multiply 2:AbstractInt)");
    }

    // TASK-1617: 属性の引数が式の木になる
    #[test]
    fn attribute_arguments_are_trees() {
        let src = "@workgroup_size(N * 2, (1 + 1)) fn f() {}";
        let f = only_fn(src);
        let args = f.attributes[0].arguments.as_ref().unwrap();
        assert_eq!(show(&args[0], src), "bin(N | Multiply 2:AbstractInt)");
        assert_eq!(
            show(&args[1], src),
            "paren(bin(1:AbstractInt | Add 1:AbstractInt))"
        );
    }

    // TASK-1617: 式の誤りの位置
    #[test]
    fn expression_error_positions() {
        assert_eq!(err("const x = 1 +;"), ("expected expression", 1, 14, 13, 1));
        assert_eq!(err("const x = a[;"), ("expected expression", 1, 13, 12, 1));
        assert_eq!(err("const x = a[1;"), ("expected ']'", 1, 14, 13, 1));
        assert_eq!(err("const x = a[1"), ("expected ']'", 1, 14, 13, 0));
        assert_eq!(err("const x = a."), ("expected identifier", 1, 13, 12, 0));
        assert_eq!(err("const x = -"), ("expected expression", 1, 12, 11, 0));
        assert_eq!(err("const x = ("), ("expected expression", 1, 12, 11, 0));
    }

    fn balanced(open: &str, close: &str, leaf: &str, depth: usize) -> String {
        format!(
            "const x = {}{leaf}{};",
            open.repeat(depth),
            close.repeat(depth)
        )
    }

    // TASK-1617: 深さの上限（括弧・呼び出し・添字・テンプレート引数）
    #[test]
    fn nesting_limit_per_construct() {
        let n = MAX_NESTING_DEPTH;
        let kinds = [
            ("(", ")", "1", "paren"),
            ("f(", ")", "1", "call"),
            ("a[", "]", "1", "index"),
            ("t<", ">", "a", "template"),
        ];
        for (open, close, leaf, name) in kinds {
            assert!(parse(&balanced(open, close, leaf, n)).is_ok(), "{name}");
            let e = parse(&balanced(open, close, leaf, n + 1)).unwrap_err();
            assert_eq!(e.message(), "nesting too deep", "{name}");
            let huge = parse(&balanced(open, close, leaf, 100_000)).unwrap_err();
            assert_eq!(huge.message(), "nesting too deep", "{name}");
        }
        let e = parse(&balanced("(", ")", "1", n + 1)).unwrap_err();
        assert_eq!(e.span(), Span::new(u32::try_from(10 + n).unwrap(), 1));
        let open_only = format!("const x = {}", "(".repeat(100_000));
        assert_eq!(parse(&open_only).unwrap_err().message(), "nesting too deep");
    }

    // TASK-1617: 長い鎖でスタックを使い切らない（5 入力とも入れ子の深さは 0 か 1 なので必ず受理される）
    #[test]
    fn long_chains_do_not_overflow_the_stack() {
        let n = 100_000;
        let chains = [
            format!("const x = a{};", "+a".repeat(n)),
            format!("const x = {}x;", "!".repeat(n)),
            format!("const x = a{};", ".b".repeat(n)),
            format!("const x = a{};", "[0]".repeat(n)),
            format!("const x = f(1{});", ",1".repeat(n)),
        ];
        for src in &chains {
            let unit = parse(src).unwrap();
            let copy = unit.clone();
            assert_eq!(copy, unit);
            assert!(!format!("{unit:?}").is_empty());
        }
    }

    // TASK-1617: 式の誤りの文言は入力の断片を含まない
    #[test]
    fn expression_messages_never_echo_input() {
        let mark = "zqxmarker";
        let inputs = [
            format!("const x = {mark} +;"),
            format!("const x = {mark}[{mark};"),
            format!("const x = f({mark} {mark});"),
            format!("const x = ({mark};"),
            format!("const x = {mark}.;"),
            format!("const x = {mark} < {mark} < {mark};"),
        ];
        for src in &inputs {
            let e = parse(src).expect_err(src);
            assert!(e.message().len() <= 128);
            assert!(!e.message().contains(mark), "{src}");
            assert!(!e.to_diagnostic(src).message.contains(mark));
        }
    }

    // TASK-1617: 式の記号を混ぜた擬似乱数の入力
    #[test]
    fn pseudo_random_expressions_hold_invariants() {
        let alphabet: Vec<&str> = vec![
            "a", "b", "1", "1.5", "true", "(", ")", "[", "]", "<", ">", ",", ".", "+", "-", "*",
            "/", "%", "&", "|", "^", "!", "~", "&&", "||", "==", "<<", ">>", " ", "f", "vec4",
        ];
        let mut state: u64 = 0x1357_9bdf_2468_ace0;
        let mut next = || {
            state = state
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407);
            usize::try_from(state >> 33).unwrap()
        };
        let (mut ok, mut bad) = (0, 0);
        for _ in 0..6000 {
            let n = next() % 14;
            let body: String = (0..n).map(|_| alphabet[next() % alphabet.len()]).collect();
            let src = format!("const a = {body};");
            match parse(&src) {
                Ok(_) => ok += 1,
                Err(e) => {
                    bad += 1;
                    assert!(e.message().len() <= 128);
                    assert!(e.to_diagnostic(&src).location.is_some(), "{src:?}");
                }
            }
        }
        assert!(ok > 50 && bad > 50, "ok={ok} bad={bad}");
    }

    fn stmts(src: &str) -> Vec<Statement> {
        let full = format!("fn f() {{ {src} }}");
        only_fn(&full).body.statements
    }

    fn kind_names(src: &str) -> Vec<&'static str> {
        stmts(src)
            .iter()
            .map(|s| match &s.kind {
                StatementKind::Block(_) => "block",
                StatementKind::Return(_) => "return",
                StatementKind::If(_) => "if",
                StatementKind::Switch(_) => "switch",
                StatementKind::Loop(_) => "loop",
                StatementKind::For(_) => "for",
                StatementKind::While(_) => "while",
                StatementKind::Call(_) => "call",
                StatementKind::Let(_) => "let",
                StatementKind::Variable(_) => "var",
                StatementKind::Const(_) => "const",
                StatementKind::ConstAssert(_) => "const_assert",
                StatementKind::Assignment(_) => "assign",
                StatementKind::Increment(_) => "inc",
                StatementKind::Decrement(_) => "dec",
                StatementKind::Break => "break",
                StatementKind::Continue => "continue",
                StatementKind::Discard => "discard",
            })
            .collect()
    }

    // TASK-1617: 文の種類ごとに木の種類を確かめる。
    #[test]
    fn statement_kinds() {
        let src = [
            "return; return 1; let a: i32 = 1; var<function> b: f32; var c = 2;",
            "const d = 3; const_assert true; f(1); array<i32, 2>(1, 2); x = 1;",
            "x++; x--; _ = f(); break; continue; discard; { } ;;",
        ]
        .join(" ");
        let src = src.as_str();
        assert_eq!(
            kind_names(src),
            [
                "return",
                "return",
                "let",
                "var",
                "var",
                "const",
                "const_assert",
                "call",
                "call",
                "assign",
                "inc",
                "dec",
                "assign",
                "break",
                "continue",
                "discard",
                "block"
            ]
        );
    }

    // TASK-1617: 複合代入 10 種と左辺の形。
    #[test]
    fn assignments() {
        let ops = [
            ("=", AssignmentOperator::Assign),
            ("+=", AssignmentOperator::Add),
            ("-=", AssignmentOperator::Subtract),
            ("*=", AssignmentOperator::Multiply),
            ("/=", AssignmentOperator::Divide),
            ("%=", AssignmentOperator::Modulo),
            ("&=", AssignmentOperator::And),
            ("|=", AssignmentOperator::Or),
            ("^=", AssignmentOperator::Xor),
            ("<<=", AssignmentOperator::ShiftLeft),
            (">>=", AssignmentOperator::ShiftRight),
        ];
        for (text, op) in ops {
            let src = format!("a[i].b {text} 2;");
            let st = stmts(&src);
            match &st[0].kind {
                StatementKind::Assignment(a) => {
                    assert_eq!(a.operator, op, "{text}");
                    assert!(a.target.is_some());
                }
                other => panic!("{other:?}"),
            }
        }
        for lhs in ["*p", "(*p).x", "&a", "*(p)", "((a))[0]", "a.b.c[1][2]"] {
            let src = format!("{lhs} = 1;");
            assert_eq!(kind_names(&src), ["assign"], "{lhs}");
        }
        match &stmts("_ = 1;")[0].kind {
            StatementKind::Assignment(a) => assert!(a.target.is_none()),
            other => panic!("{other:?}"),
        }
    }

    // TASK-1617: if・else if・else は鎖を Vec に並べる。
    #[test]
    fn if_chain() {
        let st =
            stmts("@diagnostic(off, x.y) if a { } else if b { } else if (c) { return; } else { }");
        match &st[0].kind {
            StatementKind::If(i) => {
                assert_eq!(i.attributes.len(), 1);
                assert_eq!(i.else_ifs.len(), 2);
                assert!(i.otherwise.is_some());
                assert_eq!(i.else_ifs[1].body.statements.len(), 1);
            }
            other => panic!("{other:?}"),
        }
    }

    // TASK-1617: 制御文の本体の `{` の前の属性を Block に保持する。
    #[test]
    fn control_bodies_accept_attributes() {
        let src = [
            "if a @diagnostic(off, x.y) { } else if b @diagnostic(off, x.y) { }",
            "else @diagnostic(off, x.y) { }",
            "while a @diagnostic(off, x.y) { } for (;;) @diagnostic(off, x.y) { }",
            "switch x { case 1, @diagnostic(off, x.y) { } case 2: @diagnostic(off, x.y) { }",
            "default @diagnostic(off, x.y) { } }",
        ]
        .join(" ");
        let st = stmts(&src);
        assert_eq!(st.len(), 4);
        match &st[0].kind {
            StatementKind::If(i) => {
                assert_eq!(i.body.attributes.len(), 1);
                assert_eq!(i.else_ifs[0].body.attributes.len(), 1);
                assert_eq!(i.otherwise.as_ref().unwrap().attributes.len(), 1);
            }
            other => panic!("{other:?}"),
        }
        match &st[3].kind {
            StatementKind::Switch(s) => {
                assert!(s.clauses.iter().all(|c| c.body.attributes.len() == 1));
            }
            other => panic!("{other:?}"),
        }
        let bad = "fn f() { if a @diagnostic(off, x.y) return; }";
        assert!(parse(bad).is_err());
    }

    // TASK-1617: 通常の文の宣言の範囲は末尾の `;` を含む。
    #[test]
    fn local_declaration_span_includes_semicolon() {
        let src = "let a = 1; var b = 2; const c = 3; const_assert true;";
        let full = format!("fn f() {{ {src} }}");
        let base = 9u32;
        let st = only_fn(&full).body.statements;
        let spans: Vec<_> = st
            .iter()
            .map(|s| match &s.kind {
                StatementKind::Let(d) => d.span,
                StatementKind::Variable(d) => d.span,
                StatementKind::Const(d) => d.span,
                StatementKind::ConstAssert(d) => d.span,
                other => panic!("{other:?}"),
            })
            .collect();
        let ends = [10u32, 21, 34, 53];
        for (sp, e) in spans.iter().zip(ends) {
            assert_eq!(sp.end(), Some(base + e));
        }
    }

    // TASK-1617: switch の節（複数の選択子・default・省略できる `:`・末尾の `,`）。
    #[test]
    fn switch_clauses() {
        let st = stmts(
            "switch x { case 1, 2, { } case 3: { break; } case default { } default: { } default { } }",
        );
        match &st[0].kind {
            StatementKind::Switch(s) => {
                assert_eq!(s.clauses.len(), 5);
                assert_eq!(s.clauses[0].selectors.len(), 2);
                assert!(matches!(
                    s.clauses[2].selectors[0],
                    CaseSelector::Default(_)
                ));
                assert!(matches!(
                    s.clauses[3].selectors[0],
                    CaseSelector::Default(_)
                ));
            }
            other => panic!("{other:?}"),
        }
        let st = stmts("@a switch x @b { default { } }");
        match &st[0].kind {
            StatementKind::Switch(s) => {
                assert_eq!((s.attributes.len(), s.body_attributes.len()), (1, 1));
            }
            other => panic!("{other:?}"),
        }
    }

    // TASK-1617: loop・continuing・break if。
    #[test]
    fn loop_continuing_break_if() {
        let st = stmts("loop { a(); continuing { b(); break if c; } }");
        match &st[0].kind {
            StatementKind::Loop(l) => {
                assert_eq!(l.body.statements.len(), 1);
                let c = l.continuing.as_ref().unwrap();
                assert_eq!(c.body.statements.len(), 1);
                assert!(c.break_if.is_some());
            }
            other => panic!("{other:?}"),
        }
        let st = stmts("@a loop @b { break; continuing { } }");
        match &st[0].kind {
            StatementKind::Loop(l) => {
                assert_eq!(l.attributes.len(), 1);
                assert_eq!(l.body.attributes.len(), 1);
                assert!(l.continuing.as_ref().unwrap().break_if.is_none());
            }
            other => panic!("{other:?}"),
        }
    }

    // TASK-1617: for の頭の 3 欄の有無と while。
    #[test]
    fn for_and_while() {
        for (head, init, cond, upd) in [
            (";;", false, false, false),
            ("var i = 0; i < 4; i++", true, true, true),
            ("let i = 0;; i += 1", true, false, true),
            (";a;f()", false, true, true),
            ("i = 0;;", true, false, false),
        ] {
            let st = stmts(&format!("for ({head}) {{ }}"));
            match &st[0].kind {
                StatementKind::For(f) => {
                    assert_eq!(
                        (
                            f.initializer.is_some(),
                            f.condition.is_some(),
                            f.update.is_some()
                        ),
                        (init, cond, upd),
                        "{head}"
                    );
                }
                other => panic!("{other:?}"),
            }
        }
        assert_eq!(kind_names("@a while x < 2 { }"), ["while"]);
    }

    // TASK-1617: 文の誤りの文言と位置。
    #[test]
    fn statement_error_positions() {
        let cases = [
            ("fn f() { return 1 }", ("expected ';'", 1, 19, 18, 1)),
            ("fn f() { else {} }", ("unexpected token", 1, 10, 9, 4)),
            ("fn f() { case 1: {} }", ("unexpected token", 1, 10, 9, 4)),
            (
                "fn f() { continuing {} }",
                ("unexpected token", 1, 10, 9, 10),
            ),
            (
                "fn f() { @a return; }",
                ("attributes are not allowed here", 1, 13, 12, 6),
            ),
            ("fn f() { ; ] }", ("expected statement", 1, 12, 11, 1)),
            (
                "fn f() { a }",
                ("expected assignment operator", 1, 12, 11, 1),
            ),
            ("fn f() { _ += 1; }", ("expected '='", 1, 12, 11, 2)),
            ("fn f() { a<b>; }", ("expected '('", 1, 14, 13, 1)),
            (
                "fn f() { switch a { } }",
                ("expected 'case' or 'default'", 1, 21, 20, 1),
            ),
            (
                "fn f() { loop { continuing {} a(); } }",
                ("expected '}'", 1, 31, 30, 1),
            ),
            (
                "fn f() { loop { continuing { break if a; b(); } } }",
                ("expected '}'", 1, 42, 41, 1),
            ),
            ("fn f() { break if a; }", ("expected ';'", 1, 16, 15, 2)),
            (
                "fn f() { for (a b) { } }",
                ("expected assignment operator", 1, 17, 16, 1),
            ),
            (
                "fn f() { for (;;a=1;) { } }",
                ("expected ')'", 1, 20, 19, 1),
            ),
            (
                "fn f() { for (;; let a = 1) { } }",
                ("expected statement", 1, 18, 17, 3),
            ),
            ("fn f() { let a; }", ("expected '='", 1, 15, 14, 1)),
            ("fn f() { if a { } else }", ("expected '{'", 1, 24, 23, 1)),
            ("fn f() { x = ", ("expected expression", 1, 14, 13, 0)),
        ];
        for (src, want) in cases {
            assert_eq!(err(src), want, "{src}");
        }
        assert_eq!(
            err("fn f() { loop { "),
            ("unexpected end of source", 1, 17, 16, 0)
        );
        assert_eq!(
            err("fn f() { loop { continuing { "),
            ("unexpected end of source", 1, 30, 29, 0)
        );
    }

    // TASK-1617: 構文ごとの入れ子の深さ。本体の `{` も 1 と数える。
    #[test]
    fn statement_nesting_limit() {
        let wraps = [
            ("{ ", " }"),
            ("if a { ", " }"),
            ("while a { ", " }"),
            ("for (;;) { ", " }"),
            ("loop { ", " }"),
            ("switch a { default { ", " } }"),
        ];
        for (open, close) in wraps {
            // 各 wrap が使う深さ（`{` の数）。
            let per = open.matches('{').count();
            let ok_n = (MAX_NESTING_DEPTH - 1) / per;
            let src = format!("fn f() {{ {}{}", open.repeat(ok_n), close.repeat(ok_n));
            let src = format!("{src} }}");
            assert!(parse(&src).is_ok(), "{open} ok");
            let bad_n = ok_n + 1;
            let src = format!("fn f() {{ {}{} }}", open.repeat(bad_n), close.repeat(bad_n));
            assert_eq!(
                parse(&src).unwrap_err().message(),
                "nesting too deep",
                "{open}"
            );
        }
        let lhs = |n: usize| format!("fn f() {{ {}a{} = 1; }}", "(".repeat(n), ")".repeat(n));
        assert!(parse(&lhs(MAX_NESTING_DEPTH - 1)).is_ok());
        assert_eq!(
            parse(&lhs(MAX_NESTING_DEPTH)).unwrap_err().message(),
            "nesting too deep"
        );
        // 複文と式の括弧を混ぜた上限ちょうどの入力。
        let mixed = format!(
            "fn f() {{ {}x = {}1{};{} }}",
            "{ ".repeat(60),
            "(".repeat(67),
            ")".repeat(67),
            " }".repeat(60)
        );
        assert!(parse(&mixed).is_ok());
        let mixed = mixed.replacen("((", "(((", 1).replacen("))", ")))", 1);
        assert_eq!(parse(&mixed).unwrap_err().message(), "nesting too deep");
    }

    // TASK-1617: 長い並びは再帰せず、スタックを使い切らない。
    #[test]
    fn long_statement_lists_do_not_overflow_the_stack() {
        let n = 100_000;
        let inputs = [
            format!("fn f() {{ if a {{ }}{} }}", " else if b { }".repeat(n)),
            format!("fn f() {{ {} }}", "a = 1;".repeat(n)),
            format!("fn f() {{ switch a {{ {} }} }}", "case 1 { }".repeat(n)),
        ];
        for src in &inputs {
            let unit = parse(src).unwrap();
            let copy = unit.clone();
            assert!(unit == copy);
            assert!(!format!("{unit:?}").is_empty());
        }
    }
}
