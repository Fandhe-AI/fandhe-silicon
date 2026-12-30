//! 加速構造のフラグ・更新の方式・索引の形式の値の型（TASK-2085）。

use core::ops::{BitOr, BitOrAssign};

/// 加速構造のフラグの集合。
///
/// `|` で組み合わせ、`contains` で調べる。
///
/// ```
/// use fandhe_silicon_core::ray_tracing::AccelerationStructureFlags as F;
/// let flags = F::ALLOW_UPDATE | F::ALLOW_COMPACTION;
/// assert!(flags.contains(F::ALLOW_UPDATE));
/// assert!(!F::ALLOW_UPDATE.contains(flags));
/// ```
///
/// 中の値からは作れない。
///
/// ```compile_fail,E0423
/// use fandhe_silicon_core::ray_tracing::AccelerationStructureFlags;
/// let _ = AccelerationStructureFlags(1);
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct AccelerationStructureFlags(u32);

impl AccelerationStructureFlags {
    /// 更新を許すフラグ。
    pub const ALLOW_UPDATE: Self = Self(1 << 0);
    /// 圧縮を許すフラグ。
    pub const ALLOW_COMPACTION: Self = Self(1 << 1);
    /// 走査の速さを優先するフラグ。
    pub const PREFER_FAST_TRACE: Self = Self(1 << 2);
    /// 構築の速さを優先するフラグ。
    pub const PREFER_FAST_BUILD: Self = Self(1 << 3);
    /// メモリの少なさを優先するフラグ。
    pub const LOW_MEMORY: Self = Self(1 << 4);
    /// 変換の行列を使うフラグ。
    pub const USE_TRANSFORM: Self = Self(1 << 5);
    /// レイが当たった位置の頂点の取り出しを許すフラグ。
    pub const ALLOW_RAY_HIT_VERTEX_RETURN: Self = Self(1 << 6);

    /// どのフラグも含まない値。
    pub const fn empty() -> Self {
        Self(0)
    }

    /// どのフラグも含まないとき `true`。
    pub const fn is_empty(self) -> bool {
        self.0 == 0
    }

    /// `other` のフラグをすべて含むとき `true`。
    pub const fn contains(self, other: Self) -> bool {
        self.0 & other.0 == other.0
    }
}

impl BitOr for AccelerationStructureFlags {
    type Output = Self;

    /// 2 つの値の和集合を返す。
    fn bitor(self, rhs: Self) -> Self {
        Self(self.0 | rhs.0)
    }
}

impl BitOrAssign for AccelerationStructureFlags {
    /// フラグを足す。
    fn bitor_assign(&mut self, rhs: Self) {
        self.0 |= rhs.0;
    }
}

/// 加速構造のジオメトリのフラグの集合。
///
/// `|` で組み合わせ、`contains` で調べる。
///
/// ```
/// use fandhe_silicon_core::ray_tracing::AccelerationStructureGeometryFlags as F;
/// let flags = F::OPAQUE | F::NO_DUPLICATE_ANY_HIT_INVOCATION;
/// assert!(flags.contains(F::OPAQUE));
/// assert!(!F::OPAQUE.contains(flags));
/// ```
///
/// 中の値からは作れない。
///
/// ```compile_fail,E0423
/// use fandhe_silicon_core::ray_tracing::AccelerationStructureGeometryFlags;
/// let _ = AccelerationStructureGeometryFlags(1);
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct AccelerationStructureGeometryFlags(u32);

impl AccelerationStructureGeometryFlags {
    /// 不透明なジオメトリを表すフラグ。
    pub const OPAQUE: Self = Self(1 << 0);
    /// any-hit の重複した呼び出しをしないフラグ。
    pub const NO_DUPLICATE_ANY_HIT_INVOCATION: Self = Self(1 << 1);

    /// どのフラグも含まない値。
    pub const fn empty() -> Self {
        Self(0)
    }

    /// どのフラグも含まないとき `true`。
    pub const fn is_empty(self) -> bool {
        self.0 == 0
    }

    /// `other` のフラグをすべて含むとき `true`。
    pub const fn contains(self, other: Self) -> bool {
        self.0 & other.0 == other.0
    }
}

impl BitOr for AccelerationStructureGeometryFlags {
    type Output = Self;

    /// 2 つの値の和集合を返す。
    fn bitor(self, rhs: Self) -> Self {
        Self(self.0 | rhs.0)
    }
}

impl BitOrAssign for AccelerationStructureGeometryFlags {
    /// フラグを足す。
    fn bitor_assign(&mut self, rhs: Self) {
        self.0 |= rhs.0;
    }
}

/// 加速構造の更新の方式。
///
/// 外の crate の `match` には `_` の腕が要る。
///
/// ```compile_fail,E0004
/// use fandhe_silicon_core::ray_tracing::AccelerationStructureUpdateMode as F;
/// fn name(f: F) -> &'static str {
///     match f {
///         F::Build => "build",
///         F::PreferUpdate => "preferupdate",
///     }
/// }
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum AccelerationStructureUpdateMode {
    /// 構築する。
    Build,
    /// 更新を優先する。
    PreferUpdate,
}

/// 加速構造の入力の索引の形式。
///
/// 外の crate の `match` には `_` の腕が要る。
///
/// ```compile_fail,E0004
/// use fandhe_silicon_core::ray_tracing::AccelerationStructureIndexFormat as F;
/// fn name(f: F) -> &'static str {
///     match f {
///         F::Uint16 => "uint16",
///         F::Uint32 => "uint32",
///     }
/// }
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum AccelerationStructureIndexFormat {
    /// 16 bit の符号なし整数。
    Uint16,
    /// 32 bit の符号なし整数。
    Uint32,
}

impl AccelerationStructureIndexFormat {
    /// 索引 1 個のバイト長。
    ///
    /// ```
    /// use fandhe_silicon_core::ray_tracing::AccelerationStructureIndexFormat as F;
    /// assert_eq!(F::Uint16.byte_size(), 2);
    /// ```
    #[must_use]
    pub const fn byte_size(self) -> u64 {
        match self {
            Self::Uint16 => 2,
            Self::Uint32 => 4,
        }
    }
}
