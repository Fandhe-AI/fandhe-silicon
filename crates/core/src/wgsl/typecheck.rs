//! 式の型検査（TASK-1618）。
//!
//! 構文木の式（リテラル・識別子・呼び出し・単項・後置・二項）の型と、定数・`override`・実行時の段を求める。
//! 入力は構文木・ソース・名前解決の結果・配列の個数を評価する口で、モジュールの宣言の型の表を先に作る。
//! 参照から値への読み出し、抽象の型の具体化と共通の型、ポインタ型の値への `.`・`[]` を扱う。
//! 誤りは [`SemanticError`]（固定の英語の句と位置）で、最初の 1 件で返す。入力の断片は載せない。
//! `enable`・能力・受理の判定は見ない。文・関数の本体・値の評価は持たない。
//! crate の中だけにあり、`check_source`・`check_unit` から呼ばれる。panic しない。

use std::collections::HashMap;

use super::ast::{
    Accessor, BinaryExpression, BinaryOperator, CallExpression, Declaration, Expression,
    ExpressionKind, Ident, Literal, PostfixExpression, TemplateElaboratedIdent, TemplateList,
    TranslationUnit, TypeSpecifier, UnaryExpression, UnaryOperation, UnaryOperator,
};
use super::builtin_types::{BuiltinTypeError, numeric_builtin, result_member};
use super::builtin_types_resource::{resource_builtin, resource_result_member};
use super::lexer::NumberKind;
use super::resolve::{Binding, LocalKind, Resolution, SemanticError};
use super::span::Span;
use super::types::{
    ArrayCount, NamedType, Scalar, TextureClass, Type, TypeGenerator, VectorSize, access_of,
    predeclared_type, type_generator,
};
use super::{AccessMode, AddressSpace, WgslScalar, storage_texel_format};
use crate::texture::StorageTextureAccess;

const NOT_A_VALUE: &str = "name does not denote a value";
const NO_TYPE: &str = "declaration has no type here";
const TEMPLATE_ON_VALUE: &str = "template arguments are not allowed on a value";
const NO_VALUE: &str = "call does not produce a value";
const NOT_A_TYPE_ARG: &str = "template argument is not a type";
const NOT_A_TYPE: &str = "name does not denote a type";
const BAD_TEMPLATE: &str = "template arguments do not match the type";
const BAD_ELEMENT: &str = "type is not allowed as an element";
const COUNT_NOT_CONST: &str = "count is not a constant integer expression";
const COUNT_ZERO: &str = "count must be at least one";
const ATOMIC_READ: &str = "atomic cannot be read as a plain value";
const RUNTIME_READ: &str = "runtime-sized array cannot be read as a plain value";
const WRITE_ONLY: &str = "write-only reference cannot be read";
const ADDRESS_OF_COMPONENT: &str = "address of a vector component is not allowed";
const NOT_A_REFERENCE: &str = "operand is not a reference";
const NOT_A_POINTER: &str = "operand is not a pointer";
const BAD_UNARY: &str = "operand type is not accepted by the unary operator";
const BAD_BINARY: &str = "operand types are not accepted by the binary operator";
const BAD_MEMBER: &str = "type has no such member";
const BAD_SWIZZLE: &str = "invalid vector component selection";
const BAD_INDEX_BASE: &str = "type cannot be indexed";
const BAD_INDEX_TYPE: &str = "index must be an integer scalar";
const BAD_CONSTRUCTOR: &str = "arguments are not accepted by the type constructor";
const NOT_CALLABLE: &str = "name cannot be called";
const ARGUMENT_COUNT: &str = "wrong number of arguments for function";
const ARGUMENT_TYPE: &str = "argument type does not match the parameter";
const NOT_CONST_ARGUMENT: &str = "argument must be a constant expression";
const TYPE_MISMATCH: &str = "initializer type does not match the declared type";
const NOT_CONST_INITIALIZER: &str = "initializer is not a constant expression";
const NOT_MODULE_INITIALIZER: &str = "initializer is not allowed at module scope";
const NO_DECLARED_TYPE: &str = "declaration has neither a type nor an initializer";
const NO_ADDRESS_SPACE: &str = "variable needs an address space or a resource type";
const BAD_ADDRESS_SPACE: &str = "invalid address space or access mode";
const TOO_MANY: &str = "too many declarations";
const OUTSIDE_SOURCE: &str = "identifier is outside the source";

/// 式がいつ値になるか。大きい方が遅い。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Stage {
    /// 定数式。
    Const,
    /// `override` を含む式。
    Override,
    /// 実行時にだけ決まる式。
    Runtime,
}

/// 式の型と段。
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Typed {
    /// 型。参照のままの式は `Type::Reference`。
    pub(crate) ty: Type,
    /// 段。
    pub(crate) stage: Stage,
    /// ベクトルの成分の参照なら真（`Type::Reference` では表せないため）。
    pub(crate) component: bool,
}

/// 呼び出しの型づけの結果。
pub(crate) struct CallTyped {
    /// 結果。値を返さない呼び出しは `None`。
    pub(crate) result: Option<Typed>,
    /// 選ばれた形の仮引数の型（引数と同じ数）。型の構築など仮引数を持たない呼び出しは `None`。
    pub(crate) parameters: Option<Vec<Type>>,
}

impl CallTyped {
    fn constructed(result: Typed, parameters: Option<Vec<Type>>) -> Self {
        Self {
            result: Some(result),
            parameters,
        }
    }
}

impl Typed {
    /// 値の式。
    pub(crate) fn value(ty: Type, stage: Stage) -> Self {
        Self {
            ty,
            stage,
            component: false,
        }
    }

    fn reference(space: AddressSpace, store: Type, stage: Stage, component: bool) -> Self {
        Self {
            ty: Type::Reference {
                space,
                store: Box::new(store),
            },
            stage,
            component,
        }
    }
}

/// 関数の中の宣言ごとの型。文の検査が埋め、式の検査が引く。
#[derive(Debug, Clone, Default)]
pub(crate) struct LocalTypes {
    types: HashMap<u32, Typed>,
}

impl LocalTypes {
    /// 宣言の番号（`Resolution` の局所の番号）に型を置く。
    ///
    /// `var` は `function` 空間の参照、`let`・仮引数は実行時の値、`const` は定数の値にする。
    pub(crate) fn declare(&mut self, local: u32, kind: LocalKind, ty: Type, stage: Stage) {
        let typed = match kind {
            LocalKind::Var => Typed::reference(AddressSpace::Function, ty, Stage::Runtime, false),
            LocalKind::Const => Typed::value(ty, Stage::Const),
            LocalKind::Let | LocalKind::Parameter => Typed::value(ty, stage.max(Stage::Runtime)),
        };
        self.types.insert(local, typed);
    }

    /// 宣言の番号の型。
    pub(crate) fn get(&self, local: u32) -> Option<&Typed> {
        self.types.get(&local)
    }
}

/// 配列の個数の式から値を求める口。呼び手が渡す。作りかけの `Checker` を受け、参照先の宣言の型を引ける。
pub(crate) type CountEvaluator<'a> =
    &'a dyn Fn(&Checker<'a>, &Expression) -> Result<u32, SemanticError>;

/// 構造体の宣言から作る情報。
#[derive(Debug, Clone)]
struct StructInfo<'a> {
    members: Vec<(&'a str, Type)>,
    has_atomic: bool,
    has_runtime_array: bool,
    constructible: bool,
}

/// 関数の仮引数の型と戻り型。
#[derive(Debug, Clone)]
struct FunctionSig {
    params: Vec<Type>,
    ret: Option<Type>,
}

/// モジュールの宣言の型。
#[derive(Debug, Clone)]
enum Decl<'a> {
    /// 型を持たない宣言（`const_assert`）。
    Unit,
    Alias(Type),
    Struct(StructInfo<'a>),
    Value(Typed),
    Function(FunctionSig),
}

/// モジュールの宣言の型の表を持ち、式の型を求める。
pub(crate) struct Checker<'a> {
    source: &'a str,
    unit: &'a TranslationUnit,
    resolution: &'a Resolution,
    count: CountEvaluator<'a>,
    decls: Vec<Option<Decl<'a>>>,
}

fn err<T>(message: &'static str, span: Span) -> Result<T, SemanticError> {
    Err(SemanticError::new(message, span))
}

fn size_len(size: VectorSize) -> usize {
    match size {
        VectorSize::Two => 2,
        VectorSize::Three => 3,
        VectorSize::Four => 4,
    }
}

fn size_from(len: usize) -> Option<VectorSize> {
    match len {
        2 => Some(VectorSize::Two),
        3 => Some(VectorSize::Three),
        4 => Some(VectorSize::Four),
        _ => None,
    }
}

pub(super) fn bool_scalar() -> Scalar {
    Scalar::Concrete(WgslScalar::Bool)
}

fn is_float(s: Scalar) -> bool {
    matches!(
        s,
        Scalar::AbstractFloat
            | Scalar::Concrete(WgslScalar::F16 | WgslScalar::F32 | WgslScalar::F64)
    )
}

pub(super) fn is_integer(s: Scalar) -> bool {
    matches!(
        s,
        Scalar::AbstractInt
            | Scalar::Concrete(
                WgslScalar::I16
                    | WgslScalar::U16
                    | WgslScalar::I32
                    | WgslScalar::U32
                    | WgslScalar::I64
                    | WgslScalar::U64
            )
    )
}

fn is_signed(s: Scalar) -> bool {
    is_float(s)
        || matches!(
            s,
            Scalar::AbstractInt
                | Scalar::Concrete(WgslScalar::I16 | WgslScalar::I32 | WgslScalar::I64)
        )
}

/// スカラー・ベクトル・行列の形。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Shape {
    Scalar,
    Vector(VectorSize),
    /// 列数と行数。
    Matrix(VectorSize, VectorSize),
}

fn shape_of(ty: &Type) -> Option<(Shape, Scalar)> {
    match ty {
        Type::Scalar(s) => Some((Shape::Scalar, *s)),
        Type::Vector { size, scalar } => Some((Shape::Vector(*size), *scalar)),
        Type::Matrix {
            columns,
            rows,
            scalar,
        } => Some((Shape::Matrix(*columns, *rows), *scalar)),
        _ => None,
    }
}

fn build(shape: Shape, scalar: Scalar) -> Type {
    match shape {
        Shape::Scalar => Type::Scalar(scalar),
        Shape::Vector(size) => Type::Vector { size, scalar },
        Shape::Matrix(columns, rows) => Type::Matrix {
            columns,
            rows,
            scalar,
        },
    }
}

/// 葉の型を置き換えた型。葉の無い型はそのまま。
fn with_leaf(ty: &Type, leaf: Scalar) -> Type {
    match ty {
        Type::Scalar(_) => Type::Scalar(leaf),
        Type::Vector { size, .. } => Type::Vector {
            size: *size,
            scalar: leaf,
        },
        Type::Matrix { columns, rows, .. } => Type::Matrix {
            columns: *columns,
            rows: *rows,
            scalar: leaf,
        },
        Type::Array { element, count } => Type::Array {
            element: Box::new(with_leaf(element, leaf)),
            count: *count,
        },
        other => other.clone(),
    }
}

/// 葉の型の共通の型。`start` があればそれを下限にする。
fn consensus(start: Option<Scalar>, leaves: impl Iterator<Item = Scalar>) -> Option<Scalar> {
    let mut current = start;
    for leaf in leaves {
        current = match current {
            None => Some(leaf),
            Some(c) => Some(c.combine(leaf)?),
        };
    }
    current
}

fn literal_type(literal: &Literal) -> Type {
    let scalar = match literal {
        Literal::Bool(_) => bool_scalar(),
        Literal::Number(kind) => match kind {
            NumberKind::AbstractInt => Scalar::AbstractInt,
            NumberKind::AbstractFloat => Scalar::AbstractFloat,
            NumberKind::I32 => Scalar::Concrete(WgslScalar::I32),
            NumberKind::U32 => Scalar::Concrete(WgslScalar::U32),
            NumberKind::F32 => Scalar::Concrete(WgslScalar::F32),
            NumberKind::F16 => Scalar::Concrete(WgslScalar::F16),
        },
    };
    Type::Scalar(scalar)
}

fn access_from_name(name: &str) -> Option<AccessMode> {
    match name {
        "read" => Some(AccessMode::Read),
        "write" => Some(AccessMode::Write),
        "read_write" => Some(AccessMode::ReadWrite),
        _ => None,
    }
}

fn storage_access_from_name(name: &str) -> Option<StorageTextureAccess> {
    match name {
        "read" => Some(StorageTextureAccess::ReadOnly),
        "write" => Some(StorageTextureAccess::WriteOnly),
        "read_write" => Some(StorageTextureAccess::ReadWrite),
        "atomic" => Some(StorageTextureAccess::Atomic),
        _ => None,
    }
}

/// 単項演算の結果の型。
fn unary_type(operator: UnaryOperator, ty: &Type) -> Option<Type> {
    let (shape, leaf) = shape_of(ty)?;
    if matches!(shape, Shape::Matrix(..)) {
        return None;
    }
    let ok = match operator {
        UnaryOperator::Negation => is_signed(leaf),
        UnaryOperator::LogicalNot => leaf == bool_scalar(),
        UnaryOperator::Complement => is_integer(leaf),
        UnaryOperator::Indirection | UnaryOperator::AddressOf => false,
    };
    ok.then(|| ty.clone())
}

/// 四則と剰余の結果の型。
fn arithmetic_type(operator: BinaryOperator, a: &Type, b: &Type) -> Option<Type> {
    let (sa, la) = shape_of(a)?;
    let (sb, lb) = shape_of(b)?;
    let leaf = la.combine(lb)?;
    if leaf == bool_scalar() {
        return None;
    }
    let shape = match operator {
        BinaryOperator::Add | BinaryOperator::Subtract => match (sa, sb) {
            (x, y) if x == y => x,
            (Shape::Scalar, Shape::Vector(n)) | (Shape::Vector(n), Shape::Scalar) => {
                Shape::Vector(n)
            }
            _ => return None,
        },
        BinaryOperator::Divide | BinaryOperator::Modulo => match (sa, sb) {
            (Shape::Matrix(..), _) | (_, Shape::Matrix(..)) => return None,
            (x, y) if x == y => x,
            (Shape::Scalar, Shape::Vector(n)) | (Shape::Vector(n), Shape::Scalar) => {
                Shape::Vector(n)
            }
            _ => return None,
        },
        BinaryOperator::Multiply => match (sa, sb) {
            (Shape::Scalar, other) | (other, Shape::Scalar) => other,
            (Shape::Vector(n), Shape::Vector(m)) if n == m => Shape::Vector(n),
            (Shape::Matrix(c, r), Shape::Vector(n)) if n == c => Shape::Vector(r),
            (Shape::Vector(n), Shape::Matrix(c, r)) if n == r => Shape::Vector(c),
            (Shape::Matrix(c1, r1), Shape::Matrix(c2, r2)) if c1 == r2 => Shape::Matrix(c2, r1),
            _ => return None,
        },
        _ => return None,
    };
    let involves_matrix = matches!(sa, Shape::Matrix(..)) || matches!(sb, Shape::Matrix(..));
    if involves_matrix && !is_float(leaf) {
        return None;
    }
    Some(build(shape, leaf))
}

/// 比較の結果の型。
fn comparison_type(operator: BinaryOperator, a: &Type, b: &Type) -> Option<Type> {
    let (sa, la) = shape_of(a)?;
    let (sb, lb) = shape_of(b)?;
    if sa != sb || matches!(sa, Shape::Matrix(..)) {
        return None;
    }
    let leaf = la.combine(lb)?;
    let equality = matches!(operator, BinaryOperator::Equal | BinaryOperator::NotEqual);
    if !equality && leaf == bool_scalar() {
        return None;
    }
    Some(build(sa, bool_scalar()))
}

/// シフトの結果の型。左の項の型になる。
fn shift_type(a: &Type, b: &Type) -> Option<Type> {
    let (sa, la) = shape_of(a)?;
    let (sb, lb) = shape_of(b)?;
    if sa != sb || matches!(sa, Shape::Matrix(..)) || !is_integer(la) {
        return None;
    }
    let right_ok = matches!(lb, Scalar::AbstractInt | Scalar::Concrete(WgslScalar::U32));
    if !right_ok {
        return None;
    }
    // 右が具体型の u32 のとき、抽象整数の左は具体型（i32）へ落ちる。
    if matches!(lb, Scalar::Concrete(WgslScalar::U32)) {
        Some(a.concretize())
    } else {
        Some(a.clone())
    }
}

/// `&`・`|`・`^` の結果の型。
fn bitwise_type(operator: BinaryOperator, a: &Type, b: &Type) -> Option<Type> {
    let (sa, la) = shape_of(a)?;
    let (sb, lb) = shape_of(b)?;
    if sa != sb || matches!(sa, Shape::Matrix(..)) {
        return None;
    }
    let leaf = la.combine(lb)?;
    let ok = is_integer(leaf) || (leaf == bool_scalar() && operator != BinaryOperator::Xor);
    ok.then(|| build(sa, leaf))
}

pub(super) fn binary_type(operator: BinaryOperator, a: &Type, b: &Type) -> Option<Type> {
    match operator {
        BinaryOperator::ShortCircuitOr | BinaryOperator::ShortCircuitAnd => {
            let boolean = Type::Scalar(bool_scalar());
            (*a == boolean && *b == boolean).then_some(boolean)
        }
        BinaryOperator::Or | BinaryOperator::And | BinaryOperator::Xor => {
            bitwise_type(operator, a, b)
        }
        BinaryOperator::Equal
        | BinaryOperator::NotEqual
        | BinaryOperator::LessThan
        | BinaryOperator::LessThanEqual
        | BinaryOperator::GreaterThan
        | BinaryOperator::GreaterThanEqual => comparison_type(operator, a, b),
        BinaryOperator::ShiftLeft | BinaryOperator::ShiftRight => shift_type(a, b),
        BinaryOperator::Add
        | BinaryOperator::Subtract
        | BinaryOperator::Multiply
        | BinaryOperator::Divide
        | BinaryOperator::Modulo => arithmetic_type(operator, a, b),
    }
}

/// 成分の選択の綴りから、成分の数と各成分の位置を求める。
fn swizzle(name: &str) -> Option<(usize, u8)> {
    let len = name.chars().count();
    if !(1..=4).contains(&len) {
        return None;
    }
    let position = |c: char, set: &str| set.find(c).and_then(|p| u8::try_from(p).ok());
    for set in ["xyzw", "rgba"] {
        let mut highest = 0u8;
        let mut all = true;
        for c in name.chars() {
            match position(c, set) {
                Some(p) => highest = highest.max(p),
                None => {
                    all = false;
                    break;
                }
            }
        }
        if all {
            return Some((len, highest));
        }
    }
    None
}

/// 型の構築の対象。
enum Target {
    Explicit(Type),
    PartialVector(VectorSize),
    PartialMatrix(VectorSize, VectorSize),
    PartialArray,
}

/// 構築子の引数のうちの要素の形。
enum Component {
    Scalar(Scalar),
    Vector(VectorSize, Scalar),
}

fn component_of(ty: &Type) -> Option<Component> {
    match ty {
        Type::Scalar(s) => Some(Component::Scalar(*s)),
        Type::Vector { size, scalar } => Some(Component::Vector(*size, *scalar)),
        _ => None,
    }
}

impl<'a> Checker<'a> {
    /// モジュールの宣言の型の表を作る。参照先が先の順に 1 回ずつ反復し、再帰しない。
    pub(crate) fn new(
        unit: &'a TranslationUnit,
        source: &'a str,
        resolution: &'a Resolution,
        count: CountEvaluator<'a>,
    ) -> Result<Self, SemanticError> {
        let mut checker = Self {
            source,
            unit,
            resolution,
            count,
            decls: vec![None; unit.declarations.len()],
        };
        for &index in resolution.order() {
            let slot = usize::try_from(index)
                .map_err(|_| SemanticError::new(TOO_MANY, Span::new(0, 0)))?;
            let Some(declaration) = unit.declarations.get(slot) else {
                continue;
            };
            let decl = checker.declaration(declaration)?;
            if let Some(entry) = checker.decls.get_mut(slot) {
                *entry = Some(decl);
            }
        }
        Ok(checker)
    }

    /// 関数の仮引数の型を入れた局所の型の枠を作る。`function` は宣言の添字。
    pub(crate) fn parameter_locals(&self, function: u32) -> Result<LocalTypes, SemanticError> {
        let mut locals = LocalTypes::default();
        let slot =
            usize::try_from(function).map_err(|_| SemanticError::new(TOO_MANY, Span::new(0, 0)))?;
        let Some(Declaration::Function(decl)) = self.unit.declarations.get(slot) else {
            return Ok(locals);
        };
        for parameter in &decl.parameters {
            let ty = self.type_spec(&parameter.ty)?;
            if let Some(local) = self.resolution.declared_local(&parameter.name) {
                locals.declare(local, LocalKind::Parameter, ty, Stage::Runtime);
            }
        }
        Ok(locals)
    }

    /// 関数の戻り型。`function` は宣言の添字。関数でなければ `None`、戻り型が無い関数は `Some(None)`。
    pub(super) fn function_return(&self, function: u32) -> Option<Option<Type>> {
        match self.decl(function)? {
            Decl::Function(sig) => Some(sig.ret.clone()),
            _ => None,
        }
    }

    /// 関数の仮引数の型。`function` は宣言の添字。関数でなければ `None`。
    pub(super) fn function_params(&self, function: u32) -> Option<&[Type]> {
        match self.decl(function)? {
            Decl::Function(sig) => Some(&sig.params),
            _ => None,
        }
    }

    fn text(&self, ident: &Ident) -> Result<&'a str, SemanticError> {
        ident
            .text(self.source)
            .ok_or_else(|| SemanticError::new(OUTSIDE_SOURCE, ident.span))
    }

    fn decl(&self, number: u32) -> Option<&Decl<'a>> {
        self.decls
            .get(usize::try_from(number).ok()?)
            .and_then(Option::as_ref)
    }

    /// モジュールの値の宣言（`const`・`override`・`var`）の型と段。値でない宣言は `None`。
    pub(crate) fn module_value(&self, number: u32) -> Option<&Typed> {
        match self.decl(number)? {
            Decl::Value(typed) => Some(typed),
            _ => None,
        }
    }

    /// 構造体（宣言の添字 `number`）のメンバーの型。構造体でなければ `None`。
    pub(super) fn struct_member_types(&self, number: u32) -> Option<impl Iterator<Item = &Type>> {
        self.struct_info(number)
            .map(|info| info.members.iter().map(|(_, ty)| ty))
    }

    fn struct_info(&self, number: u32) -> Option<&StructInfo<'a>> {
        match self.decl(number)? {
            Decl::Struct(info) => Some(info),
            _ => None,
        }
    }

    /// 参照を値にする。`atomic` を含む型・実行時サイズの配列を含む型を指す参照と、
    /// 書き込み専用の参照は拒否する。
    fn read(&self, typed: Typed, span: Span) -> Result<Typed, SemanticError> {
        let stage = typed.stage;
        match typed.ty {
            Type::Reference { space, store } => {
                if self.type_has_atomic(&store) {
                    return err(ATOMIC_READ, span);
                }
                if self.type_has_runtime_array(&store) {
                    return err(RUNTIME_READ, span);
                }
                if access_of(space) == AccessMode::Write {
                    return err(WRITE_ONLY, span);
                }
                Ok(Typed::value(*store, stage))
            }
            ty => Ok(Typed {
                ty,
                stage,
                component: false,
            }),
        }
    }

    /// 型が実行時サイズの配列そのもの、またはそれを含むか。
    pub(super) fn type_has_runtime_array(&self, ty: &Type) -> bool {
        match ty {
            Type::Array {
                count: ArrayCount::Runtime,
                ..
            } => true,
            Type::Array { element, .. } => self.type_has_runtime_array(element),
            Type::Struct(n) => self.struct_info(*n).is_some_and(|i| i.has_runtime_array),
            _ => false,
        }
    }

    fn type_has_atomic(&self, ty: &Type) -> bool {
        match ty {
            Type::Atomic(_) => true,
            Type::Array { element, .. } => self.type_has_atomic(element),
            Type::Struct(n) => self.struct_info(*n).is_some_and(|i| i.has_atomic),
            _ => false,
        }
    }

    pub(super) fn constructible(&self, ty: &Type) -> bool {
        match ty {
            Type::Scalar(Scalar::Concrete(_)) | Type::Vector { .. } | Type::Matrix { .. } => true,
            Type::Array {
                element,
                count: ArrayCount::Fixed(_),
            } => self.constructible(element),
            Type::Struct(n) => self.struct_info(*n).is_some_and(|i| i.constructible),
            // 組み込み関数の結果の構造体と予め宣言された構造体は、メンバーがすべて構築可能。
            Type::Named(
                NamedType::ModfResult { .. }
                | NamedType::FrexpResult { .. }
                | NamedType::AtomicCompareExchangeResult { .. }
                | NamedType::RayDesc
                | NamedType::RayIntersection,
            ) => true,
            _ => false,
        }
    }

    // ---- 宣言 ----

    fn declaration(&self, declaration: &'a Declaration) -> Result<Decl<'a>, SemanticError> {
        match declaration {
            Declaration::Alias(d) => Ok(Decl::Alias(self.type_spec(&d.ty)?)),
            Declaration::Struct(d) => {
                let mut members = Vec::with_capacity(d.members.len());
                let mut has_atomic = false;
                let mut has_runtime_array = false;
                let mut constructible = true;
                for member in &d.members {
                    let ty = self.type_spec(&member.ty)?;
                    has_atomic |= self.type_has_atomic(&ty);
                    has_runtime_array |= self.type_has_runtime_array(&ty);
                    constructible &= self.constructible(&ty);
                    members.push((self.text(&member.name)?, ty));
                }
                Ok(Decl::Struct(StructInfo {
                    members,
                    has_atomic,
                    has_runtime_array,
                    constructible,
                }))
            }
            Declaration::Const(d) => {
                let (ty, init) =
                    self.initialized(d.ty.as_ref(), Some(&d.initializer), false, d.span)?;
                if init != Some(Stage::Const) {
                    return err(NOT_CONST_INITIALIZER, d.initializer.span);
                }
                Ok(Decl::Value(Typed::value(ty, Stage::Const)))
            }
            Declaration::Override(d) => {
                let (ty, init) =
                    self.initialized(d.ty.as_ref(), d.initializer.as_ref(), true, d.span)?;
                // WGSL 7.2.2: `override` の初期値は override-expression（別の `override` を参照してよい）。
                // const-expression に限らない。拒否するのは実行時の式だけ。
                if init == Some(Stage::Runtime) {
                    return err(
                        NOT_MODULE_INITIALIZER,
                        d.initializer.as_ref().map_or(d.span, |e| e.span),
                    );
                }
                Ok(Decl::Value(Typed::value(ty, Stage::Override)))
            }
            Declaration::Variable(d) => {
                let (ty, init) =
                    self.initialized(d.ty.as_ref(), d.initializer.as_ref(), true, d.span)?;
                // WGSL 7.3: `var<private>` の初期値は const-expression か override-expression。
                // 拒否するのは実行時の式だけ。
                if init == Some(Stage::Runtime) {
                    return err(
                        NOT_MODULE_INITIALIZER,
                        d.initializer.as_ref().map_or(d.span, |e| e.span),
                    );
                }
                Ok(Decl::Value(self.module_variable(d, ty)?))
            }
            Declaration::Function(d) => {
                let mut params = Vec::with_capacity(d.parameters.len());
                for parameter in &d.parameters {
                    params.push(self.type_spec(&parameter.ty)?);
                }
                let ret = match &d.return_type {
                    Some(r) => Some(self.type_spec(&r.ty)?),
                    None => None,
                };
                Ok(Decl::Function(FunctionSig { params, ret }))
            }
            Declaration::ConstAssert(_) => Ok(Decl::Unit),
        }
    }

    /// 型の指定と初期値から宣言の型を決める。初期値の段も返す。
    ///
    /// 指定があれば初期値がそこへ自動変換できるかを照らし、無ければ初期値の型の具体化を採る
    /// （`concretize` が偽のとき抽象の型のまま残す）。
    fn initialized(
        &self,
        declared: Option<&TypeSpecifier>,
        initializer: Option<&Expression>,
        concretize: bool,
        span: Span,
    ) -> Result<(Type, Option<Stage>), SemanticError> {
        let locals = LocalTypes::default();
        let declared = match declared {
            Some(spec) => Some(self.type_spec(spec)?),
            None => None,
        };
        let init = match initializer {
            Some(e) => Some((self.value(&locals, e)?, e.span)),
            None => None,
        };
        match (declared, init) {
            (Some(ty), Some((typed, span))) => {
                if !typed.ty.converts_to(&ty) {
                    return err(TYPE_MISMATCH, span);
                }
                Ok((ty, Some(typed.stage)))
            }
            (Some(ty), None) => Ok((ty, None)),
            (None, Some((typed, _))) => {
                let ty = if concretize {
                    typed.ty.concretize()
                } else {
                    typed.ty
                };
                Ok((ty, Some(typed.stage)))
            }
            (None, None) => err(NO_DECLARED_TYPE, span),
        }
    }

    fn module_variable(
        &self,
        d: &'a super::ast::VariableDecl,
        ty: Type,
    ) -> Result<Typed, SemanticError> {
        let Some(list) = &d.template_list else {
            let resource = matches!(ty, Type::Named(_) | Type::BindingArray { .. });
            if resource {
                return Ok(Typed::value(ty, Stage::Runtime));
            }
            return err(NO_ADDRESS_SPACE, d.span);
        };
        let space_expr = list.arguments.first();
        let access_expr = list.arguments.get(1);
        let (Some(space_expr), true) = (space_expr, list.arguments.len() <= 2) else {
            return err(BAD_ADDRESS_SPACE, list.span);
        };
        let space = self.address_space(space_expr, access_expr)?;
        Ok(Typed::reference(space, ty, Stage::Runtime, false))
    }

    fn address_space(
        &self,
        space: &Expression,
        access: Option<&Expression>,
    ) -> Result<AddressSpace, SemanticError> {
        let space_name = self.enumerant_text(space)?;
        let access = match access {
            Some(e) => Some(
                access_from_name(self.enumerant_text(e)?)
                    .ok_or_else(|| SemanticError::new(BAD_ADDRESS_SPACE, e.span))?,
            ),
            None => None,
        };
        AddressSpace::from_name(space_name, access)
            .ok_or_else(|| SemanticError::new(BAD_ADDRESS_SPACE, space.span))
    }

    // ---- 型指定子から型 ----

    pub(super) fn enumerant_text(&self, expression: &Expression) -> Result<&'a str, SemanticError> {
        match &expression.kind {
            ExpressionKind::Identifier(i) if i.template_list.is_none() => self.text(&i.name),
            _ => err(BAD_TEMPLATE, expression.span),
        }
    }

    pub(super) fn type_spec(&self, spec: &TypeSpecifier) -> Result<Type, SemanticError> {
        self.type_named(&spec.name, spec.template_list.as_ref())
    }

    fn type_arg(&self, expression: &Expression) -> Result<Type, SemanticError> {
        match &expression.kind {
            ExpressionKind::Identifier(i) => self.type_named(&i.name, i.template_list.as_ref()),
            _ => err(NOT_A_TYPE_ARG, expression.span),
        }
    }

    fn type_named(
        &self,
        name: &Ident,
        template: Option<&TemplateList>,
    ) -> Result<Type, SemanticError> {
        let text = self.text(name)?;
        match self.resolution.binding(name) {
            Some(Binding::Module(number)) => {
                if template.is_some() {
                    return err(BAD_TEMPLATE, name.span);
                }
                match self.decl(number) {
                    Some(Decl::Alias(ty)) => Ok(ty.clone()),
                    Some(Decl::Struct(_)) => Ok(Type::Struct(number)),
                    _ => err(NOT_A_TYPE, name.span),
                }
            }
            Some(Binding::PredeclaredType) if template.is_none() => {
                predeclared_type(text).ok_or_else(|| SemanticError::new(NOT_A_TYPE, name.span))
            }
            Some(Binding::TypeGenerator) => match (type_generator(text), template) {
                (Some(generator), Some(list)) => self.generated_type(generator, list),
                _ => err(BAD_TEMPLATE, name.span),
            },
            _ => err(NOT_A_TYPE, name.span),
        }
    }

    fn exact(list: &TemplateList, min: usize, max: usize) -> Result<&[Expression], SemanticError> {
        if (min..=max).contains(&list.arguments.len()) {
            Ok(&list.arguments)
        } else {
            err(BAD_TEMPLATE, list.span)
        }
    }

    fn scalar_arg(&self, expression: &Expression) -> Result<WgslScalar, SemanticError> {
        match self.type_arg(expression)? {
            Type::Scalar(Scalar::Concrete(s)) => Ok(s),
            _ => err(BAD_ELEMENT, expression.span),
        }
    }

    fn generated_type(
        &self,
        generator: TypeGenerator,
        list: &TemplateList,
    ) -> Result<Type, SemanticError> {
        match generator {
            TypeGenerator::Vector(size) => {
                let args = Self::exact(list, 1, 1)?;
                let [element] = args else {
                    return err(BAD_TEMPLATE, list.span);
                };
                let s = self.scalar_arg(element)?;
                Ok(Type::Vector {
                    size,
                    scalar: Scalar::Concrete(s),
                })
            }
            TypeGenerator::Matrix { columns, rows } => {
                let args = Self::exact(list, 1, 1)?;
                let [element] = args else {
                    return err(BAD_TEMPLATE, list.span);
                };
                match self.scalar_arg(element)? {
                    s @ (WgslScalar::F32 | WgslScalar::F16) => Ok(Type::Matrix {
                        columns,
                        rows,
                        scalar: Scalar::Concrete(s),
                    }),
                    _ => err(BAD_ELEMENT, element.span),
                }
            }
            TypeGenerator::Array => self.array_type(list),
            TypeGenerator::Atomic => {
                let args = Self::exact(list, 1, 1)?;
                let [element] = args else {
                    return err(BAD_TEMPLATE, list.span);
                };
                match self.scalar_arg(element)? {
                    s @ (WgslScalar::I32 | WgslScalar::U32 | WgslScalar::I64 | WgslScalar::U64) => {
                        Ok(Type::Atomic(s))
                    }
                    _ => err(BAD_ELEMENT, element.span),
                }
            }
            TypeGenerator::Pointer => {
                let args = Self::exact(list, 2, 3)?;
                let (Some(space), Some(store)) = (args.first(), args.get(1)) else {
                    return err(BAD_TEMPLATE, list.span);
                };
                let space = self.address_space(space, args.get(2))?;
                let store = self.type_arg(store)?;
                if matches!(store, Type::Pointer { .. } | Type::Reference { .. }) {
                    return err(BAD_ELEMENT, list.span);
                }
                Ok(Type::Pointer {
                    space,
                    store: Box::new(store),
                })
            }
            TypeGenerator::SampledTexture {
                dim,
                arrayed,
                multisampled,
            } => {
                let args = Self::exact(list, 1, 1)?;
                let [element] = args else {
                    return err(BAD_TEMPLATE, list.span);
                };
                match self.scalar_arg(element)? {
                    scalar @ (WgslScalar::F32 | WgslScalar::I32 | WgslScalar::U32) => {
                        Ok(Type::Named(NamedType::Texture {
                            dim,
                            arrayed,
                            class: TextureClass::Sampled {
                                scalar,
                                multisampled,
                            },
                        }))
                    }
                    _ => err(BAD_ELEMENT, element.span),
                }
            }
            TypeGenerator::StorageTexture { dim, arrayed } => {
                let args = Self::exact(list, 2, 2)?;
                let (Some(format), Some(access)) = (args.first(), args.get(1)) else {
                    return err(BAD_TEMPLATE, list.span);
                };
                let format = storage_texel_format(self.enumerant_text(format)?)
                    .ok_or_else(|| SemanticError::new(BAD_TEMPLATE, format.span))?;
                let access = storage_access_from_name(self.enumerant_text(access)?)
                    .ok_or_else(|| SemanticError::new(BAD_TEMPLATE, access.span))?;
                Ok(Type::Named(NamedType::Texture {
                    dim,
                    arrayed,
                    class: TextureClass::Storage { format, access },
                }))
            }
            TypeGenerator::BindingArray => {
                let args = Self::exact(list, 1, 2)?;
                let Some(element) = args.first() else {
                    return err(BAD_TEMPLATE, list.span);
                };
                let element_ty = self.type_arg(element)?;
                let count = match args.get(1) {
                    Some(e) => Some(self.integer_count(e)?),
                    None => None,
                };
                Ok(Type::BindingArray {
                    element: Box::new(element_ty),
                    count,
                })
            }
            TypeGenerator::AccelerationStructure | TypeGenerator::RayQuery => {
                let args = Self::exact(list, 1, 1)?;
                let [flag] = args else {
                    return err(BAD_TEMPLATE, list.span);
                };
                if self.enumerant_text(flag)? != "vertex_return" {
                    return err(BAD_TEMPLATE, flag.span);
                }
                let named = if matches!(generator, TypeGenerator::RayQuery) {
                    NamedType::RayQuery {
                        vertex_return: true,
                    }
                } else {
                    NamedType::AccelerationStructure {
                        vertex_return: true,
                    }
                };
                Ok(Type::Named(named))
            }
            TypeGenerator::CooperativeMatrix(size) => {
                let args = Self::exact(list, 2, 2)?;
                let (Some(element), Some(role)) = (args.first(), args.get(1)) else {
                    return err(BAD_TEMPLATE, list.span);
                };
                let scalar = self.scalar_arg(element)?;
                if !matches!(self.enumerant_text(role)?, "A" | "B" | "C") {
                    return err(BAD_TEMPLATE, role.span);
                }
                Ok(Type::Named(NamedType::CooperativeMatrix { size, scalar }))
            }
        }
    }

    fn array_type(&self, list: &TemplateList) -> Result<Type, SemanticError> {
        let args = Self::exact(list, 1, 2)?;
        let Some(element) = args.first() else {
            return err(BAD_TEMPLATE, list.span);
        };
        let element_ty = self.type_arg(element)?;
        // 束縛の配列・テクスチャ・サンプラーなど、配列の要素にできない型を拒む。
        if matches!(
            element_ty,
            Type::Pointer { .. }
                | Type::Reference { .. }
                | Type::BindingArray { .. }
                | Type::Named(
                    NamedType::Sampler { .. }
                        | NamedType::Texture { .. }
                        | NamedType::AccelerationStructure { .. }
                        | NamedType::RayQuery { .. }
                )
        ) || self.type_has_runtime_array(&element_ty)
        {
            return err(BAD_ELEMENT, element.span);
        }
        let count = match args.get(1) {
            Some(e) => self.array_count(e)?,
            None => ArrayCount::Runtime,
        };
        Ok(Type::Array {
            element: Box::new(element_ty),
            count,
        })
    }

    /// 配列の個数。`override` を指す識別子 1 つなら `override` の個数、ほかは整数の定数式。
    fn array_count(&self, expression: &Expression) -> Result<ArrayCount, SemanticError> {
        if let ExpressionKind::Identifier(i) = &expression.kind
            && i.template_list.is_none()
            && let Some(Binding::Module(number)) = self.resolution.binding(&i.name)
            && let Some(slot) = usize::try_from(number).ok()
            && matches!(
                self.unit.declarations.get(slot),
                Some(Declaration::Override(_))
            )
        {
            let integer = matches!(
                self.decl(number),
                Some(Decl::Value(Typed {
                    ty: Type::Scalar(Scalar::Concrete(WgslScalar::I32 | WgslScalar::U32)),
                    ..
                }))
            );
            if !integer {
                return err(COUNT_NOT_CONST, expression.span);
            }
            return Ok(ArrayCount::Override(number));
        }
        Ok(ArrayCount::Fixed(self.integer_count(expression)?))
    }

    /// 整数の定数式として型を検査し、値は呼び手の口で求める。0 は拒否する。
    fn integer_count(&self, expression: &Expression) -> Result<u32, SemanticError> {
        let locals = LocalTypes::default();
        let typed = self.value(&locals, expression)?;
        let integer = matches!(
            typed.ty,
            Type::Scalar(Scalar::AbstractInt | Scalar::Concrete(WgslScalar::I32 | WgslScalar::U32))
        );
        if !integer || typed.stage != Stage::Const {
            return err(COUNT_NOT_CONST, expression.span);
        }
        match (self.count)(self, expression)? {
            0 => err(COUNT_ZERO, expression.span),
            n => Ok(n),
        }
    }

    // ---- 式 ----

    /// 式の型と段。参照は参照のまま返す。
    pub(crate) fn expression(
        &self,
        locals: &LocalTypes,
        expression: &Expression,
    ) -> Result<Typed, SemanticError> {
        match &expression.kind {
            ExpressionKind::Literal(literal) => {
                Ok(Typed::value(literal_type(literal), Stage::Const))
            }
            ExpressionKind::Identifier(i) => self.identifier(locals, i, expression.span),
            ExpressionKind::Call(call) => self
                .call_result(locals, call)?
                .ok_or_else(|| SemanticError::new(NO_VALUE, expression.span)),
            ExpressionKind::Paren(inner) => self.expression(locals, inner),
            ExpressionKind::Unary(u) => self.unary(locals, u),
            ExpressionKind::Postfix(p) => self.postfix(locals, p),
            ExpressionKind::Binary(b) => self.binary(locals, b),
        }
    }

    /// 式の値の型と段。参照は読み出して値にする。
    pub(crate) fn value(
        &self,
        locals: &LocalTypes,
        expression: &Expression,
    ) -> Result<Typed, SemanticError> {
        self.read(self.expression(locals, expression)?, expression.span)
    }

    fn identifier(
        &self,
        locals: &LocalTypes,
        ident: &TemplateElaboratedIdent,
        span: Span,
    ) -> Result<Typed, SemanticError> {
        if ident.template_list.is_some() {
            return err(TEMPLATE_ON_VALUE, span);
        }
        match self.resolution.binding(&ident.name) {
            Some(Binding::Module(number)) => match self.decl(number) {
                Some(Decl::Value(typed)) => Ok(typed.clone()),
                Some(_) => err(NOT_A_VALUE, span),
                None => err(NO_TYPE, span),
            },
            Some(Binding::Local(number)) => locals
                .get(number)
                .cloned()
                .ok_or_else(|| SemanticError::new(NO_TYPE, span)),
            _ => err(NOT_A_VALUE, span),
        }
    }

    fn unary(&self, locals: &LocalTypes, u: &UnaryExpression) -> Result<Typed, SemanticError> {
        let mut current = self.expression(locals, &u.operand)?;
        let mut span = u.operand.span;
        for operation in u.operators.iter().rev() {
            current = self.apply_unary(current, operation, span)?;
            span = operation.operator_span;
        }
        Ok(current)
    }

    fn apply_unary(
        &self,
        current: Typed,
        operation: &UnaryOperation,
        operand_span: Span,
    ) -> Result<Typed, SemanticError> {
        let span = operation.operator_span;
        match operation.operator {
            UnaryOperator::AddressOf => {
                let stage = current.stage;
                match current.ty {
                    Type::Reference { .. } if current.component => err(ADDRESS_OF_COMPONENT, span),
                    Type::Reference { space, store } => {
                        Ok(Typed::value(Type::Pointer { space, store }, stage))
                    }
                    _ => err(NOT_A_REFERENCE, span),
                }
            }
            UnaryOperator::Indirection => {
                let value = self.read(current, operand_span)?;
                let stage = value.stage;
                match value.ty {
                    Type::Pointer { space, store } => {
                        Ok(Typed::reference(space, *store, stage, false))
                    }
                    _ => err(NOT_A_POINTER, span),
                }
            }
            operator => {
                let value = self.read(current, operand_span)?;
                match unary_type(operator, &value.ty) {
                    Some(ty) => Ok(Typed::value(ty, value.stage)),
                    None => err(BAD_UNARY, span),
                }
            }
        }
    }

    fn postfix(&self, locals: &LocalTypes, p: &PostfixExpression) -> Result<Typed, SemanticError> {
        let mut current = self.expression(locals, &p.base)?;
        for accessor in &p.accessors {
            current = match accessor {
                Accessor::Member(name) => self.member(current, name)?,
                Accessor::Index { index, span } => self.index(locals, current, index, *span)?,
            };
        }
        Ok(current)
    }

    /// 後置の式の添字ごとに、添字を当てる基底の中の型と添字の式を `visit` へ渡す。
    ///
    /// 参照・ポインタは指す先の型にして渡す。型づけの誤りは通常の型づけと同じ句で返す。
    #[cfg_attr(not(test), expect(dead_code))]
    pub(super) fn for_each_index(
        &self,
        locals: &LocalTypes,
        p: &PostfixExpression,
        visit: &mut dyn FnMut(&Type, &Expression, Span) -> Result<(), SemanticError>,
    ) -> Result<(), SemanticError> {
        let mut current = self.expression(locals, &p.base)?;
        for accessor in &p.accessors {
            current = match accessor {
                Accessor::Member(name) => self.member(current, name)?,
                Accessor::Index { index, span } => {
                    let (_, inner, _) = Self::composite(current.clone());
                    visit(&inner, index, *span)?;
                    self.index(locals, current, index, *span)?
                }
            };
        }
        Ok(())
    }

    /// ポインタは参照とみなす。返す組は、参照の空間（値なら `None`）と中の型。
    fn composite(typed: Typed) -> (Option<AddressSpace>, Type, Stage) {
        let stage = typed.stage;
        match typed.ty {
            Type::Reference { space, store } | Type::Pointer { space, store } => {
                (Some(space), *store, stage)
            }
            ty => (None, ty, stage),
        }
    }

    fn lift(space: Option<AddressSpace>, ty: Type, stage: Stage, component: bool) -> Typed {
        match space {
            Some(space) => Typed::reference(space, ty, stage, component),
            None => Typed::value(ty, stage),
        }
    }

    fn member(&self, base: Typed, name: &Ident) -> Result<Typed, SemanticError> {
        let text = self.text(name)?;
        let (space, inner, stage) = Self::composite(base);
        match &inner {
            Type::Struct(number) => {
                let info = self
                    .struct_info(*number)
                    .ok_or_else(|| SemanticError::new(NO_TYPE, name.span))?;
                match info.members.iter().find(|(n, _)| *n == text) {
                    Some((_, ty)) => Ok(Self::lift(space, ty.clone(), stage, false)),
                    None => err(BAD_MEMBER, name.span),
                }
            }
            Type::Vector { size, scalar } => {
                let Some((len, highest)) = swizzle(text) else {
                    return err(BAD_SWIZZLE, name.span);
                };
                if usize::from(highest) >= size_len(*size) {
                    return err(BAD_SWIZZLE, name.span);
                }
                if len == 1 {
                    return Ok(Self::lift(space, Type::Scalar(*scalar), stage, true));
                }
                // 複数成分は値になるので、参照の読み出しの検査をここで行う。
                if space.is_some_and(|sp| access_of(sp) == AccessMode::Write) {
                    return err(WRITE_ONLY, name.span);
                }
                match size_from(len) {
                    Some(size) => Ok(Typed::value(
                        Type::Vector {
                            size,
                            scalar: *scalar,
                        },
                        stage,
                    )),
                    None => err(BAD_SWIZZLE, name.span),
                }
            }
            Type::Named(named) => {
                let member =
                    result_member(*named, text).or_else(|| resource_result_member(*named, text));
                match member {
                    Some(ty) => Ok(Self::lift(space, ty, stage, false)),
                    None => err(BAD_MEMBER, name.span),
                }
            }
            _ => err(BAD_MEMBER, name.span),
        }
    }

    fn index(
        &self,
        locals: &LocalTypes,
        base: Typed,
        index: &Expression,
        span: Span,
    ) -> Result<Typed, SemanticError> {
        let index_value = self.value(locals, index)?;
        let integer = matches!(
            index_value.ty,
            Type::Scalar(Scalar::AbstractInt | Scalar::Concrete(WgslScalar::I32 | WgslScalar::U32))
        );
        if !integer {
            return err(BAD_INDEX_TYPE, index.span);
        }
        let stage = base.stage.max(index_value.stage);
        let (space, mut inner, _) = Self::composite(base);
        // 定数でない添字の前に、抽象の値は具体化する。
        if space.is_none() && index_value.stage != Stage::Const {
            inner = inner.concretize();
        }
        match inner {
            Type::Array { element, .. } => Ok(Self::lift(space, *element, stage, false)),
            Type::BindingArray { element, .. } => Ok(Self::lift(space, *element, stage, false)),
            Type::Vector { scalar, .. } => Ok(Self::lift(space, Type::Scalar(scalar), stage, true)),
            Type::Matrix { rows, scalar, .. } => Ok(Self::lift(
                space,
                Type::Vector { size: rows, scalar },
                stage,
                false,
            )),
            _ => err(BAD_INDEX_BASE, span),
        }
    }

    fn binary(&self, locals: &LocalTypes, b: &BinaryExpression) -> Result<Typed, SemanticError> {
        let mut left = self.value(locals, &b.first)?;
        for operand in &b.rest {
            let right = self.value(locals, &operand.operand)?;
            let Some(ty) = binary_type(operand.operator, &left.ty, &right.ty) else {
                return err(BAD_BINARY, operand.operator_span);
            };
            left = Typed::value(ty, left.stage.max(right.stage));
        }
        Ok(left)
    }

    // ---- 呼び出し ----

    /// 呼び出しの結果。値を返さない呼び出しは `None`（文の位置で使う）。
    pub(crate) fn call_result(
        &self,
        locals: &LocalTypes,
        call: &CallExpression,
    ) -> Result<Option<Typed>, SemanticError> {
        self.call_typed(locals, call).map(|c| c.result)
    }

    /// 呼び出しの結果と、選ばれた形の仮引数の型（引数ごとの変換先）。
    /// 式の呼び出しと文の呼び出しが、定数の引数を同じ基準で範囲検証するための入口。
    /// 型の構築では、結果の型が決めた要素・メンバーの型（1 引数の変換や分割の形は `None`）。
    pub(crate) fn call_typed(
        &self,
        locals: &LocalTypes,
        call: &CallExpression,
    ) -> Result<CallTyped, SemanticError> {
        let callee = &call.callee;
        let text = self.text(&callee.name)?;
        let mut args = Vec::with_capacity(call.arguments.len());
        for argument in &call.arguments {
            args.push(self.value(locals, argument)?);
        }
        match self.resolution.binding(&callee.name) {
            Some(Binding::BuiltinFunction) => self.builtin_call(text, call, &args),
            Some(Binding::Module(number)) => match self.decl(number) {
                Some(Decl::Function(sig)) => {
                    self.user_call(call, sig, &args).map(|result| CallTyped {
                        result,
                        parameters: Some(sig.params.clone()),
                    })
                }
                Some(Decl::Alias(_) | Decl::Struct(_)) if callee.template_list.is_some() => {
                    err(BAD_TEMPLATE, callee.span)
                }
                Some(Decl::Alias(ty)) => self
                    .construct(Target::Explicit(ty.clone()), &args, call)
                    .map(|(typed, parameters)| CallTyped::constructed(typed, parameters)),
                Some(Decl::Struct(_)) => self
                    .construct(Target::Explicit(Type::Struct(number)), &args, call)
                    .map(|(typed, parameters)| CallTyped::constructed(typed, parameters)),
                _ => err(NOT_CALLABLE, callee.name.span),
            },
            Some(Binding::PredeclaredType) => {
                if callee.template_list.is_some() {
                    return err(BAD_TEMPLATE, callee.span);
                }
                let ty = predeclared_type(text)
                    .ok_or_else(|| SemanticError::new(NOT_CALLABLE, callee.name.span))?;
                self.construct(Target::Explicit(ty), &args, call)
                    .map(|(typed, parameters)| CallTyped::constructed(typed, parameters))
            }
            Some(Binding::TypeGenerator) => {
                let target = match (&callee.template_list, type_generator(text)) {
                    (Some(list), Some(generator)) => {
                        Target::Explicit(self.generated_type(generator, list)?)
                    }
                    (None, Some(TypeGenerator::Vector(size))) => Target::PartialVector(size),
                    (None, Some(TypeGenerator::Matrix { columns, rows })) => {
                        Target::PartialMatrix(columns, rows)
                    }
                    (None, Some(TypeGenerator::Array)) => Target::PartialArray,
                    _ => return err(NOT_CALLABLE, callee.name.span),
                };
                self.construct(target, &args, call)
                    .map(|(typed, parameters)| CallTyped::constructed(typed, parameters))
            }
            _ => err(NOT_CALLABLE, callee.name.span),
        }
    }

    fn builtin_call(
        &self,
        text: &str,
        call: &CallExpression,
        args: &[Typed],
    ) -> Result<CallTyped, SemanticError> {
        let template = match &call.callee.template_list {
            Some(list) => match list.arguments.as_slice() {
                [one] => Some(self.type_arg(one)?),
                _ => return err(BAD_TEMPLATE, list.span),
            },
            None => None,
        };
        let types: Vec<Type> = args.iter().map(|a| a.ty.clone()).collect();
        let stage = args.iter().map(|a| a.stage).max().unwrap_or(Stage::Const);
        let to_error = |e: BuiltinTypeError| {
            let span = match e {
                BuiltinTypeError::ArgumentType { index } => call
                    .arguments
                    .get(index)
                    .map_or(call.span, |argument| argument.span),
                _ => call.span,
            };
            SemanticError::new(e.message(), span)
        };
        if let Some(word) = numeric_builtin(text) {
            let all_constant = args.iter().all(|a| a.stage == Stage::Const);
            let overload = word
                .resolve(template.as_ref(), &types, all_constant)
                .map_err(to_error)?;
            return Ok(CallTyped {
                result: Some(Typed::value(overload.result, stage)),
                parameters: Some(overload.parameters),
            });
        }
        let Some(word) = resource_builtin(text) else {
            return err(NOT_CALLABLE, call.callee.name.span);
        };
        let overload = word
            .resolve(template.as_ref(), &types, &|id| {
                self.struct_info(id).is_some_and(|i| i.has_atomic)
            })
            .map_err(to_error)?;
        for &position in &overload.const_arguments {
            let constant = args.get(position).is_some_and(|a| a.stage == Stage::Const);
            if !constant {
                let span = call
                    .arguments
                    .get(position)
                    .map_or(call.span, |argument| argument.span);
                return err(NOT_CONST_ARGUMENT, span);
            }
        }
        Ok(CallTyped {
            result: overload.result.map(|ty| Typed::value(ty, Stage::Runtime)),
            parameters: Some(overload.parameters),
        })
    }

    fn user_call(
        &self,
        call: &CallExpression,
        sig: &FunctionSig,
        args: &[Typed],
    ) -> Result<Option<Typed>, SemanticError> {
        if call.callee.template_list.is_some() {
            return err(TEMPLATE_ON_VALUE, call.callee.span);
        }
        if args.len() != sig.params.len() {
            return err(ARGUMENT_COUNT, call.span);
        }
        for (index, (arg, param)) in args.iter().zip(&sig.params).enumerate() {
            if !arg.ty.converts_to(param) {
                let span = call.arguments.get(index).map_or(call.span, |a| a.span);
                return err(ARGUMENT_TYPE, span);
            }
        }
        Ok(sig.ret.clone().map(|ty| Typed::value(ty, Stage::Runtime)))
    }

    // ---- 型の構築 ----

    fn construct(
        &self,
        target: Target,
        args: &[Typed],
        call: &CallExpression,
    ) -> Result<(Typed, Option<Vec<Type>>), SemanticError> {
        let stage = args.iter().map(|a| a.stage).max().unwrap_or(Stage::Const);
        let types: Vec<&Type> = args.iter().map(|a| &a.ty).collect();
        let result = match target {
            Target::Explicit(ty) => self.construct_explicit(ty, &types),
            Target::PartialVector(size) => Self::construct_partial_vector(size, &types),
            Target::PartialMatrix(columns, rows) => {
                Self::construct_partial_matrix(columns, rows, &types)
            }
            Target::PartialArray => self.construct_partial_array(&types),
        };
        match result {
            Some(ty) => {
                let parameters = self.constructor_parameters(&ty, &types);
                Ok((Typed::value(ty, stage), parameters))
            }
            None => err(BAD_CONSTRUCTOR, call.span),
        }
    }

    /// 構築の結果の型から、引数ごとの変換先（要素・列・メンバーの型）を決める。
    /// 型の引数が無い形も、推論で決まった結果の型を使う。
    /// 1 引数の形（変換・分割・複製）と、引数の無い形は `None`。
    fn constructor_parameters(&self, ty: &Type, args: &[&Type]) -> Option<Vec<Type>> {
        if args.len() < 2 && !matches!(ty, Type::Array { .. } | Type::Struct(_)) {
            return None;
        }
        let per_component = |scalar: Scalar, column: Option<VectorSize>| -> Vec<Type> {
            args.iter()
                .map(|a| match (component_of(a), column) {
                    (Some(Component::Vector(n, _)), _) => Type::Vector { size: n, scalar },
                    (_, Some(rows)) if !matches!(a, Type::Scalar(_)) => {
                        Type::Vector { size: rows, scalar }
                    }
                    _ => Type::Scalar(scalar),
                })
                .collect()
        };
        match ty {
            Type::Vector { scalar, .. } => Some(per_component(*scalar, None)),
            Type::Matrix { scalar, rows, .. } => Some(per_component(*scalar, Some(*rows))),
            Type::Array { element, .. } => Some(vec![(**element).clone(); args.len()]),
            Type::Struct(number) => {
                let info = self.struct_info(*number)?;
                Some(info.members.iter().map(|(_, m)| m.clone()).collect())
            }
            _ => None,
        }
    }

    fn construct_explicit(&self, ty: Type, args: &[&Type]) -> Option<Type> {
        if args.is_empty() {
            return self.constructible(&ty).then_some(ty);
        }
        let ok = match &ty {
            Type::Scalar(Scalar::Concrete(_)) => {
                matches!(args, [one] if matches!(one, Type::Scalar(_)))
            }
            Type::Vector { size, scalar } => Self::vector_args(*size, *scalar, args),
            Type::Matrix {
                columns,
                rows,
                scalar,
            } => Self::matrix_args(*columns, *rows, *scalar, args),
            Type::Array {
                element,
                count: ArrayCount::Fixed(n),
            } => {
                self.constructible(&ty)
                    && usize::try_from(*n).is_ok_and(|n| n == args.len())
                    && args.iter().all(|a| a.converts_to(element))
            }
            Type::Struct(number) => self.struct_info(*number).is_some_and(|info| {
                info.constructible
                    && info.members.len() == args.len()
                    && info
                        .members
                        .iter()
                        .zip(args)
                        .all(|((_, member), a)| a.converts_to(member))
            }),
            _ => false,
        };
        ok.then_some(ty)
    }

    fn vector_args(size: VectorSize, scalar: Scalar, args: &[&Type]) -> bool {
        if let [one] = args {
            return match component_of(one) {
                Some(Component::Scalar(s)) => s.converts_to(scalar),
                Some(Component::Vector(n, _)) => n == size,
                None => false,
            };
        }
        let mut total = 0usize;
        for arg in args {
            match component_of(arg) {
                Some(Component::Scalar(s)) if s.converts_to(scalar) => total += 1,
                Some(Component::Vector(n, s)) if s.converts_to(scalar) => total += size_len(n),
                _ => return false,
            }
        }
        total == size_len(size)
    }

    fn matrix_args(columns: VectorSize, rows: VectorSize, scalar: Scalar, args: &[&Type]) -> bool {
        if let [one] = args {
            return matches!(one, Type::Matrix { columns: c, rows: r, .. } if *c == columns && *r == rows);
        }
        if args.len() == size_len(columns) * size_len(rows) {
            return args.iter().all(
                |a| matches!(component_of(a), Some(Component::Scalar(s)) if s.converts_to(scalar)),
            );
        }
        args.len() == size_len(columns)
            && args.iter().all(|a| {
                matches!(component_of(a), Some(Component::Vector(n, s)) if n == rows && s.converts_to(scalar))
            })
    }

    fn construct_partial_vector(size: VectorSize, args: &[&Type]) -> Option<Type> {
        match args {
            [] => None,
            [one] => match component_of(one)? {
                Component::Scalar(s) => Some(Type::Vector { size, scalar: s }),
                Component::Vector(n, s) if n == size => Some(Type::Vector { size, scalar: s }),
                Component::Vector(..) => None,
            },
            _ => {
                let mut total = 0usize;
                let mut leaves = Vec::with_capacity(args.len());
                for arg in args {
                    match component_of(arg)? {
                        Component::Scalar(s) => {
                            total += 1;
                            leaves.push(s);
                        }
                        Component::Vector(n, s) => {
                            total += size_len(n);
                            leaves.push(s);
                        }
                    }
                }
                if total != size_len(size) {
                    return None;
                }
                let scalar = consensus(None, leaves.into_iter())?;
                Some(Type::Vector { size, scalar })
            }
        }
    }

    fn construct_partial_matrix(
        columns: VectorSize,
        rows: VectorSize,
        args: &[&Type],
    ) -> Option<Type> {
        if let [one] = args {
            return match one {
                Type::Matrix {
                    columns: c,
                    rows: r,
                    ..
                } if *c == columns && *r == rows => Some((*one).clone()),
                _ => None,
            };
        }
        if args.is_empty() {
            return None;
        }
        let scalars = args.len() == size_len(columns) * size_len(rows);
        let vectors = args.len() == size_len(columns);
        let mut leaves = Vec::with_capacity(args.len());
        for arg in args {
            match component_of(arg)? {
                Component::Scalar(s) if scalars => leaves.push(s),
                Component::Vector(n, s) if vectors && !scalars && n == rows => leaves.push(s),
                _ => return None,
            }
        }
        let scalar = consensus(Some(Scalar::AbstractFloat), leaves.into_iter())?;
        is_float(scalar).then_some(Type::Matrix {
            columns,
            rows,
            scalar,
        })
    }

    fn construct_partial_array(&self, args: &[&Type]) -> Option<Type> {
        let first = *args.first()?;
        let leaves: Option<Vec<Scalar>> = args.iter().map(|a| a.leaf_scalar()).collect();
        let element = match leaves.and_then(|l| consensus(None, l.into_iter())) {
            Some(leaf) => with_leaf(first, leaf),
            None => first.clone(),
        };
        if !self.constructible(&element.concretize())
            || !args.iter().all(|a| a.converts_to(&element))
        {
            return None;
        }
        let count = u32::try_from(args.len()).ok()?;
        Some(Type::Array {
            element: Box::new(element),
            count: ArrayCount::Fixed(count),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::super::ast::StatementKind;
    use super::super::parse_source;
    use super::super::resolve::resolve;
    use super::*;

    type W = WgslScalar;

    fn sc(w: W) -> Type {
        Type::Scalar(Scalar::Concrete(w))
    }
    fn abs_i() -> Type {
        Type::Scalar(Scalar::AbstractInt)
    }
    fn abs_f() -> Type {
        Type::Scalar(Scalar::AbstractFloat)
    }
    fn vecn(n: VectorSize, w: W) -> Type {
        Type::Vector {
            size: n,
            scalar: Scalar::Concrete(w),
        }
    }
    fn lit_count(
        source: &str,
    ) -> impl Fn(&Checker<'_>, &Expression) -> Result<u32, SemanticError> + '_ {
        move |_, e| {
            e.text(source)
                .and_then(|t| t.parse::<u32>().ok())
                .ok_or_else(|| SemanticError::new("count is not a literal", e.span))
        }
    }

    const DECLS: &str = "struct S { a: f32, v: vec3<f32>, n: i32 }\n\
        struct A { x: atomic<u32> }\n\
        const k = 4;\noverride ov: f32 = 1;\n\
        var<private> g: S;\nvar<private> gv: vec4<f32>;\nvar<private> ga: array<i32, 3>;\n\
        var<workgroup> at: atomic<u32>;\n\
        var<workgroup> sa: A;\nvar<workgroup> saa: array<A, 2>;\n\
        var<storage, read_write> ra: array<u32>;\n\
        var<storage, read> st: array<u32>;\n\
        var<storage, write> wv: vec4<f32>;\n\
        fn add(a: f32, b: f32) -> f32 { return a; }\nfn nothing() {}\n\
        struct R { n: u32, d: array<u32> }\n\
        var<storage, read_write> rt: R;\n\
        override oc: u32 = 3;\n";

    /// 宣言と仮引数のもとで、式の型・段または誤りと位置を返す。
    fn check(params: &str, expr: &str) -> Result<Typed, (&'static str, (u32, u32))> {
        let source = format!("{DECLS}fn probe({params}) {{ let probe_zz = {expr}; }}\n");
        let unit = parse_source(&source).expect("parse");
        let resolution = resolve(&unit, &source).expect("resolve");
        let eval = lit_count(&source);
        let to_pos = |e: SemanticError| {
            let loc = e.span().location(&source).expect("location");
            (e.message(), (loc.line, loc.column))
        };
        let checker = Checker::new(&unit, &source, &resolution, &eval).map_err(to_pos)?;
        let index = unit.declarations.len() - 1;
        let locals = checker
            .parameter_locals(u32::try_from(index).unwrap())
            .map_err(to_pos)?;
        let Declaration::Function(f) = &unit.declarations[index] else {
            panic!()
        };
        let StatementKind::Let(l) = &f.body.statements[0].kind else {
            panic!()
        };
        checker.expression(&locals, &l.initializer).map_err(to_pos)
    }

    fn ty(params: &str, expr: &str) -> Type {
        check(params, expr).expect("typed").ty
    }
    fn msg(params: &str, expr: &str) -> &'static str {
        check(params, expr).expect_err("rejected").0
    }

    #[test]
    fn literals_and_identifiers() {
        assert_eq!(ty("", "1"), abs_i());
        assert_eq!(ty("", "1.5"), abs_f());
        assert_eq!(ty("", "1u"), sc(W::U32));
        assert_eq!(ty("", "true"), sc(W::Bool));
        assert_eq!(ty("", "1.0h"), sc(W::F16));
    }

    #[test]
    fn identifiers_and_reads() {
        let t = check("", "k").unwrap();
        assert_eq!((t.ty, t.stage), (abs_i(), Stage::Const));
        let t = check("", "ov").unwrap();
        assert_eq!((t.ty, t.stage), (sc(W::F32), Stage::Override));
        let t = check("x: f32", "x").unwrap();
        assert_eq!((t.ty, t.stage), (sc(W::F32), Stage::Runtime));
        let t = check("", "gv").unwrap();
        assert_eq!(
            t.ty,
            Type::Reference {
                space: AddressSpace::Private,
                store: Box::new(vecn(VectorSize::Four, W::F32)),
            }
        );
        assert_eq!(ty("", "gv + gv"), vecn(VectorSize::Four, W::F32));
        assert_eq!(msg("", "at + 1u"), ATOMIC_READ);
        assert_eq!(msg("", "sa + sa"), ATOMIC_READ);
        assert_eq!(msg("", "saa + saa"), ATOMIC_READ);
        assert_eq!(msg("", "rt + rt"), RUNTIME_READ);
        assert_eq!(msg("", "ra + ra"), RUNTIME_READ);
        assert_eq!(msg("", "wv.xy + wv.xy"), WRITE_ONLY);
        assert_eq!(msg("", "add"), NOT_A_VALUE);
        assert_eq!(msg("", "vec3<f32>"), TEMPLATE_ON_VALUE);
    }

    #[test]
    fn binary_rules_and_positions() {
        assert_eq!(ty("", "1 + 2.0"), abs_f());
        assert_eq!(ty("v: i32", "v + 1"), sc(W::I32));
        assert_eq!(ty("", "1u + 2"), sc(W::U32));
        let err = check("", "1u +\n 1i").unwrap_err();
        assert_eq!(err.0, BAD_BINARY);
        assert_eq!(err.1, (check_line(), 32));
        let v3 = vecn(VectorSize::Three, W::F32);
        assert_eq!(ty("v: vec3<f32>", "v * 2.0"), v3);
        assert_eq!(ty("v: vec3<f32>", "1.0 + v"), v3);
        let m = Type::Matrix {
            columns: VectorSize::Three,
            rows: VectorSize::Two,
            scalar: Scalar::Concrete(W::F32),
        };
        assert_eq!(
            ty("m: mat3x2<f32>, v: vec3<f32>", "m * v"),
            vecn(VectorSize::Two, W::F32)
        );
        assert_eq!(ty("m: mat3x2<f32>, v: vec2<f32>", "v * m"), v3.clone());
        assert_eq!(ty("m: mat3x2<f32>", "m * 2.0"), m);
        assert_eq!(msg("m: mat3x2<f32>, v: vec2<f32>", "m * v"), BAD_BINARY);
        assert_eq!(
            ty("v: vec3<f32>, w: vec3<f32>", "v < w"),
            vecn(VectorSize::Three, W::Bool)
        );
        assert_eq!(ty("a: i32", "a == 1"), sc(W::Bool));
        assert_eq!(ty("a: bool, b: bool", "a && b"), sc(W::Bool));
        assert_eq!(ty("a: u32", "a << 2"), sc(W::U32));
        assert_eq!(msg("a: u32, b: i32", "a << b"), BAD_BINARY);
        assert_eq!(msg("a: bool, b: bool", "a ^ b"), BAD_BINARY);
        assert_eq!(ty("a: bool, b: bool", "a & b"), sc(W::Bool));
        assert_eq!(msg("a: f32", "a % true"), BAD_BINARY);
    }

    fn check_line() -> u32 {
        DECLS.lines().count() as u32 + 1
    }

    #[test]
    fn unary_rules() {
        assert_eq!(msg("a: u32", "-a"), BAD_UNARY);
        assert_eq!(ty("a: i32", "-a"), sc(W::I32));
        assert_eq!(ty("a: bool", "!a"), sc(W::Bool));
        assert_eq!(ty("a: u32", "~a"), sc(W::U32));
        assert_eq!(msg("a: f32", "~a"), BAD_UNARY);
        let p = ty("", "&g");
        assert_eq!(
            p,
            Type::Pointer {
                space: AddressSpace::Private,
                store: Box::new(Type::Struct(0)),
            }
        );
        assert_eq!(ty("", "*&gv"), ty("", "gv"));
        assert_eq!(msg("", "&gv.x"), ADDRESS_OF_COMPONENT);
        assert_eq!(msg("a: f32", "&a"), NOT_A_REFERENCE);
        assert_eq!(msg("a: f32", "*a"), NOT_A_POINTER);
    }

    #[test]
    fn pointer_member_and_index_access() {
        let same = |p: &str, a: &str, b: &str| assert_eq!(ty(p, a), ty(p, b), "{a}");
        same("p: ptr<function, S>", "p.a", "(*p).a");
        assert_eq!(
            ty("p: ptr<function, S>", "p.a"),
            ty("p: ptr<function, S>", "(*p).a")
        );
        let r = ty("p: ptr<function, S>", "p.v");
        assert!(matches!(r, Type::Reference { .. }));
        same("p: ptr<function, array<i32, 3>>", "p[0]", "(*p)[0]");
        same("p: ptr<function, vec4<f32>>", "p.xy", "(*p).xy");
        same("p: ptr<function, vec4<f32>>", "p.x", "(*p).x");
        assert_eq!(
            ty("p: ptr<function, vec4<f32>>", "p.xy"),
            vecn(VectorSize::Two, W::F32)
        );
        let x = check("p: ptr<function, vec4<f32>>", "p.x").unwrap();
        assert!(x.component);
        assert_eq!(ty("", "ga[1]"), ty("", "g.n"));
        assert_eq!(ty("v: vec3<f32>", "v[1]"), sc(W::F32));
        assert_eq!(ty("m: mat3x2<f32>", "m[1]"), vecn(VectorSize::Two, W::F32));
        assert_eq!(ty("", "modf(1.5f).fract"), sc(W::F32));
    }

    #[test]
    fn swizzles_and_indices_are_checked() {
        assert_eq!(ty("v: vec3<f32>", "v.zyx"), vecn(VectorSize::Three, W::F32));
        assert_eq!(ty("v: vec3<f32>", "v.rg"), vecn(VectorSize::Two, W::F32));
        assert_eq!(msg("v: vec3<f32>", "v.xg"), BAD_SWIZZLE);
        assert_eq!(msg("v: vec4<f32>", "v.xxxxx"), BAD_SWIZZLE);
        assert_eq!(msg("v: vec2<f32>", "v.z"), BAD_SWIZZLE);
        assert_eq!(msg("v: vec2<f32>, f: f32", "v[f]"), BAD_INDEX_TYPE);
        assert_eq!(msg("", "g.zz"), BAD_MEMBER);
        assert_eq!(msg("a: f32", "a.x"), BAD_MEMBER);
        assert_eq!(msg("a: f32", "a[0]"), BAD_INDEX_BASE);
    }

    #[test]
    fn constructors() {
        let v3 = vecn(VectorSize::Three, W::F32);
        assert_eq!(
            ty("", "vec3(1.0)"),
            Type::Vector {
                size: VectorSize::Three,
                scalar: Scalar::AbstractFloat
            }
        );
        assert_eq!(ty("", "vec3<f32>(1.0, 2, 3.0)"), v3);
        assert_eq!(msg("", "vec3<f32>(1.0, 2, 3u)"), BAD_CONSTRUCTOR);
        assert_eq!(ty("a: vec2<f32>", "vec3<f32>(a, 1)"), v3);
        assert_eq!(ty("a: vec3<i32>", "vec3<f32>(a)"), v3);
        assert_eq!(
            ty("a: u32", "vec3(a, 1, 2)"),
            vecn(VectorSize::Three, W::U32)
        );
        assert_eq!(ty("", "vec3f(1)"), v3);
        assert_eq!(ty("", "f32(1u)"), sc(W::F32));
        assert_eq!(ty("", "bool()"), sc(W::Bool));
        assert_eq!(msg("", "vec2<f32>(1, 2, 3)"), BAD_CONSTRUCTOR);
        assert_eq!(
            ty("", "array(1, 2, 3)"),
            Type::Array {
                element: Box::new(abs_i()),
                count: ArrayCount::Fixed(3)
            }
        );
        assert_eq!(
            ty("", "array(1, 2.5)"),
            Type::Array {
                element: Box::new(abs_f()),
                count: ArrayCount::Fixed(2)
            }
        );
        assert_eq!(ty("", "array<i32, 2>(1, 2)"), ty("", "array<i32, 2>()"));
        assert_eq!(msg("", "array<i32, 2>(1)"), BAD_CONSTRUCTOR);
        assert_eq!(msg("", "array()"), BAD_CONSTRUCTOR);
        assert_eq!(ty("", "S(1, vec3<f32>(), 2)"), Type::Struct(0));
        assert_eq!(ty("", "S()"), Type::Struct(0));
        assert_eq!(msg("", "S(1)"), BAD_CONSTRUCTOR);
        assert_eq!(msg("", "A()"), BAD_CONSTRUCTOR);
        assert_eq!(
            ty("", "mat2x2(1, 2, 3, 4)"),
            Type::Matrix {
                columns: VectorSize::Two,
                rows: VectorSize::Two,
                scalar: Scalar::AbstractFloat
            }
        );
        assert_eq!(ty("a: vec2<f32>", "mat2x2<f32>(a, a)"), ty("", "mat2x2f()"));
        assert_eq!(msg("", "mat2x2()"), BAD_CONSTRUCTOR);
    }

    #[test]
    fn user_and_builtin_calls() {
        assert_eq!(ty("a: f32", "add(a, 1)"), sc(W::F32));
        assert_eq!(msg("a: f32", "add(a)"), ARGUMENT_COUNT);
        let e = check("a: f32", "add(a, 1u)").unwrap_err();
        assert_eq!(e.0, ARGUMENT_TYPE);
        assert_eq!(msg("", "nothing()"), NO_VALUE);
        // 全引数が定数なら抽象の型、そうでなければ具体の型。
        assert_eq!(ty("", "sqrt(2.0)"), abs_f());
        assert_eq!(ty("", "sqrt(ov)"), sc(W::F32));
        assert_eq!(ty("a: f32", "sqrt(a)"), sc(W::F32));
        assert_eq!(ty("a: f32", "pow(2.0, a)"), sc(W::F32));
        assert_eq!(
            msg("a: u32", "sqrt(a)"),
            "argument type is not accepted by builtin function"
        );
        assert_eq!(
            ty("a: vec2<f32>", "bitcast<vec2<i32>>(a)"),
            vecn(VectorSize::Two, W::I32)
        );
        assert_eq!(ty("", "atomicLoad(&at)"), sc(W::U32));
        assert_eq!(msg("", "workgroupBarrier()"), NO_VALUE);
    }

    #[test]
    fn messages_are_short_and_ascii() {
        for m in [
            NOT_A_VALUE,
            NO_TYPE,
            TEMPLATE_ON_VALUE,
            NO_VALUE,
            NOT_A_TYPE_ARG,
            NOT_A_TYPE,
            BAD_TEMPLATE,
            BAD_ELEMENT,
            COUNT_NOT_CONST,
            COUNT_ZERO,
            ATOMIC_READ,
            RUNTIME_READ,
            WRITE_ONLY,
            ADDRESS_OF_COMPONENT,
            NOT_A_REFERENCE,
            NOT_A_POINTER,
            BAD_UNARY,
            BAD_BINARY,
            BAD_MEMBER,
            BAD_SWIZZLE,
            BAD_INDEX_BASE,
            BAD_INDEX_TYPE,
            BAD_CONSTRUCTOR,
            NOT_CALLABLE,
            ARGUMENT_COUNT,
            ARGUMENT_TYPE,
            NOT_CONST_ARGUMENT,
            TYPE_MISMATCH,
            NOT_CONST_INITIALIZER,
            NOT_MODULE_INITIALIZER,
            NO_DECLARED_TYPE,
            NO_ADDRESS_SPACE,
            BAD_ADDRESS_SPACE,
            TOO_MANY,
            OUTSIDE_SOURCE,
        ] {
            assert!(m.len() <= 128 && m.is_ascii(), "{m}");
        }
    }

    /// モジュールだけを型検査し、宣言の型の表を作れたかを返す。
    fn module_check(source: &str) -> Result<(), &'static str> {
        let unit = parse_source(source).expect("parse");
        let resolution = resolve(&unit, source).expect("resolve");
        let eval = lit_count(source);
        Checker::new(&unit, source, &resolution, &eval)
            .map(|_| ())
            .map_err(|e| e.message())
    }

    #[test]
    fn override_initializer_may_reference_another_override() {
        assert_eq!(
            module_check("override a: i32 = 1;\noverride b: i32 = a * 2;\n"),
            Ok(())
        );
    }

    #[test]
    fn variable_initializer_may_reference_an_override() {
        assert_eq!(
            module_check("override a: i32 = 1;\nvar<private> v: i32 = a;\n"),
            Ok(())
        );
    }

    #[test]
    fn module_initializer_rejects_runtime_expressions() {
        assert_eq!(
            module_check("fn f() -> i32 { return 1; }\nvar<private> v: i32 = f();\n"),
            Err(NOT_MODULE_INITIALIZER)
        );
        assert_eq!(
            module_check("var<private> g: i32;\noverride o: i32 = g;\n"),
            Err(NOT_MODULE_INITIALIZER)
        );
    }

    #[test]
    fn requires_declaration_does_not_change_pointer_access() {
        let body = "struct S { m: f32 }\nfn f(p: ptr<function, S>) { let r = p.m; }\n";
        let types: Vec<Type> = ["", "requires pointer_composite_access;\n"]
            .iter()
            .map(|head| {
                let source = format!("{head}{body}");
                let unit = parse_source(&source).expect("parse");
                let resolution = resolve(&unit, &source).expect("resolve");
                let eval = lit_count(&source);
                let checker = Checker::new(&unit, &source, &resolution, &eval).unwrap();
                let locals = checker.parameter_locals(1).unwrap();
                let Declaration::Function(f) = &unit.declarations[1] else {
                    panic!()
                };
                let StatementKind::Let(l) = &f.body.statements[0].kind else {
                    panic!()
                };
                checker.expression(&locals, &l.initializer).unwrap().ty
            })
            .collect();
        assert_eq!(types.first(), types.get(1));
    }

    #[test]
    fn constructor_and_shift_rejections() {
        assert_eq!(msg("", "f32<i32>(1)"), BAD_TEMPLATE);
        assert_eq!(msg("", "S<f32>()"), BAD_TEMPLATE);
        assert_eq!(msg("", "vec3()"), BAD_CONSTRUCTOR);
        assert_eq!(msg("", "array(&g)"), BAD_CONSTRUCTOR);
        assert_eq!(msg("", "array(&g, &g)"), BAD_CONSTRUCTOR);
        assert_eq!(ty("", "1 << 2u"), sc(W::I32));
        assert_eq!(ty("", "1 << 2"), abs_i());
        assert_eq!(
            ty("", "array(1, 2)"),
            Type::Array {
                element: Box::new(abs_i()),
                count: ArrayCount::Fixed(2),
            }
        );
    }

    #[test]
    fn array_counts() {
        let arr = |count| Type::Array {
            element: Box::new(sc(W::F32)),
            count,
        };
        assert_eq!(ty("a: array<f32, 4>", "a"), arr(ArrayCount::Fixed(4)));
        assert_eq!(ty("a: array<f32>", "a"), arr(ArrayCount::Runtime));
        assert_eq!(ty("a: array<f32, oc>", "a"), arr(ArrayCount::Override(17)));
        assert_eq!(msg("a: array<f32, ov>", "a"), COUNT_NOT_CONST);
        assert_eq!(msg("a: array<f32, 0>", "a"), COUNT_ZERO);
        assert_eq!(msg("a: array<array<f32>, 4>", "a"), BAD_ELEMENT);
        assert_eq!(msg("a: array<sampler, 4>", "a"), BAD_ELEMENT);
        assert_eq!(msg("a: array<texture_2d<f32>, 4>", "a"), BAD_ELEMENT);
        assert_eq!(msg("a: array<binding_array<f32, 2>, 4>", "a"), BAD_ELEMENT);
        assert!(check("a: array<array<f32, 2>, 4>", "a").is_ok());
        assert!(check("a: array<atomic<u32>, 4>", "a").is_ok());
        assert_eq!(msg("a: array<f32, oc>", "a[0.5]"), BAD_INDEX_TYPE);
    }
}
