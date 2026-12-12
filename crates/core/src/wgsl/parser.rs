//! 指示・属性・宣言の構文の解析（TASK-1617）。
//!
//! [`parse`] は [`tokenize`] の結果から空白とコメントを外した列を読み、翻訳単位を作る。
//! 式と関数の本体は字句の範囲として切り出し、中を木にしない。
//! 再帰を使わず、括弧の対応は [`MAX_NESTING_DEPTH`] までの `Vec` で数える。
//! 最初の誤りで止まり、文言は入力の断片を含まない固定の句。

use super::ast::{
    AliasDecl, Attribute, Block, ConstAssertDecl, ConstDecl, Declaration, DiagnosticControl,
    Directive, Expression, ExtensionList, FunctionDecl, Ident, OverrideDecl, Parameter, ReturnType,
    StructDecl, StructMember, TemplateList, TranslationUnit, TypeSpecifier, VariableDecl,
};
use super::error::SyntaxError;
use super::lexer::{Symbol, Token, TokenKind, tokenize};
use super::span::Span;

/// 括弧・テンプレート引数・ブロックの入れ子の深さの上限。超えると `nesting too deep`。
pub const MAX_NESTING_DEPTH: usize = 128;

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
    }
    .translation_unit()
}

/// 開きの記号に対応する閉じの記号。
fn closer_of(symbol: Symbol) -> Option<Symbol> {
    match symbol {
        Symbol::ParenLeft => Some(Symbol::ParenRight),
        Symbol::BracketLeft => Some(Symbol::BracketRight),
        Symbol::TemplateArgsStart => Some(Symbol::TemplateArgsEnd),
        _ => None,
    }
}

fn is_closer(symbol: Symbol) -> bool {
    matches!(
        symbol,
        Symbol::ParenRight | Symbol::BracketRight | Symbol::TemplateArgsEnd
    )
}

/// 式を終わらせる記号（括弧の外にあるとき）。
fn ends_expression(symbol: Symbol) -> bool {
    matches!(
        symbol,
        Symbol::Comma
            | Symbol::Semicolon
            | Symbol::BraceLeft
            | Symbol::BraceRight
            | Symbol::Equal
            | Symbol::Colon
            | Symbol::At
            | Symbol::Arrow
            | Symbol::PlusPlus
            | Symbol::MinusMinus
            | Symbol::PlusEqual
            | Symbol::MinusEqual
            | Symbol::TimesEqual
            | Symbol::DivisionEqual
            | Symbol::ModuloEqual
            | Symbol::AndEqual
            | Symbol::OrEqual
            | Symbol::XorEqual
            | Symbol::ShiftRightAssign
            | Symbol::ShiftLeftAssign
    )
}

struct Parser<'a> {
    source: &'a str,
    tokens: Vec<Token>,
    pos: usize,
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

    /// 式を字句の範囲として切り出す。括弧の外の区切りか閉じで止まる。
    fn expression(&mut self) -> PResult<Expression> {
        let start = self.pos;
        let mut stack: Vec<Symbol> = Vec::new();
        loop {
            let Some(token) = self.peek() else {
                if stack.is_empty() {
                    break;
                }
                return Err(self.error_here("unexpected end of source"));
            };
            if let TokenKind::Symbol(symbol) = token.kind {
                if let Some(close) = closer_of(symbol) {
                    if stack.len() >= MAX_NESTING_DEPTH {
                        return Err(SyntaxError::new("nesting too deep", token.span));
                    }
                    stack.push(close);
                } else if is_closer(symbol) {
                    match stack.last() {
                        Some(&top) if top == symbol => {
                            stack.pop();
                        }
                        Some(_) => return Err(SyntaxError::new("unexpected token", token.span)),
                        None => break,
                    }
                } else if ends_expression(symbol) {
                    if stack.is_empty() {
                        break;
                    }
                    // 括弧の内側では引数の区切りの `,` と `:` を式の一部として読む。
                    if !matches!(symbol, Symbol::Comma | Symbol::Colon) {
                        return Err(SyntaxError::new("unexpected token", token.span));
                    }
                }
            }
            self.advance();
        }
        let first = self.tokens.get(start).filter(|_| self.pos > start);
        match first {
            Some(t) => Ok(Expression {
                span: self.span_from(t.span.offset),
            }),
            None => Err(self.error_here("expected expression")),
        }
    }

    fn template_list(&mut self) -> PResult<TemplateList> {
        let open = self.expect_symbol(Symbol::TemplateArgsStart, "expected '<'")?;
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

    /// `{` から対応する `}` までを字句の範囲として切り出す。
    fn block(&mut self, attributes: Vec<Attribute>) -> PResult<Block> {
        let open = self.expect_symbol(Symbol::BraceLeft, "expected '{'")?;
        let mut stack = vec![Symbol::BraceRight];
        while !stack.is_empty() {
            let Some(token) = self.peek() else {
                return Err(self.error_here("unexpected end of source"));
            };
            if let TokenKind::Symbol(symbol) = token.kind {
                if let Some(close) = closer_of(symbol)
                    .or_else(|| (symbol == Symbol::BraceLeft).then_some(Symbol::BraceRight))
                {
                    if stack.len() >= MAX_NESTING_DEPTH {
                        return Err(SyntaxError::new("nesting too deep", token.span));
                    }
                    stack.push(close);
                } else if is_closer(symbol) || symbol == Symbol::BraceRight {
                    if stack.last() == Some(&symbol) {
                        stack.pop();
                    } else {
                        return Err(SyntaxError::new("unexpected token", token.span));
                    }
                }
            }
            self.advance();
        }
        Ok(Block {
            attributes,
            span: self.span_from(open.span.offset),
        })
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
        assert_eq!(err("@a((]) fn f() {}"), ("unexpected token", 1, 5, 4, 1));
        assert_eq!(err("const a = (1;"), ("unexpected token", 1, 13, 12, 1));
        assert_eq!(err("fn f() { ( }"), ("unexpected token", 1, 12, 11, 1));
        assert_eq!(
            err("const a = (1"),
            ("unexpected end of source", 1, 13, 12, 0)
        );
    }

    #[test]
    fn commas_inside_brackets_are_part_of_expression() {
        for src in [
            "const x = vec2<f32>(1.0, 2.0);",
            "const x = f(a, b);",
            "const y = (a, b);",
            "const x = a[1,2];",
            "@a(f(1,2)) fn f() {}",
        ] {
            assert!(parse(src).is_ok(), "{src}");
        }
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
        format!("@a({}{}) fn f() {{}}", "(".repeat(depth), ")".repeat(depth))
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
        let mixed = format!("fn f() {{ {} }}", "[".repeat(100_000));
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
}
