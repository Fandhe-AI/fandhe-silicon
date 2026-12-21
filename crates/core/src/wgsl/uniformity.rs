//! 値の一様性の判定の土台（TASK-1619）。crate の中だけにある。
//!
//! 関数ごとに有向グラフを作る。辺 X → Y は「X が一様であるには Y が一様でなければならない」で、
//! `UNKNOWN` へ届く節は一様でない。式の値と、分岐の無い直線の文の中の `var` の値を節で表す。
//! 制御の流れの節は呼び手が引数で渡す。節と辺は検証の手数に数え、到達の走査は再帰しない。
//! 失敗は固定の英語の句と位置で、入力の断片を載せない。

use std::collections::BTreeMap;
use std::collections::HashMap;

use super::acceptance::{AccessMode, AddressSpace};
use super::ast::{
    Accessor, Attribute, BinaryOperator, Block, CallExpression, Declaration, Expression,
    ExpressionKind, FunctionDecl, LetDecl, Statement, StatementKind, TranslationUnit,
    UnaryExpression, UnaryOperator, VariableDecl,
};
use super::resolve::{Binding, LocalKind, Resolution, SemanticError};
use super::span::Span;
use super::typecheck::Checker;
use super::types::{NamedType, TextureClass, Type, access_of};
use super::uniformity_flow::{BuiltinRequirement, Summaries, apply_summary};
use super::validate::{Budget, TOO_MANY_STEPS, function_stage};
use crate::binding::ShaderStageSet;
use crate::texture::StorageTextureAccess;

/// 節の番号。
pub(super) type NodeId = u32;

/// 一様でなければならない点。
pub(super) const REQUIRED: NodeId = 0;
/// 一様と示せない点。
pub(super) const UNKNOWN: NodeId = 1;
/// 関数の始まりの制御の流れ。
pub(super) const START: NodeId = 2;
/// 関数の戻り値。
pub(super) const RETURN: NodeId = 3;

const NOT_STRAIGHT_LINE: &str = "statement is not supported by the value analysis";

/// 関数 1 つ分の有向グラフ。
pub(super) struct Graph<'b> {
    edges: Vec<Vec<NodeId>>,
    budget: &'b Budget,
}

impl<'b> Graph<'b> {
    /// 特別な 4 つの節だけを持つグラフを作る。
    pub(super) fn new(budget: &'b Budget) -> Self {
        Self {
            edges: vec![Vec::new(); 4],
            budget,
        }
    }

    /// 辺を持たない節を足す。
    pub(super) fn add_node(&mut self, span: Span) -> Result<NodeId, SemanticError> {
        self.budget.tick(1, span)?;
        let id = u32::try_from(self.edges.len())
            .map_err(|_| SemanticError::new(TOO_MANY_STEPS, span))?;
        self.edges.push(Vec::new());
        Ok(id)
    }

    /// 辺 `from` → `to` を足す。範囲外の節には何もしない。
    pub(super) fn add_edge(
        &mut self,
        from: NodeId,
        to: NodeId,
        span: Span,
    ) -> Result<(), SemanticError> {
        self.budget.tick(1, span)?;
        let in_range = usize::try_from(to).is_ok_and(|t| t < self.edges.len());
        let slot = usize::try_from(from)
            .ok()
            .and_then(|f| self.edges.get_mut(f));
        if let (Some(slot), true) = (slot, in_range) {
            slot.push(to);
        }
        Ok(())
    }

    /// 新しい節から `nodes` の各節へ辺を張る。節が 1 つだけならその節を返す。
    pub(super) fn join(&mut self, nodes: &[NodeId], span: Span) -> Result<NodeId, SemanticError> {
        let mut unique = nodes.to_vec();
        unique.sort_unstable();
        unique.dedup();
        if let [only] = unique[..] {
            return Ok(only);
        }
        let node = self.add_node(span)?;
        for to in unique {
            self.add_edge(node, to, span)?;
        }
        Ok(node)
    }

    /// `from` から辺をたどって届く節の表。明示の stack で走査し、各節を 1 回だけ訪ねる。
    pub(super) fn reached(&self, from: NodeId) -> Vec<bool> {
        let mut seen = vec![false; self.edges.len()];
        let mut stack = vec![from];
        while let Some(node) = stack.pop() {
            let Some(slot) = usize::try_from(node).ok().and_then(|n| seen.get_mut(n)) else {
                continue;
            };
            if *slot {
                continue;
            }
            *slot = true;
            if let Some(next) = usize::try_from(node).ok().and_then(|n| self.edges.get(n)) {
                stack.extend(next.iter().copied());
            }
        }
        seen
    }

    /// 手数の数え。
    pub(super) fn budget(&self) -> &'b Budget {
        self.budget
    }

    /// `reached` と同じ走査で、訪ねた節ごとに手数を数える。
    pub(super) fn reached_counted(
        &self,
        from: NodeId,
        span: Span,
    ) -> Result<Vec<bool>, SemanticError> {
        let mut seen = vec![false; self.edges.len()];
        let mut stack = vec![from];
        while let Some(node) = stack.pop() {
            let Some(slot) = usize::try_from(node).ok().and_then(|n| seen.get_mut(n)) else {
                continue;
            };
            if *slot {
                continue;
            }
            *slot = true;
            self.budget.tick(1, span)?;
            if let Some(next) = usize::try_from(node).ok().and_then(|n| self.edges.get(n)) {
                self.budget
                    .tick(u64::try_from(next.len()).unwrap_or(u64::MAX), span)?;
                stack.extend(next.iter().copied());
            }
        }
        Ok(seen)
    }

    /// 辺の向きを逆にした隣接。辺ごとに手数を数える。
    pub(super) fn reverse(&self, span: Span) -> Result<Vec<Vec<NodeId>>, SemanticError> {
        let mut rev = vec![Vec::new(); self.edges.len()];
        for (from, targets) in self.edges.iter().enumerate() {
            self.budget
                .tick(u64::try_from(targets.len()).unwrap_or(u64::MAX), span)?;
            let from = u32::try_from(from).map_err(|_| SemanticError::new(TOO_MANY_STEPS, span))?;
            for &to in targets {
                if let Some(slot) = usize::try_from(to).ok().and_then(|t| rev.get_mut(t)) {
                    slot.push(from);
                }
            }
        }
        Ok(rev)
    }

    /// 逆向きの隣接 `rev` で、`target` へ届く節の表。節ごとに手数を数える。
    pub(super) fn reaching(
        &self,
        rev: &[Vec<NodeId>],
        target: NodeId,
        span: Span,
    ) -> Result<Vec<bool>, SemanticError> {
        let mut seen = vec![false; rev.len()];
        let mut stack = vec![target];
        while let Some(node) = stack.pop() {
            let Some(slot) = usize::try_from(node).ok().and_then(|n| seen.get_mut(n)) else {
                continue;
            };
            if *slot {
                continue;
            }
            *slot = true;
            self.budget.tick(1, span)?;
            if let Some(prev) = usize::try_from(node).ok().and_then(|n| rev.get(n)) {
                self.budget
                    .tick(u64::try_from(prev.len()).unwrap_or(u64::MAX), span)?;
                stack.extend(prev.iter().copied());
            }
        }
        Ok(seen)
    }

    /// `from` から `to` へ届くか。
    pub(super) fn reaches(&self, from: NodeId, to: NodeId) -> bool {
        usize::try_from(to)
            .ok()
            .is_some_and(|t| self.reached(from).get(t).copied().unwrap_or(false))
    }
}

/// 組み込み関数の戻り値の決め方。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Returns {
    /// 全部の引数に依る。
    Args,
    /// 一様でない。
    Unknown,
    /// 先頭の引数のテクスチャの種類で決まる。
    Texture,
    /// 値を返さない。制御の流れだけに依る。
    Flow,
    /// 先頭の引数の指す `var` の呼び出しの後の値も一様でなくなる。
    RayQuery,
}

/// 組み込み関数の綴りから戻り値の決め方を引く。
pub(super) fn builtin_returns(word: &str) -> Returns {
    match word {
        "workgroupBarrier" | "storageBarrier" | "textureBarrier" | "subgroupBarrier" => {
            Returns::Flow
        }
        "textureLoad" => Returns::Texture,
        "dpdx"
        | "dpdxCoarse"
        | "dpdxFine"
        | "dpdy"
        | "dpdyCoarse"
        | "dpdyFine"
        | "fwidth"
        | "fwidthCoarse"
        | "fwidthFine"
        | "textureSample"
        | "textureSampleBias"
        | "textureSampleCompare"
        | "getCommittedHitVertexPositions"
        | "getCandidateHitVertexPositions"
        | "traceRay"
        | "coopLoadT"
        | "coopStoreT" => Returns::Unknown,
        _ if word.starts_with("atomic")
            || word.starts_with("textureAtomic")
            || word.starts_with("subgroup")
            || word.starts_with("quad") =>
        {
            Returns::Unknown
        }
        _ if word.starts_with("rayQuery") => Returns::RayQuery,
        _ => Returns::Args,
    }
}

/// 仮引数 1 つの節。
#[derive(Debug, Clone, Copy)]
pub(super) struct ParamNodes {
    /// 引数の値。
    pub(super) value: NodeId,
    /// ポインタの仮引数のアドレス空間。
    pub(super) space: Option<AddressSpace>,
    /// 関数の空間のポインタの、入りの中身と出の中身。
    pub(super) contents: Option<(NodeId, NodeId)>,
}

/// 参照・ポインタの根。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Root {
    /// 関数の中の `var`（局所の番号）。
    Var(u32),
    /// 関数の空間のポインタの仮引数（局所の番号）。擬似の `var` として追う。
    Pointer(u32),
    /// 関数の空間でないポインタの仮引数。
    Foreign(u32, AddressSpace),
    /// モジュールの変数（宣言の添字）。
    Module(u32),
    /// 構文で決められない根。
    Unknown,
}

/// 参照・ポインタの行き先。
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Place {
    pub(super) root: Root,
    /// 根の全部を指すか。
    pub(super) whole: bool,
    /// 行き先の中の添字の値の節。
    pub(super) indices: Vec<NodeId>,
}

impl Place {
    pub(super) fn new(root: Root) -> Self {
        Self {
            root,
            whole: true,
            indices: Vec::new(),
        }
    }
}

/// 関数 1 つの式と直線の文から、値のグラフを作る。
pub(super) struct FunctionGraph<'c, 'a> {
    pub(super) checker: &'c Checker<'a>,
    pub(super) unit: &'a TranslationUnit,
    pub(super) source: &'a str,
    pub(super) resolution: &'a Resolution,
    pub(super) function: u32,
    pub(super) graph: Graph<'c>,
    pub(super) params: HashMap<u32, ParamNodes>,
    /// `var`（と関数の空間のポインタの仮引数）の今の値。
    pub(super) vars: BTreeMap<u32, NodeId>,
    pub(super) lets: HashMap<u32, NodeId>,
    pub(super) pointers: HashMap<u32, Place>,
    /// 呼び出し先の要約。無ければ呼び出しの結果と引数の中身を一様でない側へ倒す。
    summaries: Option<&'c Summaries>,
    /// 組み込み関数の一様性の要件。無ければ要件を当てない。
    requirements: Option<&'c (dyn Fn(&str) -> BuiltinRequirement + 'c)>,
    /// `REQUIRED` から辺を張った節と、その位置。
    pub(super) required: Vec<(NodeId, Span)>,
}

impl<'c, 'a> FunctionGraph<'c, 'a> {
    /// 宣言の添字 `function` の関数のグラフを作る。関数でなければ `None`。
    pub(super) fn new(
        checker: &'c Checker<'a>,
        parts: (&'a TranslationUnit, &'a str, &'a Resolution),
        function: u32,
        budget: &'c Budget,
    ) -> Result<Option<Self>, SemanticError> {
        let (unit, source, resolution) = parts;
        let Some(Declaration::Function(decl)) = usize::try_from(function)
            .ok()
            .and_then(|i| unit.declarations.get(i))
        else {
            return Ok(None);
        };
        let mut this = Self {
            checker,
            unit,
            source,
            resolution,
            function,
            graph: Graph::new(budget),
            params: HashMap::new(),
            vars: BTreeMap::new(),
            lets: HashMap::new(),
            pointers: HashMap::new(),
            summaries: None,
            requirements: None,
            required: Vec::new(),
        };
        this.declare_params(decl)?;
        Ok(Some(this))
    }

    /// 呼び出し先の要約と組み込み関数の要件を渡す。
    pub(super) fn with_context(
        mut self,
        summaries: Option<&'c Summaries>,
        requirements: Option<&'c (dyn Fn(&str) -> BuiltinRequirement + 'c)>,
    ) -> Self {
        self.summaries = summaries;
        self.requirements = requirements;
        self
    }

    /// `node` が一様でなければならないと記録する。
    pub(super) fn require(&mut self, node: NodeId, span: Span) -> Result<(), SemanticError> {
        self.graph.add_edge(REQUIRED, node, span)?;
        self.required.push((node, span));
        Ok(())
    }

    /// グラフ。
    pub(super) fn graph(&self) -> &Graph<'c> {
        &self.graph
    }

    /// グラフを書き換える口。
    pub(super) fn graph_mut(&mut self) -> &mut Graph<'c> {
        &mut self.graph
    }

    /// 仮引数の節（局所の番号から引く）。
    pub(super) fn param(&self, local: u32) -> Option<ParamNodes> {
        self.params.get(&local).copied()
    }

    /// `var`（局所の番号）の今の値の節。
    pub(super) fn var_value(&self, local: u32) -> Option<NodeId> {
        self.vars.get(&local).copied()
    }

    /// `let`（局所の番号）の値の節。
    pub(super) fn let_value(&self, local: u32) -> Option<NodeId> {
        self.lets.get(&local).copied()
    }

    fn declare_params(&mut self, decl: &FunctionDecl) -> Result<(), SemanticError> {
        let stage = function_stage(decl, self.source);
        let types = self.checker.function_params(self.function).unwrap_or(&[]);
        for (index, parameter) in decl.parameters.iter().enumerate() {
            let Some(local) = self.resolution.declared_local(&parameter.name) else {
                continue;
            };
            let span = parameter.span;
            let value = self.graph.add_node(span)?;
            let ty = types.get(index);
            if stage != ShaderStageSet::NONE {
                let uniform = self.entry_param_uniform(stage, &parameter.attributes, ty);
                self.graph
                    .add_edge(value, if uniform { START } else { UNKNOWN }, span)?;
            }
            let space = match ty {
                Some(Type::Pointer { space, .. }) => Some(*space),
                _ => None,
            };
            let contents = if space == Some(AddressSpace::Function) {
                let incoming = self.graph.add_node(span)?;
                let outgoing = self.graph.add_node(span)?;
                self.vars.insert(local, incoming);
                Some((incoming, outgoing))
            } else {
                None
            };
            self.params.insert(
                local,
                ParamNodes {
                    value,
                    space,
                    contents,
                },
            );
        }
        Ok(())
    }

    /// 入口点の仮引数が一様な組み込み値だけで作られているか。
    fn entry_param_uniform(
        &self,
        stage: ShaderStageSet,
        attributes: &[Attribute],
        ty: Option<&Type>,
    ) -> bool {
        if let Some(Type::Struct(n)) = ty {
            let members = usize::try_from(*n)
                .ok()
                .and_then(|i| self.unit.declarations.get(i));
            return match members {
                Some(Declaration::Struct(s)) => {
                    !s.members.is_empty()
                        && s.members
                            .iter()
                            .all(|m| self.uniform_builtin(stage, &m.attributes))
                }
                _ => false,
            };
        }
        self.uniform_builtin(stage, attributes)
    }

    fn uniform_builtin(&self, stage: ShaderStageSet, attributes: &[Attribute]) -> bool {
        let name = attributes
            .iter()
            .find(|a| a.name.text(self.source) == Some("builtin"))
            .and_then(|a| a.arguments.as_ref()?.first())
            .and_then(|e| match &e.kind {
                ExpressionKind::Identifier(id) => id.name.text(self.source),
                _ => None,
            });
        let grid = stage == ShaderStageSet::COMPUTE
            || stage == ShaderStageSet::TASK
            || stage == ShaderStageSet::MESH;
        match name {
            Some("workgroup_id" | "num_workgroups" | "num_subgroups") => grid,
            Some("subgroup_size") => stage == ShaderStageSet::COMPUTE,
            _ => false,
        }
    }

    pub(super) fn join(&mut self, nodes: &[NodeId], span: Span) -> Result<NodeId, SemanticError> {
        self.graph.join(nodes, span)
    }

    /// 直線の文の並び `body` を、制御の流れ `flow` で順に処理する。
    pub(super) fn straight_line(
        &mut self,
        flow: NodeId,
        body: &Block,
    ) -> Result<(), SemanticError> {
        for statement in &body.statements {
            self.statement(flow, statement)?;
        }
        Ok(())
    }

    pub(super) fn statement(
        &mut self,
        flow: NodeId,
        statement: &Statement,
    ) -> Result<(), SemanticError> {
        self.graph.budget.tick(1, statement.span)?;
        match &statement.kind {
            StatementKind::Block(block) => self.straight_line(flow, block),
            StatementKind::Call(call) => self.call(flow, call).map(drop),
            StatementKind::Let(decl) => self.let_decl(flow, decl),
            StatementKind::Variable(decl) => self.var_decl(flow, decl),
            StatementKind::Assignment(_)
            | StatementKind::Increment(_)
            | StatementKind::Decrement(_) => self.assignment(flow, statement),
            StatementKind::Const(_)
            | StatementKind::ConstAssert(_)
            | StatementKind::Discard
            | StatementKind::Break
            | StatementKind::Continue => Ok(()),
            _ => Err(SemanticError::new(NOT_STRAIGHT_LINE, statement.span)),
        }
    }

    #[inline(never)]
    pub(super) fn let_decl(&mut self, flow: NodeId, decl: &LetDecl) -> Result<(), SemanticError> {
        let Some(local) = self.resolution.declared_local(&decl.name) else {
            return Ok(());
        };
        let init = &decl.initializer;
        if self.is_pointer_expr(init) {
            let place = self.place(flow, init)?;
            let value = self.pointer_value(flow, &place, init.span)?;
            self.pointers.insert(local, place);
            self.lets.insert(local, value);
        } else {
            let value = self.value(flow, init)?;
            self.lets.insert(local, value);
        }
        Ok(())
    }

    #[inline(never)]
    pub(super) fn var_decl(
        &mut self,
        flow: NodeId,
        decl: &VariableDecl,
    ) -> Result<(), SemanticError> {
        let Some(local) = self.resolution.declared_local(&decl.name) else {
            return Ok(());
        };
        let node = match &decl.initializer {
            Some(init) => {
                let value = self.value(flow, init)?;
                self.join(&[flow, value], decl.span)?
            }
            None => flow,
        };
        self.vars.insert(local, node);
        Ok(())
    }

    /// 代入・複合代入・増減。左辺の参照の式は 1 回だけ評価する。
    #[inline(never)]
    pub(super) fn assignment(
        &mut self,
        flow: NodeId,
        statement: &Statement,
    ) -> Result<(), SemanticError> {
        let span = statement.span;
        match &statement.kind {
            StatementKind::Assignment(a) => {
                let Some(target) = &a.target else {
                    return self.value(flow, &a.value).map(drop);
                };
                let place = self.place(flow, target)?;
                let rhs = self.value(flow, &a.value)?;
                let value = if a.operator == super::ast::AssignmentOperator::Assign {
                    rhs
                } else {
                    let old = self.read_place(flow, &place, span)?;
                    self.join(&[old, rhs], span)?
                };
                self.write_place(flow, &place, value, span)
            }
            StatementKind::Increment(target) | StatementKind::Decrement(target) => {
                let place = self.place(flow, target)?;
                let old = self.read_place(flow, &place, span)?;
                self.write_place(flow, &place, old, span)
            }
            _ => Ok(()),
        }
    }

    /// 評価した値が、ポインタの行き先を持つ式か。
    fn is_pointer_expr(&self, expr: &Expression) -> bool {
        match &expr.kind {
            ExpressionKind::Paren(inner) => self.is_pointer_expr(inner),
            ExpressionKind::Unary(u) => u
                .operators
                .first()
                .is_some_and(|o| o.operator == UnaryOperator::AddressOf),
            ExpressionKind::Identifier(id) => match self.resolution.binding(&id.name) {
                Some(Binding::Local(i)) => {
                    self.pointers.contains_key(&i)
                        || self.params.get(&i).is_some_and(|p| p.space.is_some())
                }
                _ => false,
            },
            _ => false,
        }
    }

    /// 参照・ポインタの式の行き先。読まない。左辺と `&` の被演算子で使う。
    pub(super) fn place(
        &mut self,
        flow: NodeId,
        expr: &Expression,
    ) -> Result<Place, SemanticError> {
        self.graph.budget.tick(1, expr.span)?;
        match &expr.kind {
            ExpressionKind::Paren(inner) => self.place(flow, inner),
            ExpressionKind::Identifier(id) => Ok(self.identifier_place(&id.name)),
            ExpressionKind::Unary(u) => self.unary_place(flow, expr, u),
            ExpressionKind::Postfix(_) => self.postfix_place(flow, expr),
            _ => {
                self.value(flow, expr)?;
                Ok(Place::new(Root::Unknown))
            }
        }
    }

    fn identifier_place(&self, name: &super::ast::Ident) -> Place {
        let root = match self.resolution.binding(name) {
            Some(Binding::Module(n)) => Root::Module(n),
            Some(Binding::Local(i)) => match self.resolution.local(i).map(|l| l.kind()) {
                Some(LocalKind::Var) => Root::Var(i),
                Some(LocalKind::Let) => {
                    return self
                        .pointers
                        .get(&i)
                        .cloned()
                        .unwrap_or_else(|| Place::new(Root::Unknown));
                }
                Some(LocalKind::Parameter) => match self.params.get(&i).and_then(|p| p.space) {
                    Some(AddressSpace::Function) => Root::Pointer(i),
                    Some(space) => Root::Foreign(i, space),
                    None => Root::Unknown,
                },
                _ => Root::Unknown,
            },
            _ => Root::Unknown,
        };
        Place::new(root)
    }

    #[inline(never)]
    fn unary_place(
        &mut self,
        flow: NodeId,
        expr: &Expression,
        u: &UnaryExpression,
    ) -> Result<Place, SemanticError> {
        match u.operators.last().map(|o| o.operator) {
            Some(UnaryOperator::AddressOf | UnaryOperator::Indirection) => {
                self.place(flow, &u.operand)
            }
            _ => {
                self.value(flow, expr)?;
                Ok(Place::new(Root::Unknown))
            }
        }
    }

    #[inline(never)]
    fn postfix_place(&mut self, flow: NodeId, expr: &Expression) -> Result<Place, SemanticError> {
        let ExpressionKind::Postfix(p) = &expr.kind else {
            return Ok(Place::new(Root::Unknown));
        };
        let mut place = self.place(flow, &p.base)?;
        for accessor in &p.accessors {
            place.whole = false;
            if let Accessor::Index { index, .. } = accessor {
                let node = self.value(flow, index)?;
                place.indices.push(node);
            }
        }
        Ok(place)
    }

    /// 場所の中身を読んだ値。
    pub(super) fn read_place(
        &mut self,
        flow: NodeId,
        place: &Place,
        span: Span,
    ) -> Result<NodeId, SemanticError> {
        let mut nodes = vec![flow];
        nodes.extend(&place.indices);
        match place.root {
            Root::Var(l) => {
                nodes.push(self.vars.get(&l).copied().unwrap_or(UNKNOWN));
            }
            Root::Pointer(l) => {
                nodes.push(self.vars.get(&l).copied().unwrap_or(UNKNOWN));
                nodes.push(self.params.get(&l).map_or(UNKNOWN, |p| p.value));
            }
            Root::Foreign(l, space) => {
                if access_of(space) != AccessMode::Read {
                    return Ok(UNKNOWN);
                }
                nodes.push(self.params.get(&l).map_or(UNKNOWN, |p| p.value));
            }
            Root::Module(n) => {
                if self.module_var_writable(n) {
                    return Ok(UNKNOWN);
                }
            }
            Root::Unknown => return Ok(UNKNOWN),
        }
        self.join(&nodes, span)
    }

    /// モジュールの変数が、書ける空間（か、型が引けない）なら真。
    fn module_var_writable(&self, number: u32) -> bool {
        match self.checker.module_value(number).map(|t| &t.ty) {
            Some(Type::Reference { space, .. }) => access_of(*space) != AccessMode::Read,
            Some(_) => false,
            None => true,
        }
    }

    /// ポインタの値。流・行き先の添字・ポインタの仮引数の引数の値に依る。
    pub(super) fn pointer_value(
        &mut self,
        flow: NodeId,
        place: &Place,
        span: Span,
    ) -> Result<NodeId, SemanticError> {
        let mut nodes = vec![flow];
        nodes.extend(&place.indices);
        if let Root::Pointer(l) | Root::Foreign(l, _) = place.root {
            nodes.push(self.params.get(&l).map_or(UNKNOWN, |p| p.value));
        }
        self.join(&nodes, span)
    }

    /// 場所へ値を書く。関数の中の `var` だけを追う。
    pub(super) fn write_place(
        &mut self,
        flow: NodeId,
        place: &Place,
        value: NodeId,
        span: Span,
    ) -> Result<(), SemanticError> {
        match place.root {
            Root::Var(l) | Root::Pointer(l) => {
                let mut nodes = vec![flow, value];
                if !place.whole {
                    nodes.push(self.vars.get(&l).copied().unwrap_or(UNKNOWN));
                    nodes.extend(&place.indices);
                }
                let node = self.join(&nodes, span)?;
                self.vars.insert(l, node);
                Ok(())
            }
            Root::Unknown => self.poison_vars(span),
            Root::Foreign(..) | Root::Module(_) => Ok(()),
        }
    }

    /// 行き先を決められない書き込みの後、全部の `var` の値を一様でない側へ合流させる。
    pub(super) fn poison_vars(&mut self, span: Span) -> Result<(), SemanticError> {
        let keys: Vec<u32> = self.vars.keys().copied().collect();
        for key in keys {
            let old = self.vars.get(&key).copied().unwrap_or(UNKNOWN);
            let node = self.join(&[old, UNKNOWN], span)?;
            self.vars.insert(key, node);
        }
        Ok(())
    }

    /// 値の位置の式の値の節。制御の流れ `flow` で評価する。
    pub(super) fn value(
        &mut self,
        flow: NodeId,
        expr: &Expression,
    ) -> Result<NodeId, SemanticError> {
        self.graph.budget.tick(1, expr.span)?;
        match &expr.kind {
            ExpressionKind::Literal(_) => Ok(flow),
            ExpressionKind::Paren(inner) => self.value(flow, inner),
            ExpressionKind::Identifier(id) => self.identifier_value(flow, &id.name, expr.span),
            ExpressionKind::Call(call) => self.call(flow, call),
            ExpressionKind::Unary(u) => self.unary_value(flow, u, expr.span),
            ExpressionKind::Postfix(_) => self.postfix_value(flow, expr),
            ExpressionKind::Binary(_) => self.binary_value(flow, expr),
        }
    }

    #[inline(never)]
    fn identifier_value(
        &mut self,
        flow: NodeId,
        name: &super::ast::Ident,
        span: Span,
    ) -> Result<NodeId, SemanticError> {
        match self.resolution.binding(name) {
            Some(Binding::Local(i)) => match self.resolution.local(i).map(|l| l.kind()) {
                Some(LocalKind::Parameter) => {
                    let arg = self.params.get(&i).map_or(UNKNOWN, |p| p.value);
                    self.join(&[flow, arg], span)
                }
                Some(LocalKind::Let) => {
                    let value = self.lets.get(&i).copied().unwrap_or(UNKNOWN);
                    self.join(&[flow, value], span)
                }
                Some(LocalKind::Var) => self.read_place(flow, &Place::new(Root::Var(i)), span),
                Some(LocalKind::Const) => Ok(flow),
                None => Ok(UNKNOWN),
            },
            Some(Binding::Module(n)) => {
                match self
                    .unit
                    .declarations
                    .get(usize::try_from(n).unwrap_or(usize::MAX))
                {
                    Some(Declaration::Variable(_)) => {
                        self.read_place(flow, &Place::new(Root::Module(n)), span)
                    }
                    _ => Ok(flow),
                }
            }
            Some(_) => Ok(flow),
            None => Ok(UNKNOWN),
        }
    }

    #[inline(never)]
    fn unary_value(
        &mut self,
        flow: NodeId,
        u: &UnaryExpression,
        span: Span,
    ) -> Result<NodeId, SemanticError> {
        let innermost = u.operators.last().map(|o| o.operator);
        let Some(first @ (UnaryOperator::AddressOf | UnaryOperator::Indirection)) = innermost
        else {
            return self.value(flow, &u.operand);
        };
        let place = self.place(flow, &u.operand)?;
        let mut pointer = first == UnaryOperator::AddressOf;
        let mut loaded = false;
        for op in u.operators.iter().rev().skip(1) {
            match (op.operator, pointer, loaded) {
                (UnaryOperator::AddressOf, false, false) => pointer = true,
                (UnaryOperator::Indirection, true, false) => pointer = false,
                _ => loaded = true,
            }
            if loaded {
                break;
            }
        }
        if pointer {
            self.pointer_value(flow, &place, span)
        } else {
            self.read_place(flow, &place, span)
        }
    }

    #[inline(never)]
    fn postfix_value(&mut self, flow: NodeId, expr: &Expression) -> Result<NodeId, SemanticError> {
        let ExpressionKind::Postfix(p) = &expr.kind else {
            return Ok(UNKNOWN);
        };
        if self.is_pointer_expr(&p.base) {
            let place = self.place(flow, expr)?;
            return self.read_place(flow, &place, expr.span);
        }
        let mut nodes = vec![self.value(flow, &p.base)?];
        for accessor in &p.accessors {
            if let Accessor::Index { index, .. } = accessor {
                nodes.push(self.value(flow, index)?);
            }
        }
        self.join(&nodes, expr.span)
    }

    /// `var` の今の値の写し。
    fn save_vars(&self, span: Span) -> Result<BTreeMap<u32, NodeId>, SemanticError> {
        self.graph
            .budget()
            .tick(u64::try_from(self.vars.len()).unwrap_or(u64::MAX), span)?;
        Ok(self.vars.clone())
    }

    /// `saved` の値と今の値を鍵ごとに合流させ、両方へ書く。
    fn merge_vars(
        &mut self,
        saved: &mut BTreeMap<u32, NodeId>,
        span: Span,
    ) -> Result<(), SemanticError> {
        self.graph
            .budget()
            .tick(u64::try_from(self.vars.len()).unwrap_or(u64::MAX), span)?;
        let keys: Vec<u32> = self.vars.keys().copied().collect();
        for key in keys {
            let now = self.vars.get(&key).copied().unwrap_or(UNKNOWN);
            let old = saved.get(&key).copied().unwrap_or(now);
            if old != now {
                let node = self.join(&[old, now], span)?;
                self.vars.insert(key, node);
            }
        }
        saved.clone_from(&self.vars);
        Ok(())
    }

    #[inline(never)]
    fn binary_value(&mut self, flow: NodeId, expr: &Expression) -> Result<NodeId, SemanticError> {
        let ExpressionKind::Binary(b) = &expr.kind else {
            return Ok(UNKNOWN);
        };
        let short_circuit = b.rest.first().is_some_and(|r| {
            matches!(
                r.operator,
                BinaryOperator::ShortCircuitAnd | BinaryOperator::ShortCircuitOr
            )
        });
        let first = self.value(flow, &b.first)?;
        if short_circuit {
            let mut left = first;
            // 右辺は実行されないことがあるので、実行の前後の `var` の値を合流させる。
            let mut saved = self.save_vars(expr.span)?;
            for operand in &b.rest {
                left = self.value(left, &operand.operand)?;
                self.merge_vars(&mut saved, expr.span)?;
            }
            return Ok(left);
        }
        let mut nodes = vec![first];
        for operand in &b.rest {
            nodes.push(self.value(flow, &operand.operand)?);
        }
        self.join(&nodes, expr.span)
    }

    #[inline(never)]
    fn call(&mut self, flow: NodeId, call: &CallExpression) -> Result<NodeId, SemanticError> {
        match self.resolution.binding(&call.callee.name) {
            Some(Binding::BuiltinFunction) => self.builtin_call(flow, call),
            Some(Binding::Module(n)) if self.is_function(n) => self.user_call(flow, call, n),
            Some(Binding::Module(_) | Binding::PredeclaredType | Binding::TypeGenerator) => {
                let mut nodes = vec![flow];
                for argument in &call.arguments {
                    nodes.push(self.value(flow, argument)?);
                }
                self.join(&nodes, call.span)
            }
            _ => {
                for argument in &call.arguments {
                    self.value(flow, argument)?;
                }
                Ok(UNKNOWN)
            }
        }
    }

    fn is_function(&self, number: u32) -> bool {
        matches!(
            usize::try_from(number)
                .ok()
                .and_then(|i| self.unit.declarations.get(i)),
            Some(Declaration::Function(_))
        )
    }

    /// 利用者の関数の呼び出し。結果と、ポインタで渡した `var` の後の値を一様でない側へ合流させる。
    #[inline(never)]
    fn user_call(
        &mut self,
        flow: NodeId,
        call: &CallExpression,
        function: u32,
    ) -> Result<NodeId, SemanticError> {
        if let Some(summaries) = self.summaries {
            return apply_summary(self, summaries, flow, call, function);
        }
        let checker = self.checker;
        let types = checker.function_params(function).unwrap_or(&[]);
        let mut effects = Vec::new();
        for (index, argument) in call.arguments.iter().enumerate() {
            if let Some(Type::Pointer { .. }) = types.get(index) {
                let place = self.place(flow, argument)?;
                self.pointer_value(flow, &place, argument.span)?;
                effects.push(place);
            } else {
                self.value(flow, argument)?;
            }
        }
        for place in &effects {
            self.write_place(flow, place, UNKNOWN, call.span)?;
        }
        self.join(&[flow, UNKNOWN], call.span)
    }

    #[inline(never)]
    fn builtin_call(
        &mut self,
        flow: NodeId,
        call: &CallExpression,
    ) -> Result<NodeId, SemanticError> {
        let Some(word) = call.callee.name.text(self.source) else {
            return Ok(UNKNOWN);
        };
        let returns = builtin_returns(word);
        let requirement = self.requirements.map(|f| f(word));
        let mut ray_place = None;
        let mut nodes = vec![flow];
        if requirement.is_some_and(|r| r.site) {
            self.require(flow, call.span)?;
        }
        for (index, argument) in call.arguments.iter().enumerate() {
            if index == 0 && returns == Returns::RayQuery {
                let place = self.place(flow, argument)?;
                nodes.push(self.pointer_value(flow, &place, argument.span)?);
                ray_place = Some(place);
            } else {
                nodes.push(self.value(flow, argument)?);
            }
            if requirement.is_some_and(|r| r.args.contains(&index)) {
                let node = nodes.last().copied().unwrap_or(UNKNOWN);
                self.require(node, call.span)?;
            }
        }
        if let Some(place) = ray_place {
            self.write_place(flow, &place, UNKNOWN, call.span)?;
        }
        match returns {
            Returns::Args => self.join(&nodes, call.span),
            Returns::Flow => Ok(flow),
            Returns::Unknown | Returns::RayQuery => Ok(UNKNOWN),
            Returns::Texture => {
                if self.texture_load_uniform(call.arguments.first()) {
                    self.join(&nodes, call.span)
                } else {
                    Ok(UNKNOWN)
                }
            }
        }
    }

    /// `textureLoad` の先頭の引数が、読み書きの storage テクスチャでないと引けるか。
    fn texture_load_uniform(&self, texture: Option<&Expression>) -> bool {
        let mut expr = texture;
        while let Some(Expression {
            kind: ExpressionKind::Paren(inner),
            ..
        }) = expr
        {
            expr = Some(inner);
        }
        let Some(Expression {
            kind: ExpressionKind::Identifier(id),
            ..
        }) = expr
        else {
            return false;
        };
        let ty = match self.resolution.binding(&id.name) {
            Some(Binding::Module(n)) => self.checker.module_value(n).map(|t| t.ty.clone()),
            Some(Binding::Local(i)) => {
                let index = self.param_index(i);
                index
                    .and_then(|k| self.checker.function_params(self.function)?.get(k))
                    .cloned()
            }
            _ => None,
        };
        let ty = match ty {
            Some(Type::Reference { store, .. }) => Some(*store),
            other => other,
        };
        match ty {
            Some(Type::Named(NamedType::Texture { class, .. })) => match class {
                TextureClass::Storage { access, .. } => !matches!(
                    access,
                    StorageTextureAccess::ReadWrite | StorageTextureAccess::Atomic
                ),
                _ => true,
            },
            _ => false,
        }
    }

    /// 局所の番号が、今の関数の何番目の仮引数か。
    fn param_index(&self, local: u32) -> Option<usize> {
        let Some(Declaration::Function(decl)) = self
            .unit
            .declarations
            .get(usize::try_from(self.function).ok()?)
        else {
            return None;
        };
        decl.parameters
            .iter()
            .position(|p| self.resolution.declared_local(&p.name) == Some(local))
    }
}

#[cfg(test)]
mod tests {
    use super::super::check::check_source;
    use super::super::const_eval::ConstEvaluator;
    use super::super::parser::MAX_NESTING_DEPTH;
    use super::*;

    /// 試験の入力 1 つ分。`check_source` を通した入力から関数 `name` のグラフを作る。
    fn analyze<R>(
        source: &str,
        name: &str,
        budget: &Budget,
        run: impl FnOnce(&mut FunctionGraph<'_, '_>, &FunctionDecl, &Resolution) -> R,
    ) -> Result<R, SemanticError> {
        analyze_with(source, name, budget, true, run)
    }

    /// `analyze` の本体。`walk_body` が偽なら本体の直線解析を経ず、仮引数の節だけを持つグラフで `run` を呼ぶ。
    fn analyze_with<R>(
        source: &str,
        name: &str,
        budget: &Budget,
        walk_body: bool,
        run: impl FnOnce(&mut FunctionGraph<'_, '_>, &FunctionDecl, &Resolution) -> R,
    ) -> Result<R, SemanticError> {
        let module = check_source(source).unwrap_or_else(|e| panic!("{source}: {e:?}"));
        let (unit, text, resolution) = module.parts();
        let evaluator = ConstEvaluator::new(unit, text, resolution);
        let count = |c: &Checker<'_>, e: &Expression| evaluator.count(c, e);
        let checker = Checker::new(unit, text, resolution, &count)?;
        let (index, decl) = unit
            .declarations
            .iter()
            .enumerate()
            .find_map(|(i, d)| match d {
                Declaration::Function(f) if f.name.text(text) == Some(name) => Some((i, f)),
                _ => None,
            })
            .unwrap_or_else(|| panic!("no function {name}"));
        let number = u32::try_from(index).unwrap_or(u32::MAX);
        let mut fg = FunctionGraph::new(&checker, (unit, text, resolution), number, budget)?
            .unwrap_or_else(|| panic!("not a function"));
        if walk_body {
            fg.straight_line(START, &decl.body)?;
        }
        Ok(run(&mut fg, decl, resolution))
    }

    /// 本体の最上位の `let` の名前の値の節。
    fn let_node(
        fg: &FunctionGraph<'_, '_>,
        decl: &FunctionDecl,
        res: &Resolution,
        src: &str,
        name: &str,
    ) -> NodeId {
        for s in &decl.body.statements {
            if let StatementKind::Let(l) = &s.kind
                && l.name.text(src) == Some(name)
                && let Some(local) = res.declared_local(&l.name)
            {
                return fg.let_value(local).unwrap_or(UNKNOWN);
            }
        }
        panic!("no let {name}");
    }

    /// 本体の最上位の `var` の名前の終わりの値の節。
    fn var_node(
        fg: &FunctionGraph<'_, '_>,
        decl: &FunctionDecl,
        res: &Resolution,
        src: &str,
        name: &str,
    ) -> NodeId {
        for s in &decl.body.statements {
            if let StatementKind::Variable(v) = &s.kind
                && v.name.text(src) == Some(name)
                && let Some(local) = res.declared_local(&v.name)
            {
                return fg.var_value(local).unwrap_or(UNKNOWN);
            }
        }
        panic!("no var {name}");
    }

    /// `let` か `var` の名前の値が、「要」から辺を張って一様でない側へ届くか。
    fn non_uniform(body: &str, extra: &str, name: &str) -> bool {
        let source = format!(
            "{extra}\n@compute @workgroup_size(1) fn main(@builtin(local_invocation_index) lid: u32, @builtin(workgroup_id) wg: vec3u) {{\n{body}\n}}"
        );
        let budget = Budget::with_limit(1 << 20);
        analyze(&source, "main", &budget, |fg, decl, res| {
            let is_var = decl
                .body
                .statements
                .iter()
                .any(|s| matches!(&s.kind, StatementKind::Variable(v) if v.name.text(&source) == Some(name)));
            let node = if is_var {
                var_node(fg, decl, res, &source, name)
            } else {
                let_node(fg, decl, res, &source, name)
            };
            let span = decl.span;
            let _ = fg.graph_mut().add_edge(REQUIRED, node, span);
            fg.graph().reaches(REQUIRED, UNKNOWN)
        })
        .unwrap_or_else(|e| panic!("{body}: {}", e.message()))
    }

    fn uniform(body: &str, name: &str) -> bool {
        !non_uniform(body, "", name)
    }

    fn uniform_with(extra: &str, body: &str, name: &str) -> bool {
        !non_uniform(body, extra, name)
    }

    // TASK-1619: リテラル・`const`・`override`・読むだけの資源は一様で、書ける変数の読みは一様でない。
    #[test]
    fn expression_values() {
        assert!(uniform("let a = 1u;", "a"));
        assert!(uniform("const c = 2u; let a = c + 1u;", "a"));
        let decls = "override o: u32 = 1u;\n\
            @group(0) @binding(0) var<uniform> u: vec4f;\n\
            @group(0) @binding(1) var<storage, read> sr: array<u32>;\n\
            @group(0) @binding(2) var<storage, read_write> sw: array<u32>;\n\
            @group(0) @binding(3) var t: texture_2d<f32>;\n\
            var<private> p: u32;\nvar<workgroup> w: u32;\n";
        assert!(uniform_with(decls, "let a = o;", "a"));
        assert!(uniform_with(decls, "let a = u.x;", "a"));
        assert!(uniform_with(decls, "let a = sr[0];", "a"));
        assert!(uniform_with(decls, "let a = textureDimensions(t);", "a"));
        assert!(!uniform_with(decls, "let a = sw[0];", "a"));
        assert!(!uniform_with(decls, "let a = p;", "a"));
        assert!(!uniform_with(decls, "let a = w;", "a"));
        assert!(!uniform_with(decls, "let a = sr[lid];", "a"));
        assert!(uniform_with(decls, "let a = &p;", "a"));
        assert!(uniform_with(decls, "let a = &w;", "a"));
    }

    // TASK-1619: 入口点の組み込み値は、一部の値だけが一様。
    #[test]
    fn entry_builtins() {
        assert!(uniform("let a = wg.x;", "a"));
        assert!(!uniform("let a = lid;", "a"));
        let params =
            |stage: &str, args: &str, body: &str| format!("{stage} fn main({args}) {{ {body} }}");
        let check = |src: &str| {
            let budget = Budget::with_limit(1 << 20);
            analyze_with(src, "main", &budget, false, |fg, decl, res| {
                let first = decl
                    .parameters
                    .first()
                    .and_then(|p| res.declared_local(&p.name));
                let node = first.and_then(|l| fg.param(l)).map_or(UNKNOWN, |p| p.value);
                let _ = fg.graph_mut().add_edge(REQUIRED, node, decl.span);
                fg.graph().reaches(REQUIRED, UNKNOWN)
            })
            .unwrap_or_else(|e| panic!("{src}: {}", e.message()))
        };
        let compute = "@compute @workgroup_size(1)";
        assert!(!check(&params(
            compute,
            "@builtin(num_workgroups) n: vec3u",
            ""
        )));
        assert!(!check(&params(
            compute,
            "@builtin(subgroup_size) n: u32",
            ""
        )));
        assert!(!check(&params(
            compute,
            "@builtin(num_subgroups) n: u32",
            ""
        )));
        assert!(check(&params(
            compute,
            "@builtin(subgroup_invocation_id) n: u32",
            ""
        )));
        assert!(check(
            "@vertex fn main(@builtin(vertex_index) n: u32) -> @builtin(position) vec4f { return vec4f(); }"
        ));
        let structs = "struct A { @builtin(workgroup_id) w: vec3u, @builtin(num_workgroups) n: vec3u }\n\
            struct B { @builtin(workgroup_id) w: vec3u, @builtin(local_invocation_index) l: u32 }\n";
        assert!(!check(&format!("{structs}{}", params(compute, "a: A", ""))));
        assert!(check(&format!("{structs}{}", params(compute, "b: B", ""))));
    }

    // TASK-1619: 入口点でない関数の仮引数は節だけを持ち、辺を持たない。
    #[test]
    fn helper_params() {
        let source = "fn h(a: u32, p: ptr<function, u32>, q: ptr<private, u32>) { let x = a; let y = *q; }\n@compute @workgroup_size(1) fn main() {}";
        let budget = Budget::with_limit(1 << 20);
        let result = analyze(source, "h", &budget, |fg, decl, res| {
            let local = |i: usize| {
                res.declared_local(&decl.parameters[i].name)
                    .unwrap_or(u32::MAX)
            };
            let a = fg.param(local(0)).map(|p| p.value).unwrap_or(UNKNOWN);
            let p = fg.param(local(1));
            let q = fg.param(local(2));
            let x = let_node(fg, decl, res, source, "x");
            let y = let_node(fg, decl, res, source, "y");
            (
                fg.graph().reaches(a, UNKNOWN),
                p.and_then(|p| p.contents).is_some_and(|(i, o)| i != o),
                q.is_some_and(|q| q.contents.is_none()),
                fg.graph().reaches(x, a),
                fg.graph().reaches(x, UNKNOWN),
                fg.graph().reaches(y, UNKNOWN),
            )
        });
        assert_eq!(result.ok(), Some((false, true, true, true, false, true)));
    }

    // TASK-1619: 読み取り専用のポインタ仮引数の逆参照は、仮引数自身の値に依る。
    #[test]
    fn read_pointer_param_deref_depends_on_param() {
        let source = "@group(0) @binding(0) var<storage, read> s: array<u32>;\n\
            fn h(p: ptr<storage, u32, read>, q: ptr<function, u32>) { let x = *p; let y = *q; }\n\
            @compute @workgroup_size(1) fn main() {}";
        let budget = Budget::with_limit(1 << 20);
        let result = analyze(source, "h", &budget, |fg, decl, res| {
            let local = |i: usize| {
                res.declared_local(&decl.parameters[i].name)
                    .unwrap_or(u32::MAX)
            };
            let p = fg.param(local(0)).map(|p| p.value).unwrap_or(UNKNOWN);
            let q = fg.param(local(1)).map(|p| p.value).unwrap_or(UNKNOWN);
            let x = let_node(fg, decl, res, source, "x");
            let y = let_node(fg, decl, res, source, "y");
            (fg.graph().reaches(x, p), fg.graph().reaches(y, q))
        });
        assert_eq!(result.ok(), Some((true, true)));
    }

    // TASK-1619: `var` の値は、初期値と代入で決まり、不定の後の全部への代入で一様に戻る。
    #[test]
    fn var_values() {
        assert!(uniform("var x: u32; x = 1u;", "x"));
        assert!(uniform("var x: u32;", "x"));
        assert!(!uniform("var x = lid;", "x"));
        assert!(!uniform("var x: u32; x = lid;", "x"));
        assert!(uniform("var x = lid; x = 2u;", "x"));
        assert!(uniform("var x = lid; (x) = 2u;", "x"));
        assert!(uniform("var x = lid; *(&x) = 2u;", "x"));
        assert!(!uniform("var x = 1u; x = x + lid;", "x"));
        assert!(!uniform("var x = 1u; let y = x; x = lid;", "x"));
        assert!(uniform("var x = 1u; let y = x; x = lid;", "y"));
    }

    // TASK-1619: 一部への代入は、前の値と添字と代入した値を合わせる。
    #[test]
    fn partial_assignment() {
        assert!(!uniform("var a: array<u32, 4>; a[lid % 4u] = 1u;", "a"));
        assert!(uniform("var a: array<u32, 4>; a[1] = 1u;", "a"));
        assert!(!uniform("var a: array<u32, 4>; a[1] = lid;", "a"));
        assert!(!uniform(
            "var a: array<u32, 4> = array<u32, 4>(lid, 0u, 0u, 0u); a[0] = 1u;",
            "a"
        ));
        assert!(!uniform("var v = vec2u(lid, 0u); v.y = 1u;", "v"));
        assert!(uniform("var v = vec2u(0u, 0u); v.y = 1u;", "v"));
    }

    // TASK-1619: ポインタの `let` は行き先を覚え、添字は `let` の時点の値で固まる。
    #[test]
    fn pointer_lets() {
        assert!(!uniform("var x = 0u; let p = &x; *p = lid;", "x"));
        assert!(uniform("var x = lid; let p = &x; *p = 1u;", "x"));
        assert!(!uniform(
            "var a: array<u32, 4>; var i = lid; let p = &a[i]; i = 0u; *p = 1u;",
            "a"
        ));
        assert!(uniform(
            "var a: array<u32, 4>; var i = 0u; let p = &a[i]; i = lid; *p = 1u;",
            "a"
        ));
        assert!(!uniform("var x = 0u; let p = &x; let v = *p + lid;", "v"));
        assert!(uniform("var x = 0u; let p = &x; let v = *p;", "v"));
        assert!(!uniform("var x = lid; let p = &x; let v = *p;", "v"));
    }

    // TASK-1619: `&*q` は `q` の値の依存を失わない。
    #[test]
    fn address_of_indirection_keeps_pointer_value() {
        assert!(!uniform(
            "var a: array<u32, 4>; let q = &a[lid]; let r = &*q;",
            "r"
        ));
        assert!(uniform(
            "var a: array<u32, 4>; let q = &a[0]; let r = &*q;",
            "r"
        ));
        assert!(uniform("var x = 0u; let r = &*&x;", "r"));
    }

    // TASK-1619: 複合代入は読んでから代入し、増減は一様を保つ。
    #[test]
    fn compound_and_step() {
        assert!(!uniform("var x = 0u; x += lid;", "x"));
        assert!(uniform("var x = 0u; x += 1u;", "x"));
        assert!(!uniform("var x = lid; x += 1u;", "x"));
        assert!(uniform("var x = 0u; x++;", "x"));
        assert!(!uniform("var x = lid; x--;", "x"));
        assert!(uniform("var x = 0u; _ = lid;", "x"));
    }

    // TASK-1619: `&&`・`||` は、左の値を流として右を評価する。
    #[test]
    fn short_circuit() {
        assert!(!uniform("let a = (lid == 0u) && true;", "a"));
        assert!(!uniform("let a = true || (lid == 0u);", "a"));
        assert!(!uniform(
            "let a = true && true && (lid == 0u) && true;",
            "a"
        ));
        assert!(uniform("let a = true && false;", "a"));
        assert!(uniform("let a = (1u == 1u) || (2u == 2u);", "a"));
    }

    // TASK-1619: 組み込み関数の戻り値は語ごとに決まる。
    #[test]
    fn builtin_results() {
        let decls = "var<workgroup> w: u32;\nvar<workgroup> wa: array<u32, 4>;\n\
            var<workgroup> at: atomic<u32>;\n\
            @group(0) @binding(0) var t: texture_2d<f32>;\n\
            @group(0) @binding(1) var s: sampler;\n\
            @group(0) @binding(2) var st: texture_storage_2d<rgba8unorm, read_write>;\n\
            @group(0) @binding(3) var sr: texture_storage_2d<rgba8unorm, read>;\n";
        assert!(uniform_with(decls, "let a = sin(1.0);", "a"));
        assert!(!uniform_with(decls, "let a = sin(f32(lid));", "a"));
        assert!(!uniform_with(decls, "let a = atomicAdd(&at, 1u);", "a"));
        assert!(!uniform_with(decls, "let a = atomicLoad(&at);", "a"));
        assert!(!uniform_with(decls, "let a = dpdx(1.0);", "a"));
        assert!(!uniform_with(
            decls,
            "let a = textureSample(t, s, vec2f(0.0));",
            "a"
        ));
        assert!(!uniform_with(decls, "let a = subgroupAdd(1u);", "a"));
        assert!(!uniform_with(decls, "let a = quadSwapX(1u);", "a"));
        assert!(uniform_with(
            decls,
            "let a = textureLoad(t, vec2u(0u), 0);",
            "a"
        ));
        assert!(uniform_with(
            decls,
            "let a = textureLoad(sr, vec2u(0u));",
            "a"
        ));
        assert!(!uniform_with(
            decls,
            "let a = textureLoad(st, vec2u(0u));",
            "a"
        ));
        assert!(!uniform_with(
            decls,
            "let a = textureLoad(t, vec2u(lid), 0);",
            "a"
        ));
        assert!(uniform_with(
            decls,
            "let a = workgroupUniformLoad(&w);",
            "a"
        ));
        assert!(uniform_with(
            decls,
            "let a = workgroupUniformLoad(&wa[1]);",
            "a"
        ));
        assert!(!uniform_with(
            decls,
            "let a = workgroupUniformLoad(&wa[lid]);",
            "a"
        ));
        assert!(uniform_with(decls, "let a = f32(1u) + sin(2.0);", "a"));
    }

    // TASK-1619: 組み込みの名前を覆う利用者の関数は、利用者の関数として扱う。
    #[test]
    fn shadowed_builtin() {
        let decls = "fn dpdx(x: f32) -> f32 { return x; }";
        assert!(!uniform_with(decls, "let a = dpdx(1.0);", "a"));
        let decls = "fn sin(x: f32) -> f32 { return x; }";
        assert!(!uniform_with(decls, "let a = sin(1.0);", "a"));
    }

    // TASK-1619: 利用者の関数の結果と、ポインタで渡した `var` は一様でない側に倒す。
    #[test]
    fn user_calls() {
        let decls = "fn id(x: u32) -> u32 { return x; }\n\
            fn set(p: ptr<function, u32>) { *p = 1u; }\n\
            fn setp(p: ptr<function, array<u32, 4>>) { }";
        assert!(!uniform_with(decls, "let a = id(1u);", "a"));
        assert!(!uniform_with(decls, "var x = 0u; set(&x);", "x"));
        assert!(!uniform_with(decls, "var a: array<u32, 4>; setp(&a);", "a"));
        assert!(uniform_with(decls, "var x = 0u; var y = 0u; set(&y);", "x"));
    }

    // TASK-1619: レイの問い合わせへポインタで渡した `var` は、呼び出しの後で一様でない。
    #[test]
    fn ray_query_effect() {
        let source = "enable wgpu_ray_query;\n\
            fn h(rq: ptr<function, ray_query>) { let r = rayQueryProceed(rq); }\n\
            @compute @workgroup_size(1) fn main() {}";
        let budget = Budget::with_limit(1 << 20);
        let result = analyze(source, "h", &budget, |fg, decl, res| {
            let local = res
                .declared_local(&decl.parameters[0].name)
                .unwrap_or(u32::MAX);
            let r = let_node(fg, decl, res, source, "r");
            (
                fg.var_value(local)
                    .is_some_and(|v| fg.graph().reaches(v, UNKNOWN)),
                fg.graph().reaches(r, UNKNOWN),
            )
        });
        assert_eq!(result.ok(), Some((true, true)));
    }

    // TASK-1619: `discard`・`const`・`const_assert` は流を変えない。
    #[test]
    fn neutral_statements() {
        assert!(uniform(
            "var x = 0u; discard; const c = 1u; const_assert c == 1u;",
            "x"
        ));
    }

    // TASK-1619: 直線でない文は、位置つきの固定の句で拒否する。
    #[test]
    fn rejects_branches() {
        for body in [
            "if true { }",
            "loop { break; }",
            "for (var i = 0u; i < 1u; i++) { }",
            "while false { }",
            "switch 1u { default { } }",
            "return;",
        ] {
            let source = format!("@compute @workgroup_size(1) fn main() {{ {body} }}");
            let budget = Budget::with_limit(1 << 20);
            let error = analyze(&source, "main", &budget, |_, _, _| ()).err();
            let error = error.unwrap_or_else(|| panic!("accepted: {body}"));
            assert!(error.message().len() <= 128);
            assert!(!error.message().contains("secret_name"));
            assert!(error.span().length > 0, "{body}");
        }
    }

    // TASK-1619: 句は固定で、入力の識別子を含まない。
    #[test]
    fn phrases_are_fixed() {
        let source = "@compute @workgroup_size(1) fn secret_name() { if true { } }";
        let budget = Budget::with_limit(1 << 20);
        let error = analyze(source, "secret_name", &budget, |_, _, _| ()).err();
        let message = error.map(|e| e.message()).unwrap_or("");
        assert!(!message.is_empty() && message.len() <= 128);
        assert!(!message.contains("secret_name"));
        assert!(!TOO_MANY_STEPS.contains("secret_name"));
    }

    // TASK-1619: 長い鎖を再帰せずに走査でき、循環があっても止まる。
    #[test]
    fn traversal_is_iterative() {
        let budget = Budget::with_limit(u64::MAX);
        let mut graph = Graph::new(&budget);
        let span = Span::new(0, 1);
        let first = graph.add_node(span).unwrap_or(UNKNOWN);
        let mut last = first;
        for _ in 0..50_000 {
            let next = graph.add_node(span).unwrap_or(UNKNOWN);
            let _ = graph.add_edge(last, next, span);
            last = next;
        }
        assert!(graph.reaches(first, last));
        assert!(!graph.reaches(last, first));
        let _ = graph.add_edge(last, first, span);
        assert!(graph.reaches(last, first));
        assert!(!graph.reaches(first, UNKNOWN));
        assert!(!graph.reaches(RETURN, UNKNOWN) && !graph.reaches(START, REQUIRED));
        assert_eq!(graph.reached(first).iter().filter(|&&b| b).count(), 50_001);
    }

    // TASK-1619: 手数の上限を超えたら位置つきの固定の句で拒否する。
    #[test]
    fn budget_is_enforced() {
        let budget = Budget::with_limit(0);
        let mut graph = Graph::new(&budget);
        let span = Span::new(3, 4);
        let error = graph.add_node(span).err();
        assert_eq!(error.as_ref().map(|e| e.message()), Some(TOO_MANY_STEPS));
        assert_eq!(error.map(|e| e.span()), Some(span));
        let source = "@compute @workgroup_size(1) fn main() { let a = 1u; }";
        let tight = Budget::with_limit(0);
        let error = analyze(source, "main", &tight, |_, _, _| ()).err();
        assert_eq!(error.map(|e| e.message()), Some(TOO_MANY_STEPS));
        let small = Budget::with_limit(1);
        let error = analyze(source, "main", &small, |_, _, _| ()).err();
        assert_eq!(error.map(|e| e.message()), Some(TOO_MANY_STEPS));
    }

    // TASK-1619: 入れ子の上限に近い括弧と、長い `&&` の鎖を、既定の試験のスレッドで構築できる。
    #[test]
    fn deep_expressions() {
        let depth = MAX_NESTING_DEPTH - 8;
        let nested = format!("let a = {}lid{};", "(".repeat(depth), ")".repeat(depth));
        assert!(!uniform(&nested, "a"));
        let nested = format!("let a = {}1u{};", "(".repeat(depth), ")".repeat(depth));
        assert!(uniform(&nested, "a"));
        let chain = vec!["true"; 5_000].join(" && ");
        assert!(uniform(&format!("let a = {chain};"), "a"));
        let chain = format!("{} && (lid == 0u)", vec!["true"; 5_000].join(" && "));
        assert!(!uniform(&format!("let a = {chain};"), "a"));
        let sum = vec!["1u"; 5_000].join(" + ");
        assert!(uniform(&format!("let a = {sum};"), "a"));
    }

    // TASK-1619: 既定でない語の分類を全部照らす。語を足し忘れると落ちる。
    #[test]
    fn builtin_table_is_pinned() {
        let unknown = [
            "dpdx",
            "dpdxCoarse",
            "dpdxFine",
            "dpdy",
            "dpdyCoarse",
            "dpdyFine",
            "fwidth",
            "fwidthCoarse",
            "fwidthFine",
            "textureSample",
            "textureSampleBias",
            "textureSampleCompare",
            "atomicLoad",
            "atomicStore",
            "atomicAdd",
            "atomicSub",
            "atomicMax",
            "atomicMin",
            "atomicAnd",
            "atomicOr",
            "atomicXor",
            "atomicExchange",
            "atomicCompareExchangeWeak",
            "textureAtomicMax",
            "textureAtomicMin",
            "textureAtomicAdd",
            "textureAtomicAnd",
            "textureAtomicOr",
            "textureAtomicXor",
            "subgroupAll",
            "subgroupAny",
            "subgroupAdd",
            "subgroupMul",
            "subgroupMin",
            "subgroupMax",
            "subgroupAnd",
            "subgroupOr",
            "subgroupXor",
            "subgroupInclusiveAdd",
            "subgroupInclusiveMul",
            "subgroupExclusiveAdd",
            "subgroupExclusiveMul",
            "subgroupBallot",
            "subgroupBroadcast",
            "subgroupBroadcastFirst",
            "subgroupShuffle",
            "subgroupShuffleXor",
            "subgroupShuffleUp",
            "subgroupShuffleDown",
            "quadBroadcast",
            "quadSwapX",
            "quadSwapY",
            "quadSwapDiagonal",
            "getCommittedHitVertexPositions",
            "getCandidateHitVertexPositions",
            "traceRay",
            "coopLoadT",
            "coopStoreT",
        ];
        for word in unknown {
            assert_eq!(builtin_returns(word), Returns::Unknown, "{word}");
        }
        for word in [
            "rayQueryInitialize",
            "rayQueryProceed",
            "rayQueryTerminate",
            "rayQueryGetCommittedIntersection",
            "rayQueryGetCandidateIntersection",
            "rayQueryConfirmIntersection",
            "rayQueryGenerateIntersection",
        ] {
            assert_eq!(builtin_returns(word), Returns::RayQuery, "{word}");
        }
        for word in [
            "workgroupBarrier",
            "storageBarrier",
            "textureBarrier",
            "subgroupBarrier",
        ] {
            assert_eq!(builtin_returns(word), Returns::Flow, "{word}");
        }
        assert_eq!(builtin_returns("textureLoad"), Returns::Texture);
        for word in [
            "sin",
            "select",
            "bitcast",
            "workgroupUniformLoad",
            "coopMultiplyAdd",
            "textureDimensions",
            "textureSampleLevel",
            "textureSampleGrad",
            "textureSampleCompareLevel",
            "textureSampleBaseClampToEdge",
            "textureGather",
            "textureStore",
            "arrayLength",
        ] {
            assert_eq!(builtin_returns(word), Returns::Args, "{word}");
        }
    }
}
