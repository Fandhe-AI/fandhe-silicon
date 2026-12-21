//! 制御の流れの一様性の判定（TASK-1619）。crate の中だけにある。
//!
//! 文を走査して、行き先の集合・制御の流れの節・合流点での `var` の値を求める。
//! 関数ごとに要約を作り、呼ばれる側から先に解析して呼び出しへ当てる。
//! 再帰は文の入れ子（構文の入れ子の上限の中）だけで、`else if` の鎖は反復で扱う。
//! 失敗は固定の英語の句と位置で、入力の断片を載せない。

use std::collections::{BTreeMap, HashMap};

use super::acceptance::AddressSpace;
use super::ast::{
    Block, CallExpression, ContinuingStatement, Declaration, Expression, IfStatement, Statement,
    StatementKind, SwitchStatement, TranslationUnit,
};
use super::resolve::{Resolution, SemanticError};
use super::span::Span;
use super::typecheck::Checker;
use super::types::Type;
use super::uniformity::{FunctionGraph, NodeId, ParamNodes, RETURN, Root, START, UNKNOWN};
use super::validate::{Budget, TOO_MANY_STEPS};

/// 一様性の要件を満たさない。
pub(super) const UNIFORMITY_VIOLATION: &str = "uniformity requirement is not met";
/// 呼び出し先の要約が無い。
const MISSING_SUMMARY: &str = "function summary is missing";

const NEXT: u8 = 1;
const BREAK: u8 = 2;
const CONTINUE: u8 = 4;
const RETURNS: u8 = 8;

/// `var`（と関数の空間のポインタの仮引数）の値の表。
type Table = BTreeMap<u32, NodeId>;

/// 組み込み関数の一様性の要件。
#[derive(Debug, Clone, Copy)]
pub(super) struct BuiltinRequirement {
    /// 呼び出しの場所の制御の流れが一様でなければならない。
    pub(super) site: bool,
    /// 値が一様でなければならない引数の番号。
    pub(super) args: &'static [usize],
}

impl BuiltinRequirement {
    /// 要件なし。
    pub(super) const NONE: Self = Self {
        site: false,
        args: &[],
    };
}

/// 文の終わり。行き先の集合と、出る制御の流れ。
#[derive(Debug, Clone, Copy)]
struct Exit {
    dest: u8,
    flow: NodeId,
}

/// 関数の空間のポインタの仮引数の、呼び出しの後の中身の依り方。
#[derive(Debug, Clone)]
struct OutSummary {
    unknown: bool,
    args: Vec<bool>,
    contents: Vec<bool>,
}

/// 関数の要約。
#[derive(Debug, Clone)]
pub(super) struct Summary {
    flow: Option<Span>,
    args: Vec<Option<Span>>,
    contents: Vec<Option<Span>>,
    ret_unknown: bool,
    ret_args: Vec<bool>,
    ret_contents: Vec<bool>,
    outs: Vec<Option<OutSummary>>,
}

/// モジュールの全関数の要約。宣言の添字で引く。
#[derive(Debug, Default)]
pub(super) struct Summaries {
    map: HashMap<u32, Summary>,
}

impl Summaries {
    /// 宣言の添字の関数の要約。
    pub(super) fn get(&self, function: u32) -> Option<&Summary> {
        self.map.get(&function)
    }
}

/// `break`・`continue` の行き先の記録。
struct Frame {
    is_loop: bool,
    breaks: Vec<Table>,
    continues: Vec<Table>,
}

/// ループの部品。`for`・`while` も同じ形で扱う。
struct LoopParts<'s> {
    cond: Option<&'s Expression>,
    body: &'s Block,
    continuing: Option<&'s ContinuingStatement>,
    update: Option<&'s Statement>,
    span: Span,
}

struct Walker<'f, 'c, 'a> {
    fg: &'f mut FunctionGraph<'c, 'a>,
    frames: Vec<Frame>,
}

impl Walker<'_, '_, '_> {
    fn snapshot(&self, span: Span) -> Result<Table, SemanticError> {
        let len = u64::try_from(self.fg.vars.len()).unwrap_or(u64::MAX);
        self.fg.graph.budget().tick(len, span)?;
        Ok(self.fg.vars.clone())
    }

    fn restore(&mut self, table: &Table, span: Span) -> Result<(), SemanticError> {
        let len = u64::try_from(table.len()).unwrap_or(u64::MAX);
        self.fg.graph.budget().tick(len, span)?;
        self.fg.vars.clone_from(table);
        Ok(())
    }

    /// 表の並び `tables` を、`keys` の鍵ごとに合流させる。
    fn merge(
        &mut self,
        tables: &[Table],
        keys: &Table,
        span: Span,
    ) -> Result<Table, SemanticError> {
        let cost = u64::try_from(keys.len())
            .ok()
            .zip(u64::try_from(tables.len()).ok())
            .and_then(|(a, b)| a.checked_mul(b))
            .ok_or_else(|| SemanticError::new(TOO_MANY_STEPS, span))?;
        self.fg.graph.budget().tick(cost, span)?;
        let mut out = Table::new();
        for (key, base) in keys {
            let values: Vec<NodeId> = tables
                .iter()
                .map(|t| t.get(key).copied().unwrap_or(*base))
                .collect();
            out.insert(*key, self.fg.join(&values, span)?);
        }
        Ok(out)
    }

    fn walk_block(&mut self, flow: NodeId, block: &Block) -> Result<Exit, SemanticError> {
        let mut dest = NEXT;
        let mut flow = flow;
        for statement in &block.statements {
            if dest & NEXT == 0 {
                break;
            }
            let exit = self.walk_statement(flow, statement)?;
            dest = (dest & !NEXT) | exit.dest;
            flow = exit.flow;
        }
        Ok(Exit { dest, flow })
    }

    fn walk_statement(&mut self, flow: NodeId, st: &Statement) -> Result<Exit, SemanticError> {
        self.fg.graph.budget().tick(1, st.span)?;
        match &st.kind {
            StatementKind::Block(block) => self.walk_block(flow, block),
            StatementKind::Return(value) => self.return_stmt(flow, value.as_ref(), st.span),
            StatementKind::If(i) => self.if_stmt(flow, i),
            StatementKind::Switch(s) => self.switch_stmt(flow, s),
            StatementKind::Loop(l) => self.loop_stmt(
                flow,
                &LoopParts {
                    cond: None,
                    body: &l.body,
                    continuing: l.continuing.as_deref(),
                    update: None,
                    span: st.span,
                },
            ),
            StatementKind::For(f) => {
                if let Some(init) = &f.initializer {
                    self.walk_statement(flow, init)?;
                }
                self.loop_stmt(
                    flow,
                    &LoopParts {
                        cond: f.condition.as_ref(),
                        body: &f.body,
                        continuing: None,
                        update: f.update.as_deref(),
                        span: st.span,
                    },
                )
            }
            StatementKind::While(w) => self.loop_stmt(
                flow,
                &LoopParts {
                    cond: Some(&w.condition),
                    body: &w.body,
                    continuing: None,
                    update: None,
                    span: st.span,
                },
            ),
            StatementKind::Break => {
                let table = self.snapshot(st.span)?;
                if let Some(frame) = self.frames.last_mut() {
                    frame.breaks.push(table);
                }
                Ok(Exit { dest: BREAK, flow })
            }
            StatementKind::Continue => {
                let table = self.snapshot(st.span)?;
                if let Some(frame) = self.frames.iter_mut().rev().find(|f| f.is_loop) {
                    frame.continues.push(table);
                }
                Ok(Exit {
                    dest: CONTINUE,
                    flow,
                })
            }
            _ => {
                self.fg.statement(flow, st)?;
                Ok(Exit { dest: NEXT, flow })
            }
        }
    }

    #[inline(never)]
    fn return_stmt(
        &mut self,
        flow: NodeId,
        value: Option<&Expression>,
        span: Span,
    ) -> Result<Exit, SemanticError> {
        if let Some(expr) = value {
            let node = self.fg.value(flow, expr)?;
            self.fg.graph_mut().add_edge(RETURN, node, span)?;
        }
        self.add_outputs(span)?;
        Ok(Exit {
            dest: RETURNS,
            flow,
        })
    }

    /// 関数の空間のポインタの仮引数ごとに、出の中身をこの時点の値へつなぐ。
    fn add_outputs(&mut self, span: Span) -> Result<(), SemanticError> {
        let mut outs: Vec<(u32, NodeId)> = self
            .fg
            .params
            .iter()
            .filter_map(|(local, p)| p.contents.map(|(_, out)| (*local, out)))
            .collect();
        outs.sort_unstable();
        for (local, out) in outs {
            let value = self.fg.vars.get(&local).copied().unwrap_or(UNKNOWN);
            self.fg.graph_mut().add_edge(out, value, span)?;
        }
        Ok(())
    }

    #[inline(never)]
    fn if_stmt(&mut self, flow: NodeId, i: &IfStatement) -> Result<Exit, SemanticError> {
        let span = i.span;
        let mut f = flow;
        let mut cond = &i.condition;
        let mut body = &i.body;
        let mut next = 0usize;
        let mut branches: Vec<(NodeId, Exit)> = Vec::new();
        let mut tables: Vec<Table> = Vec::new();
        let mut base;
        loop {
            let v = self.fg.value(f, cond)?;
            base = self.snapshot(span)?;
            let exit = self.walk_block(v, body)?;
            if exit.dest & NEXT != 0 {
                tables.push(self.snapshot(span)?);
            }
            self.restore(&base, span)?;
            branches.push((f, exit));
            f = v;
            match i.else_ifs.get(next) {
                Some(clause) => {
                    cond = &clause.condition;
                    body = &clause.body;
                    next += 1;
                }
                None => break,
            }
        }
        let mut rest = match &i.otherwise {
            Some(block) => self.walk_block(f, block)?,
            None => Exit {
                dest: NEXT,
                flow: f,
            },
        };
        if rest.dest & NEXT != 0 {
            tables.push(self.snapshot(span)?);
        }
        if !tables.is_empty() {
            let merged = self.merge(&tables, &base, span)?;
            self.restore(&merged, span)?;
        }
        for (start, exit) in branches.into_iter().rev() {
            let dest = exit.dest | rest.dest;
            let flow = if dest == NEXT {
                start
            } else {
                self.fg.join(&[exit.flow, rest.flow], span)?
            };
            rest = Exit { dest, flow };
        }
        Ok(rest)
    }

    #[inline(never)]
    fn switch_stmt(&mut self, flow: NodeId, s: &SwitchStatement) -> Result<Exit, SemanticError> {
        let span = s.span;
        let selector = self.fg.value(flow, &s.selector)?;
        let base = self.snapshot(span)?;
        self.frames.push(Frame {
            is_loop: false,
            breaks: Vec::new(),
            continues: Vec::new(),
        });
        let mut dest = 0u8;
        let mut flows = Vec::new();
        let mut tables = Vec::new();
        for clause in &s.clauses {
            self.restore(&base, span)?;
            let exit = self.walk_block(selector, &clause.body)?;
            if exit.dest & NEXT != 0 {
                tables.push(self.snapshot(span)?);
            }
            dest |= exit.dest;
            flows.push(exit.flow);
        }
        if let Some(frame) = self.frames.pop() {
            tables.extend(frame.breaks);
        }
        if s.clauses.is_empty() {
            dest = NEXT;
        }
        if dest & BREAK != 0 {
            dest = (dest & !BREAK) | NEXT;
        }
        self.restore(&base, span)?;
        if !tables.is_empty() {
            let merged = self.merge(&tables, &base, span)?;
            self.restore(&merged, span)?;
        }
        let out = if dest == NEXT {
            flow
        } else {
            self.fg.join(&flows, span)?
        };
        Ok(Exit { dest, flow: out })
    }

    #[inline(never)]
    fn loop_stmt(&mut self, flow: NodeId, parts: &LoopParts<'_>) -> Result<Exit, SemanticError> {
        let span = parts.span;
        let head = self.fg.graph_mut().add_node(span)?;
        self.fg.graph_mut().add_edge(head, flow, span)?;
        let entry = self.snapshot(span)?;
        let mut heads = Vec::with_capacity(entry.len());
        for (key, value) in &entry {
            let node = self.fg.graph_mut().add_node(span)?;
            self.fg.graph_mut().add_edge(node, *value, span)?;
            self.fg.vars.insert(*key, node);
            heads.push((*key, node));
        }
        let base = self.snapshot(span)?;
        self.frames.push(Frame {
            is_loop: true,
            breaks: Vec::new(),
            continues: Vec::new(),
        });
        let mut bits = 0u8;
        let body_flow = match parts.cond {
            Some(cond) => {
                let v = self.fg.value(head, cond)?;
                let table = self.snapshot(span)?;
                if let Some(frame) = self.frames.last_mut() {
                    frame.breaks.push(table);
                }
                bits |= BREAK;
                v
            }
            None => head,
        };
        let body = self.walk_block(body_flow, parts.body)?;
        bits |= body.dest & (BREAK | RETURNS);
        let looping = body.dest & (NEXT | CONTINUE) != 0;
        let mut end_table = None;
        if looping {
            let mut starts = Vec::new();
            if body.dest & NEXT != 0 {
                starts.push(self.snapshot(span)?);
            }
            if let Some(frame) = self.frames.last_mut() {
                starts.append(&mut frame.continues);
            }
            let start = self.merge(&starts, &base, span)?;
            self.restore(&start, span)?;
            let mut exit = match (parts.continuing, parts.update) {
                (Some(c), _) => self.walk_block(body.flow, &c.body)?,
                (None, Some(update)) => self.walk_statement(body.flow, update)?,
                (None, None) => Exit {
                    dest: NEXT,
                    flow: body.flow,
                },
            };
            if exit.dest & NEXT != 0
                && let Some(expr) = parts.continuing.and_then(|c| c.break_if.as_ref())
            {
                exit.flow = self.fg.value(exit.flow, expr)?;
                let table = self.snapshot(span)?;
                if let Some(frame) = self.frames.last_mut() {
                    frame.breaks.push(table);
                }
                bits |= BREAK;
            }
            bits |= exit.dest & (BREAK | RETURNS);
            if exit.dest & NEXT != 0 {
                let table = self.snapshot(span)?;
                self.fg.graph_mut().add_edge(head, exit.flow, span)?;
                for (key, node) in &heads {
                    if let Some(value) = table.get(key) {
                        self.fg.graph_mut().add_edge(*node, *value, span)?;
                    }
                }
                end_table = Some(table);
            }
        }
        let mut breaks = self.frames.pop().map(|f| f.breaks).unwrap_or_default();
        if bits & BREAK != 0
            && let Some(table) = end_table
        {
            breaks.push(table);
        }
        self.restore(&base, span)?;
        if !breaks.is_empty() {
            let merged = self.merge(&breaks, &base, span)?;
            self.restore(&merged, span)?;
        }
        let mut dest = 0u8;
        if bits & BREAK != 0 {
            dest |= NEXT;
        }
        if bits & RETURNS != 0 {
            dest |= RETURNS;
        }
        let out = if bits & RETURNS != 0 {
            if looping { head } else { body.flow }
        } else {
            flow
        };
        Ok(Exit { dest, flow: out })
    }
}

/// 要約を作る。`REQUIRED` が `UNKNOWN` へ届けば、その要件を生んだ呼び出しの位置で拒否する。
fn summarize(
    fg: &FunctionGraph<'_, '_>,
    decl_params: &[Option<ParamNodes>],
    span: Span,
) -> Result<Summary, SemanticError> {
    let graph = fg.graph();
    let reverse = graph.reverse(span)?;
    let first_span = |seen: &[bool]| -> Option<Span> {
        fg.required.iter().find_map(|(node, at)| {
            let hit = usize::try_from(*node)
                .ok()
                .and_then(|n| seen.get(n))
                .copied()
                .unwrap_or(false);
            hit.then_some(*at)
        })
    };
    if let Some(at) = first_span(&graph.reaching(&reverse, UNKNOWN, span)?) {
        return Err(SemanticError::new(UNIFORMITY_VIOLATION, at));
    }
    let flow = first_span(&graph.reaching(&reverse, START, span)?);
    let mut args = Vec::new();
    let mut contents = Vec::new();
    for nodes in decl_params {
        match nodes {
            Some(p) => {
                args.push(first_span(&graph.reaching(&reverse, p.value, span)?));
                contents.push(match p.contents {
                    Some((incoming, _)) => first_span(&graph.reaching(&reverse, incoming, span)?),
                    None => None,
                });
            }
            None => {
                args.push(None);
                contents.push(None);
            }
        }
    }
    let hit = |seen: &[bool], node: NodeId| {
        usize::try_from(node)
            .ok()
            .and_then(|n| seen.get(n))
            .copied()
            .unwrap_or(false)
    };
    let dependencies = |seen: &[bool]| -> (Vec<bool>, Vec<bool>) {
        let on_args = decl_params
            .iter()
            .map(|p| p.is_some_and(|p| hit(seen, p.value)))
            .collect();
        let on_contents = decl_params
            .iter()
            .map(|p| p.is_some_and(|p| p.contents.is_some_and(|(i, _)| hit(seen, i))))
            .collect();
        (on_args, on_contents)
    };
    let returned = graph.reached_counted(RETURN, span)?;
    let (ret_args, ret_contents) = dependencies(&returned);
    let mut outs = Vec::new();
    for nodes in decl_params {
        let out = match nodes.and_then(|p| p.contents) {
            Some((_, out)) => {
                let seen = graph.reached_counted(out, span)?;
                let (args, contents) = dependencies(&seen);
                Some(OutSummary {
                    unknown: hit(&seen, UNKNOWN),
                    args,
                    contents,
                })
            }
            None => None,
        };
        outs.push(out);
    }
    Ok(Summary {
        flow,
        args,
        contents,
        ret_unknown: hit(&returned, UNKNOWN),
        ret_args,
        ret_contents,
        outs,
    })
}

/// モジュールの全関数を、呼ばれる側から先に 1 回ずつ解析して要約を作る。
/// 入口点から届かない関数も解析する。
pub(super) fn analyze_module<'c, 'a>(
    checker: &'c Checker<'a>,
    parts: (&'a TranslationUnit, &'a str, &'a Resolution),
    budget: &'c Budget,
    requirements: &'c (dyn Fn(&str) -> BuiltinRequirement + 'c),
) -> Result<Summaries, SemanticError> {
    let (unit, _, resolution) = parts;
    let mut summaries = Summaries::default();
    for &index in resolution.order() {
        let Some(Declaration::Function(decl)) = usize::try_from(index)
            .ok()
            .and_then(|i| unit.declarations.get(i))
        else {
            continue;
        };
        let summary = {
            let Some(fg) = FunctionGraph::new(checker, parts, index, budget)? else {
                continue;
            };
            let mut fg = fg.with_context(Some(&summaries), Some(requirements));
            let mut walker = Walker {
                fg: &mut fg,
                frames: Vec::new(),
            };
            let exit = walker.walk_block(START, &decl.body)?;
            if exit.dest & NEXT != 0 {
                walker.add_outputs(decl.span)?;
            }
            let nodes: Vec<Option<ParamNodes>> = decl
                .parameters
                .iter()
                .map(|p| {
                    resolution
                        .declared_local(&p.name)
                        .and_then(|local| fg.param(local))
                })
                .collect();
            summarize(&fg, &nodes, decl.span)?
        };
        summaries.map.insert(index, summary);
    }
    Ok(summaries)
}

/// 呼び出しの引数 1 つ分。
struct Argument {
    /// 値（ポインタなら指す場所）の節。
    node: NodeId,
    /// 呼び出しの前の中身（関数の空間のポインタだけ）。
    before: NodeId,
    place: Option<super::uniformity::Place>,
    in_function_space: bool,
}

/// 利用者の関数の呼び出しへ要約を当てる。結果の節を返す。
pub(super) fn apply_summary<'c, 'a>(
    fg: &mut FunctionGraph<'c, 'a>,
    summaries: &Summaries,
    flow: NodeId,
    call: &CallExpression,
    function: u32,
) -> Result<NodeId, SemanticError> {
    let span = call.span;
    let summary = summaries
        .get(function)
        .ok_or_else(|| SemanticError::new(MISSING_SUMMARY, span))?;
    let checker = fg.checker;
    let types = checker.function_params(function).unwrap_or(&[]);
    let mut args: Vec<Argument> = Vec::with_capacity(call.arguments.len());
    for (index, argument) in call.arguments.iter().enumerate() {
        if let Some(Type::Pointer { space, .. }) = types.get(index) {
            let place = fg.place(flow, argument)?;
            let node = fg.pointer_value(flow, &place, argument.span)?;
            let in_function_space = *space == AddressSpace::Function;
            args.push(Argument {
                node,
                before: UNKNOWN,
                place: Some(place),
                in_function_space,
            });
        } else {
            let node = fg.value(flow, argument)?;
            args.push(Argument {
                node,
                before: UNKNOWN,
                place: None,
                in_function_space: false,
            });
        }
    }
    // 中身は、全部の引数の評価の後の、呼び出しの直前の値を読む。
    for arg in &mut args {
        if let (true, Some(place)) = (arg.in_function_space, &arg.place) {
            arg.before = fg.read_place(flow, place, span)?;
        }
    }
    if let Some(at) = summary.flow {
        fg.require(flow, at)?;
    }
    for (index, arg) in args.iter().enumerate() {
        if let Some(at) = summary.args.get(index).copied().flatten() {
            fg.require(arg.node, at)?;
        }
        if let Some(at) = summary.contents.get(index).copied().flatten() {
            fg.require(arg.before, at)?;
        }
    }
    let mut nodes = vec![flow];
    if summary.ret_unknown {
        nodes.push(UNKNOWN);
    }
    for (index, arg) in args.iter().enumerate() {
        if summary.ret_args.get(index).copied().unwrap_or(false) {
            nodes.push(arg.node);
        }
        if summary.ret_contents.get(index).copied().unwrap_or(false) {
            nodes.push(arg.before);
        }
    }
    let result = fg.join(&nodes, span)?;
    // 同じ `var` を指す引数が複数あるとき、前の引数の後の値を落とさない。
    let mut written: Vec<(u32, NodeId)> = Vec::new();
    for (index, arg) in args.iter().enumerate() {
        let Some(place) = &arg.place else {
            continue;
        };
        if !arg.in_function_space {
            continue;
        }
        match place.root {
            Root::Var(local) | Root::Pointer(local) => {
                let after = fg.graph_mut().add_node(span)?;
                fg.graph_mut().add_edge(after, flow, span)?;
                let own_content = match summary.outs.get(index).and_then(Option::as_ref) {
                    Some(out) => {
                        if out.unknown {
                            fg.graph_mut().add_edge(after, UNKNOWN, span)?;
                        }
                        for (q, other) in args.iter().enumerate() {
                            if out.args.get(q).copied().unwrap_or(false) {
                                fg.graph_mut().add_edge(after, other.node, span)?;
                            }
                            if out.contents.get(q).copied().unwrap_or(false) {
                                fg.graph_mut().add_edge(after, other.before, span)?;
                            }
                        }
                        out.contents.get(index).copied().unwrap_or(false)
                    }
                    None => {
                        fg.graph_mut().add_edge(after, UNKNOWN, span)?;
                        true
                    }
                };
                if !own_content && !place.whole {
                    fg.graph_mut().add_edge(after, arg.before, span)?;
                    fg.graph_mut().add_edge(after, arg.node, span)?;
                }
                // 入力の中身への要件は呼び出しの前の値に当て済み。後の値には依存だけを写す。
                if let Some(&(_, prev)) = written.iter().find(|(l, _)| *l == local) {
                    fg.graph_mut().add_edge(after, prev, span)?;
                }
                written.retain(|(l, _)| *l != local);
                written.push((local, after));
                fg.vars.insert(local, after);
            }
            Root::Unknown => fg.poison_vars(span)?,
            Root::Foreign(..) | Root::Module(_) => {}
        }
    }
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::super::check::check_source;
    use super::super::const_eval::ConstEvaluator;
    use super::super::parser::MAX_NESTING_DEPTH;
    use super::*;

    const SITE: BuiltinRequirement = BuiltinRequirement {
        site: true,
        args: &[],
    };
    const LOAD: BuiltinRequirement = BuiltinRequirement {
        site: true,
        args: &[0],
    };

    fn requirement(word: &str) -> BuiltinRequirement {
        match word {
            "workgroupBarrier" | "storageBarrier" => SITE,
            "workgroupUniformLoad" => LOAD,
            _ => BuiltinRequirement::NONE,
        }
    }

    const DECLS: &str = "@group(0) @binding(0) var<uniform> u: u32;\n\
        @group(0) @binding(1) var<storage, read_write> s: u32;\n\
        var<workgroup> w: u32;\n\
        var<workgroup> at: atomic<u32>;\n\
        var<workgroup> a: array<u32, 4>;\n";
    const MAIN: &str = "@compute @workgroup_size(1) fn main(@builtin(local_invocation_index) lid: u32, @builtin(workgroup_id) wgid: vec3u)";

    fn module(source: &str, limit: u64) -> Result<Summaries, SemanticError> {
        let checked = check_source(source).unwrap_or_else(|e| panic!("{source}: {e:?}"));
        let (unit, text, resolution) = checked.parts();
        let evaluator = ConstEvaluator::new(unit, text, resolution);
        let count = |c: &Checker<'_>, e: &Expression| evaluator.count(c, e);
        let checker = Checker::new(unit, text, resolution, &count)?;
        let budget = Budget::with_limit(limit);
        analyze_module(&checker, (unit, text, resolution), &budget, &requirement)
    }

    fn program(prefix: &str, extra: &str, body: &str) -> String {
        format!("{prefix}{DECLS}{extra}\n{MAIN} {{\n{body}\n}}")
    }

    fn verdict(prefix: &str, extra: &str, body: &str) -> Result<Summaries, SemanticError> {
        module(&program(prefix, extra, body), 1 << 22)
    }

    fn accepts(body: &str) {
        let result = verdict("", "", body);
        assert!(result.is_ok(), "rejected: {body}");
    }

    fn rejects(body: &str) {
        let error = verdict("", "", body).err();
        let error = error.unwrap_or_else(|| panic!("accepted: {body}"));
        assert_eq!(error.message(), UNIFORMITY_VIOLATION, "{body}");
    }

    fn accepts_with(extra: &str, body: &str) {
        let result = verdict("", extra, body);
        assert!(result.is_ok(), "rejected: {extra} {body}");
    }

    fn rejects_with(extra: &str, body: &str) {
        let error = verdict("", extra, body).err();
        let error = error.unwrap_or_else(|| panic!("accepted: {extra} {body}"));
        assert_eq!(error.message(), UNIFORMITY_VIOLATION, "{extra} {body}");
    }

    fn summary_of(source: &str, name: &str) -> Summary {
        let summaries = module(source, 1 << 22).unwrap_or_else(|e| panic!("{}", e.message()));
        let checked = check_source(source).unwrap_or_else(|e| panic!("{e:?}"));
        let (unit, text, _) = checked.parts();
        let index = unit
            .declarations
            .iter()
            .position(|d| matches!(d, Declaration::Function(f) if f.name.text(text) == Some(name)))
            .unwrap_or_else(|| panic!("no function {name}"));
        let index = u32::try_from(index).unwrap_or(u32::MAX);
        summaries
            .get(index)
            .cloned()
            .unwrap_or_else(|| panic!("no summary {name}"))
    }

    // TASK-1619: 一様でない値を条件にした分岐の中の呼び出しは拒否し、一様な値なら受理する。
    #[test]
    fn branch_on_values() {
        rejects("var x: u32; x = s; if x > 0 { workgroupBarrier(); }");
        accepts("var x: u32; x = u; if x > 0 { storageBarrier(); }");
        accepts("if wgid.x == 1 { workgroupBarrier(); }");
        rejects("if lid > 0 { workgroupBarrier(); }");
        rejects("let v = lid; if v > 0 { workgroupBarrier(); } else { }");
        rejects("if u > 0 { } else if lid > 0 { workgroupBarrier(); }");
        accepts("if u > 0 { workgroupBarrier(); } else if u > 1 { workgroupBarrier(); }");
        rejects("if w > 0 { workgroupBarrier(); }");
        rejects("if atomicLoad(&at) > 0 { workgroupBarrier(); }");
        accepts("let v = workgroupUniformLoad(&w); if v > 0 { workgroupBarrier(); }");
        rejects("let v = workgroupUniformLoad(&a[lid]);");
        accepts("let v = workgroupUniformLoad(&a[1]); if v > 0 { workgroupBarrier(); }");
    }

    // TASK-1619: 構造体で受けた入口点の入力は、一様でない欄が 1 つあれば全体が一様でない。
    #[test]
    fn struct_entry_input() {
        let source = |extra_member: &str| {
            format!(
                "{DECLS}struct In {{ @builtin(workgroup_id) wgid: vec3u, {extra_member} }}\n\
                @compute @workgroup_size(1) fn main(inputs: In) {{ if inputs.wgid.x == 1 {{ workgroupBarrier(); }} }}"
            )
        };
        let bad = module(
            &source("@builtin(local_invocation_index) lid: u32"),
            1 << 20,
        );
        assert!(bad.is_err());
        let good = module(&source("@builtin(num_workgroups) n: vec3u"), 1 << 20);
        assert!(good.is_ok());
    }

    // TASK-1619: 診断の指定は拒否を弱めない。
    #[test]
    fn diagnostic_does_not_weaken() {
        let body = "var x: u32; x = s; if x > 0 { workgroupBarrier(); }";
        let error = verdict("diagnostic(off, derivative_uniformity);\n", "", body).err();
        assert_eq!(error.map(|e| e.message()), Some(UNIFORMITY_VIOLATION));
    }

    // TASK-1619: subgroup の値は一様でない。
    #[test]
    fn subgroup_value_is_not_uniform() {
        let body = "if subgroupAdd(lid) > 0 { workgroupBarrier(); }";
        let error = verdict("enable subgroups;\n", "", body).err();
        assert_eq!(error.map(|e| e.message()), Some(UNIFORMITY_VIOLATION));
    }

    // TASK-1619: ループの中の制御の流れと、ループの後の流れ。
    #[test]
    fn loops() {
        rejects(
            "for (var i = 0u; i < 10; i++) { workgroupBarrier(); if (lid + i) > 7 { break; } }",
        );
        accepts(
            "for (var i = 0u; i < 10; i++) { if (lid + i) > 7 { break; } } workgroupBarrier();",
        );
        accepts("for (var i = 0u; i < 10; i++) { workgroupBarrier(); }");
        rejects("for (var i = 0u; i < lid; i++) { workgroupBarrier(); }");
        accepts("var i = 0u; while i < lid { i += 1u; } workgroupBarrier();");
        rejects("var i = 0u; while i < lid { workgroupBarrier(); i += 1u; }");
        rejects("loop { if lid > 0 { continue; } workgroupBarrier(); break; }");
        accepts("loop { workgroupBarrier(); if u > 0 { break; } }");
        rejects("loop { if lid > 3 { return; } workgroupBarrier(); }");
        rejects("for (var i = 0u; i < 4; i++) { if lid > 3 { return; } } workgroupBarrier();");
        accepts("loop { if u > 3 { break; } } workgroupBarrier();");
    }

    // TASK-1619: 一様でない枝の中の `return` の後は一様でなく、枝の後ろの届かない文は見ない。
    #[test]
    fn returns_and_unreachable() {
        rejects("if lid > 0 { return; } workgroupBarrier();");
        accepts("if u > 0 { return; } workgroupBarrier();");
        accepts("if lid > 0 { return; workgroupBarrier(); }");
        accepts("if lid > 0 { s = 1u; } workgroupBarrier();");
        accepts_with(
            "fn f(x: u32) { if x > 0 { return; } }",
            "f(lid); workgroupBarrier();",
        );
    }

    // TASK-1619: `switch` の節の始まりの流は選択の式の値。
    #[test]
    fn switches() {
        rejects("switch lid { case 0u { workgroupBarrier(); } default { } }");
        accepts("switch u { case 0u { workgroupBarrier(); } default { } }");
        accepts("switch lid { case 0u { s = 1u; } default { } } workgroupBarrier();");
        rejects("switch lid { case 0u { return; } default { } } workgroupBarrier();");
    }

    // TASK-1619: `var` の値は合流点で、分岐の終わりの値の全部に依る。
    #[test]
    fn var_merges() {
        rejects("var x = 0u; if lid > 0 { x = 1u; } if x > 0 { workgroupBarrier(); }");
        accepts("var x = 0u; if u > 0 { x = 1u; } if x > 0 { workgroupBarrier(); }");
        accepts(
            "var x = lid; if u > 0 { x = 1u; } else { x = 2u; } if x > 0 { workgroupBarrier(); }",
        );
        rejects("var x = 0u; if u > 0 { x = s; } if x > 0 { workgroupBarrier(); }");
        rejects("var a2: array<u32, 4>; a2[lid % 4] = 1u; if a2[0] > 0 { workgroupBarrier(); }");
        rejects(
            "var x = 0u; for (var i = 0u; i < 4; i++) { x = s; } if x > 0 { workgroupBarrier(); }",
        );
        accepts(
            "var x = 0u; for (var i = 0u; i < 4; i++) { x = u; } if x > 0 { workgroupBarrier(); }",
        );
        rejects("var x = 0u; loop { if u > 0 { break; } x = s; } if x > 0 { workgroupBarrier(); }");
        rejects(
            "var x = 0u; loop { x = s; continuing { break if u > 0; } } if x > 0 { workgroupBarrier(); }",
        );
        accepts(
            "var x = 0u; loop { x = u; continuing { break if u > 0; } } if x > 0 { workgroupBarrier(); }",
        );
        rejects(
            "var x = 0u; switch u { case 0u { x = s; } default { } } if x > 0 { workgroupBarrier(); }",
        );
    }

    // TASK-1619: 要約を通した要件は、利用者の関数の呼び出しの場所と引数に当たる。
    #[test]
    fn requirements_through_calls() {
        let barrier = "fn g() { workgroupBarrier(); }";
        rejects_with(barrier, "if lid > 0 { g(); }");
        accepts_with(barrier, "if u > 0 { g(); }");
        accepts_with(barrier, "g();");
        rejects_with(
            "fn h() -> bool { workgroupBarrier(); return true; }",
            "let b = lid > 0 && h();",
        );
        rejects_with(
            "fn id(x: u32) -> u32 { return x; }",
            "let r = id(lid); if r > 0 { workgroupBarrier(); }",
        );
        accepts_with(
            "fn id(x: u32) -> u32 { return x; }",
            "let r = id(u); if r > 0 { workgroupBarrier(); }",
        );
        let load = "fn k(i: u32) { let v = workgroupUniformLoad(&a[i]); }";
        rejects_with(load, "k(lid);");
        accepts_with(load, "k(1u);");
        rejects_with(
            "fn m() { g(); }\nfn g() { workgroupBarrier(); }",
            "if lid > 0 { m(); }",
        );
    }

    // TASK-1619: 違反の位置は、呼ばれる側の組み込み関数の呼び出しの場所。
    #[test]
    fn violation_span_points_at_callee_call() {
        let extra = "fn g() { workgroupBarrier(); }";
        let source = program("", extra, "if lid > 0 { g(); }");
        let error = module(&source, 1 << 22).err();
        let span = error.map(|e| e.span()).unwrap_or(Span::new(0, 0));
        let offset = usize::try_from(span.offset).unwrap_or(usize::MAX);
        let tail = source.get(offset..).unwrap_or("");
        assert!(tail.starts_with("workgroupBarrier"), "{tail:?}");
        assert!(!source.get(..offset).unwrap_or("").contains("fn main"));
    }

    // TASK-1619: ポインタで渡した `var` の呼び出しの後の値と、引数の中身への要件。
    #[test]
    fn pointer_arguments() {
        let set = "fn f(p: ptr<function, u32>) { *p = 1u; }";
        rejects_with(
            set,
            "var x = 0u; if lid > 0 { f(&x); } if x > 0 { workgroupBarrier(); }",
        );
        accepts_with(
            set,
            "var x = 0u; if u > 0 { f(&x); } if x > 0 { workgroupBarrier(); }",
        );
        accepts_with(set, "var x = lid; f(&x); if x > 0 { workgroupBarrier(); }");
        let check = "fn f(p: ptr<function, u32>) { if *p > 0 { workgroupBarrier(); } *p = 0u; }";
        rejects_with(check, "var x = lid; f(&x);");
        accepts_with(check, "var x = u; f(&x);");
        let read = "fn f(p: ptr<function, u32>) -> u32 { return *p; }";
        rejects_with(
            read,
            "var x = lid; let r = f(&x); if r > 0 { workgroupBarrier(); }",
        );
        accepts_with(
            read,
            "var x = u; let r = f(&x); if r > 0 { workgroupBarrier(); }",
        );
        let store = "fn f(p: ptr<function, u32>) { *p = s; }";
        rejects_with(store, "var x = 0u; f(&x); if x > 0 { workgroupBarrier(); }");
        let part = "fn f(p: ptr<function, u32>) { *p = 1u; }";
        rejects_with(
            part,
            "var y = array<u32, 2>(lid, 0u); f(&y[1]); if y[0] > 0 { workgroupBarrier(); }",
        );
    }

    // TASK-1619: 要約の欄は、グラフの届き方から作る。
    #[test]
    fn summary_fields() {
        let ret = summary_of(&program("", "fn f(x: u32) -> u32 { return x; }", ""), "f");
        assert!(!ret.ret_unknown && ret.ret_args == [true]);
        let ret = summary_of(&program("", "fn f() -> u32 { return s; }", ""), "f");
        assert!(ret.ret_unknown);
        let ret = summary_of(
            &program("", "fn f(p: ptr<function, u32>) -> u32 { return *p; }", ""),
            "f",
        );
        assert!(ret.ret_contents == [true] && !ret.ret_unknown);
        let out = summary_of(
            &program("", "fn f(p: ptr<function, u32>) { *p = s; }", ""),
            "f",
        );
        assert!(out.outs[0].as_ref().is_some_and(|o| o.unknown));
        let out = summary_of(
            &program("", "fn f(p: ptr<function, u32>, x: u32) { *p = x; }", ""),
            "f",
        );
        let o = out.outs[0].as_ref();
        assert!(o.is_some_and(|o| !o.unknown
            && o.args == [false, true]
            && o.contents == [false, false]));
        let flow = summary_of(&program("", "fn f() { workgroupBarrier(); }", ""), "f");
        assert!(flow.flow.is_some() && flow.args.is_empty());
        let arg = summary_of(
            &program(
                "",
                "fn f(i: u32) { let v = workgroupUniformLoad(&a[i]); }",
                "",
            ),
            "f",
        );
        assert!(arg.args[0].is_some());
    }

    // TASK-1619: 入口点から届かない関数も解析する。
    #[test]
    fn unreachable_functions_are_analyzed() {
        let source = program(
            "",
            "fn dead() { if lid_value() > 0 { workgroupBarrier(); } }\nfn lid_value() -> u32 { return s; }",
            "",
        );
        assert!(module(&source, 1 << 22).is_err());
    }

    // TASK-1619: 入れ子の上限の近くまで `if`・`loop` を重ねても、既定の試験のスレッドで通る。
    #[test]
    fn deep_nesting() {
        let depth = MAX_NESTING_DEPTH - 8;
        let mut open = String::new();
        let mut close = String::new();
        for level in 0..depth {
            if level % 2 == 0 {
                open.push_str("if u > 0 { ");
            } else {
                open.push_str("loop { ");
            }
            close.push_str("} ");
        }
        let source = program("", "", &format!("{open} workgroupBarrier(); {close}"));
        assert!(module(&source, 1 << 24).is_ok());
        let source = program(
            "",
            "",
            &format!("{open} if lid > 0 {{ return; }} {close} workgroupBarrier();"),
        );
        assert!(module(&source, 1 << 24).is_err());
    }

    // TASK-1619: 長い `else if` の鎖でも再帰があふれない。
    #[test]
    fn long_else_if_chain() {
        let mut body = String::from("if u > 0 { workgroupBarrier(); }");
        for n in 1..3000 {
            body.push_str(&format!(" else if u > {n} {{ workgroupBarrier(); }}"));
        }
        assert!(verdict("", "", &body).is_ok());
        body.push_str(" else { if lid > 0 { workgroupBarrier(); } }");
        assert!(verdict("", "", &body).is_err());
    }

    // TASK-1619: 中身は全部の引数の評価の後の、呼び出しの直前の値を読む。
    #[test]
    fn contents_read_after_all_arguments() {
        let extra = "fn f(p: ptr<function, u32>, y: u32) { if *p > 0 { workgroupBarrier(); } }\n\
            fn g(q: ptr<function, u32>) -> u32 { *q = s; return 0u; }";
        rejects_with(extra, "var x = 0u; f(&x, g(&x));");
        accepts_with(extra, "var x = 0u; var z = 0u; f(&x, g(&z));");
    }

    // TASK-1619: 入力の中身への要件は呼び出しの前の値だけに当たる。
    #[test]
    fn input_requirement_not_on_output() {
        let extra = "fn f(p: ptr<function, u32>) { if *p > 0 { workgroupBarrier(); } *p = s; }";
        accepts_with(extra, "var x = 0u; f(&x);");
        rejects_with(extra, "var x = s; f(&x);");
        rejects_with(extra, "var x = 0u; f(&x); if x > 0 { workgroupBarrier(); }");
    }

    // TASK-1619: 同じ `var` の別の要素を指す引数の書き込みは落ちない。
    #[test]
    fn aliased_pointer_arguments_join() {
        let extra = "fn h(p: ptr<function, u32>, q: ptr<function, u32>) { *p = s; *q = 1u; }";
        rejects_with(
            extra,
            "var a2: array<u32, 2>; h(&a2[0], &a2[1]); if a2[1] > 0 { workgroupBarrier(); }",
        );
        accepts_with(
            extra,
            "var a2: array<u32, 2>; var b2: u32 = 0u; h(&a2[0], &b2); if b2 > 0 { workgroupBarrier(); }",
        );
    }

    // TASK-1619: 短絡評価の右辺の中の更新は、実行されない経路の値と合流する。
    #[test]
    fn short_circuit_rhs_merges_vars() {
        let extra = "fn reset(p: ptr<function, u32>) -> bool { *p = 0u; return true; }";
        rejects_with(
            extra,
            "var x = s; let b = u > 0 && reset(&x); if x > 0 { workgroupBarrier(); }",
        );
        accepts_with(
            extra,
            "var x = u; let b = u > 0 && reset(&x); if x > 0 { workgroupBarrier(); }",
        );
    }

    // TASK-1619: 逆向きの探索も辺の走査を手数に数える。
    #[test]
    fn reverse_search_counts_edges() {
        let body = "var x = 0u; if u > 0 { x = 1u; } if x > 0 { workgroupBarrier(); }\n\
            workgroupBarrier();";
        let source = program("", "fn f(p: ptr<function, u32>, q: u32) { *p = q; }", body);
        assert!(module(&source, 1 << 22).is_ok());
        let mut limit = 1u64;
        while module(&source, limit).is_err() {
            limit += 1;
        }
        assert!(limit > 1);
        assert!(module(&source, limit - 1).is_err());
    }

    // TASK-1619: 手数の上限を超えたら固定の句で拒否する。
    #[test]
    fn budget_is_enforced() {
        let source = program(
            "",
            "",
            "var x = 0u; if u > 0 { x = 1u; } if x > 0 { workgroupBarrier(); }",
        );
        let error = module(&source, 8).err();
        assert_eq!(error.as_ref().map(|e| e.message()), Some(TOO_MANY_STEPS));
        assert!(error.is_some_and(|e| e.span().length > 0));
    }

    // TASK-1619: 句は固定で、入力の識別子を含まない。
    #[test]
    fn phrase_is_fixed() {
        let source = program(
            "",
            "fn secret_name() { if s > 0 { workgroupBarrier(); } }",
            "",
        );
        let error = module(&source, 1 << 22).err();
        let message = error.map(|e| e.message()).unwrap_or("");
        assert!(!message.is_empty() && message.len() <= 128);
        assert!(!message.contains("secret_name"));
        assert!(!MISSING_SUMMARY.contains("secret_name") && MISSING_SUMMARY.len() <= 128);
    }
}
