//! WGSL の型の値の表現と、型の等しさ・抽象の型の具体化と自動変換の規則を持つ。
//!
//! - [`Type`] はスカラー・ベクトル・行列・配列・構造体・`atomic`・ポインタ・参照・名前の型を表す。
//! - 等しさは構造の一致で、構造体は宣言の識別の番号で比べる。
//! - 抽象の整数・抽象の浮動小数は [`Scalar`] の葉で表し、具体化・自動変換・共通の型の規則を持つ。
//! - 予め宣言された型の綴りと、型の生成子の綴りを引く関数を持つ。
//!
//! 入力はソースの文字列を保持せず、固定の綴りの表からだけ型を作る。panic しない。

use super::{AccessMode, AddressSpace, CooperativeMatrixSize, WgslScalar};
use crate::texture::StorageTextureAccess;
use crate::texture_format::TextureFormat;

/// スカラーの葉。抽象の整数・抽象の浮動小数と具体の数値型・bool。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Scalar {
    /// 抽象の整数。
    AbstractInt,
    /// 抽象の浮動小数。
    AbstractFloat,
    /// 具体の数値型・bool。
    Concrete(WgslScalar),
}

impl Scalar {
    /// 具体化した型。抽象の整数は `i32`、抽象の浮動小数は `f32`、具体はそのまま。
    pub(crate) fn concretize(self) -> Scalar {
        match self {
            Scalar::AbstractInt => Scalar::Concrete(WgslScalar::I32),
            Scalar::AbstractFloat => Scalar::Concrete(WgslScalar::F32),
            Scalar::Concrete(_) => self,
        }
    }

    /// 値に依る具体化で試す具体の型の順。具体の型は空。
    #[cfg(test)]
    pub(crate) fn concretization_candidates(self) -> &'static [WgslScalar] {
        match self {
            Scalar::AbstractInt => &[WgslScalar::I32, WgslScalar::U32, WgslScalar::F32],
            Scalar::AbstractFloat => &[WgslScalar::F32],
            Scalar::Concrete(_) => &[],
        }
    }

    /// `self` から `goal` へ自動で変換できるなら真。同じ型は真。
    pub(crate) fn converts_to(self, goal: Scalar) -> bool {
        if self == goal {
            return true;
        }
        match (self, goal) {
            (Scalar::AbstractInt, Scalar::AbstractFloat) => true,
            (Scalar::AbstractInt, Scalar::Concrete(c)) => is_integer(c) || is_float(c),
            (Scalar::AbstractFloat, Scalar::Concrete(c)) => is_float(c),
            _ => false,
        }
    }

    /// 2 つの型の共通の型。どちらへも自動変換できる型が無ければ `None`。
    pub(crate) fn combine(self, other: Scalar) -> Option<Scalar> {
        if self.converts_to(other) {
            Some(other)
        } else if other.converts_to(self) {
            Some(self)
        } else {
            None
        }
    }

    /// 抽象の型なら真。
    pub(crate) fn is_abstract(self) -> bool {
        matches!(self, Scalar::AbstractInt | Scalar::AbstractFloat)
    }
}

/// 整数の具体の型なら真。
fn is_integer(s: WgslScalar) -> bool {
    matches!(
        s,
        WgslScalar::I16
            | WgslScalar::U16
            | WgslScalar::I32
            | WgslScalar::U32
            | WgslScalar::I64
            | WgslScalar::U64
    )
}

/// 浮動小数の具体の型なら真。
fn is_float(s: WgslScalar) -> bool {
    matches!(s, WgslScalar::F16 | WgslScalar::F32 | WgslScalar::F64)
}

/// ベクトルの要素数・行列の列数と行数。2 から 4 だけを表す。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum VectorSize {
    /// 2。
    Two,
    /// 3。
    Three,
    /// 4。
    Four,
}

/// 配列の個数。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ArrayCount {
    /// 固定の個数。
    Fixed(u32),
    /// `override` の個数。値は `override` の識別の番号で、同じ番号だけが等しい。
    Override(u32),
    /// 実行時に決まる長さ。
    Runtime,
}

/// テクスチャの次元。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum TextureDim {
    /// 1 次元。
    D1,
    /// 2 次元。
    D2,
    /// 3 次元。
    D3,
    /// キューブ。
    Cube,
}

/// テクスチャの種類。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum TextureClass {
    /// 標本化できる色のテクスチャ。
    Sampled {
        /// 要素の型。
        scalar: WgslScalar,
        /// マルチサンプルなら真。
        multisampled: bool,
    },
    /// 深度のテクスチャ。
    Depth {
        /// マルチサンプルなら真。
        multisampled: bool,
    },
    /// storage テクスチャ。
    Storage {
        /// テクセルの形式。
        format: TextureFormat,
        /// アクセス。
        access: StorageTextureAccess,
    },
    /// 外部テクスチャ。
    External,
}

/// 綴りで作る名前の型。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum NamedType {
    /// サンプラー。
    Sampler {
        /// 比較サンプラーなら真。
        comparison: bool,
    },
    /// テクスチャ。
    Texture {
        /// 次元。
        dim: TextureDim,
        /// 配列なら真。
        arrayed: bool,
        /// 種類。
        class: TextureClass,
    },
    /// 加速構造。
    AccelerationStructure {
        /// 頂点の戻りを持つなら真。
        vertex_return: bool,
    },
    /// レイクエリ。
    RayQuery {
        /// 頂点の戻りを持つなら真。
        vertex_return: bool,
    },
    /// 予め宣言された構造体 `RayDesc`。
    RayDesc,
    /// 予め宣言された構造体 `RayIntersection`。
    RayIntersection,
    /// 協調行列。
    CooperativeMatrix {
        /// 形。
        size: CooperativeMatrixSize,
        /// 要素の型。
        scalar: WgslScalar,
    },
    /// `modf` の結果の型。組み込み関数の結果の型で、綴りからは作らない。
    ModfResult {
        /// ベクトルの要素数。スカラーなら `None`。
        size: Option<VectorSize>,
        /// 要素の型。組み込み関数から入るのは具体の浮動小数だけ（抽象の引数は f32 に具体化される）。
        scalar: Scalar,
    },
    /// `atomicCompareExchangeWeak` の結果の型（メンバー `old_value`・`exchanged`）。綴りからは作らない。
    AtomicCompareExchangeResult {
        /// atomic の要素の型。
        scalar: WgslScalar,
    },
    /// `frexp` の結果の型。組み込み関数の結果の型で、綴りからは作らない。
    FrexpResult {
        /// ベクトルの要素数。スカラーなら `None`。
        size: Option<VectorSize>,
        /// 要素の型。組み込み関数から入るのは具体の浮動小数だけ（抽象の引数は f32 に具体化される）。
        scalar: Scalar,
    },
}

/// WGSL の型。
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Type {
    /// スカラー。
    Scalar(Scalar),
    /// ベクトル。
    Vector {
        /// 要素数。
        size: VectorSize,
        /// 要素の型。
        scalar: Scalar,
    },
    /// 行列。
    Matrix {
        /// 列数。
        columns: VectorSize,
        /// 行数。
        rows: VectorSize,
        /// 要素の型。
        scalar: Scalar,
    },
    /// 配列。
    Array {
        /// 要素の型。
        element: Box<Type>,
        /// 個数。
        count: ArrayCount,
    },
    /// 束縛の配列。個数が無ければ実行時の長さ。
    BindingArray {
        /// 要素の型。
        element: Box<Type>,
        /// 個数。
        count: Option<u32>,
    },
    /// 構造体。値は宣言の識別の番号。
    Struct(u32),
    /// `atomic`。
    Atomic(WgslScalar),
    /// ポインタ。
    Pointer {
        /// アドレス空間。アクセスは [`access_of`] で決まる。
        space: AddressSpace,
        /// 指す先の型。
        store: Box<Type>,
    },
    /// 参照。
    Reference {
        /// アドレス空間。アクセスは [`access_of`] で決まる。
        space: AddressSpace,
        /// 指す先の型。
        store: Box<Type>,
    },
    /// 名前の型。
    Named(NamedType),
}

/// アドレス空間から決まるアクセス。
pub(crate) fn access_of(space: AddressSpace) -> AccessMode {
    match space {
        AddressSpace::Storage(access) => access,
        AddressSpace::Uniform | AddressSpace::Immediate => AccessMode::Read,
        AddressSpace::Function
        | AddressSpace::Private
        | AddressSpace::Workgroup
        | AddressSpace::TaskPayload
        | AddressSpace::RayPayload
        | AddressSpace::IncomingRayPayload => AccessMode::ReadWrite,
    }
}

impl Type {
    /// スカラー・ベクトル・行列の葉の型。配列は要素の葉。ほかは `None`。
    pub(crate) fn leaf_scalar(&self) -> Option<Scalar> {
        match self {
            Type::Scalar(scalar) | Type::Vector { scalar, .. } | Type::Matrix { scalar, .. } => {
                Some(*scalar)
            }
            Type::Array { element, .. } => element.leaf_scalar(),
            Type::Named(
                NamedType::ModfResult { scalar, .. } | NamedType::FrexpResult { scalar, .. },
            ) => Some(*scalar),
            _ => None,
        }
    }

    /// 葉が抽象の型なら真。
    pub(crate) fn is_abstract(&self) -> bool {
        self.leaf_scalar().is_some_and(Scalar::is_abstract)
    }

    /// 葉を具体化した型。葉の無い型はそのまま。
    pub(crate) fn concretize(&self) -> Type {
        match self {
            Type::Scalar(s) => Type::Scalar(s.concretize()),
            Type::Vector { size, scalar } => Type::Vector {
                size: *size,
                scalar: scalar.concretize(),
            },
            Type::Matrix {
                columns,
                rows,
                scalar,
            } => Type::Matrix {
                columns: *columns,
                rows: *rows,
                scalar: scalar.concretize(),
            },
            Type::Array { element, count } => Type::Array {
                element: Box::new(element.concretize()),
                count: *count,
            },
            Type::Named(NamedType::ModfResult { size, scalar }) => {
                Type::Named(NamedType::ModfResult {
                    size: *size,
                    scalar: scalar.concretize(),
                })
            }
            Type::Named(NamedType::FrexpResult { size, scalar }) => {
                Type::Named(NamedType::FrexpResult {
                    size: *size,
                    scalar: scalar.concretize(),
                })
            }
            other => other.clone(),
        }
    }

    /// `self` から `goal` へ自動で変換できるなら真。構成子が同じ型の葉だけを変換する。
    pub(crate) fn converts_to(&self, goal: &Type) -> bool {
        match (self, goal) {
            (Type::Scalar(a), Type::Scalar(b)) => a.converts_to(*b),
            (
                Type::Vector {
                    size: sa,
                    scalar: a,
                },
                Type::Vector {
                    size: sb,
                    scalar: b,
                },
            ) => sa == sb && a.converts_to(*b),
            (
                Type::Matrix {
                    columns: ca,
                    rows: ra,
                    scalar: a,
                },
                Type::Matrix {
                    columns: cb,
                    rows: rb,
                    scalar: b,
                },
            ) => ca == cb && ra == rb && a.converts_to(*b),
            (
                Type::Array {
                    element: ea,
                    count: na,
                },
                Type::Array {
                    element: eb,
                    count: nb,
                },
            ) => na == nb && ea.converts_to(eb),
            (
                Type::Named(NamedType::ModfResult {
                    size: sa,
                    scalar: a,
                }),
                Type::Named(NamedType::ModfResult {
                    size: sb,
                    scalar: b,
                }),
            )
            | (
                Type::Named(NamedType::FrexpResult {
                    size: sa,
                    scalar: a,
                }),
                Type::Named(NamedType::FrexpResult {
                    size: sb,
                    scalar: b,
                }),
            ) => sa == sb && a.converts_to(*b),
            _ => self == goal,
        }
    }

    /// 2 つの型の共通の型。構成子が同じ型の葉だけを合わせる。無ければ `None`。
    pub(crate) fn combine(&self, other: &Type) -> Option<Type> {
        match (self, other) {
            (Type::Scalar(a), Type::Scalar(b)) => a.combine(*b).map(Type::Scalar),
            (
                Type::Vector {
                    size: sa,
                    scalar: a,
                },
                Type::Vector {
                    size: sb,
                    scalar: b,
                },
            ) if sa == sb => a
                .combine(*b)
                .map(|scalar| Type::Vector { size: *sa, scalar }),
            (
                Type::Matrix {
                    columns: ca,
                    rows: ra,
                    scalar: a,
                },
                Type::Matrix {
                    columns: cb,
                    rows: rb,
                    scalar: b,
                },
            ) if ca == cb && ra == rb => a.combine(*b).map(|scalar| Type::Matrix {
                columns: *ca,
                rows: *ra,
                scalar,
            }),
            (
                Type::Array {
                    element: ea,
                    count: na,
                },
                Type::Array {
                    element: eb,
                    count: nb,
                },
            ) if na == nb => ea.combine(eb).map(|element| Type::Array {
                element: Box::new(element),
                count: *na,
            }),
            (
                Type::Named(NamedType::ModfResult {
                    size: sa,
                    scalar: a,
                }),
                Type::Named(NamedType::ModfResult {
                    size: sb,
                    scalar: b,
                }),
            ) if sa == sb => a
                .combine(*b)
                .map(|scalar| Type::Named(NamedType::ModfResult { size: *sa, scalar })),
            (
                Type::Named(NamedType::FrexpResult {
                    size: sa,
                    scalar: a,
                }),
                Type::Named(NamedType::FrexpResult {
                    size: sb,
                    scalar: b,
                }),
            ) if sa == sb => a
                .combine(*b)
                .map(|scalar| Type::Named(NamedType::FrexpResult { size: *sa, scalar })),
            _ if self == other => Some(self.clone()),
            _ => None,
        }
    }
}

/// テンプレート引数を取る型の生成子の種類。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum TypeGenerator {
    /// `vec2`〜`vec4`。
    Vector(VectorSize),
    /// `mat2x2`〜`mat4x4`。
    Matrix {
        /// 列数。
        columns: VectorSize,
        /// 行数。
        rows: VectorSize,
    },
    /// `array`。
    Array,
    /// `atomic`。
    Atomic,
    /// `ptr`。
    Pointer,
    /// 標本化できるテクスチャ。
    SampledTexture {
        /// 次元。
        dim: TextureDim,
        /// 配列なら真。
        arrayed: bool,
        /// マルチサンプルなら真。
        multisampled: bool,
    },
    /// storage テクスチャ。
    StorageTexture {
        /// 次元。
        dim: TextureDim,
        /// 配列なら真。
        arrayed: bool,
    },
    /// `binding_array`。
    BindingArray,
    /// `acceleration_structure`。
    AccelerationStructure,
    /// `ray_query`。
    RayQuery,
    /// `coop_mat8x8`・`coop_mat16x16`。
    CooperativeMatrix(CooperativeMatrixSize),
}

fn size_from_digit(c: char) -> Option<VectorSize> {
    match c {
        '2' => Some(VectorSize::Two),
        '3' => Some(VectorSize::Three),
        '4' => Some(VectorSize::Four),
        _ => None,
    }
}

/// 別名の末尾の 1 文字が表す要素の型。
fn suffix_scalar(c: char) -> Option<WgslScalar> {
    match c {
        'i' => Some(WgslScalar::I32),
        'u' => Some(WgslScalar::U32),
        'f' => Some(WgslScalar::F32),
        'h' => Some(WgslScalar::F16),
        _ => None,
    }
}

fn vector_alias(rest: &str) -> Option<Type> {
    let mut it = rest.chars();
    let size = size_from_digit(it.next()?)?;
    let scalar = Scalar::Concrete(suffix_scalar(it.next()?)?);
    if it.next().is_some() {
        return None;
    }
    Some(Type::Vector { size, scalar })
}

fn matrix_alias(rest: &str) -> Option<Type> {
    let mut it = rest.chars();
    let columns = size_from_digit(it.next()?)?;
    if it.next()? != 'x' {
        return None;
    }
    let rows = size_from_digit(it.next()?)?;
    let scalar = match it.next()? {
        'f' => Scalar::Concrete(WgslScalar::F32),
        'h' => Scalar::Concrete(WgslScalar::F16),
        _ => return None,
    };
    if it.next().is_some() {
        return None;
    }
    Some(Type::Matrix {
        columns,
        rows,
        scalar,
    })
}

fn depth_texture(dim: TextureDim, arrayed: bool, multisampled: bool) -> Type {
    Type::Named(NamedType::Texture {
        dim,
        arrayed,
        class: TextureClass::Depth { multisampled },
    })
}

/// テンプレート引数を取らない予め宣言された型の綴りから型を作る。大文字と小文字を区別する。
pub(crate) fn predeclared_type(name: &str) -> Option<Type> {
    if let Some(s) = WgslScalar::from_name(name) {
        return Some(Type::Scalar(Scalar::Concrete(s)));
    }
    if let Some(rest) = name.strip_prefix("vec") {
        return vector_alias(rest);
    }
    if let Some(rest) = name.strip_prefix("mat") {
        return matrix_alias(rest);
    }
    Some(match name {
        "sampler" => Type::Named(NamedType::Sampler { comparison: false }),
        "sampler_comparison" => Type::Named(NamedType::Sampler { comparison: true }),
        "texture_depth_2d" => depth_texture(TextureDim::D2, false, false),
        "texture_depth_2d_array" => depth_texture(TextureDim::D2, true, false),
        "texture_depth_cube" => depth_texture(TextureDim::Cube, false, false),
        "texture_depth_cube_array" => depth_texture(TextureDim::Cube, true, false),
        "texture_depth_multisampled_2d" => depth_texture(TextureDim::D2, false, true),
        "texture_external" => Type::Named(NamedType::Texture {
            dim: TextureDim::D2,
            arrayed: false,
            class: TextureClass::External,
        }),
        "acceleration_structure" => Type::Named(NamedType::AccelerationStructure {
            vertex_return: false,
        }),
        "ray_query" => Type::Named(NamedType::RayQuery {
            vertex_return: false,
        }),
        "RayDesc" => Type::Named(NamedType::RayDesc),
        "RayIntersection" => Type::Named(NamedType::RayIntersection),
        _ => return None,
    })
}

fn sampled(dim: TextureDim, arrayed: bool, multisampled: bool) -> TypeGenerator {
    TypeGenerator::SampledTexture {
        dim,
        arrayed,
        multisampled,
    }
}

fn storage(dim: TextureDim, arrayed: bool) -> TypeGenerator {
    TypeGenerator::StorageTexture { dim, arrayed }
}

fn matrix_generator(columns: VectorSize, rows: VectorSize) -> TypeGenerator {
    TypeGenerator::Matrix { columns, rows }
}

/// テンプレート引数を取る型の生成子の綴りから種類を引く。大文字と小文字を区別する。
pub(crate) fn type_generator(name: &str) -> Option<TypeGenerator> {
    use TextureDim::{Cube, D1, D2, D3};
    use VectorSize::{Four, Three, Two};
    Some(match name {
        "vec2" => TypeGenerator::Vector(Two),
        "vec3" => TypeGenerator::Vector(Three),
        "vec4" => TypeGenerator::Vector(Four),
        "mat2x2" => matrix_generator(Two, Two),
        "mat2x3" => matrix_generator(Two, Three),
        "mat2x4" => matrix_generator(Two, Four),
        "mat3x2" => matrix_generator(Three, Two),
        "mat3x3" => matrix_generator(Three, Three),
        "mat3x4" => matrix_generator(Three, Four),
        "mat4x2" => matrix_generator(Four, Two),
        "mat4x3" => matrix_generator(Four, Three),
        "mat4x4" => matrix_generator(Four, Four),
        "array" => TypeGenerator::Array,
        "atomic" => TypeGenerator::Atomic,
        "ptr" => TypeGenerator::Pointer,
        "texture_1d" => sampled(D1, false, false),
        "texture_2d" => sampled(D2, false, false),
        "texture_2d_array" => sampled(D2, true, false),
        "texture_3d" => sampled(D3, false, false),
        "texture_cube" => sampled(Cube, false, false),
        "texture_cube_array" => sampled(Cube, true, false),
        "texture_multisampled_2d" => sampled(D2, false, true),
        "texture_storage_1d" => storage(D1, false),
        "texture_storage_2d" => storage(D2, false),
        "texture_storage_2d_array" => storage(D2, true),
        "texture_storage_3d" => storage(D3, false),
        "binding_array" => TypeGenerator::BindingArray,
        "acceleration_structure" => TypeGenerator::AccelerationStructure,
        "ray_query" => TypeGenerator::RayQuery,
        "coop_mat8x8" => TypeGenerator::CooperativeMatrix(CooperativeMatrixSize::Size8x8),
        "coop_mat16x16" => TypeGenerator::CooperativeMatrix(CooperativeMatrixSize::Size16x16),
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const AI: Scalar = Scalar::AbstractInt;
    const AF: Scalar = Scalar::AbstractFloat;

    fn c(s: WgslScalar) -> Scalar {
        Scalar::Concrete(s)
    }

    fn vec_of(size: VectorSize, scalar: Scalar) -> Type {
        Type::Vector { size, scalar }
    }

    fn array_of(scalar: Scalar, count: ArrayCount) -> Type {
        Type::Array {
            element: Box::new(Type::Scalar(scalar)),
            count,
        }
    }

    fn ptr(space: AddressSpace) -> Type {
        Type::Pointer {
            space,
            store: Box::new(Type::Scalar(c(WgslScalar::F32))),
        }
    }

    #[test]
    fn equality_distinguishes_every_field() {
        use VectorSize::{Four, Three, Two};
        let f32s = c(WgslScalar::F32);
        assert_eq!(vec_of(Three, f32s), vec_of(Three, f32s));
        assert_ne!(vec_of(Three, f32s), vec_of(Four, f32s));
        assert_ne!(vec_of(Three, f32s), vec_of(Three, c(WgslScalar::I32)));
        assert_ne!(vec_of(Three, AI), vec_of(Three, AF));
        let m = |columns, rows| Type::Matrix {
            columns,
            rows,
            scalar: f32s,
        };
        assert_eq!(m(Two, Three), m(Two, Three));
        assert_ne!(m(Two, Three), m(Three, Two));
        assert_ne!(m(Two, Three), m(Two, Four));
        assert_eq!(
            array_of(f32s, ArrayCount::Fixed(4)),
            array_of(f32s, ArrayCount::Fixed(4))
        );
        assert_ne!(
            array_of(f32s, ArrayCount::Fixed(4)),
            array_of(f32s, ArrayCount::Fixed(5))
        );
        assert_ne!(
            array_of(f32s, ArrayCount::Override(0)),
            array_of(f32s, ArrayCount::Override(1))
        );
        assert_eq!(
            array_of(f32s, ArrayCount::Override(1)),
            array_of(f32s, ArrayCount::Override(1))
        );
        assert_ne!(
            array_of(f32s, ArrayCount::Fixed(4)),
            array_of(f32s, ArrayCount::Runtime)
        );
        assert_eq!(Type::Struct(3), Type::Struct(3));
        assert_ne!(Type::Struct(3), Type::Struct(4));
        assert_eq!(Type::Atomic(WgslScalar::U32), Type::Atomic(WgslScalar::U32));
        assert_ne!(Type::Atomic(WgslScalar::U32), Type::Atomic(WgslScalar::I32));
        assert_eq!(ptr(AddressSpace::Function), ptr(AddressSpace::Function));
        assert_ne!(ptr(AddressSpace::Function), ptr(AddressSpace::Private));
        assert_ne!(
            ptr(AddressSpace::Storage(AccessMode::Read)),
            ptr(AddressSpace::Storage(AccessMode::ReadWrite))
        );
        let reference = Type::Reference {
            space: AddressSpace::Function,
            store: Box::new(Type::Scalar(f32s)),
        };
        assert_ne!(reference, ptr(AddressSpace::Function));
        assert_eq!(reference.clone(), reference);
    }

    #[test]
    fn binding_array_and_named_types_compare_by_fields() {
        let element = Box::new(Type::Named(NamedType::Sampler { comparison: false }));
        let sized = Type::BindingArray {
            element: element.clone(),
            count: Some(4),
        };
        let runtime = Type::BindingArray {
            element,
            count: None,
        };
        assert_ne!(sized, runtime);
        assert_eq!(sized.clone(), sized);

        let tex = |dim, arrayed, class| {
            Type::Named(NamedType::Texture {
                dim,
                arrayed,
                class,
            })
        };
        let sampled = TextureClass::Sampled {
            scalar: WgslScalar::F32,
            multisampled: false,
        };
        let classes = [
            sampled,
            TextureClass::Sampled {
                scalar: WgslScalar::U32,
                multisampled: true,
            },
            TextureClass::Depth {
                multisampled: false,
            },
            TextureClass::Depth { multisampled: true },
            TextureClass::Storage {
                format: TextureFormat::Rgba8Unorm,
                access: StorageTextureAccess::WriteOnly,
            },
            TextureClass::Storage {
                format: TextureFormat::Rgba8Unorm,
                access: StorageTextureAccess::ReadWrite,
            },
            TextureClass::External,
        ];
        for (i, a) in classes.iter().enumerate() {
            for (j, b) in classes.iter().enumerate() {
                assert_eq!(
                    tex(TextureDim::D2, false, *a) == tex(TextureDim::D2, false, *b),
                    i == j
                );
            }
        }
        assert_ne!(
            tex(TextureDim::D2, false, sampled),
            tex(TextureDim::D3, false, sampled)
        );
        assert_ne!(
            tex(TextureDim::D1, false, sampled),
            tex(TextureDim::Cube, false, sampled)
        );
        assert_ne!(
            tex(TextureDim::D2, false, sampled),
            tex(TextureDim::D2, true, sampled)
        );

        let named = [
            NamedType::Sampler { comparison: false },
            NamedType::Sampler { comparison: true },
            NamedType::AccelerationStructure {
                vertex_return: false,
            },
            NamedType::AccelerationStructure {
                vertex_return: true,
            },
            NamedType::RayQuery {
                vertex_return: false,
            },
            NamedType::RayQuery {
                vertex_return: true,
            },
            NamedType::RayDesc,
            NamedType::RayIntersection,
            NamedType::CooperativeMatrix {
                size: CooperativeMatrixSize::Size8x8,
                scalar: WgslScalar::F16,
            },
            NamedType::CooperativeMatrix {
                size: CooperativeMatrixSize::Size16x16,
                scalar: WgslScalar::F16,
            },
            NamedType::CooperativeMatrix {
                size: CooperativeMatrixSize::Size8x8,
                scalar: WgslScalar::F32,
            },
        ];
        for (i, a) in named.iter().enumerate() {
            for (j, b) in named.iter().enumerate() {
                assert_eq!(Type::Named(*a) == Type::Named(*b), i == j);
            }
        }
    }

    #[test]
    fn abstract_modf_frexp_results_concretize_and_convert() {
        use VectorSize::Two;
        let f32s = Scalar::Concrete(WgslScalar::F32);
        for make in [
            |size, scalar| Type::Named(NamedType::ModfResult { size, scalar }),
            |size, scalar| Type::Named(NamedType::FrexpResult { size, scalar }),
        ] {
            let abs = make(Some(Two), AF);
            let conc = make(Some(Two), f32s);
            assert_eq!(abs.leaf_scalar(), Some(AF));
            assert!(abs.is_abstract());
            assert!(!conc.is_abstract());
            assert_eq!(abs.concretize(), conc);
            assert!(abs.converts_to(&conc));
            assert!(!conc.converts_to(&abs));
            assert!(!abs.converts_to(&make(None, f32s)));
            assert_eq!(abs.combine(&conc), Some(conc.clone()));
            assert_eq!(abs.combine(&make(None, f32s)), None);
        }
        let modf = Type::Named(NamedType::ModfResult {
            size: None,
            scalar: AF,
        });
        let frexp = Type::Named(NamedType::FrexpResult {
            size: None,
            scalar: AF,
        });
        assert!(!modf.converts_to(&frexp));
        assert_eq!(modf.combine(&frexp), None);
    }

    #[test]
    fn concretize_resolves_abstract_leaves() {
        use VectorSize::{Three, Two};
        assert_eq!(AI.concretize(), c(WgslScalar::I32));
        assert_eq!(AF.concretize(), c(WgslScalar::F32));
        assert_eq!(c(WgslScalar::U32).concretize(), c(WgslScalar::U32));
        assert_eq!(
            vec_of(Three, AF).concretize(),
            vec_of(Three, c(WgslScalar::F32))
        );
        let m = Type::Matrix {
            columns: Two,
            rows: Three,
            scalar: AF,
        };
        assert_eq!(
            m.concretize(),
            Type::Matrix {
                columns: Two,
                rows: Three,
                scalar: c(WgslScalar::F32)
            }
        );
        assert_eq!(
            array_of(AI, ArrayCount::Fixed(2)).concretize(),
            array_of(c(WgslScalar::I32), ArrayCount::Fixed(2))
        );
        let concrete = vec_of(Two, c(WgslScalar::U32));
        assert_eq!(concrete.concretize(), concrete);
        assert_eq!(Type::Struct(1).concretize(), Type::Struct(1));
        assert!(vec_of(Two, AI).is_abstract());
        assert!(array_of(AF, ArrayCount::Runtime).is_abstract());
        assert!(!concrete.is_abstract());
        assert!(!Type::Struct(1).is_abstract());
        assert_eq!(array_of(AI, ArrayCount::Fixed(1)).leaf_scalar(), Some(AI));
        assert_eq!(Type::Atomic(WgslScalar::U32).leaf_scalar(), None);
    }

    #[test]
    fn concretization_candidates_follow_the_order() {
        assert_eq!(
            AI.concretization_candidates(),
            &[WgslScalar::I32, WgslScalar::U32, WgslScalar::F32]
        );
        assert_eq!(AF.concretization_candidates(), &[WgslScalar::F32]);
        assert!(c(WgslScalar::I32).concretization_candidates().is_empty());
    }

    #[test]
    fn scalar_conversions() {
        use WgslScalar::*;
        for to in [I16, U16, I32, U32, I64, U64, F16, F32, F64] {
            assert!(AI.converts_to(c(to)), "{to:?}");
        }
        assert!(AI.converts_to(AF));
        for to in [F16, F32, F64] {
            assert!(AF.converts_to(c(to)), "{to:?}");
        }
        assert!(!AF.converts_to(c(I32)));
        assert!(!AF.converts_to(AI));
        assert!(!AI.converts_to(c(Bool)));
        assert!(!AF.converts_to(c(Bool)));
        assert!(!c(Bool).converts_to(AI));
        assert!(!c(I32).converts_to(c(U32)));
        assert!(!c(F32).converts_to(c(F16)));
        assert!(!c(I32).converts_to(AI));
        assert!(c(I32).converts_to(c(I32)));
        assert!(AI.converts_to(AI));
    }

    #[test]
    fn scalar_combine() {
        use WgslScalar::*;
        assert_eq!(AI.combine(c(F32)), Some(c(F32)));
        assert_eq!(c(F32).combine(AI), Some(c(F32)));
        assert_eq!(AI.combine(AF), Some(AF));
        assert_eq!(AF.combine(c(F16)), Some(c(F16)));
        assert_eq!(AI.combine(c(U32)), Some(c(U32)));
        assert_eq!(AF.combine(c(I32)), None);
        assert_eq!(c(I32).combine(c(U32)), None);
        assert_eq!(c(Bool).combine(c(Bool)), Some(c(Bool)));
        assert_eq!(c(Bool).combine(AI), None);
        assert_eq!(AI.combine(AI), Some(AI));
    }

    #[test]
    fn type_conversions_keep_the_constructor() {
        use VectorSize::{Four, Three, Two};
        let f32s = c(WgslScalar::F32);
        assert!(vec_of(Three, AF).converts_to(&vec_of(Three, f32s)));
        assert!(!vec_of(Three, AF).converts_to(&vec_of(Four, f32s)));
        assert!(!Type::Scalar(AF).converts_to(&vec_of(Three, f32s)));
        assert!(!vec_of(Three, f32s).converts_to(&Type::Scalar(f32s)));
        let m = |scalar| Type::Matrix {
            columns: Two,
            rows: Three,
            scalar,
        };
        assert!(m(AF).converts_to(&m(f32s)));
        assert!(!m(AF).converts_to(&Type::Matrix {
            columns: Three,
            rows: Two,
            scalar: f32s
        }));
        assert!(
            array_of(AI, ArrayCount::Fixed(3)).converts_to(&array_of(f32s, ArrayCount::Fixed(3)))
        );
        assert!(
            !array_of(AI, ArrayCount::Fixed(3)).converts_to(&array_of(f32s, ArrayCount::Fixed(4)))
        );
        assert!(Type::Struct(1).converts_to(&Type::Struct(1)));
        assert!(!Type::Struct(1).converts_to(&Type::Struct(2)));
        assert!(Type::Atomic(WgslScalar::U32).converts_to(&Type::Atomic(WgslScalar::U32)));
        assert!(!Type::Scalar(AI).converts_to(&Type::Atomic(WgslScalar::U32)));
    }

    #[test]
    fn type_combine_follows_leaf_rules() {
        use VectorSize::{Three, Two};
        let f32s = c(WgslScalar::F32);
        assert_eq!(
            vec_of(Three, AI).combine(&vec_of(Three, f32s)),
            Some(vec_of(Three, f32s))
        );
        assert_eq!(vec_of(Three, AI).combine(&vec_of(Two, f32s)), None);
        assert_eq!(Type::Scalar(AI).combine(&vec_of(Three, AI)), None);
        let m = |scalar| Type::Matrix {
            columns: Two,
            rows: Two,
            scalar,
        };
        assert_eq!(m(AI).combine(&m(AF)), Some(m(AF)));
        assert_eq!(
            array_of(AI, ArrayCount::Fixed(2)).combine(&array_of(f32s, ArrayCount::Fixed(2))),
            Some(array_of(f32s, ArrayCount::Fixed(2)))
        );
        assert_eq!(
            array_of(AI, ArrayCount::Fixed(2)).combine(&array_of(f32s, ArrayCount::Fixed(3))),
            None
        );
        assert_eq!(
            Type::Struct(1).combine(&Type::Struct(1)),
            Some(Type::Struct(1))
        );
        assert_eq!(Type::Struct(1).combine(&Type::Struct(2)), None);
    }

    #[test]
    fn access_follows_the_address_space() {
        use AddressSpace::*;
        assert_eq!(access_of(Function), AccessMode::ReadWrite);
        assert_eq!(access_of(Private), AccessMode::ReadWrite);
        assert_eq!(access_of(Workgroup), AccessMode::ReadWrite);
        assert_eq!(access_of(TaskPayload), AccessMode::ReadWrite);
        assert_eq!(access_of(RayPayload), AccessMode::ReadWrite);
        assert_eq!(access_of(IncomingRayPayload), AccessMode::ReadWrite);
        assert_eq!(access_of(Uniform), AccessMode::Read);
        assert_eq!(access_of(Immediate), AccessMode::Read);
        assert_eq!(access_of(Storage(AccessMode::Read)), AccessMode::Read);
        assert_eq!(access_of(Storage(AccessMode::Write)), AccessMode::Write);
        assert_eq!(
            access_of(Storage(AccessMode::ReadWrite)),
            AccessMode::ReadWrite
        );
    }

    #[test]
    fn predeclared_spellings() {
        use VectorSize::{Four, Three, Two};
        assert_eq!(
            predeclared_type("vec3h"),
            Some(vec_of(Three, c(WgslScalar::F16)))
        );
        assert_eq!(
            predeclared_type("vec2i"),
            Some(vec_of(Two, c(WgslScalar::I32)))
        );
        assert_eq!(
            predeclared_type("vec4u"),
            Some(vec_of(Four, c(WgslScalar::U32)))
        );
        assert_eq!(
            predeclared_type("mat4x2f"),
            Some(Type::Matrix {
                columns: Four,
                rows: Two,
                scalar: c(WgslScalar::F32)
            })
        );
        assert_eq!(
            predeclared_type("f32"),
            Some(Type::Scalar(c(WgslScalar::F32)))
        );
        assert_eq!(
            predeclared_type("bool"),
            Some(Type::Scalar(c(WgslScalar::Bool)))
        );
        assert_eq!(
            predeclared_type("texture_depth_cube_array"),
            Some(Type::Named(NamedType::Texture {
                dim: TextureDim::Cube,
                arrayed: true,
                class: TextureClass::Depth {
                    multisampled: false
                }
            }))
        );
        assert_eq!(
            predeclared_type("texture_depth_multisampled_2d"),
            Some(Type::Named(NamedType::Texture {
                dim: TextureDim::D2,
                arrayed: false,
                class: TextureClass::Depth { multisampled: true }
            }))
        );
        assert_eq!(
            predeclared_type("texture_external"),
            Some(Type::Named(NamedType::Texture {
                dim: TextureDim::D2,
                arrayed: false,
                class: TextureClass::External
            }))
        );
        assert_eq!(
            predeclared_type("sampler_comparison"),
            Some(Type::Named(NamedType::Sampler { comparison: true }))
        );
        assert_eq!(
            predeclared_type("acceleration_structure"),
            Some(Type::Named(NamedType::AccelerationStructure {
                vertex_return: false
            }))
        );
        assert_eq!(
            predeclared_type("ray_query"),
            Some(Type::Named(NamedType::RayQuery {
                vertex_return: false
            }))
        );
        assert_eq!(
            predeclared_type("RayDesc"),
            Some(Type::Named(NamedType::RayDesc))
        );
        assert_eq!(
            predeclared_type("RayIntersection"),
            Some(Type::Named(NamedType::RayIntersection))
        );
        for bad in [
            "Vec3h",
            "vec5f",
            "vec3",
            "vec3fx",
            "vec3d",
            "mat2x2",
            "mat2y2f",
            "mat5x2f",
            "mat2x2i",
            "texture_2d",
            "array",
            "",
            "F32",
        ] {
            assert_eq!(predeclared_type(bad), None, "{bad:?}");
        }
    }

    #[test]
    fn generator_spellings() {
        use TextureDim::{Cube, D1, D2, D3};
        use VectorSize::{Four, Three, Two};
        assert_eq!(type_generator("vec2"), Some(TypeGenerator::Vector(Two)));
        assert_eq!(type_generator("vec4"), Some(TypeGenerator::Vector(Four)));
        assert_eq!(
            type_generator("mat3x2"),
            Some(TypeGenerator::Matrix {
                columns: Three,
                rows: Two
            })
        );
        assert_eq!(type_generator("array"), Some(TypeGenerator::Array));
        assert_eq!(type_generator("atomic"), Some(TypeGenerator::Atomic));
        assert_eq!(type_generator("ptr"), Some(TypeGenerator::Pointer));
        assert_eq!(
            type_generator("texture_cube_array"),
            Some(TypeGenerator::SampledTexture {
                dim: Cube,
                arrayed: true,
                multisampled: false
            })
        );
        assert_eq!(
            type_generator("texture_multisampled_2d"),
            Some(TypeGenerator::SampledTexture {
                dim: D2,
                arrayed: false,
                multisampled: true
            })
        );
        assert_eq!(
            type_generator("texture_storage_2d_array"),
            Some(TypeGenerator::StorageTexture {
                dim: D2,
                arrayed: true
            })
        );
        assert_eq!(
            type_generator("texture_storage_1d"),
            Some(TypeGenerator::StorageTexture {
                dim: D1,
                arrayed: false
            })
        );
        assert_eq!(
            type_generator("texture_3d"),
            Some(TypeGenerator::SampledTexture {
                dim: D3,
                arrayed: false,
                multisampled: false
            })
        );
        assert_eq!(
            type_generator("binding_array"),
            Some(TypeGenerator::BindingArray)
        );
        assert_eq!(
            type_generator("acceleration_structure"),
            Some(TypeGenerator::AccelerationStructure)
        );
        assert_eq!(type_generator("ray_query"), Some(TypeGenerator::RayQuery));
        assert_eq!(
            type_generator("coop_mat8x8"),
            Some(TypeGenerator::CooperativeMatrix(
                CooperativeMatrixSize::Size8x8
            ))
        );
        assert_eq!(
            type_generator("coop_mat16x16"),
            Some(TypeGenerator::CooperativeMatrix(
                CooperativeMatrixSize::Size16x16
            ))
        );
        for bad in ["f32", "vec5", "mat5x5", "Array", "sampler", ""] {
            assert_eq!(type_generator(bad), None, "{bad:?}");
        }
    }
}
