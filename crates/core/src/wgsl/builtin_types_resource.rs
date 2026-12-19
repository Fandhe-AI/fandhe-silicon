//! 資源と同期の組み込み関数（atomic・テクスチャ・微分・バリア・subgroup・quad・協調行列・レイ）の型づけ（TASK-1618）。
//!
//! 語の綴りから [`ResourceBuiltin`] を引き、引数の型の組から使う形（引数ごとの変換先の型と結果の型）を選ぶ。
//! 値を返さない語は結果が `None`。誤りは数値の語と同じ [`BuiltinTypeError`] で返す。
//! 受理の判定の関数・`enable`・能力を見ない。入力の文字列を保持せず、panic しない。
//! crate の中だけにあり、`check_source`・`check_unit` から呼ばれる。

use super::builtin_types::BuiltinTypeError;
use super::types::{
    ArrayCount, NamedType, Scalar, TextureClass, TextureDim, Type, VectorSize, access_of,
};
use super::{AccessMode, AddressSpace, WgslScalar};
use crate::texture::StorageTextureAccess;
use crate::texture_format::TextureFormat;

/// 組み込み関数の型づけの規則の種類。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Rule {
    AtomicLoad,
    AtomicStore,
    /// 値を 1 つ取り、元の値を返す atomic。真なら整数だけを受ける。
    AtomicRmw {
        integer_only: bool,
    },
    AtomicCompareExchange,
    TextureAtomic,
    Texture(Tex),
    Derivative,
    Barrier,
    UniformLoad,
    ArrayLength,
    Vote,
    /// subgroup の集約。真なら整数だけを受ける。
    Arithmetic {
        integer_only: bool,
    },
    Ballot,
    /// 値と番号を取る subgroup・quad の語。真なら番号が定数式。
    Gather {
        const_index: bool,
    },
    /// 値だけを取り同じ型を返す語。
    SameValue,
    CoopLoad,
    CoopStore,
    CoopMultiplyAdd,
    RayInitialize,
    RayProceed,
    /// ray query のポインタだけを取り値を返さない語。
    RayVoid,
    RayIntersection,
    RayGenerate,
    RayVertices,
    TraceRay,
}

/// テクスチャの語。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Tex {
    Dimensions,
    Gather,
    GatherCompare,
    Load,
    NumLayers,
    NumLevels,
    NumSamples,
    Sample,
    Bias,
    Compare,
    CompareLevel,
    Grad,
    Level,
    BaseClampToEdge,
    Store,
}

const fn atomic_rmw(integer_only: bool) -> Rule {
    Rule::AtomicRmw { integer_only }
}

const fn arith(integer_only: bool) -> Rule {
    Rule::Arithmetic { integer_only }
}

const fn gather(const_index: bool) -> Rule {
    Rule::Gather { const_index }
}

/// 語の綴りと規則。
static WORDS: [(&str, Rule); 84] = [
    ("atomicLoad", Rule::AtomicLoad),
    ("atomicStore", Rule::AtomicStore),
    ("atomicAdd", atomic_rmw(false)),
    ("atomicSub", atomic_rmw(false)),
    ("atomicMax", atomic_rmw(true)),
    ("atomicMin", atomic_rmw(true)),
    ("atomicAnd", atomic_rmw(true)),
    ("atomicOr", atomic_rmw(true)),
    ("atomicXor", atomic_rmw(true)),
    ("atomicExchange", atomic_rmw(false)),
    ("atomicCompareExchangeWeak", Rule::AtomicCompareExchange),
    ("textureAtomicAdd", Rule::TextureAtomic),
    ("textureAtomicAnd", Rule::TextureAtomic),
    ("textureAtomicOr", Rule::TextureAtomic),
    ("textureAtomicXor", Rule::TextureAtomic),
    ("textureAtomicMax", Rule::TextureAtomic),
    ("textureAtomicMin", Rule::TextureAtomic),
    ("textureDimensions", Rule::Texture(Tex::Dimensions)),
    ("textureGather", Rule::Texture(Tex::Gather)),
    ("textureGatherCompare", Rule::Texture(Tex::GatherCompare)),
    ("textureLoad", Rule::Texture(Tex::Load)),
    ("textureNumLayers", Rule::Texture(Tex::NumLayers)),
    ("textureNumLevels", Rule::Texture(Tex::NumLevels)),
    ("textureNumSamples", Rule::Texture(Tex::NumSamples)),
    ("textureSample", Rule::Texture(Tex::Sample)),
    ("textureSampleBias", Rule::Texture(Tex::Bias)),
    ("textureSampleCompare", Rule::Texture(Tex::Compare)),
    (
        "textureSampleCompareLevel",
        Rule::Texture(Tex::CompareLevel),
    ),
    ("textureSampleGrad", Rule::Texture(Tex::Grad)),
    ("textureSampleLevel", Rule::Texture(Tex::Level)),
    (
        "textureSampleBaseClampToEdge",
        Rule::Texture(Tex::BaseClampToEdge),
    ),
    ("textureStore", Rule::Texture(Tex::Store)),
    ("dpdx", Rule::Derivative),
    ("dpdxCoarse", Rule::Derivative),
    ("dpdxFine", Rule::Derivative),
    ("dpdy", Rule::Derivative),
    ("dpdyCoarse", Rule::Derivative),
    ("dpdyFine", Rule::Derivative),
    ("fwidth", Rule::Derivative),
    ("fwidthCoarse", Rule::Derivative),
    ("fwidthFine", Rule::Derivative),
    ("workgroupBarrier", Rule::Barrier),
    ("storageBarrier", Rule::Barrier),
    ("textureBarrier", Rule::Barrier),
    ("subgroupBarrier", Rule::Barrier),
    ("workgroupUniformLoad", Rule::UniformLoad),
    ("arrayLength", Rule::ArrayLength),
    ("subgroupAll", Rule::Vote),
    ("subgroupAny", Rule::Vote),
    ("subgroupAdd", arith(false)),
    ("subgroupMul", arith(false)),
    ("subgroupMin", arith(false)),
    ("subgroupMax", arith(false)),
    ("subgroupAnd", arith(true)),
    ("subgroupOr", arith(true)),
    ("subgroupXor", arith(true)),
    ("subgroupInclusiveAdd", arith(false)),
    ("subgroupInclusiveMul", arith(false)),
    ("subgroupExclusiveAdd", arith(false)),
    ("subgroupExclusiveMul", arith(false)),
    ("subgroupBallot", Rule::Ballot),
    ("subgroupBroadcast", gather(true)),
    ("subgroupBroadcastFirst", Rule::SameValue),
    ("subgroupShuffle", gather(false)),
    ("subgroupShuffleXor", gather(false)),
    ("subgroupShuffleUp", gather(false)),
    ("subgroupShuffleDown", gather(false)),
    ("quadBroadcast", gather(true)),
    ("quadSwapX", Rule::SameValue),
    ("quadSwapY", Rule::SameValue),
    ("quadSwapDiagonal", Rule::SameValue),
    ("coopLoadT", Rule::CoopLoad),
    ("coopStoreT", Rule::CoopStore),
    ("coopMultiplyAdd", Rule::CoopMultiplyAdd),
    ("rayQueryInitialize", Rule::RayInitialize),
    ("rayQueryProceed", Rule::RayProceed),
    ("rayQueryTerminate", Rule::RayVoid),
    ("rayQueryGetCommittedIntersection", Rule::RayIntersection),
    ("rayQueryGetCandidateIntersection", Rule::RayIntersection),
    ("rayQueryConfirmIntersection", Rule::RayVoid),
    ("rayQueryGenerateIntersection", Rule::RayGenerate),
    ("getCommittedHitVertexPositions", Rule::RayVertices),
    ("getCandidateHitVertexPositions", Rule::RayVertices),
    ("traceRay", Rule::TraceRay),
];

/// 資源と同期の組み込み関数の語。
#[derive(Debug, Clone, Copy)]
pub(crate) struct ResourceBuiltin(Rule);

/// 綴りから語を引く。大文字と小文字を区別し、この群の語でなければ `None`。
pub(crate) fn resource_builtin(name: &str) -> Option<ResourceBuiltin> {
    WORDS
        .iter()
        .find(|(word, _)| *word == name)
        .map(|(_, rule)| ResourceBuiltin(*rule))
}

/// 選んだ形。
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ResourceOverload {
    /// 引数ごとの変換先の型。引数と同じ数。
    pub(crate) parameters: Vec<Type>,
    /// 結果の型。値を返さない語は `None`。
    pub(crate) result: Option<Type>,
    /// 定数式でなければならない引数の番号。判定は呼び手が行う。
    pub(crate) const_arguments: Vec<usize>,
}

type Resolved = Result<ResourceOverload, BuiltinTypeError>;

impl ResourceBuiltin {
    /// 引数の型の組から使う形を選ぶ。
    ///
    /// `template` は `<...>` の型（`coopLoadT` だけが取る）、`args` は参照を読み出した後の引数の型。
    /// `struct_has_atomic` は構造体の番号から、その構造体が atomic を（入れ子を含めて）持つかを答える
    /// （`workgroupUniformLoad` の検査だけが使う。定義を持つ呼び手が渡す）。
    pub(crate) fn resolve(
        self,
        template: Option<&Type>,
        args: &[Type],
        struct_has_atomic: &dyn Fn(u32) -> bool,
    ) -> Resolved {
        if matches!(self.0, Rule::CoopLoad) {
            let Some(matrix) = template else {
                return Err(BuiltinTypeError::MissingTemplate);
            };
            if !matches!(matrix, Type::Named(NamedType::CooperativeMatrix { .. })) {
                return Err(BuiltinTypeError::MissingTemplate);
            }
            return coop_load(matrix, args);
        }
        if template.is_some() {
            return Err(BuiltinTypeError::UnexpectedTemplate);
        }
        match self.0 {
            Rule::AtomicLoad => atomic(args, Atomic::Load),
            Rule::AtomicStore => atomic(args, Atomic::Store),
            Rule::AtomicRmw { integer_only } => atomic(args, Atomic::Rmw { integer_only }),
            Rule::AtomicCompareExchange => atomic(args, Atomic::CompareExchange),
            Rule::TextureAtomic => texture_atomic(args),
            Rule::Texture(tex) => texture(tex, args),
            Rule::Derivative => derivative(args),
            Rule::Barrier => barrier(args),
            Rule::UniformLoad => uniform_load(args, struct_has_atomic),
            Rule::ArrayLength => array_length(args),
            Rule::Vote => vote(args),
            Rule::Arithmetic { integer_only } => subgroup_value(
                args,
                if integer_only {
                    &SUBGROUP_INTEGERS
                } else {
                    &SUBGROUP_ARITHMETIC
                },
            ),
            Rule::Ballot => ballot(args),
            Rule::Gather { const_index } => subgroup_gather(args, const_index),
            Rule::SameValue => subgroup_value(args, &SUBGROUP_SCALARS),
            Rule::CoopLoad => Err(BuiltinTypeError::MissingTemplate),
            Rule::CoopStore => coop_store(args),
            Rule::CoopMultiplyAdd => coop_multiply_add(args),
            Rule::RayInitialize => ray_initialize(args),
            Rule::RayProceed => ray_query_only(args, false, Some(bool_ty())),
            Rule::RayVoid => ray_query_only(args, false, None),
            Rule::RayIntersection => {
                ray_query_only(args, false, Some(Type::Named(NamedType::RayIntersection)))
            }
            Rule::RayGenerate => ray_generate(args),
            Rule::RayVertices => ray_query_only(args, true, Some(vertex_positions())),
            Rule::TraceRay => trace_ray(args),
        }
    }
}

/// `atomicCompareExchangeWeak` の結果の型のメンバーの型。ほかの型・知らないメンバーは `None`。
pub(crate) fn resource_result_member(named: NamedType, member: &str) -> Option<Type> {
    let NamedType::AtomicCompareExchangeResult { scalar } = named else {
        return None;
    };
    match member {
        "old_value" => Some(Type::Scalar(Scalar::Concrete(scalar))),
        "exchanged" => Some(bool_ty()),
        _ => None,
    }
}

/// storage テクスチャの形式のテクセルの要素の型。41 形式以外は `None`。
pub(crate) fn storage_texel_scalar(format: TextureFormat) -> Option<WgslScalar> {
    use TextureFormat as F;
    match format {
        F::R8Unorm
        | F::R8Snorm
        | F::R16Unorm
        | F::R16Snorm
        | F::R16Float
        | F::Rg8Unorm
        | F::Rg8Snorm
        | F::R32Float
        | F::Rg16Unorm
        | F::Rg16Snorm
        | F::Rg16Float
        | F::Rgba8Unorm
        | F::Rgba8Snorm
        | F::Rgb10a2Unorm
        | F::Rg11b10Ufloat
        | F::Rg32Float
        | F::Rgba16Unorm
        | F::Rgba16Snorm
        | F::Rgba16Float
        | F::Rgba32Float
        | F::Bgra8Unorm => Some(WgslScalar::F32),
        F::R8Uint
        | F::R16Uint
        | F::Rg8Uint
        | F::R32Uint
        | F::Rg16Uint
        | F::Rgba8Uint
        | F::Rgb10a2Uint
        | F::Rg32Uint
        | F::Rgba16Uint
        | F::Rgba32Uint => Some(WgslScalar::U32),
        F::R8Sint
        | F::R16Sint
        | F::Rg8Sint
        | F::R32Sint
        | F::Rg16Sint
        | F::Rgba8Sint
        | F::Rg32Sint
        | F::Rgba16Sint
        | F::Rgba32Sint => Some(WgslScalar::I32),
        F::R64Uint => Some(WgslScalar::U64),
        _ => None,
    }
}

// ---- 型の部品 ----

fn concrete(w: WgslScalar) -> Scalar {
    Scalar::Concrete(w)
}

fn scalar_ty(w: WgslScalar) -> Type {
    Type::Scalar(concrete(w))
}

fn bool_ty() -> Type {
    scalar_ty(WgslScalar::Bool)
}

fn u32_ty() -> Type {
    scalar_ty(WgslScalar::U32)
}

/// 要素数が `None` ならスカラー、あれば同じ要素数のベクトル。
fn shape(size: Option<VectorSize>, scalar: Scalar) -> Type {
    match size {
        Some(size) => Type::Vector { size, scalar },
        None => Type::Scalar(scalar),
    }
}

fn vec4(w: WgslScalar) -> Type {
    Type::Vector {
        size: VectorSize::Four,
        scalar: concrete(w),
    }
}

fn vertex_positions() -> Type {
    Type::Array {
        element: Box::new(Type::Vector {
            size: VectorSize::Three,
            scalar: concrete(WgslScalar::F32),
        }),
        count: ArrayCount::Fixed(3),
    }
}

/// `arg` が `goal` へ自動変換できれば `goal` を返す。
fn conv(arg: &Type, goal: Type) -> Option<Type> {
    arg.converts_to(&goal).then_some(goal)
}

/// 添字の型。具体の `i32`・`u32` はそのまま、抽象の整数は `i32`。
fn index_ty(arg: &Type) -> Option<Type> {
    match arg {
        Type::Scalar(Scalar::Concrete(WgslScalar::I32 | WgslScalar::U32)) => Some(arg.clone()),
        Type::Scalar(Scalar::AbstractInt) => Some(scalar_ty(WgslScalar::I32)),
        _ => None,
    }
}

/// 要素数 `size` の整数の座標の型。具体の `i32`・`u32` はそのまま、抽象の整数は `i32`。
fn int_coord_ty(arg: &Type, size: Option<VectorSize>) -> Option<Type> {
    let (got, leaf) = match arg {
        Type::Scalar(s) => (None, *s),
        Type::Vector { size, scalar } => (Some(*size), *scalar),
        _ => return None,
    };
    if got != size {
        return None;
    }
    match leaf {
        Scalar::Concrete(WgslScalar::I32 | WgslScalar::U32) => Some(arg.clone()),
        Scalar::AbstractInt => Some(shape(size, concrete(WgslScalar::I32))),
        _ => None,
    }
}

/// スカラーかベクトルの引数を、候補の要素の型の先頭から試して合うものへ変換した型。
fn pick(arg: &Type, set: &[WgslScalar]) -> Option<Type> {
    let size = match arg {
        Type::Scalar(_) => None,
        Type::Vector { size, .. } => Some(*size),
        _ => return None,
    };
    set.iter()
        .map(|w| shape(size, concrete(*w)))
        .find(|t| arg.converts_to(t))
}

/// ポインタのアドレス空間と指す先。
fn pointer_parts(ty: &Type) -> Option<(AddressSpace, &Type)> {
    match ty {
        Type::Pointer { space, store } => Some((*space, store.as_ref())),
        _ => None,
    }
}

fn is_integer(w: WgslScalar) -> bool {
    matches!(
        w,
        WgslScalar::I16
            | WgslScalar::U16
            | WgslScalar::I32
            | WgslScalar::U32
            | WgslScalar::I64
            | WgslScalar::U64
    )
}

fn has_write(access: AccessMode) -> bool {
    matches!(access, AccessMode::Write | AccessMode::ReadWrite)
}

/// 引数を前から順に取り、変換先の型を集める。
struct Cursor<'a> {
    args: &'a [Type],
    params: Vec<Type>,
    consts: Vec<usize>,
}

impl<'a> Cursor<'a> {
    fn new(args: &'a [Type]) -> Self {
        Cursor {
            args,
            params: Vec::new(),
            consts: Vec::new(),
        }
    }

    /// 次の引数の番号。
    fn next_index(&self) -> usize {
        self.params.len()
    }

    /// 次の引数を `f` で変換先の型にして取る。引数が無ければ個数の誤り、型が合わなければ型の誤り。
    fn expect(&mut self, f: impl FnOnce(&Type) -> Option<Type>) -> Result<(), BuiltinTypeError> {
        let index = self.next_index();
        let arg = self
            .args
            .get(index)
            .ok_or(BuiltinTypeError::ArgumentCount)?;
        let param = f(arg).ok_or(BuiltinTypeError::ArgumentType { index })?;
        self.params.push(param);
        Ok(())
    }

    /// `expect` で、その引数を定数式として記録する。
    fn expect_const(
        &mut self,
        f: impl FnOnce(&Type) -> Option<Type>,
    ) -> Result<(), BuiltinTypeError> {
        let index = self.next_index();
        self.expect(f)?;
        self.consts.push(index);
        Ok(())
    }

    /// 次の引数があれば `expect`、無ければ何もしない。
    fn optional(&mut self, f: impl FnOnce(&Type) -> Option<Type>) -> Result<(), BuiltinTypeError> {
        if self.args.get(self.next_index()).is_some() {
            self.expect(f)
        } else {
            Ok(())
        }
    }

    /// 次の引数を変換せずに取る。
    fn keep(&mut self, f: impl FnOnce(&Type) -> bool) -> Result<(), BuiltinTypeError> {
        self.expect(|t| f(t).then(|| t.clone()))
    }

    /// 引数を使い切ったことを確かめて形を返す。
    fn finish(self, result: Option<Type>) -> Resolved {
        if self.params.len() != self.args.len() {
            return Err(BuiltinTypeError::ArgumentCount);
        }
        Ok(ResourceOverload {
            parameters: self.params,
            result,
            const_arguments: self.consts,
        })
    }
}

// ---- atomic ----

#[derive(Debug, Clone, Copy)]
enum Atomic {
    Load,
    Store,
    Rmw { integer_only: bool },
    CompareExchange,
}

/// atomic のポインタの指す先の型。workgroup か読み書きできる storage だけ。
fn atomic_scalar(arg: &Type) -> Option<WgslScalar> {
    let (space, store) = pointer_parts(arg)?;
    if !matches!(
        space,
        AddressSpace::Workgroup | AddressSpace::Storage(AccessMode::ReadWrite)
    ) {
        return None;
    }
    match store {
        Type::Atomic(w) => Some(*w),
        _ => None,
    }
}

fn atomic(args: &[Type], kind: Atomic) -> Resolved {
    let mut c = Cursor::new(args);
    let mut inner = None;
    c.expect(|t| {
        inner = atomic_scalar(t);
        inner.map(|_| t.clone())
    })?;
    let Some(w) = inner else {
        return Err(BuiltinTypeError::ArgumentType { index: 0 });
    };
    let value = scalar_ty(w);
    let integer_only = match kind {
        Atomic::Rmw { integer_only } => integer_only,
        Atomic::CompareExchange => true,
        Atomic::Load | Atomic::Store => false,
    };
    if integer_only && !is_integer(w) {
        return Err(BuiltinTypeError::ArgumentType { index: 0 });
    }
    match kind {
        Atomic::Load => c.finish(Some(value)),
        Atomic::Store => {
            c.expect(|t| conv(t, value.clone()))?;
            c.finish(None)
        }
        Atomic::Rmw { .. } => {
            c.expect(|t| conv(t, value.clone()))?;
            c.finish(Some(value))
        }
        Atomic::CompareExchange => {
            c.expect(|t| conv(t, value.clone()))?;
            c.expect(|t| conv(t, value.clone()))?;
            c.finish(Some(Type::Named(NamedType::AtomicCompareExchangeResult {
                scalar: w,
            })))
        }
    }
}

// ---- テクスチャ ----

/// テクスチャの種類を取り出す。
fn texture_parts(arg: &Type) -> Option<(TextureDim, bool, TextureClass)> {
    match arg {
        Type::Named(NamedType::Texture {
            dim,
            arrayed,
            class,
        }) => Some((*dim, *arrayed, *class)),
        _ => None,
    }
}

/// 標本化の座標の要素数。1 次元はスカラー。
fn sample_size(dim: TextureDim) -> Option<VectorSize> {
    match dim {
        TextureDim::D1 => None,
        TextureDim::D2 => Some(VectorSize::Two),
        TextureDim::D3 | TextureDim::Cube => Some(VectorSize::Three),
    }
}

/// 整数の座標の要素数。キューブは無い。
fn load_size(dim: TextureDim) -> Option<Option<VectorSize>> {
    match dim {
        TextureDim::D1 => Some(None),
        TextureDim::D2 => Some(Some(VectorSize::Two)),
        TextureDim::D3 => Some(Some(VectorSize::Three)),
        TextureDim::Cube => None,
    }
}

fn is_multisampled(class: TextureClass) -> bool {
    matches!(
        class,
        TextureClass::Sampled {
            multisampled: true,
            ..
        } | TextureClass::Depth { multisampled: true }
    )
}

fn texture(tex: Tex, args: &[Type]) -> Resolved {
    match tex {
        Tex::Dimensions => texture_dimensions(args),
        Tex::NumLayers | Tex::NumLevels | Tex::NumSamples => texture_query(tex, args),
        Tex::Load => texture_load(args),
        Tex::Store => texture_store(args),
        _ => texture_sample(tex, args),
    }
}

fn texture_dimensions(args: &[Type]) -> Resolved {
    let mut c = Cursor::new(args);
    let mut parts = None;
    c.expect(|t| {
        parts = texture_parts(t);
        parts.map(|_| t.clone())
    })?;
    let Some((dim, _, class)) = parts else {
        return Err(BuiltinTypeError::ArgumentType { index: 0 });
    };
    let leveled = matches!(
        class,
        TextureClass::Sampled {
            multisampled: false,
            ..
        } | TextureClass::Depth {
            multisampled: false
        }
    );
    if leveled {
        c.optional(index_ty)?;
    }
    let u = concrete(WgslScalar::U32);
    let result = match (class, dim) {
        (TextureClass::External, _) => shape(Some(VectorSize::Two), u),
        (_, TextureDim::D1) => shape(None, u),
        (_, TextureDim::D2 | TextureDim::Cube) => shape(Some(VectorSize::Two), u),
        (_, TextureDim::D3) => shape(Some(VectorSize::Three), u),
    };
    c.finish(Some(result))
}

fn texture_query(tex: Tex, args: &[Type]) -> Resolved {
    let mut c = Cursor::new(args);
    let ok = |t: &Type| {
        let Some((_, arrayed, class)) = texture_parts(t) else {
            return false;
        };
        let color_or_depth = matches!(
            class,
            TextureClass::Sampled { .. } | TextureClass::Depth { .. }
        );
        match tex {
            Tex::NumLayers => arrayed && !matches!(class, TextureClass::External),
            Tex::NumLevels => color_or_depth && !is_multisampled(class),
            _ => color_or_depth && is_multisampled(class),
        }
    };
    c.keep(ok)?;
    c.finish(Some(u32_ty()))
}

fn texture_load(args: &[Type]) -> Resolved {
    let mut c = Cursor::new(args);
    let mut parts = None;
    c.expect(|t| {
        parts = texture_parts(t);
        parts.map(|_| t.clone())
    })?;
    let Some((dim, arrayed, class)) = parts else {
        return Err(BuiltinTypeError::ArgumentType { index: 0 });
    };
    let bad = BuiltinTypeError::ArgumentType { index: 0 };
    let (result, extra) = match class {
        TextureClass::Sampled {
            scalar,
            multisampled,
        } => (vec4(scalar), Some(multisampled)),
        TextureClass::Depth { multisampled } => (scalar_ty(WgslScalar::F32), Some(multisampled)),
        TextureClass::Storage { format, access } => {
            if matches!(
                access,
                StorageTextureAccess::WriteOnly | StorageTextureAccess::Atomic
            ) {
                return Err(bad);
            }
            let w = storage_texel_scalar(format).ok_or(bad)?;
            (vec4(w), None)
        }
        TextureClass::External => {
            if dim != TextureDim::D2 || arrayed {
                return Err(bad);
            }
            (vec4(WgslScalar::F32), None)
        }
    };
    let size = load_size(dim).ok_or(bad)?;
    c.expect(|t| int_coord_ty(t, size))?;
    if arrayed {
        c.expect(index_ty)?;
    }
    // 追加の引数は、標本化できる色・深度なら mip の水準かマルチサンプルの番号。
    // 非マルチサンプルの深度は水準を省けるものとして受ける。
    match (extra, class) {
        (Some(false), TextureClass::Depth { .. }) => c.optional(index_ty)?,
        (Some(_), _) => c.expect(index_ty)?,
        (None, _) => {}
    }
    c.finish(Some(result))
}

/// storage テクスチャの値・座標を取る語（`textureStore`）。
fn texture_store(args: &[Type]) -> Resolved {
    let mut c = Cursor::new(args);
    let mut parts = None;
    c.expect(|t| {
        parts = texture_parts(t);
        parts.map(|_| t.clone())
    })?;
    let bad = BuiltinTypeError::ArgumentType { index: 0 };
    let Some((dim, arrayed, TextureClass::Storage { format, access })) = parts else {
        return Err(bad);
    };
    if !matches!(
        access,
        StorageTextureAccess::WriteOnly | StorageTextureAccess::ReadWrite
    ) {
        return Err(bad);
    }
    let w = storage_texel_scalar(format).ok_or(bad)?;
    let size = load_size(dim).ok_or(bad)?;
    c.expect(|t| int_coord_ty(t, size))?;
    if arrayed {
        c.expect(index_ty)?;
    }
    c.expect(|t| conv(t, vec4(w)))?;
    c.finish(None)
}

fn texture_atomic(args: &[Type]) -> Resolved {
    let mut c = Cursor::new(args);
    let mut parts = None;
    c.expect(|t| {
        parts = texture_parts(t);
        parts.map(|_| t.clone())
    })?;
    let bad = BuiltinTypeError::ArgumentType { index: 0 };
    let Some((dim, arrayed, TextureClass::Storage { format, access })) = parts else {
        return Err(bad);
    };
    if access != StorageTextureAccess::Atomic {
        return Err(bad);
    }
    let w = match storage_texel_scalar(format) {
        Some(w @ (WgslScalar::U32 | WgslScalar::I32 | WgslScalar::U64)) if is_integer(w) => w,
        _ => return Err(bad),
    };
    let size = load_size(dim).ok_or(bad)?;
    c.expect(|t| int_coord_ty(t, size))?;
    if arrayed {
        c.expect(index_ty)?;
    }
    c.expect(|t| conv(t, scalar_ty(w)))?;
    c.finish(None)
}

/// 標本化・集める語。
fn texture_sample(tex: Tex, args: &[Type]) -> Resolved {
    let mut c = Cursor::new(args);
    if tex == Tex::Gather
        && !matches!(
            args.first().and_then(texture_parts),
            Some((_, _, TextureClass::Depth { .. }))
        )
    {
        c.expect_const(index_ty)?;
    }
    let image_index = c.next_index();
    let mut parts = None;
    c.expect(|t| {
        parts = texture_parts(t);
        parts.map(|_| t.clone())
    })?;
    let bad = BuiltinTypeError::ArgumentType { index: image_index };
    let Some((dim, arrayed, class)) = parts else {
        return Err(bad);
    };
    let f32_w = WgslScalar::F32;
    let plain = !matches!(dim, TextureDim::D1 | TextureDim::D3);
    // 受ける種類と結果の型。
    let result = match (tex, class) {
        (
            Tex::Sample | Tex::Bias | Tex::Grad | Tex::Level,
            TextureClass::Sampled {
                scalar: WgslScalar::F32,
                multisampled: false,
            },
        ) if tex == Tex::Sample || dim != TextureDim::D1 => vec4(f32_w),
        (
            Tex::Sample | Tex::Level,
            TextureClass::Depth {
                multisampled: false,
            },
        ) => scalar_ty(f32_w),
        (
            Tex::Compare | Tex::CompareLevel,
            TextureClass::Depth {
                multisampled: false,
            },
        ) => scalar_ty(f32_w),
        (
            Tex::Gather,
            TextureClass::Sampled {
                scalar,
                multisampled: false,
            },
        ) if plain => vec4(scalar),
        (
            Tex::Gather | Tex::GatherCompare,
            TextureClass::Depth {
                multisampled: false,
            },
        ) if plain && (tex == Tex::GatherCompare || image_index == 0) => vec4(f32_w),
        (
            Tex::BaseClampToEdge,
            TextureClass::Sampled {
                scalar: WgslScalar::F32,
                multisampled: false,
            },
        ) if dim == TextureDim::D2 && !arrayed => vec4(f32_w),
        (Tex::BaseClampToEdge, TextureClass::External) if dim == TextureDim::D2 && !arrayed => {
            vec4(f32_w)
        }
        _ => return Err(bad),
    };
    let comparison = matches!(tex, Tex::Compare | Tex::CompareLevel | Tex::GatherCompare);
    c.keep(|t| matches!(t, Type::Named(NamedType::Sampler { comparison: k }) if *k == comparison))?;
    let size = sample_size(dim);
    let coord = shape(size, concrete(f32_w));
    c.expect(|t| conv(t, coord.clone()))?;
    if arrayed {
        c.expect(index_ty)?;
    }
    match tex {
        Tex::Bias => c.expect(|t| conv(t, scalar_ty(f32_w)))?,
        Tex::Compare | Tex::CompareLevel | Tex::GatherCompare => {
            c.expect(|t| conv(t, scalar_ty(f32_w)))?;
        }
        Tex::Grad => {
            c.expect(|t| conv(t, coord.clone()))?;
            c.expect(|t| conv(t, coord.clone()))?;
        }
        Tex::Level => {
            if matches!(class, TextureClass::Depth { .. }) {
                // 深度の水準は整数も f32 も受ける。
                c.expect(|t| index_ty(t).or_else(|| conv(t, scalar_ty(f32_w))))?;
            } else {
                c.expect(|t| conv(t, scalar_ty(f32_w)))?;
            }
        }
        _ => {}
    }
    let offset = match dim {
        _ if tex == Tex::BaseClampToEdge => None,
        TextureDim::D2 => Some(VectorSize::Two),
        TextureDim::D3 => Some(VectorSize::Three),
        TextureDim::D1 | TextureDim::Cube => None,
    };
    if let Some(n) = offset {
        let ty = shape(Some(n), concrete(WgslScalar::I32));
        let index = c.next_index();
        if c.args.get(index).is_some() {
            c.expect_const(|t| conv(t, ty))?;
        }
    }
    c.finish(Some(result))
}

// ---- 微分・同期・配列 ----

fn derivative(args: &[Type]) -> Resolved {
    let mut c = Cursor::new(args);
    let mut out = None;
    c.expect(|t| {
        out = pick(t, &[WgslScalar::F32]);
        out.clone()
    })?;
    c.finish(out)
}

fn barrier(args: &[Type]) -> Resolved {
    Cursor::new(args).finish(None)
}

fn uniform_load(args: &[Type], struct_has_atomic: &dyn Fn(u32) -> bool) -> Resolved {
    let mut c = Cursor::new(args);
    let mut out = None;
    c.expect(|t| {
        let (space, store) = pointer_parts(t)?;
        if space != AddressSpace::Workgroup {
            return None;
        }
        if contains_atomic(store, struct_has_atomic) {
            return None;
        }
        out = Some(store.clone());
        Some(t.clone())
    })?;
    c.finish(out)
}

/// 型が atomic（配列の要素・構造体のメンバーを含む）か。
///
/// 構造体（`Type::Struct`）の中身はこの層には無いので、番号から答える `struct_has_atomic` に尋ねる。
fn contains_atomic(ty: &Type, struct_has_atomic: &dyn Fn(u32) -> bool) -> bool {
    match ty {
        Type::Atomic(_) => true,
        Type::Array { element, .. } => contains_atomic(element, struct_has_atomic),
        Type::Struct(id) => struct_has_atomic(*id),
        _ => false,
    }
}

fn array_length(args: &[Type]) -> Resolved {
    let mut c = Cursor::new(args);
    c.keep(|t| {
        matches!(
            pointer_parts(t),
            Some((
                AddressSpace::Storage(_),
                Type::Array {
                    count: ArrayCount::Runtime,
                    ..
                }
            ))
        )
    })?;
    c.finish(Some(u32_ty()))
}

// ---- subgroup・quad ----

const SUBGROUP_SCALARS: [WgslScalar; 4] = [
    WgslScalar::I32,
    WgslScalar::U32,
    WgslScalar::F32,
    WgslScalar::F16,
];
/// 算術の集約は f16 を受けない。
const SUBGROUP_ARITHMETIC: [WgslScalar; 3] = [WgslScalar::I32, WgslScalar::U32, WgslScalar::F32];
const SUBGROUP_INTEGERS: [WgslScalar; 2] = [WgslScalar::I32, WgslScalar::U32];

fn vote(args: &[Type]) -> Resolved {
    let mut c = Cursor::new(args);
    c.expect(|t| conv(t, bool_ty()))?;
    c.finish(Some(bool_ty()))
}

fn ballot(args: &[Type]) -> Resolved {
    let mut c = Cursor::new(args);
    c.optional(|t| conv(t, bool_ty()))?;
    c.finish(Some(vec4(WgslScalar::U32)))
}

/// 値を 1 つ取り同じ型を返す語。`set` は受ける要素の型。
fn subgroup_value(args: &[Type], set: &[WgslScalar]) -> Resolved {
    let mut c = Cursor::new(args);
    let mut out = None;
    c.expect(|t| {
        out = pick(t, set);
        out.clone()
    })?;
    c.finish(out)
}

/// 値と番号を取り値の型を返す語。
fn subgroup_gather(args: &[Type], const_index: bool) -> Resolved {
    let mut c = Cursor::new(args);
    let mut out = None;
    c.expect(|t| {
        out = pick(t, &SUBGROUP_SCALARS);
        out.clone()
    })?;
    if const_index {
        c.expect_const(|t| conv(t, u32_ty()))?;
    } else {
        c.expect(|t| conv(t, u32_ty()))?;
    }
    c.finish(out)
}

// ---- 協調行列 ----

/// 協調行列の型ごとの形と要素の型。
fn coop_parts(ty: &Type) -> Option<(NamedType, WgslScalar)> {
    match ty {
        Type::Named(named @ NamedType::CooperativeMatrix { scalar, .. }) => Some((*named, *scalar)),
        _ => None,
    }
}

/// 協調行列の入出力に使うポインタ。配列を指す workgroup か storage のもの。
fn coop_pointer(arg: &Type, writable: bool, element: WgslScalar) -> bool {
    let Some((space, store)) = pointer_parts(arg) else {
        return false;
    };
    matches!(
        store,
        Type::Array { element: e, .. }
            if **e == Type::Scalar(Scalar::Concrete(element))
    ) && matches!(space, AddressSpace::Workgroup | AddressSpace::Storage(_))
        && (!writable || has_write(access_of(space)))
}

fn coop_load(matrix: &Type, args: &[Type]) -> Resolved {
    let mut c = Cursor::new(args);
    let element = coop_parts(matrix).map(|(_, w)| w);
    c.keep(|t| element.is_some_and(|w| coop_pointer(t, false, w)))?;
    c.optional(|t| conv(t, u32_ty()))?;
    c.finish(Some(matrix.clone()))
}

fn coop_store(args: &[Type]) -> Resolved {
    let mut c = Cursor::new(args);
    c.keep(|t| coop_parts(t).is_some())?;
    let element = args.first().and_then(coop_parts).map(|(_, w)| w);
    c.keep(|t| element.is_some_and(|w| coop_pointer(t, true, w)))?;
    c.optional(|t| conv(t, u32_ty()))?;
    c.finish(None)
}

fn coop_multiply_add(args: &[Type]) -> Resolved {
    let mut c = Cursor::new(args);
    c.keep(|t| coop_parts(t).is_some())?;
    let first = args.first().and_then(coop_parts);
    c.keep(|t| match (coop_parts(t), first) {
        (Some((NamedType::CooperativeMatrix { size, .. }, w)), Some((fa, fw))) => {
            matches!(fa, NamedType::CooperativeMatrix { size: s, .. } if s == size) && w == fw
        }
        _ => false,
    })?;
    let mut out = None;
    c.keep(|t| {
        let Some((NamedType::CooperativeMatrix { size, .. }, w)) = coop_parts(t) else {
            return false;
        };
        let same_size = matches!(
            first,
            Some((NamedType::CooperativeMatrix { size: s, .. }, fw)) if s == size && fw == w
        );
        if same_size {
            out = Some(t.clone());
        }
        same_size
    })?;
    c.finish(out)
}

// ---- レイ ----

/// ray query を指すポインタ。`vertices` が真なら頂点の戻りを持つものだけ。
fn ray_query_pointer(arg: &Type, vertices: bool) -> bool {
    match pointer_parts(arg) {
        Some((_, Type::Named(NamedType::RayQuery { vertex_return }))) => {
            !vertices || *vertex_return
        }
        _ => false,
    }
}

fn ray_query_only(args: &[Type], vertices: bool, result: Option<Type>) -> Resolved {
    let mut c = Cursor::new(args);
    c.keep(|t| ray_query_pointer(t, vertices))?;
    c.finish(result)
}

fn ray_initialize(args: &[Type]) -> Resolved {
    let mut c = Cursor::new(args);
    c.keep(|t| ray_query_pointer(t, false))?;
    c.keep(|t| matches!(t, Type::Named(NamedType::AccelerationStructure { .. })))?;
    c.keep(|t| matches!(t, Type::Named(NamedType::RayDesc)))?;
    c.finish(None)
}

fn ray_generate(args: &[Type]) -> Resolved {
    let mut c = Cursor::new(args);
    c.keep(|t| ray_query_pointer(t, false))?;
    c.expect(|t| conv(t, scalar_ty(WgslScalar::F32)))?;
    c.finish(None)
}

fn trace_ray(args: &[Type]) -> Resolved {
    let mut c = Cursor::new(args);
    c.keep(|t| matches!(t, Type::Named(NamedType::AccelerationStructure { .. })))?;
    c.keep(|t| matches!(t, Type::Named(NamedType::RayDesc)))?;
    c.keep(|t| matches!(pointer_parts(t), Some((AddressSpace::RayPayload, _))))?;
    c.finish(None)
}

#[cfg(test)]
mod tests {
    use super::super::CooperativeMatrixSize;
    use super::super::builtin_types::numeric_builtin;
    use super::super::storage_texel_format;
    use super::*;
    use VectorSize::{Four, Three, Two};
    use WgslScalar as W;
    use std::cell::RefCell;

    const WORD_LIST: [&str; 84] = [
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
        "textureAtomicAdd",
        "textureAtomicAnd",
        "textureAtomicOr",
        "textureAtomicXor",
        "textureAtomicMax",
        "textureAtomicMin",
        "textureDimensions",
        "textureGather",
        "textureGatherCompare",
        "textureLoad",
        "textureNumLayers",
        "textureNumLevels",
        "textureNumSamples",
        "textureSample",
        "textureSampleBias",
        "textureSampleCompare",
        "textureSampleCompareLevel",
        "textureSampleGrad",
        "textureSampleLevel",
        "textureSampleBaseClampToEdge",
        "textureStore",
        "dpdx",
        "dpdxCoarse",
        "dpdxFine",
        "dpdy",
        "dpdyCoarse",
        "dpdyFine",
        "fwidth",
        "fwidthCoarse",
        "fwidthFine",
        "workgroupBarrier",
        "storageBarrier",
        "textureBarrier",
        "subgroupBarrier",
        "workgroupUniformLoad",
        "arrayLength",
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
        "coopLoadT",
        "coopStoreT",
        "coopMultiplyAdd",
        "rayQueryInitialize",
        "rayQueryProceed",
        "rayQueryTerminate",
        "rayQueryGetCommittedIntersection",
        "rayQueryGetCandidateIntersection",
        "rayQueryConfirmIntersection",
        "rayQueryGenerateIntersection",
        "getCommittedHitVertexPositions",
        "getCandidateHitVertexPositions",
        "traceRay",
    ];

    const AI: Scalar = Scalar::AbstractInt;
    const AF: Scalar = Scalar::AbstractFloat;

    fn s(w: W) -> Type {
        scalar_ty(w)
    }
    fn v(n: VectorSize, w: W) -> Type {
        Type::Vector {
            size: n,
            scalar: concrete(w),
        }
    }
    fn av(n: VectorSize, a: Scalar) -> Type {
        Type::Vector { size: n, scalar: a }
    }
    fn ptr(space: AddressSpace, store: Type) -> Type {
        Type::Pointer {
            space,
            store: Box::new(store),
        }
    }
    const RW: AddressSpace = AddressSpace::Storage(AccessMode::ReadWrite);
    fn tex(dim: TextureDim, arrayed: bool, class: TextureClass) -> Type {
        Type::Named(NamedType::Texture {
            dim,
            arrayed,
            class,
        })
    }
    fn sampled(dim: TextureDim, arrayed: bool, w: W) -> Type {
        tex(
            dim,
            arrayed,
            TextureClass::Sampled {
                scalar: w,
                multisampled: false,
            },
        )
    }
    fn ms() -> Type {
        tex(
            TextureDim::D2,
            false,
            TextureClass::Sampled {
                scalar: W::F32,
                multisampled: true,
            },
        )
    }
    fn depth(dim: TextureDim, arrayed: bool) -> Type {
        tex(
            dim,
            arrayed,
            TextureClass::Depth {
                multisampled: false,
            },
        )
    }
    fn storage(dim: TextureDim, arrayed: bool, f: TextureFormat, a: StorageTextureAccess) -> Type {
        tex(
            dim,
            arrayed,
            TextureClass::Storage {
                format: f,
                access: a,
            },
        )
    }
    fn sampler(comparison: bool) -> Type {
        Type::Named(NamedType::Sampler { comparison })
    }
    fn coop(w: W) -> Type {
        Type::Named(NamedType::CooperativeMatrix {
            size: CooperativeMatrixSize::Size8x8,
            scalar: w,
        })
    }
    fn query(vertex_return: bool) -> Type {
        ptr(
            AddressSpace::Function,
            Type::Named(NamedType::RayQuery { vertex_return }),
        )
    }
    fn accel() -> Type {
        Type::Named(NamedType::AccelerationStructure {
            vertex_return: false,
        })
    }
    fn atomic_u32(space: AddressSpace) -> Type {
        ptr(space, Type::Atomic(W::U32))
    }
    fn rt_array(space: AddressSpace) -> Type {
        ptr(
            space,
            Type::Array {
                element: Box::new(s(W::F32)),
                count: ArrayCount::Runtime,
            },
        )
    }

    thread_local! {
        static SEEN: RefCell<Vec<&'static str>> = const { RefCell::new(Vec::new()) };
    }

    fn run(name: &str, template: Option<&Type>, args: &[Type]) -> Resolved {
        run_with(name, template, args, &|id| id == ATOMIC_STRUCT)
    }

    /// 番号 7 の構造体だけが atomic を持つ定義の見立て。
    const ATOMIC_STRUCT: u32 = 7;

    fn run_with(
        name: &str,
        template: Option<&Type>,
        args: &[Type],
        struct_has_atomic: &dyn Fn(u32) -> bool,
    ) -> Resolved {
        resource_builtin(name)
            .expect("known word")
            .resolve(template, args, struct_has_atomic)
    }

    fn mark(name: &'static str) {
        SEEN.with(|s| s.borrow_mut().push(name));
    }

    fn ok(name: &'static str, args: &[Type], params: &[Type], result: Option<Type>) {
        mark(name);
        let got = run(name, None, args).unwrap_or_else(|e| panic!("{name}: {e:?}"));
        assert_eq!(got.parameters, params, "{name} parameters");
        assert_eq!(got.result, result, "{name} result");
    }

    fn err(name: &'static str, args: &[Type], e: BuiltinTypeError) {
        assert_eq!(run(name, None, args), Err(e), "{name}");
    }

    fn at(index: usize) -> BuiltinTypeError {
        BuiltinTypeError::ArgumentType { index }
    }

    #[test]
    fn word_set_is_exactly_the_listed_words() {
        assert_eq!(WORD_LIST.len(), 84);
        for w in WORD_LIST {
            assert!(resource_builtin(w).is_some(), "{w}");
            assert!(numeric_builtin(w).is_none(), "{w} overlaps numeric words");
        }
        for w in [
            "sin",
            "select",
            "bitcast",
            "coopLoad",
            "coopStore",
            "subgroupElect",
            "atomicload",
            "",
        ] {
            assert!(resource_builtin(w).is_none(), "{w}");
        }
    }

    #[test]
    fn atomic_words() {
        let a = atomic_u32(AddressSpace::Workgroup);
        let u = s(W::U32);
        ok(
            "atomicLoad",
            std::slice::from_ref(&a),
            std::slice::from_ref(&a),
            Some(u.clone()),
        );
        err(
            "atomicLoad",
            &[ptr(AddressSpace::Workgroup, u.clone())],
            at(0),
        );
        ok(
            "atomicStore",
            &[a.clone(), Type::Scalar(AI)],
            &[a.clone(), u.clone()],
            None,
        );
        err("atomicStore", &[a.clone(), s(W::I32)], at(1));
        for n in [
            "atomicAdd",
            "atomicSub",
            "atomicMax",
            "atomicMin",
            "atomicAnd",
            "atomicOr",
            "atomicXor",
            "atomicExchange",
        ] {
            ok(
                n,
                &[a.clone(), u.clone()],
                &[a.clone(), u.clone()],
                Some(u.clone()),
            );
            err(n, &[atomic_u32(AddressSpace::Uniform), u.clone()], at(0));
        }
        err(
            "atomicAnd",
            &[ptr(RW, Type::Atomic(W::F32)), s(W::F32)],
            at(0),
        );
        ok(
            "atomicExchange",
            &[ptr(RW, Type::Atomic(W::F32)), s(W::F32)],
            &[ptr(RW, Type::Atomic(W::F32)), s(W::F32)],
            Some(s(W::F32)),
        );
        err(
            "atomicAdd",
            &[
                atomic_u32(AddressSpace::Storage(AccessMode::Read)),
                u.clone(),
            ],
            at(0),
        );
        err("atomicLoad", &[], BuiltinTypeError::ArgumentCount);
        let cx = Type::Named(NamedType::AtomicCompareExchangeResult { scalar: W::U32 });
        ok(
            "atomicCompareExchangeWeak",
            &[a.clone(), u.clone(), u.clone()],
            &[a.clone(), u.clone(), u.clone()],
            Some(cx.clone()),
        );
        err(
            "atomicCompareExchangeWeak",
            &[a.clone(), u.clone()],
            BuiltinTypeError::ArgumentCount,
        );
        let Type::Named(named) = cx else { panic!() };
        assert_eq!(resource_result_member(named, "old_value"), Some(u));
        assert_eq!(resource_result_member(named, "exchanged"), Some(s(W::Bool)));
        assert_eq!(resource_result_member(named, "other"), None);
        assert_eq!(
            resource_result_member(NamedType::RayDesc, "old_value"),
            None
        );
    }

    #[test]
    fn texture_atomic_words() {
        let t = storage(
            TextureDim::D2,
            false,
            TextureFormat::R32Uint,
            StorageTextureAccess::Atomic,
        );
        let c = v(Two, W::I32);
        for n in [
            "textureAtomicAdd",
            "textureAtomicAnd",
            "textureAtomicOr",
            "textureAtomicXor",
            "textureAtomicMax",
            "textureAtomicMin",
        ] {
            ok(
                n,
                &[t.clone(), av(Two, AI), Type::Scalar(AI)],
                &[t.clone(), c.clone(), s(W::U32)],
                None,
            );
            let plain = storage(
                TextureDim::D2,
                false,
                TextureFormat::R32Uint,
                StorageTextureAccess::ReadWrite,
            );
            err(n, &[plain, c.clone(), s(W::U32)], at(0));
        }
    }

    #[test]
    fn texture_sampling_words() {
        use TextureDim::{Cube, D1, D2, D3};
        let t2 = sampled(D2, false, W::F32);
        let f2 = v(Two, W::F32);
        let f = s(W::F32);
        let i = s(W::I32);
        let samp = sampler(false);
        let cmp = sampler(true);
        let vec4f = Some(v(Four, W::F32));
        let c2 = av(Two, AF);
        ok(
            "textureSample",
            &[t2.clone(), samp.clone(), c2.clone()],
            &[t2.clone(), samp.clone(), f2.clone()],
            vec4f.clone(),
        );
        let r = run(
            "textureSample",
            None,
            &[t2.clone(), samp.clone(), f2.clone(), av(Two, AI)],
        )
        .expect("offset");
        assert_eq!(r.parameters.get(3), Some(&v(Two, W::I32)));
        assert_eq!(r.const_arguments, vec![3]);
        err(
            "textureSample",
            &[t2.clone(), cmp.clone(), f2.clone()],
            at(1),
        );
        err(
            "textureSample",
            &[sampled(D2, false, W::I32), samp.clone(), f2.clone()],
            at(0),
        );
        err(
            "textureSample",
            &[
                sampled(D1, false, W::F32),
                samp.clone(),
                f.clone(),
                v(Two, W::I32),
            ],
            BuiltinTypeError::ArgumentCount,
        );
        // 配列の番号は i32 か u32。
        ok(
            "textureSample",
            &[
                sampled(D2, true, W::F32),
                samp.clone(),
                f2.clone(),
                s(W::U32),
            ],
            &[
                sampled(D2, true, W::F32),
                samp.clone(),
                f2.clone(),
                s(W::U32),
            ],
            vec4f.clone(),
        );
        ok(
            "textureSample",
            &[depth(Cube, false), samp.clone(), v(Three, W::F32)],
            &[depth(Cube, false), samp.clone(), v(Three, W::F32)],
            Some(f.clone()),
        );
        ok(
            "textureSampleBias",
            &[t2.clone(), samp.clone(), f2.clone(), Type::Scalar(AF)],
            &[t2.clone(), samp.clone(), f2.clone(), f.clone()],
            vec4f.clone(),
        );
        err(
            "textureSampleBias",
            &[depth(D2, false), samp.clone(), f2.clone(), f.clone()],
            at(0),
        );
        let d2 = depth(D2, false);
        ok(
            "textureSampleCompare",
            &[d2.clone(), cmp.clone(), f2.clone(), f.clone()],
            &[d2.clone(), cmp.clone(), f2.clone(), f.clone()],
            Some(f.clone()),
        );
        err(
            "textureSampleCompare",
            &[d2.clone(), samp.clone(), f2.clone(), f.clone()],
            at(1),
        );
        ok(
            "textureSampleCompareLevel",
            &[d2.clone(), cmp.clone(), f2.clone(), f.clone()],
            &[d2.clone(), cmp.clone(), f2.clone(), f.clone()],
            Some(f.clone()),
        );
        err(
            "textureSampleCompareLevel",
            &[t2.clone(), cmp.clone(), f2.clone(), f.clone()],
            at(0),
        );
        ok(
            "textureSampleGrad",
            &[t2.clone(), samp.clone(), f2.clone(), f2.clone(), f2.clone()],
            &[t2.clone(), samp.clone(), f2.clone(), f2.clone(), f2.clone()],
            vec4f.clone(),
        );
        err(
            "textureSampleGrad",
            &[t2.clone(), samp.clone(), f2.clone(), f2.clone(), f.clone()],
            at(4),
        );
        ok(
            "textureSampleLevel",
            &[t2.clone(), samp.clone(), f2.clone(), f.clone()],
            &[t2.clone(), samp.clone(), f2.clone(), f.clone()],
            vec4f.clone(),
        );
        ok(
            "textureSampleLevel",
            &[d2.clone(), samp.clone(), f2.clone(), Type::Scalar(AI)],
            &[d2.clone(), samp.clone(), f2.clone(), i.clone()],
            Some(f.clone()),
        );
        ok(
            "textureSampleLevel",
            &[d2.clone(), samp.clone(), f2.clone(), f.clone()],
            &[d2.clone(), samp.clone(), f2.clone(), f.clone()],
            Some(f.clone()),
        );
        err(
            "textureSampleLevel",
            &[t2.clone(), samp.clone(), f2.clone(), i.clone()],
            at(3),
        );
        ok(
            "textureSampleBaseClampToEdge",
            &[t2.clone(), samp.clone(), f2.clone()],
            &[t2.clone(), samp.clone(), f2.clone()],
            vec4f.clone(),
        );
        let ext = tex(D2, false, TextureClass::External);
        ok(
            "textureSampleBaseClampToEdge",
            &[ext.clone(), samp.clone(), f2.clone()],
            &[ext, samp.clone(), f2.clone()],
            vec4f.clone(),
        );
        err(
            "textureSampleBaseClampToEdge",
            &[sampled(D3, false, W::F32), samp.clone(), v(Three, W::F32)],
            at(0),
        );
        // 集める語。
        let t_u = sampled(D2, false, W::U32);
        ok(
            "textureGather",
            &[Type::Scalar(AI), t_u.clone(), samp.clone(), f2.clone()],
            &[i.clone(), t_u.clone(), samp.clone(), f2.clone()],
            Some(v(Four, W::U32)),
        );
        let r = run(
            "textureGather",
            None,
            &[Type::Scalar(AI), t_u.clone(), samp.clone(), f2.clone()],
        )
        .expect("gather");
        assert_eq!(r.const_arguments, vec![0]);
        ok(
            "textureGather",
            &[d2.clone(), samp.clone(), f2.clone()],
            &[d2.clone(), samp.clone(), f2.clone()],
            vec4f.clone(),
        );
        err(
            "textureGather",
            &[t_u.clone(), samp.clone(), f2.clone()],
            at(0),
        );
        err(
            "textureGather",
            &[
                i.clone(),
                sampled(D3, false, W::F32),
                samp.clone(),
                v(Three, W::F32),
            ],
            at(1),
        );
        err(
            "textureGather",
            &[i.clone(), d2.clone(), samp.clone(), f2.clone()],
            at(1),
        );
        for n in ["textureSampleBias", "textureSampleLevel"] {
            err(
                n,
                &[
                    sampled(D1, false, W::F32),
                    samp.clone(),
                    f.clone(),
                    f.clone(),
                ],
                at(0),
            );
        }
        err(
            "textureSampleGrad",
            &[
                sampled(D1, false, W::F32),
                samp.clone(),
                f.clone(),
                f.clone(),
                f.clone(),
            ],
            at(0),
        );
        ok(
            "textureGatherCompare",
            &[d2.clone(), cmp.clone(), f2.clone(), f.clone()],
            &[d2.clone(), cmp.clone(), f2.clone(), f.clone()],
            vec4f,
        );
        err(
            "textureGatherCompare",
            &[t2.clone(), cmp.clone(), f2.clone(), f.clone()],
            at(0),
        );
    }

    #[test]
    fn texture_data_words() {
        use TextureDim::{D1, D2, D3};
        let t2 = sampled(D2, false, W::I32);
        let i2 = v(Two, W::I32);
        let i = s(W::I32);
        ok(
            "textureLoad",
            &[t2.clone(), av(Two, AI), Type::Scalar(AI)],
            &[t2.clone(), i2.clone(), i.clone()],
            Some(v(Four, W::I32)),
        );
        let d = depth(D2, false);
        ok(
            "textureLoad",
            &[d.clone(), v(Two, W::I32)],
            &[d.clone(), v(Two, W::I32)],
            Some(s(W::F32)),
        );
        ok(
            "textureLoad",
            &[d.clone(), v(Two, W::I32), i.clone()],
            &[d.clone(), v(Two, W::I32), i.clone()],
            Some(s(W::F32)),
        );
        err(
            "textureLoad",
            &[t2.clone(), i2.clone()],
            BuiltinTypeError::ArgumentCount,
        );
        ok(
            "textureLoad",
            &[ms(), v(Two, W::U32), s(W::U32)],
            &[ms(), v(Two, W::U32), s(W::U32)],
            Some(v(Four, W::F32)),
        );
        let st = storage(
            D3,
            false,
            TextureFormat::Rgba16Float,
            StorageTextureAccess::ReadOnly,
        );
        ok(
            "textureLoad",
            &[st.clone(), v(Three, W::I32)],
            &[st, v(Three, W::I32)],
            Some(v(Four, W::F32)),
        );
        err(
            "textureLoad",
            &[t2.clone(), v(Two, W::F32), i.clone()],
            at(1),
        );
        err(
            "textureLoad",
            &[
                sampled(TextureDim::Cube, false, W::F32),
                v(Three, W::I32),
                i.clone(),
            ],
            at(0),
        );
        let wo = storage(
            D2,
            false,
            TextureFormat::Rgba8Uint,
            StorageTextureAccess::WriteOnly,
        );
        ok(
            "textureStore",
            &[wo.clone(), i2.clone(), av(Four, AI)],
            &[wo.clone(), i2.clone(), v(Four, W::U32)],
            None,
        );
        err(
            "textureStore",
            &[wo.clone(), i2.clone(), v(Four, W::I32)],
            at(2),
        );
        err(
            "textureStore",
            &[t2.clone(), i2.clone(), v(Four, W::I32)],
            at(0),
        );
        ok(
            "textureDimensions",
            std::slice::from_ref(&t2),
            std::slice::from_ref(&t2),
            Some(v(Two, W::U32)),
        );
        ok(
            "textureDimensions",
            &[sampled(D1, false, W::F32), s(W::U32)],
            &[sampled(D1, false, W::F32), s(W::U32)],
            Some(s(W::U32)),
        );
        err("textureDimensions", std::slice::from_ref(&i), at(0));
        err(
            "textureDimensions",
            &[ms(), i.clone()],
            BuiltinTypeError::ArgumentCount,
        );
        let arr = sampled(D2, true, W::F32);
        ok(
            "textureNumLayers",
            std::slice::from_ref(&arr),
            std::slice::from_ref(&arr),
            Some(s(W::U32)),
        );
        err("textureNumLayers", std::slice::from_ref(&t2), at(0));
        ok(
            "textureNumLevels",
            std::slice::from_ref(&t2),
            std::slice::from_ref(&t2),
            Some(s(W::U32)),
        );
        err("textureNumLevels", &[ms()], at(0));
        ok("textureNumSamples", &[ms()], &[ms()], Some(s(W::U32)));
        err("textureNumSamples", &[t2], at(0));
    }

    #[test]
    fn derivative_and_barrier_words() {
        for n in [
            "dpdx",
            "dpdxCoarse",
            "dpdxFine",
            "dpdy",
            "dpdyCoarse",
            "dpdyFine",
            "fwidth",
            "fwidthCoarse",
            "fwidthFine",
        ] {
            ok(
                n,
                &[v(Three, W::F32)],
                &[v(Three, W::F32)],
                Some(v(Three, W::F32)),
            );
            err(n, &[v(Three, W::F16)], at(0));
            ok(n, &[Type::Scalar(AF)], &[s(W::F32)], Some(s(W::F32)));
            err(n, &[s(W::I32)], at(0));
        }
        for n in [
            "workgroupBarrier",
            "storageBarrier",
            "textureBarrier",
            "subgroupBarrier",
        ] {
            ok(n, &[], &[], None);
            err(n, &[s(W::U32)], BuiltinTypeError::ArgumentCount);
        }
    }

    #[test]
    fn memory_words() {
        let wg = AddressSpace::Workgroup;
        let m = Type::Matrix {
            columns: Two,
            rows: Two,
            scalar: concrete(W::F32),
        };
        ok(
            "workgroupUniformLoad",
            &[ptr(wg, m.clone())],
            &[ptr(wg, m.clone())],
            Some(m.clone()),
        );
        err("workgroupUniformLoad", &[atomic_u32(wg)], at(0));
        err(
            "workgroupUniformLoad",
            &[ptr(
                wg,
                Type::Array {
                    element: Box::new(Type::Atomic(W::U32)),
                    count: ArrayCount::Fixed(4),
                },
            )],
            at(0),
        );
        err(
            "workgroupUniformLoad",
            &[ptr(AddressSpace::Private, m)],
            at(0),
        );
        let plain = Type::Struct(1);
        ok(
            "workgroupUniformLoad",
            &[ptr(wg, plain.clone())],
            &[ptr(wg, plain)],
            Some(Type::Struct(1)),
        );
        err(
            "workgroupUniformLoad",
            &[ptr(wg, Type::Struct(ATOMIC_STRUCT))],
            at(0),
        );
        err(
            "workgroupUniformLoad",
            &[ptr(
                wg,
                Type::Array {
                    element: Box::new(Type::Struct(ATOMIC_STRUCT)),
                    count: ArrayCount::Fixed(2),
                },
            )],
            at(0),
        );
        let a = rt_array(AddressSpace::Storage(AccessMode::Read));
        ok(
            "arrayLength",
            std::slice::from_ref(&a),
            std::slice::from_ref(&a),
            Some(s(W::U32)),
        );
        err("arrayLength", &[ptr(RW, s(W::U32))], at(0));
    }

    #[test]
    fn subgroup_and_quad_words() {
        let b = s(W::Bool);
        for n in ["subgroupAll", "subgroupAny"] {
            ok(
                n,
                std::slice::from_ref(&b),
                std::slice::from_ref(&b),
                Some(b.clone()),
            );
            err(n, &[s(W::I32)], at(0));
        }
        for n in [
            "subgroupAdd",
            "subgroupMul",
            "subgroupMin",
            "subgroupMax",
            "subgroupInclusiveAdd",
            "subgroupInclusiveMul",
            "subgroupExclusiveAdd",
            "subgroupExclusiveMul",
        ] {
            ok(n, &[Type::Scalar(AF)], &[s(W::F32)], Some(s(W::F32)));
            ok(n, &[Type::Scalar(AI)], &[s(W::I32)], Some(s(W::I32)));
            err(n, std::slice::from_ref(&b), at(0));
        }
        for n in ["subgroupAnd", "subgroupOr", "subgroupXor"] {
            ok(
                n,
                &[v(Two, W::U32)],
                &[v(Two, W::U32)],
                Some(v(Two, W::U32)),
            );
            err(n, &[s(W::F32)], at(0));
        }
        ok("subgroupBallot", &[], &[], Some(v(Four, W::U32)));
        ok(
            "subgroupBallot",
            std::slice::from_ref(&b),
            std::slice::from_ref(&b),
            Some(v(Four, W::U32)),
        );
        err("subgroupBallot", &[s(W::U32)], at(0));
        for n in ["subgroupAdd", "subgroupInclusiveMul", "subgroupMax"] {
            err(n, &[s(W::F16)], at(0));
        }
        ok(
            "subgroupBroadcastFirst",
            &[s(W::F16)],
            &[s(W::F16)],
            Some(s(W::F16)),
        );
        ok(
            "subgroupBroadcast",
            &[v(Two, W::F32), Type::Scalar(AI)],
            &[v(Two, W::F32), s(W::U32)],
            Some(v(Two, W::F32)),
        );
        err("subgroupBroadcast", &[s(W::F32), s(W::I32)], at(1));
        err("quadBroadcast", &[s(W::F32), s(W::I32)], at(1));
        let r = run("subgroupBroadcast", None, &[s(W::F32), s(W::U32)]).expect("ok");
        assert_eq!(r.const_arguments, vec![1]);
        err("subgroupBroadcast", &[s(W::F32), s(W::F32)], at(1));
        ok(
            "subgroupBroadcastFirst",
            &[s(W::U32)],
            &[s(W::U32)],
            Some(s(W::U32)),
        );
        for n in [
            "subgroupShuffle",
            "subgroupShuffleXor",
            "subgroupShuffleUp",
            "subgroupShuffleDown",
        ] {
            ok(
                n,
                &[s(W::I32), s(W::U32)],
                &[s(W::I32), s(W::U32)],
                Some(s(W::I32)),
            );
            err(n, &[s(W::I32), s(W::Bool)], at(1));
            err(n, &[s(W::I32), s(W::I32)], at(1));
            ok(
                n,
                &[s(W::I32), Type::Scalar(AI)],
                &[s(W::I32), s(W::U32)],
                Some(s(W::I32)),
            );
            assert!(
                run(n, None, &[s(W::I32), s(W::U32)]).is_ok_and(|r| r.const_arguments.is_empty())
            );
        }
        ok(
            "quadBroadcast",
            &[s(W::F16), s(W::U32)],
            &[s(W::F16), s(W::U32)],
            Some(s(W::F16)),
        );
        err(
            "quadBroadcast",
            &[s(W::F16)],
            BuiltinTypeError::ArgumentCount,
        );
        for n in ["quadSwapX", "quadSwapY", "quadSwapDiagonal"] {
            ok(
                n,
                &[v(Four, W::F32)],
                &[v(Four, W::F32)],
                Some(v(Four, W::F32)),
            );
            err(n, &[s(W::Bool)], at(0));
        }
    }

    #[test]
    fn cooperative_words() {
        let m = coop(W::F32);
        let arr = ptr(
            AddressSpace::Workgroup,
            Type::Array {
                element: Box::new(s(W::F32)),
                count: ArrayCount::Fixed(64),
            },
        );
        mark("coopLoadT");
        let r = run("coopLoadT", Some(&m), &[arr.clone(), Type::Scalar(AI)]).expect("load");
        assert_eq!(r.parameters, vec![arr.clone(), s(W::U32)]);
        assert_eq!(r.result, Some(m.clone()));
        assert_eq!(
            run("coopLoadT", None, std::slice::from_ref(&arr)),
            Err(BuiltinTypeError::MissingTemplate)
        );
        assert_eq!(
            run("coopLoadT", Some(&s(W::F32)), std::slice::from_ref(&arr)),
            Err(BuiltinTypeError::MissingTemplate)
        );
        assert_eq!(run("coopLoadT", Some(&m), &[s(W::F32)]), Err(at(0)));
        assert_eq!(
            run("atomicLoad", Some(&m), &[]),
            Err(BuiltinTypeError::UnexpectedTemplate)
        );
        ok(
            "coopStoreT",
            &[m.clone(), arr.clone()],
            &[m.clone(), arr.clone()],
            None,
        );
        err(
            "coopStoreT",
            &[
                m.clone(),
                ptr(AddressSpace::Storage(AccessMode::Read), arr_store()),
            ],
            at(1),
        );
        let arr_u = ptr(
            AddressSpace::Workgroup,
            Type::Array {
                element: Box::new(s(W::U32)),
                count: ArrayCount::Fixed(64),
            },
        );
        assert_eq!(
            run("coopLoadT", Some(&m), std::slice::from_ref(&arr_u)),
            Err(at(0))
        );
        err("coopStoreT", &[m.clone(), arr_u], at(1));
        err(
            "coopMultiplyAdd",
            &[m.clone(), m.clone(), coop(W::F16)],
            at(2),
        );
        ok(
            "coopMultiplyAdd",
            &[m.clone(), m.clone(), coop(W::F32)],
            &[m.clone(), m.clone(), coop(W::F32)],
            Some(coop(W::F32)),
        );
        err(
            "coopMultiplyAdd",
            &[m.clone(), coop(W::F16), m.clone()],
            at(1),
        );
    }

    fn arr_store() -> Type {
        Type::Array {
            element: Box::new(s(W::F32)),
            count: ArrayCount::Fixed(64),
        }
    }

    #[test]
    fn ray_words() {
        let q = query(false);
        let desc = Type::Named(NamedType::RayDesc);
        ok(
            "rayQueryInitialize",
            &[q.clone(), accel(), desc.clone()],
            &[q.clone(), accel(), desc.clone()],
            None,
        );
        err(
            "rayQueryInitialize",
            &[q.clone(), desc.clone(), accel()],
            at(1),
        );
        ok(
            "rayQueryProceed",
            std::slice::from_ref(&q),
            std::slice::from_ref(&q),
            Some(s(W::Bool)),
        );
        ok(
            "rayQueryTerminate",
            std::slice::from_ref(&q),
            std::slice::from_ref(&q),
            None,
        );
        ok(
            "rayQueryConfirmIntersection",
            std::slice::from_ref(&q),
            std::slice::from_ref(&q),
            None,
        );
        for n in [
            "rayQueryGetCommittedIntersection",
            "rayQueryGetCandidateIntersection",
        ] {
            ok(
                n,
                std::slice::from_ref(&q),
                std::slice::from_ref(&q),
                Some(Type::Named(NamedType::RayIntersection)),
            );
            err(n, &[s(W::U32)], at(0));
        }
        ok(
            "rayQueryGenerateIntersection",
            &[q.clone(), Type::Scalar(AF)],
            &[q.clone(), s(W::F32)],
            None,
        );
        err(
            "rayQueryGenerateIntersection",
            &[q.clone(), s(W::U32)],
            at(1),
        );
        let qv = query(true);
        for n in [
            "getCommittedHitVertexPositions",
            "getCandidateHitVertexPositions",
        ] {
            ok(
                n,
                std::slice::from_ref(&qv),
                std::slice::from_ref(&qv),
                Some(vertex_positions()),
            );
            err(n, std::slice::from_ref(&q), at(0));
        }
        let payload = ptr(AddressSpace::RayPayload, s(W::U32));
        ok(
            "traceRay",
            &[accel(), desc.clone(), payload.clone()],
            &[accel(), desc.clone(), payload],
            None,
        );
        err(
            "traceRay",
            &[accel(), desc, ptr(AddressSpace::Private, s(W::U32))],
            at(2),
        );
    }

    #[test]
    fn every_word_has_an_accepted_and_a_rejected_form() {
        // 上の試験が呼んだ語の集合が語の一覧に一致する。
        word_set_is_exactly_the_listed_words();
        atomic_words();
        texture_atomic_words();
        texture_sampling_words();
        texture_data_words();
        derivative_and_barrier_words();
        memory_words();
        subgroup_and_quad_words();
        cooperative_words();
        ray_words();
        SEEN.with(|seen| {
            let mut seen = seen.borrow().clone();
            seen.sort_unstable();
            seen.dedup();
            let mut all = WORD_LIST.to_vec();
            all.sort_unstable();
            assert_eq!(seen, all);
        });
    }

    #[test]
    fn no_word_panics_on_odd_inputs() {
        let odd: Vec<Vec<Type>> = vec![
            vec![],
            vec![s(W::U32); 9],
            vec![coop(W::F32); 4],
            vec![ptr(RW, s(W::U32)), Type::Struct(0)],
        ];
        for (name, _) in WORDS {
            for args in &odd {
                let _ = run(name, None, args);
                let _ = run(name, Some(&coop(W::F32)), args);
                let _ = run(name, Some(&s(W::F32)), args);
            }
        }
    }

    #[test]
    fn texel_scalars_cover_the_storage_formats() {
        let f32_names = [
            "r8unorm",
            "r8snorm",
            "r16unorm",
            "r16snorm",
            "r16float",
            "rg8unorm",
            "rg8snorm",
            "r32float",
            "rg16unorm",
            "rg16snorm",
            "rg16float",
            "rgba8unorm",
            "rgba8snorm",
            "rgb10a2unorm",
            "rg11b10ufloat",
            "rg32float",
            "rgba16unorm",
            "rgba16snorm",
            "rgba16float",
            "rgba32float",
            "bgra8unorm",
        ];
        let u32_names = [
            "r8uint",
            "r16uint",
            "rg8uint",
            "r32uint",
            "rg16uint",
            "rgba8uint",
            "rgb10a2uint",
            "rg32uint",
            "rgba16uint",
            "rgba32uint",
        ];
        let i32_names = [
            "r8sint",
            "r16sint",
            "rg8sint",
            "r32sint",
            "rg16sint",
            "rgba8sint",
            "rg32sint",
            "rgba16sint",
            "rgba32sint",
        ];
        let mut count = 0;
        for (names, want) in [
            (&f32_names[..], W::F32),
            (&u32_names[..], W::U32),
            (&i32_names[..], W::I32),
            (&["r64uint"][..], W::U64),
        ] {
            for n in names {
                let f = storage_texel_format(n).expect("storage format");
                assert_eq!(storage_texel_scalar(f), Some(want), "{n}");
                count += 1;
            }
        }
        assert_eq!(count, 41);
        assert_eq!(storage_texel_scalar(TextureFormat::Rgba8UnormSrgb), None);
        assert_eq!(storage_texel_scalar(TextureFormat::Depth32Float), None);
    }
}
