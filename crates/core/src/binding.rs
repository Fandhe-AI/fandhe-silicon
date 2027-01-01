//! 束縛の宣言・束縛の組・束縛の組の配置・パイプラインの配置の型。
//!
//! 3 段で受け渡す束縛の型を置く。値は純粋なデータで、背後実装の物を持たない。
//! device から組と 2 つの配置を作る操作の口は `BindingOps`。下位の API へ渡す口はこのモジュールに無い。
//! 宣言・組・配置を照らす純粋関数は、結果を返すだけで物を作らない。
//! 背後実装（下-1）だけが使う `__backend_new` は検査をせず、渡された値をそのまま写す。
//! 対応づけ: TASK-419（ポインタのみ）。

use core::num::{NonZeroU32, NonZeroU64};
use core::ops::{BitOr, BitOrAssign};

use crate::memory::BufferHandle;
use crate::sampler::SamplerHandle;
use crate::texture::{StorageTextureAccess, TextureView, TextureViewDimension};
use crate::texture_format::TextureFormat;

mod ops;
pub use ops::BindingOps;

mod visibility_check;
pub use visibility_check::{
    StageBindings, StageUse, check_visibility_capability, validate_stage_visibility,
    visibility_requirements,
};

mod capability_key;
pub use capability_key::{
    ARRAY_LAYOUT_BINDING, BINDING_CAPABILITY_KEYS, BUFFER_ADDRESS, BUFFER_LAYOUT_SCALAR,
    BUFFER_LAYOUT_UNIFORM_STANDARD, UNALIGNED_VECTOR_ACCESS,
};

mod array_layout;
pub use array_layout::{
    ArrayLayout, ArrayLayoutDeclaration, check_array_layout_matches, check_array_layout_range,
};

mod type_check;
pub use type_check::{
    check_acceleration_structure_capability, check_binding_type, check_external_texture_capability,
    check_external_texture_view, check_sampler_binding, check_sampling_pair,
    check_storage_texture_binding, check_texture_binding,
};

mod bind_group_check;
pub use bind_group_check::{
    BufferBindingLimits, ResolvedBufferBinding, STORAGE_BINDING_SIZE_ALIGNMENT,
    validate_bind_group_buffers, validate_bind_group_entries,
};

mod resource_check;
pub use resource_check::{BindGroupFacts, BoundTextureView, validate_bind_group_resources};

mod layout_limits_check;
pub use layout_limits_check::{
    BindingLayoutLimits, validate_bind_group_layout_limits, validate_pipeline_layout_limits,
};

mod dynamic_offset_check;
pub use dynamic_offset_check::validate_dynamic_offsets;

mod pipeline_layout_check;
pub use pipeline_layout_check::{
    validate_bind_group_compatibility, validate_bind_group_layout_bindings, validate_immediate_size,
};

// ---- 束縛の宣言 ----

/// 束縛の宣言 1 件。番号・可視性・種類・配列の要素の数を持つ。
///
/// 外の crate は構造体式で作れない。`new` か `array` で作る。欄は `pub` で、読むことも書き換えることもできる。
///
/// ```
/// use fandhe_silicon_core::binding::{
///     BindingDeclaration, BindingType, BufferBindingType, ShaderStageSet,
/// };
/// let d = BindingDeclaration::new(
///     0,
///     ShaderStageSet::COMPUTE,
///     BindingType::buffer(BufferBindingType::Uniform),
/// );
/// assert_eq!(d.binding, 0);
/// ```
///
/// 構造体式は拒まれる。
///
/// ```compile_fail,E0639
/// use fandhe_silicon_core::binding::{
///     BindingDeclaration, BindingType, BufferBindingType, ShaderStageSet,
/// };
/// let _ = BindingDeclaration {
///     binding: 0,
///     visibility: ShaderStageSet::COMPUTE,
///     ty: BindingType::buffer(BufferBindingType::Uniform),
/// };
/// ```
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub struct BindingDeclaration {
    /// 束縛の番号。
    pub binding: u32,
    /// この束縛が見える段の集合。
    pub visibility: ShaderStageSet,
    /// 束縛の種類。
    pub ty: BindingType,
    /// 配列の要素の数。`None` は配列でない。
    ///
    /// 整数はそのまま入れられない。
    ///
    /// ```compile_fail,E0308
    /// use fandhe_silicon_core::binding::{
    ///     BindingDeclaration, BindingType, BufferBindingType, ShaderStageSet,
    /// };
    /// let mut d = BindingDeclaration::new(
    ///     0,
    ///     ShaderStageSet::COMPUTE,
    ///     BindingType::buffer(BufferBindingType::Uniform),
    /// );
    /// d.count = Some(4);
    /// ```
    pub count: Option<NonZeroU32>,
}

impl BindingDeclaration {
    /// 番号・可視性・種類から、配列でない宣言を作る。検査はしない。
    pub fn new(binding: u32, visibility: ShaderStageSet, ty: BindingType) -> Self {
        Self {
            binding,
            visibility,
            ty,
            count: None,
        }
    }

    /// 番号・可視性・種類・要素の数から、配列の宣言を作る。検査はしない。
    ///
    /// ```
    /// use core::num::NonZeroU32;
    /// use fandhe_silicon_core::binding::{
    ///     BindingDeclaration, BindingType, BufferBindingType, ShaderStageSet,
    /// };
    /// let count = NonZeroU32::new(4).unwrap();
    /// let d = BindingDeclaration::array(
    ///     0,
    ///     ShaderStageSet::COMPUTE,
    ///     BindingType::buffer(BufferBindingType::Uniform),
    ///     count,
    /// );
    /// assert_eq!(d.count, Some(count));
    /// ```
    pub fn array(
        binding: u32,
        visibility: ShaderStageSet,
        ty: BindingType,
        count: NonZeroU32,
    ) -> Self {
        Self {
            binding,
            visibility,
            ty,
            count: Some(count),
        }
    }
}

/// 束縛の種類。変種は `Buffer`・`Sampler`・`Texture`・`StorageTexture`・`AccelerationStructure`・`ExternalTexture` の 6 種。
///
/// `_` の腕のない `match` は拒まれる。
///
/// ```compile_fail,E0004
/// use fandhe_silicon_core::binding::{BindingType, BufferBindingType};
/// let t = BindingType::buffer(BufferBindingType::Uniform);
/// match t {
///     BindingType::Buffer { .. } => (),
///     BindingType::Sampler { .. } => (),
///     BindingType::Texture { .. } => (),
///     BindingType::StorageTexture { .. } => (),
///     BindingType::AccelerationStructure { .. } => (),
///     BindingType::ExternalTexture { .. } => (),
/// }
/// ```
///
/// 変種の構造体式は拒まれる。組み立ての関数で作る。
///
/// ```compile_fail,E0639
/// use fandhe_silicon_core::binding::{BindingType, SamplerBindingType};
/// let _ = BindingType::Sampler { ty: SamplerBindingType::Filtering };
/// ```
///
/// ```
/// use fandhe_silicon_core::binding::{BindingType, BufferBindingType};
/// let t = BindingType::buffer(BufferBindingType::Uniform);
/// assert!(matches!(t, BindingType::Buffer { .. }));
/// ```
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub enum BindingType {
    /// バッファの束縛。
    #[non_exhaustive]
    Buffer {
        /// バッファの束縛の種類。
        ty: BufferBindingType,
        /// 束縛の組を設定するときに動的なオフセットを受けるなら `true`。
        has_dynamic_offset: bool,
        /// 束縛できる大きさの下限（バイト）。`None` なら宣言しない。束縛の組の項目を照らす関数が、解決した大きさと比べる。
        min_binding_size: Option<NonZeroU64>,
    },
    /// サンプラーの束縛。
    #[non_exhaustive]
    Sampler {
        /// サンプラーの束縛の種類。
        ty: SamplerBindingType,
    },
    /// 標本化するテクスチャの束縛。
    #[non_exhaustive]
    Texture {
        /// 標本の型。
        sample_type: TextureSampleType,
        /// view の次元。
        view_dimension: TextureViewDimension,
        /// マルチサンプルなら `true`。
        multisampled: bool,
    },
    /// storage テクスチャの束縛。
    #[non_exhaustive]
    StorageTexture {
        /// アクセスの種類。
        access: StorageTextureAccess,
        /// テクスチャの形式。
        format: TextureFormat,
        /// view の次元。
        view_dimension: TextureViewDimension,
    },
    /// 加速構造の束縛。
    #[non_exhaustive]
    AccelerationStructure {
        /// 頂点の返却を要するなら `true`。
        vertex_return: bool,
    },
    /// 外部テクスチャの束縛。
    #[non_exhaustive]
    ExternalTexture,
}

impl BindingType {
    /// 動的なオフセットを持たず、大きさの下限も宣言しないバッファの束縛の種類を作る。外の crate が `Buffer` を組み立てる口。
    pub const fn buffer(ty: BufferBindingType) -> Self {
        Self::Buffer {
            ty,
            has_dynamic_offset: false,
            min_binding_size: None,
        }
    }

    /// 動的なオフセットを持ち、大きさの下限を宣言しないバッファの束縛の種類を作る。検査はしない。
    pub const fn buffer_with_dynamic_offset(ty: BufferBindingType) -> Self {
        Self::Buffer {
            ty,
            has_dynamic_offset: true,
            min_binding_size: None,
        }
    }

    /// 束縛できる大きさの下限を宣言するバッファの束縛の種類を作る。検査はしない。
    ///
    /// 束縛の組の項目を照らす関数（[`validate_bind_group_buffers`] など）は、
    /// 解決した大きさが `min_binding_size` より小さい項目を拒む。
    ///
    /// ```
    /// use core::num::NonZeroU64;
    /// use fandhe_silicon_core::binding::{BindingType, BufferBindingType};
    /// let min = NonZeroU64::new(64).unwrap();
    /// let t = BindingType::buffer_with_min_binding_size(BufferBindingType::Uniform, false, min);
    /// assert!(matches!(t, BindingType::Buffer { min_binding_size, .. } if min_binding_size == Some(min)));
    /// ```
    pub const fn buffer_with_min_binding_size(
        ty: BufferBindingType,
        has_dynamic_offset: bool,
        min_binding_size: NonZeroU64,
    ) -> Self {
        Self::Buffer {
            ty,
            has_dynamic_offset,
            min_binding_size: Some(min_binding_size),
        }
    }

    /// サンプラーの束縛の種類を作る。検査はしない。
    pub const fn sampler(ty: SamplerBindingType) -> Self {
        Self::Sampler { ty }
    }

    /// テクスチャの束縛の種類を作る。検査はしない。
    pub const fn texture(
        sample_type: TextureSampleType,
        view_dimension: TextureViewDimension,
        multisampled: bool,
    ) -> Self {
        Self::Texture {
            sample_type,
            view_dimension,
            multisampled,
        }
    }

    /// storage テクスチャの束縛の種類を作る。検査はしない。
    pub const fn storage_texture(
        access: StorageTextureAccess,
        format: TextureFormat,
        view_dimension: TextureViewDimension,
    ) -> Self {
        Self::StorageTexture {
            access,
            format,
            view_dimension,
        }
    }

    /// 加速構造の束縛の種類を作る。検査はしない。
    pub const fn acceleration_structure(vertex_return: bool) -> Self {
        Self::AccelerationStructure { vertex_return }
    }

    /// 外部テクスチャの束縛の種類を作る。検査はしない。
    pub const fn external_texture() -> Self {
        Self::ExternalTexture
    }
}

/// バッファの束縛の種類。読み書きの別は `Storage` の中に置く。
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub enum BufferBindingType {
    /// uniform バッファ。
    Uniform,
    /// storage バッファ。
    Storage {
        /// 読み取り専用なら `true`。
        read_only: bool,
    },
}

/// サンプラーの束縛の種類。
///
/// ```compile_fail,E0004
/// use fandhe_silicon_core::binding::SamplerBindingType;
/// let t = SamplerBindingType::Filtering;
/// match t {
///     SamplerBindingType::Filtering => (),
///     SamplerBindingType::NonFiltering => (),
///     SamplerBindingType::Comparison => (),
/// }
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum SamplerBindingType {
    /// フィルタリングするサンプラー。
    Filtering,
    /// フィルタリングしないサンプラー。
    NonFiltering,
    /// 比較サンプラー。
    Comparison,
}

/// テクスチャの標本の型。
///
/// ```compile_fail,E0004
/// use fandhe_silicon_core::binding::TextureSampleType;
/// let t = TextureSampleType::Depth;
/// match t {
///     TextureSampleType::Float { .. } => (),
///     TextureSampleType::Depth => (),
///     TextureSampleType::Sint => (),
///     TextureSampleType::Uint => (),
/// }
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum TextureSampleType {
    /// 浮動小数。
    Float {
        /// フィルタ可なら `true`。
        filterable: bool,
    },
    /// 深度。
    Depth,
    /// 符号つき整数。
    Sint,
    /// 符号なし整数。
    Uint,
}

/// 可視性（段の集合）。内部のビットは非公開で、ビット列から値は作れない。
///
/// ```
/// use fandhe_silicon_core::binding::ShaderStageSet;
/// assert!((ShaderStageSet::VERTEX | ShaderStageSet::FRAGMENT).contains(ShaderStageSet::VERTEX));
/// ```
///
/// ```compile_fail,E0423
/// use fandhe_silicon_core::binding::ShaderStageSet;
/// let _ = ShaderStageSet(1);
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct ShaderStageSet(u32);

impl ShaderStageSet {
    /// どの段も含まない。
    pub const NONE: Self = Self(0);
    /// 頂点段。
    pub const VERTEX: Self = Self(1 << 0);
    /// フラグメント段。
    pub const FRAGMENT: Self = Self(1 << 1);
    /// compute 段。
    pub const COMPUTE: Self = Self(1 << 2);
    /// task 段。
    pub const TASK: Self = Self(1 << 3);
    /// mesh 段。
    pub const MESH: Self = Self(1 << 4);
    /// レイ生成段。
    pub const RAY_GENERATION: Self = Self(1 << 5);
    /// any-hit 段。
    pub const ANY_HIT: Self = Self(1 << 6);
    /// closest-hit 段。
    pub const CLOSEST_HIT: Self = Self(1 << 7);
    /// miss 段。
    pub const MISS: Self = Self(1 << 8);
    /// 頂点段とフラグメント段の和。
    pub const VERTEX_FRAGMENT: Self = Self(Self::VERTEX.0 | Self::FRAGMENT.0);

    /// どの段も含まない値を返す。`NONE` と等しい。
    pub const fn empty() -> Self {
        Self::NONE
    }

    /// 段のビットの値を返す。
    ///
    /// ```
    /// use fandhe_silicon_core::binding::ShaderStageSet;
    /// assert_eq!(ShaderStageSet::MISS.bits(), 1 << 8);
    /// assert_eq!(ShaderStageSet::VERTEX_FRAGMENT.bits(), 0b11);
    /// ```
    pub const fn bits(self) -> u32 {
        self.0
    }

    /// どの段も含まないとき `true`。
    pub const fn is_empty(self) -> bool {
        self.0 == 0
    }

    /// `other` の段をすべて含むとき `true`。
    pub const fn contains(self, other: Self) -> bool {
        self.0 & other.0 == other.0
    }
}

impl BitOr for ShaderStageSet {
    type Output = Self;

    /// 2 つの集合の和を返す。
    fn bitor(self, rhs: Self) -> Self {
        Self(self.0 | rhs.0)
    }
}

impl BitOrAssign for ShaderStageSet {
    /// 段を足す。
    fn bitor_assign(&mut self, rhs: Self) {
        self.0 |= rhs.0;
    }
}

// ---- 束縛の組の配置 ----

/// 束縛の組の配置の旗の集合。内部のビットは非公開で、ビット列から値は作れない。
///
/// ```
/// use fandhe_silicon_core::binding::BindGroupLayoutFlags;
/// let f = BindGroupLayoutFlags::NONE | BindGroupLayoutFlags::NON_UNIFORM_INDEXING;
/// assert!(f.contains(BindGroupLayoutFlags::NON_UNIFORM_INDEXING));
/// ```
///
/// ```compile_fail,E0423
/// use fandhe_silicon_core::binding::BindGroupLayoutFlags;
/// let _ = BindGroupLayoutFlags(1);
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct BindGroupLayoutFlags(u32);

impl BindGroupLayoutFlags {
    /// どの旗も含まない。
    pub const NONE: Self = Self(0);
    /// 配列の添字が非一様であることの指定。配置の中の配列の宣言すべてに掛かる。
    pub const NON_UNIFORM_INDEXING: Self = Self(1 << 0);

    /// どの旗も含まないとき `true`。
    pub const fn is_empty(self) -> bool {
        self.0 == 0
    }

    /// `other` の旗をすべて含むとき `true`。
    pub const fn contains(self, other: Self) -> bool {
        self.0 & other.0 == other.0
    }
}

impl BitOr for BindGroupLayoutFlags {
    type Output = Self;

    /// 2 つの集合の和を返す。
    fn bitor(self, rhs: Self) -> Self {
        Self(self.0 | rhs.0)
    }
}

impl BitOrAssign for BindGroupLayoutFlags {
    /// 旗を足す。
    fn bitor_assign(&mut self, rhs: Self) {
        self.0 |= rhs.0;
    }
}

/// 束縛の組の配置を作る操作に渡す記述子。宣言の並びを借りる。
///
/// ```
/// use fandhe_silicon_core::binding::BindGroupLayoutDescriptor;
/// let d = BindGroupLayoutDescriptor::new(&[]);
/// assert!(d.entries.is_empty());
/// ```
///
/// ```compile_fail,E0639
/// use fandhe_silicon_core::binding::{BindGroupLayoutDescriptor, BindGroupLayoutFlags};
/// let _ = BindGroupLayoutDescriptor {
///     label: None,
///     entries: &[],
///     flags: BindGroupLayoutFlags::NONE,
/// };
/// ```
#[derive(Debug, Clone)]
#[non_exhaustive]
pub struct BindGroupLayoutDescriptor<'a> {
    /// 作る配置の名前。`None` は名前なし。配置の値は名前を持たない。
    pub label: Option<&'a str>,
    /// 宣言の並び。
    pub entries: &'a [BindingDeclaration],
    /// 配置の旗。
    pub flags: BindGroupLayoutFlags,
}

impl<'a> BindGroupLayoutDescriptor<'a> {
    /// 宣言の並びから、名前が無く旗が `NONE` の記述子を作る。
    pub fn new(entries: &'a [BindingDeclaration]) -> Self {
        Self {
            label: None,
            entries,
            flags: BindGroupLayoutFlags::NONE,
        }
    }

    /// 旗を `flags` に置き換えた記述子を返す。宣言の並びは変えない。検査はしない。
    ///
    /// ```
    /// use fandhe_silicon_core::binding::{BindGroupLayoutDescriptor, BindGroupLayoutFlags};
    /// let d = BindGroupLayoutDescriptor::new(&[])
    ///     .with_flags(BindGroupLayoutFlags::NON_UNIFORM_INDEXING);
    /// assert_eq!(d.flags, BindGroupLayoutFlags::NON_UNIFORM_INDEXING);
    /// ```
    #[must_use]
    pub fn with_flags(self, flags: BindGroupLayoutFlags) -> Self {
        Self { flags, ..self }
    }
}

/// 束縛の組の配置。device の識別子・宣言の並び・旗だけを持つ純粋なデータ。
///
/// 欄は非公開で、構造体式は拒まれる。
///
/// ```compile_fail,E0451
/// use fandhe_silicon_core::binding::{BindGroupLayout, BindGroupLayoutFlags};
/// let _ = BindGroupLayout {
///     device_id: 0,
///     entries: Vec::new(),
///     flags: BindGroupLayoutFlags::NONE,
/// };
/// ```
#[derive(Debug, Clone, PartialEq)]
pub struct BindGroupLayout {
    device_id: u64,
    entries: Vec<BindingDeclaration>,
    flags: BindGroupLayoutFlags,
}

impl BindGroupLayout {
    /// 宣言の並びを返す。`__backend_new` に渡された値をそのまま返す。背後実装を呼ばず、失敗しない。
    pub fn entries(&self) -> &[BindingDeclaration] {
        &self.entries
    }

    /// 配置の旗を返す。`__backend_new` に渡された値をそのまま返す。背後実装を呼ばず、失敗しない。
    pub fn flags(&self) -> BindGroupLayoutFlags {
        self.flags
    }

    /// 背後実装が配置を作る。記述子の宣言と旗を写す。検査はしない。
    ///
    /// 背後実装（下-1）だけが使う口。safe で誰でも値を作れるため、
    /// 背後実装はこの値を自分の記録で照らしてから下位の API に渡すこと。
    #[doc(hidden)]
    pub fn __backend_new(device_id: u64, desc: &BindGroupLayoutDescriptor<'_>) -> Self {
        Self {
            device_id,
            entries: desc.entries.to_vec(),
            flags: desc.flags,
        }
    }

    /// 背後実装が device の識別子を読む。
    #[doc(hidden)]
    pub fn __backend_device_id(&self) -> u64 {
        self.device_id
    }
}

// ---- パイプラインの配置 ----

/// パイプラインの配置を作る操作に渡す記述子。添字がグループ番号で、`None` は空き。
///
/// ```
/// use fandhe_silicon_core::binding::PipelineLayoutDescriptor;
/// let d = PipelineLayoutDescriptor::new(&[], 0);
/// assert_eq!(d.immediate_size, 0);
/// ```
///
/// ```compile_fail,E0639
/// use fandhe_silicon_core::binding::PipelineLayoutDescriptor;
/// let _ = PipelineLayoutDescriptor {
///     label: None,
///     bind_group_layouts: &[],
///     immediate_size: 0,
/// };
/// ```
#[derive(Debug, Clone)]
#[non_exhaustive]
pub struct PipelineLayoutDescriptor<'a> {
    /// 作る配置の名前。`None` は名前なし。配置の値は名前を持たない。
    pub label: Option<&'a str>,
    /// グループ番号ごとの束縛の組の配置。`None` は空き。
    pub bind_group_layouts: &'a [Option<&'a BindGroupLayout>],
    /// immediate データの大きさ（バイト）。
    pub immediate_size: u32,
}

impl<'a> PipelineLayoutDescriptor<'a> {
    /// 配置の並びと immediate データの大きさから、名前の無い記述子を作る。
    pub fn new(bind_group_layouts: &'a [Option<&'a BindGroupLayout>], immediate_size: u32) -> Self {
        Self {
            label: None,
            bind_group_layouts,
            immediate_size,
        }
    }
}

/// パイプラインの配置。束縛の組の配置の写しと `immediate_size` を持つ純粋なデータ。寿命の引数を持たない。
///
/// 欄は非公開で、構造体式は拒まれる。
///
/// ```compile_fail,E0451
/// use fandhe_silicon_core::binding::PipelineLayout;
/// let _ = PipelineLayout { device_id: 0, bind_group_layouts: Vec::new(), immediate_size: 0 };
/// ```
#[derive(Debug, Clone, PartialEq)]
pub struct PipelineLayout {
    device_id: u64,
    bind_group_layouts: Vec<Option<BindGroupLayout>>,
    immediate_size: u32,
}

impl PipelineLayout {
    /// グループ番号ごとの束縛の組の配置を返す。`None` は空き。渡された値をそのまま返す。
    pub fn bind_group_layouts(&self) -> &[Option<BindGroupLayout>] {
        &self.bind_group_layouts
    }

    /// immediate データの大きさ（バイト）を返す。渡された値をそのまま返す。
    pub fn immediate_size(&self) -> u32 {
        self.immediate_size
    }

    /// 背後実装が配置を作る。各配置を複製して写す。検査はしない。
    ///
    /// 背後実装（下-1）だけが使う口。safe で誰でも値を作れるため、
    /// 背後実装はこの値を自分の記録で照らしてから下位の API に渡すこと。
    #[doc(hidden)]
    pub fn __backend_new(device_id: u64, desc: &PipelineLayoutDescriptor<'_>) -> Self {
        Self {
            device_id,
            bind_group_layouts: desc.bind_group_layouts.iter().map(|l| l.cloned()).collect(),
            immediate_size: desc.immediate_size,
        }
    }

    /// 背後実装が device の識別子を読む。
    #[doc(hidden)]
    pub fn __backend_device_id(&self) -> u64 {
        self.device_id
    }
}

// ---- 束縛の組 ----

/// 束縛の資源。変種は単体のバッファ・サンプラー・テクスチャの view。どれも借用で持つ。
///
/// 束縛の組を使う間は、サンプラーを手放せない。
///
/// ```compile_fail,E0505
/// use fandhe_silicon_core::binding::*;
/// use fandhe_silicon_core::sampler::SamplerHandle;
/// let layout = BindGroupLayout::__backend_new(7, &BindGroupLayoutDescriptor::new(&[]));
/// let sampler = SamplerHandle::__backend_new(0, 1, 7);
/// let entries = [BindGroupEntry::new(0, BindingResource::Sampler(&sampler))];
/// let group = BindGroup::__backend_new(7, &layout, &entries);
/// drop(sampler);
/// assert_eq!(group.entries().len(), 1);
/// ```
///
/// ```
/// use fandhe_silicon_core::binding::*;
/// use fandhe_silicon_core::sampler::SamplerHandle;
/// let layout = BindGroupLayout::__backend_new(7, &BindGroupLayoutDescriptor::new(&[]));
/// let sampler = SamplerHandle::__backend_new(0, 1, 7);
/// let entries = [BindGroupEntry::new(0, BindingResource::Sampler(&sampler))];
/// let group = BindGroup::__backend_new(7, &layout, &entries);
/// assert_eq!(group.entries().len(), 1);
/// drop(sampler);
/// ```
///
/// テクスチャの view も同じ。
///
/// ```compile_fail,E0505
/// use fandhe_silicon_core::binding::*;
/// use fandhe_silicon_core::texture::*;
/// use fandhe_silicon_core::texture_format::TextureFormat;
/// # let size = TextureExtent { width: 8, height: 8, depth_or_array_layers: 1 };
/// # let desc = TextureDescriptor::new(
/// #     TextureDimension::D2, size, TextureFormat::Rgba8Unorm, TextureUsage::TEXTURE_BINDING);
/// let texture = TextureHandle::__backend_new(0, 1, 7, &desc);
/// let layout = BindGroupLayout::__backend_new(7, &BindGroupLayoutDescriptor::new(&[]));
/// let view = TextureView::__backend_new(&texture, 0, 2, 7);
/// let entries = [BindGroupEntry::new(0, BindingResource::TextureView(&view))];
/// let group = BindGroup::__backend_new(7, &layout, &entries);
/// drop(view);
/// assert_eq!(group.entries().len(), 1);
/// ```
///
/// ```
/// use fandhe_silicon_core::binding::*;
/// use fandhe_silicon_core::texture::*;
/// use fandhe_silicon_core::texture_format::TextureFormat;
/// # let size = TextureExtent { width: 8, height: 8, depth_or_array_layers: 1 };
/// # let desc = TextureDescriptor::new(
/// #     TextureDimension::D2, size, TextureFormat::Rgba8Unorm, TextureUsage::TEXTURE_BINDING);
/// let texture = TextureHandle::__backend_new(0, 1, 7, &desc);
/// let layout = BindGroupLayout::__backend_new(7, &BindGroupLayoutDescriptor::new(&[]));
/// let view = TextureView::__backend_new(&texture, 0, 2, 7);
/// let entries = [BindGroupEntry::new(0, BindingResource::TextureView(&view))];
/// let group = BindGroup::__backend_new(7, &layout, &entries);
/// assert_eq!(group.entries().len(), 1);
/// drop(view);
/// ```
#[derive(Debug, Clone)]
#[non_exhaustive]
pub enum BindingResource<'a> {
    /// 単体のバッファの束縛。
    Buffer(BufferBinding<'a>),
    /// 単体のサンプラーの束縛。
    Sampler(&'a SamplerHandle),
    /// 単体のテクスチャの view の束縛。
    TextureView(&'a TextureView<'a>),
}

/// バッファの束縛。`size` が `None` なら `offset` から末尾まで。大きさ 0 は型で表せない。
///
/// ```
/// use core::num::NonZeroU64;
/// use fandhe_silicon_core::binding::BufferBinding;
/// use fandhe_silicon_core::memory::{BufferHandle, BufferUsage};
/// let h = BufferHandle::__backend_new(0, 1, 7, 64, BufferUsage::STORAGE);
/// let b = BufferBinding::new(&h, 0, NonZeroU64::new(4));
/// assert_eq!(b.offset, 0);
/// ```
///
/// ```compile_fail,E0639
/// use fandhe_silicon_core::binding::BufferBinding;
/// use fandhe_silicon_core::memory::{BufferHandle, BufferUsage};
/// let h = BufferHandle::__backend_new(0, 1, 7, 64, BufferUsage::STORAGE);
/// let _ = BufferBinding { buffer: &h, offset: 0, size: None };
/// ```
#[derive(Debug, Clone)]
#[non_exhaustive]
pub struct BufferBinding<'a> {
    /// 束縛するバッファ。
    pub buffer: &'a BufferHandle,
    /// 束縛の開始位置（バイト）。
    pub offset: u64,
    /// 束縛する大きさ（バイト）。`None` は `offset` から末尾まで。
    pub size: Option<NonZeroU64>,
}

impl<'a> BufferBinding<'a> {
    /// バッファ・開始位置・大きさから束縛を作る。検査はしない。
    pub fn new(buffer: &'a BufferHandle, offset: u64, size: Option<NonZeroU64>) -> Self {
        Self {
            buffer,
            offset,
            size,
        }
    }
}

/// 束縛の組の項目 1 件。番号と資源を持つ。
///
/// ```
/// use fandhe_silicon_core::binding::{BindGroupEntry, BindingResource, BufferBinding};
/// use fandhe_silicon_core::memory::{BufferHandle, BufferUsage};
/// let h = BufferHandle::__backend_new(0, 1, 7, 64, BufferUsage::STORAGE);
/// let e = BindGroupEntry::new(0, BindingResource::Buffer(BufferBinding::new(&h, 0, None)));
/// assert_eq!(e.binding, 0);
/// ```
///
/// ```compile_fail,E0639
/// use fandhe_silicon_core::binding::{BindGroupEntry, BindingResource, BufferBinding};
/// use fandhe_silicon_core::memory::{BufferHandle, BufferUsage};
/// let h = BufferHandle::__backend_new(0, 1, 7, 64, BufferUsage::STORAGE);
/// let _ = BindGroupEntry {
///     binding: 0,
///     resource: BindingResource::Buffer(BufferBinding::new(&h, 0, None)),
/// };
/// ```
#[derive(Debug, Clone)]
#[non_exhaustive]
pub struct BindGroupEntry<'a> {
    /// 束縛の番号。
    pub binding: u32,
    /// 束縛する資源。
    pub resource: BindingResource<'a>,
}

impl<'a> BindGroupEntry<'a> {
    /// 番号と資源から項目を作る。検査はしない。
    pub fn new(binding: u32, resource: BindingResource<'a>) -> Self {
        Self { binding, resource }
    }
}

/// 束縛の組を作る操作に渡す記述子。名前・配置・項目の並びを借りる。
///
/// 名前・配置・項目の並び・資源は同じ寿命 `'a` で借りる。この記述子から作った組を使う間は、
/// 名前と項目の並びも生きている必要がある（例は `BindingOps`）。
///
/// ```
/// use fandhe_silicon_core::binding::*;
/// let layout = BindGroupLayout::__backend_new(7, &BindGroupLayoutDescriptor::new(&[]));
/// let d = BindGroupDescriptor::new(&layout, &[]);
/// assert!(d.label.is_none());
/// ```
///
/// 構造体式は拒まれる。
///
/// ```compile_fail,E0639
/// use fandhe_silicon_core::binding::*;
/// let layout = BindGroupLayout::__backend_new(7, &BindGroupLayoutDescriptor::new(&[]));
/// let _ = BindGroupDescriptor {
///     label: None,
///     layout: &layout,
///     entries: &[],
/// };
/// ```
#[derive(Debug, Clone)]
#[non_exhaustive]
pub struct BindGroupDescriptor<'a> {
    /// 作る組の名前。`None` は名前なし。組の値は名前を持たないが、寿命 `'a` は組と同じ。
    pub label: Option<&'a str>,
    /// 組の配置。
    pub layout: &'a BindGroupLayout,
    /// 項目の並び。
    pub entries: &'a [BindGroupEntry<'a>],
}

impl<'a> BindGroupDescriptor<'a> {
    /// 配置と項目の並びから、名前の無い記述子を作る。検査はしない。
    pub fn new(layout: &'a BindGroupLayout, entries: &'a [BindGroupEntry<'a>]) -> Self {
        Self {
            label: None,
            layout,
            entries,
        }
    }
}

/// 束縛の組。配置と資源を借用する値で、`Clone`・`Copy` を持たない。
///
/// 欄は非公開で、構造体式は拒まれる。
///
/// ```compile_fail,E0451
/// use fandhe_silicon_core::binding::{BindGroup, BindGroupLayout};
/// fn f(layout: &BindGroupLayout) {
///     let _ = BindGroup { device_id: 0, layout, entries: Vec::new() };
/// }
/// ```
///
/// 複製は拒まれる。
///
/// ```compile_fail,E0599
/// use fandhe_silicon_core::binding::BindGroup;
/// fn f(g: BindGroup<'_>) {
///     let _ = g.clone();
/// }
/// ```
///
/// 組が生きている間は資源を値で手放せない。
///
/// ```compile_fail,E0505
/// use fandhe_silicon_core::binding::*;
/// use fandhe_silicon_core::memory::{BufferHandle, BufferUsage};
/// let layout = BindGroupLayout::__backend_new(7, &BindGroupLayoutDescriptor::new(&[]));
/// let h = BufferHandle::__backend_new(0, 1, 7, 64, BufferUsage::STORAGE);
/// let entries = [BindGroupEntry::new(0, BindingResource::Buffer(BufferBinding::new(&h, 0, None)))];
/// let group = BindGroup::__backend_new(7, &layout, &entries);
/// drop(h);
/// let _ = group.entries();
/// ```
///
/// 陽性対照: 組を使い終えてから手放す書き方は通る。
///
/// ```
/// use fandhe_silicon_core::binding::*;
/// use fandhe_silicon_core::memory::{BufferHandle, BufferUsage};
/// let layout = BindGroupLayout::__backend_new(7, &BindGroupLayoutDescriptor::new(&[]));
/// let h = BufferHandle::__backend_new(0, 1, 7, 64, BufferUsage::STORAGE);
/// let entries = [BindGroupEntry::new(0, BindingResource::Buffer(BufferBinding::new(&h, 0, None)))];
/// let group = BindGroup::__backend_new(7, &layout, &entries);
/// let _ = group.entries();
/// drop(group);
/// drop(h);
/// ```
///
/// 組が生きている間は配置も手放せない。
///
/// ```compile_fail,E0597
/// use fandhe_silicon_core::binding::*;
/// let group;
/// {
///     let layout = BindGroupLayout::__backend_new(7, &BindGroupLayoutDescriptor::new(&[]));
///     group = BindGroup::__backend_new(7, &layout, &[]);
/// }
/// let _ = group.entries();
/// ```
#[derive(Debug)]
pub struct BindGroup<'a> {
    device_id: u64,
    layout: &'a BindGroupLayout,
    entries: Vec<BindGroupEntry<'a>>,
}

impl<'a> BindGroup<'a> {
    /// 借用している配置を返す。渡された参照をそのまま返す。
    pub fn layout(&self) -> &'a BindGroupLayout {
        self.layout
    }

    /// 項目の並びを返す。渡された値をそのまま返す。
    pub fn entries(&self) -> &[BindGroupEntry<'a>] {
        &self.entries
    }

    /// 背後実装が束縛の組を作る。`entries` を写し、呼び手の slice は借用し続けない。検査はしない。
    ///
    /// 背後実装（下-1）だけが使う口。safe で誰でも値を作れるため、
    /// 背後実装はこの値を自分の記録で照らしてから下位の API に渡すこと。
    #[doc(hidden)]
    pub fn __backend_new(
        device_id: u64,
        layout: &'a BindGroupLayout,
        entries: &[BindGroupEntry<'a>],
    ) -> Self {
        Self {
            device_id,
            layout,
            entries: entries.to_vec(),
        }
    }

    /// 背後実装が device の識別子を読む。
    #[doc(hidden)]
    pub fn __backend_device_id(&self) -> u64 {
        self.device_id
    }
}
