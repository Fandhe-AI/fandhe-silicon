//! 検証の段の制御の流れの検査（TASK-1619）。crate の中だけにある。
//!
//! `break`・`continue`・`return` の置き場所、`switch` の `default` の個数、値を返さない経路を、
//! 型を使わない 1 回の再帰で見る。失敗は固定の英語の句と位置で、入力の断片を載せない。
//! 再帰は構文の入れ子の上限の中に収まり、重い腕は別の関数に分けて 1 段の枠を小さくする。

use std::collections::HashMap;

use super::ast::Declaration;
use super::ast::{
    Block, CaseSelector, ForStatement, IfStatement, LoopStatement, Statement, StatementKind,
    SwitchStatement, TranslationUnit, WhileStatement,
};
use super::resolve::SemanticError;
use super::span::Span;
use super::validate::{Budget, TOO_MANY_STEPS};

const BREAK_OUTSIDE: &str = "break is outside of a loop or switch";
const CONTINUE_OUTSIDE: &str = "continue is outside of a loop";
const LEAVES_CONTINUING: &str = "control flow cannot leave a continuing block";
const NO_DEFAULT: &str = "switch has no default clause";
const MANY_DEFAULTS: &str = "switch has more than one default clause";
const NO_RETURN: &str = "function can reach its end without returning a value";

/// `case` の選択子の式の範囲から、その `switch` の通し番号への表。
pub(super) type CaseSpans = HashMap<Span, u32>;

const NEXT: u8 = 1;
const BREAK: u8 = 2;
const CONTINUE: u8 = 4;
const RETURN: u8 = 8;

/// 文の振る舞いの集合（`NEXT`・`BREAK`・`CONTINUE`・`RETURN` のビット和）。
type Behavior = u8;

/// 文が置かれた場所で、ある種の飛び出しが許されるか。
#[derive(Clone, Copy, PartialEq, Eq)]
enum Gate {
    Allowed,
    Outside,
    Continuing,
}

/// 置き場所の文脈。
#[derive(Clone, Copy)]
struct Flow {
    brk: Gate,
    cont: Gate,
    ret: Gate,
}

impl Flow {
    const FUNCTION: Self = Self {
        brk: Gate::Outside,
        cont: Gate::Outside,
        ret: Gate::Allowed,
    };

    /// `loop`・`for`・`while` の本体。
    fn in_loop(self) -> Self {
        Self {
            brk: Gate::Allowed,
            cont: Gate::Allowed,
            ret: self.ret,
        }
    }

    /// `switch` の節の本体。
    fn in_switch(self) -> Self {
        Self {
            brk: Gate::Allowed,
            ..self
        }
    }

    /// `continuing` の本体。
    const CONTINUING: Self = Self {
        brk: Gate::Continuing,
        cont: Gate::Continuing,
        ret: Gate::Continuing,
    };
}

/// 飛び出しの許可 `gate` を照らす。許されなければ `span` で拒否する。
fn gate_check(gate: Gate, outside: &'static str, span: Span) -> Result<(), SemanticError> {
    match gate {
        Gate::Allowed => Ok(()),
        Gate::Outside => Err(SemanticError::new(outside, span)),
        Gate::Continuing => Err(SemanticError::new(LEAVES_CONTINUING, span)),
    }
}

struct Walker<'b> {
    budget: &'b Budget,
    spans: CaseSpans,
    switches: u32,
    /// 今たどっている関数の宣言の添字。
    function: u32,
    /// 関数ごとの最初の `discard` の範囲（宣言の順）。
    discards: Vec<(u32, Span)>,
}

/// 制御の流れの検査の結果。
#[derive(Debug)]
pub(super) struct FlowFacts {
    /// `case` の式の範囲の表。
    pub(super) case_spans: CaseSpans,
    /// 関数ごとの最初の `discard` の範囲。宣言の順で、関数ごとに高々 1 件。
    pub(super) discards: Vec<(u32, Span)>,
}

/// 全部の関数の制御の流れを検査し、`case` の式の範囲の表と `discard` の位置を返す。最初の 1 件で止める。
pub(super) fn check_flow(
    unit: &TranslationUnit,
    budget: &Budget,
) -> Result<FlowFacts, SemanticError> {
    let mut walker = Walker {
        budget,
        spans: HashMap::new(),
        switches: 0,
        function: 0,
        discards: Vec::new(),
    };
    for (index, declaration) in unit.declarations.iter().enumerate() {
        let Declaration::Function(function) = declaration else {
            continue;
        };
        walker.function = u32::try_from(index)
            .map_err(|_| SemanticError::new(TOO_MANY_STEPS, function.name.span))?;
        let behavior = walker.block(&function.body, Flow::FUNCTION)?;
        if function.return_type.is_some() && behavior & NEXT != 0 {
            return Err(SemanticError::new(NO_RETURN, function.name.span));
        }
    }
    Ok(FlowFacts {
        case_spans: walker.spans,
        discards: walker.discards,
    })
}

impl Walker<'_> {
    /// 文の並びを順にたどる。届かない文も置き場所は検査するが、集合には入れない。
    fn block(&mut self, block: &Block, flow: Flow) -> Result<Behavior, SemanticError> {
        let mut set = NEXT;
        for statement in &block.statements {
            let behavior = self.statement(statement, flow)?;
            if set & NEXT != 0 {
                set = (set & !NEXT) | behavior;
            }
        }
        Ok(set)
    }

    /// 振り分けだけを持つ。入れ子を作る腕は別の関数に置く。
    fn statement(&mut self, statement: &Statement, flow: Flow) -> Result<Behavior, SemanticError> {
        self.budget.tick(1, statement.span)?;
        match &statement.kind {
            StatementKind::Block(b) => self.block(b, flow),
            StatementKind::If(s) => self.if_statement(s, flow),
            StatementKind::Switch(s) => self.switch_statement(statement.span, s, flow),
            StatementKind::Loop(s) => self.loop_statement(s, flow),
            StatementKind::For(s) => self.for_statement(s, flow),
            StatementKind::While(s) => self.while_statement(s, flow),
            StatementKind::Discard => {
                self.note_discard(statement.span);
                Ok(NEXT)
            }
            _ => simple_statement(statement, flow),
        }
    }

    /// 今の関数の最初の `discard` だけを覚える。
    #[inline(never)]
    fn note_discard(&mut self, span: Span) {
        if self
            .discards
            .last()
            .is_none_or(|&(f, _)| f != self.function)
        {
            self.discards.push((self.function, span));
        }
    }

    #[inline(never)]
    fn if_statement(&mut self, s: &IfStatement, flow: Flow) -> Result<Behavior, SemanticError> {
        let mut set = self.block(&s.body, flow)?;
        for e in &s.else_ifs {
            set |= self.block(&e.body, flow)?;
        }
        match &s.otherwise {
            Some(b) => set |= self.block(b, flow)?,
            None => set |= NEXT,
        }
        Ok(set)
    }

    #[inline(never)]
    fn switch_statement(
        &mut self,
        span: Span,
        s: &SwitchStatement,
        flow: Flow,
    ) -> Result<Behavior, SemanticError> {
        let id = self.switches;
        self.switches = id
            .checked_add(1)
            .ok_or_else(|| SemanticError::new(TOO_MANY_STEPS, span))?;
        let mut defaults: u32 = 0;
        for clause in &s.clauses {
            for selector in &clause.selectors {
                match selector {
                    CaseSelector::Default(at) => {
                        self.budget.tick(1, *at)?;
                        defaults = defaults
                            .checked_add(1)
                            .ok_or_else(|| SemanticError::new(TOO_MANY_STEPS, *at))?;
                        if defaults > 1 {
                            return Err(SemanticError::new(MANY_DEFAULTS, *at));
                        }
                    }
                    CaseSelector::Expression(e) => {
                        self.budget.tick(1, e.span)?;
                        self.spans.insert(e.span, id);
                    }
                }
            }
        }
        if defaults == 0 {
            return Err(SemanticError::new(NO_DEFAULT, span));
        }
        let inner = flow.in_switch();
        let mut set: Behavior = 0;
        for clause in &s.clauses {
            set |= self.block(&clause.body, inner)?;
        }
        if set & BREAK != 0 {
            set = (set & !BREAK) | NEXT;
        }
        Ok(set)
    }

    #[inline(never)]
    fn loop_statement(&mut self, s: &LoopStatement, flow: Flow) -> Result<Behavior, SemanticError> {
        let mut set = self.block(&s.body, flow.in_loop())?;
        if let Some(continuing) = &s.continuing {
            let after = self.block(&continuing.body, Flow::CONTINUING)?;
            if set & (NEXT | CONTINUE) != 0 {
                set |= after;
                // `break if` は continuing の末尾に届くときだけ抜け道になる。
                if continuing.break_if.is_some() && after & NEXT != 0 {
                    set |= BREAK;
                }
            }
        }
        Ok(leave_loop(set, false))
    }

    #[inline(never)]
    fn for_statement(&mut self, s: &ForStatement, flow: Flow) -> Result<Behavior, SemanticError> {
        if let Some(initializer) = &s.initializer {
            self.statement(initializer, flow)?;
        }
        if let Some(update) = &s.update {
            self.statement(update, flow)?;
        }
        let set = self.block(&s.body, flow.in_loop())?;
        Ok(leave_loop(set, s.condition.is_some()))
    }

    #[inline(never)]
    fn while_statement(
        &mut self,
        s: &WhileStatement,
        flow: Flow,
    ) -> Result<Behavior, SemanticError> {
        let set = self.block(&s.body, flow.in_loop())?;
        Ok(leave_loop(set, true))
    }
}

/// 繰り返しの振る舞い。本体の `NEXT` は先頭へ戻るので落とし、
/// `break` に届く経路があるか条件で抜けうるときだけ `NEXT` を付ける。
fn leave_loop(set: Behavior, exits_by_condition: bool) -> Behavior {
    let next = if exits_by_condition || set & BREAK != 0 {
        NEXT
    } else {
        0
    };
    (set & !(BREAK | CONTINUE | NEXT)) | next
}

/// 入れ子を作らない文。置き場所を照らし、振る舞いを返す。
#[inline(never)]
fn simple_statement(statement: &Statement, flow: Flow) -> Result<Behavior, SemanticError> {
    match &statement.kind {
        StatementKind::Break => {
            gate_check(flow.brk, BREAK_OUTSIDE, statement.span)?;
            Ok(BREAK)
        }
        StatementKind::Continue => {
            gate_check(flow.cont, CONTINUE_OUTSIDE, statement.span)?;
            Ok(CONTINUE)
        }
        StatementKind::Return(_) => {
            gate_check(flow.ret, LEAVES_CONTINUING, statement.span)?;
            Ok(RETURN)
        }
        _ => Ok(NEXT),
    }
}

#[cfg(test)]
mod tests {
    use super::super::check::check_source;
    use super::super::parser::MAX_NESTING_DEPTH;
    use super::super::validate::validate;
    use crate::error::ContractError;

    /// 検査は通り、検証で拒否される。`(行, 列, 句)` を返す。
    fn reject(source: &str) -> (u32, u32, String) {
        let m = check_source(source).unwrap();
        let failure = validate(&m).expect_err("must be rejected");
        let ContractError::ArtifactRejected { kind, reason } = failure.to_contract_error() else {
            panic!("not a rejection");
        };
        assert_eq!(kind, "wgsl");
        assert!(reason.len() <= 128, "{reason}");
        let mut parts = reason.splitn(3, ':');
        let line = parts.next().unwrap().parse().unwrap();
        let col = parts.next().unwrap().parse().unwrap();
        (line, col, parts.next().unwrap().trim().to_string())
    }

    fn accept(source: &str) {
        let m = check_source(source).unwrap();
        assert!(validate(&m).is_ok(), "{source}");
    }

    fn phrase(source: &str) -> String {
        reject(source).2
    }

    // TASK-1619: 置き場所の誤りは位置つきの固定の句で拒否する。
    #[test]
    fn placement_rejections() {
        assert_eq!(
            reject("fn f() { break; }"),
            (1, 10, super::BREAK_OUTSIDE.into())
        );
        assert_eq!(
            phrase("fn f(c: bool) { if c { break; } }"),
            super::BREAK_OUTSIDE
        );
        assert_eq!(phrase("fn f() { continue; }"), super::CONTINUE_OUTSIDE);
        assert_eq!(
            phrase("fn f() { switch 1 { default: { continue; } } }"),
            super::CONTINUE_OUTSIDE
        );
        for body in ["return;", "break;", "continue;"] {
            assert_eq!(
                phrase(&format!(
                    "fn f() {{ loop {{ break; continuing {{ {body} }} }} }}"
                )),
                super::LEAVES_CONTINUING
            );
        }
        assert_eq!(
            phrase("fn f() { loop { break; continuing { switch 1 { default: { continue; } } } } }"),
            super::LEAVES_CONTINUING
        );
        assert_eq!(
            phrase("fn f() { loop { break; continuing { loop { return; } } } }"),
            super::LEAVES_CONTINUING
        );
    }

    // TASK-1619: 許される置き場所は受理する。
    #[test]
    fn placement_accepts() {
        accept(
            "fn f() { loop { break; } for (var i = 0; i < 2; i++) { continue; } while true { break; } }",
        );
        accept("fn f() { switch 1 { default: { break; } } }");
        accept("fn f() { loop { switch 1 { default: { continue; } } break; } }");
        accept("fn f() { loop { break; continuing { loop { break; } } } }");
        accept("fn f() { loop { break; continuing { switch 1 { default: { break; } } } } }");
        accept("fn f(c: bool) { loop { continuing { break if c; } } }");
    }

    // TASK-1619: default の個数と case の重複。
    #[test]
    fn switch_rules() {
        assert_eq!(
            reject("fn f() { switch 1 { case 1: {} } }"),
            (1, 10, super::NO_DEFAULT.into())
        );
        assert_eq!(
            reject("fn f() { switch 1 { default: {} default: {} } }"),
            (1, 33, super::MANY_DEFAULTS.into())
        );
        assert_eq!(
            phrase("fn f() { switch 1 { case 1, default: {} default: {} } }"),
            super::MANY_DEFAULTS
        );
        accept("fn f() { switch 1 { case 1, default: {} } }");
        accept("fn f() { switch 1 { case 1: {} case 2: {} default: {} } }");
        assert_eq!(
            reject("fn f() { switch 1 { case 1: {} case 1: {} default: {} } }"),
            (1, 37, "duplicate case value in switch".into())
        );
        assert_eq!(
            phrase("fn f() { switch 1 { case 1, 1: {} default: {} } }"),
            "duplicate case value in switch"
        );
        assert_eq!(
            phrase("fn f(x: u32) { switch x { case 1: {} case 1u: {} default: {} } }"),
            "duplicate case value in switch"
        );
        assert_eq!(
            phrase(
                "const k = 2;\nfn f() { const j = 2; switch 1 { case k: {} case j: {} default: {} } }"
            ),
            "duplicate case value in switch"
        );
        accept(
            "fn f() { switch 1 { case 1: { switch 2 { case 1: {} default: {} } } default: {} } }",
        );
    }

    // TASK-1619: 値を返さない経路。
    #[test]
    fn missing_return() {
        let bad = [
            "fn f() -> i32 { }",
            "fn f() -> i32 { var a = 1; a = 2; }",
            "fn f() -> i32 { g(); }\nfn g() {}",
            "fn f(c: bool) -> i32 { if c { return 1; } }",
            "fn f(c: bool) -> i32 { if c { return 1; } else {} }",
            "fn f(c: bool) -> i32 { loop { if c { break; } return 1; } }",
            "fn f() -> i32 { for (;;) { break; } }",
            "fn f() -> i32 { for (var i = 0; i < 2; i++) { return 1; } }",
            "fn f() -> i32 { while true { return 1; } }",
            "fn f() -> i32 { switch 1 { default: { break; } } }",
            "fn f(c: bool) -> i32 { switch 1 { default: { if c { break; } return 1; } } }",
        ];
        for source in bad {
            let (_, _, p) = reject(source);
            assert_eq!(p, super::NO_RETURN, "{source}");
        }
        assert_eq!(reject("fn f() -> i32 { }").0, 1);
        assert_eq!(reject("fn f() -> i32 { }").1, 4);
        accept("fn f() -> i32 { return 1; }");
        accept("fn f(c: bool) -> i32 { if c { return 1; } else { return 2; } }");
        accept("fn f() -> i32 { switch 1 { case 1: { return 1; } default: { return 2; } } }");
        assert_eq!(
            phrase("@fragment fn f() -> @location(0) vec4f { discard; }"),
            super::NO_RETURN
        );
        accept("fn f() -> i32 { loop { return 1; } }");
        accept("fn f() -> i32 { loop { } }");
        accept("fn f() -> i32 { for (;;) { } }");
        accept("fn f() -> i32 { loop { return 1; continuing { break if true; } } }");
        accept("fn f() -> i32 { for (;;) { return 1; } }");
        accept("fn f() -> i32 { loop { switch 1 { default: { break; } } return 1; } }");
        accept("fn f() -> i32 { return 1; var a = 1; a = 2; }");
        accept("fn f() -> i32 { return 1; {} }");
        accept("fn f() -> i32 { return 1; let a = 2; }");
        accept("fn f() {}");
    }

    // TASK-1619: 置き場所の誤りは戻り忘れより先に返る。
    #[test]
    fn placement_before_return() {
        assert_eq!(phrase("fn f() -> i32 { break; }"), super::BREAK_OUTSIDE);
    }

    // TASK-1619: 句は入力の識別子を含まない。
    #[test]
    fn no_input_fragments() {
        let (_, _, p) = reject("fn secret_name() -> i32 { }");
        assert!(!p.contains("secret_name"));
    }

    // TASK-1619: 深い入れ子でもスタックを溢れさせない。
    #[test]
    fn deep_nesting() {
        let n = MAX_NESTING_DEPTH - 2;
        accept(&format!(
            "fn f() {{ {}break;{} }}",
            "loop {".repeat(n),
            "}".repeat(n)
        ));
        accept(&format!("fn f() {{ {}{} }}", "{".repeat(n), "}".repeat(n)));
        let c = n / 4;
        accept(&format!(
            "fn f(a: bool) {{ {}{} }}",
            "if a { } else if a {".repeat(c),
            "}".repeat(c)
        ));
        let h = n / 2;
        accept(&format!(
            "fn f() {{ {}{} }}",
            "switch 1 { default: {".repeat(h),
            "}}".repeat(h)
        ));
    }

    // TASK-1619: discard の位置は関数ごとに最初の 1 件だけを宣言の順で返す。
    #[test]
    fn discard_per_function() {
        let m = check_source(
            "fn a() { discard; discard; }\nfn b() {}\nfn c() { if true { discard; } }",
        )
        .unwrap();
        let (unit, _, _) = m.parts();
        let facts = super::check_flow(unit, &super::Budget::with_limit(1000)).unwrap();
        let got: Vec<u32> = facts.discards.iter().map(|d| d.0).collect();
        assert_eq!(got, vec![0, 2]);
        assert!(facts.discards[0].1.offset < facts.discards[1].1.offset);
    }

    // TASK-1619: 手数の上限は固定の句で拒否する。
    #[test]
    fn step_limit() {
        let m = check_source("fn f() { var a = 1; a = 2; a = 3; }").unwrap();
        let (unit, _, _) = m.parts();
        let budget = super::Budget::with_limit(2);
        let e = super::check_flow(unit, &budget).unwrap_err();
        assert_eq!(e.message(), super::TOO_MANY_STEPS);
    }
}
