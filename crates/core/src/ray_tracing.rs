//! 加速構造の型（TASK-684）。
//!
//! feature の条件なしで公開される。背後実装の API は呼ばず、BLAS を指す不透明な handle と、
//! 加速構造の入力の頂点の形式の値の型を置く。

/// BLAS を指す不透明な handle。
///
/// 欄は非公開で、`Clone`・`Copy` を実装しない。`__backend_*` は背後実装だけが使う口。
/// `__backend_new` は safe で、値を検査しない。
///
/// ```
/// use fandhe_silicon_core::ray_tracing::BlasHandle;
/// let h = BlasHandle::__backend_new(5, 3, 1);
/// assert_eq!(h.__backend_generation(), 5);
/// assert_eq!(h.__backend_id(), 3);
/// assert_eq!(h.__backend_device_id(), 1);
/// ```
///
/// 構造体式は拒まれる。
///
/// ```compile_fail,E0451
/// use fandhe_silicon_core::ray_tracing::BlasHandle;
/// let _ = BlasHandle { generation: 5, id: 3, device_id: 1 };
/// ```
///
/// `clone` は呼べない。
///
/// ```compile_fail,E0599
/// use fandhe_silicon_core::ray_tracing::BlasHandle;
/// let h = BlasHandle::__backend_new(5, 3, 1);
/// let _ = h.clone();
/// ```
///
/// 値で受ける関数に渡した後は使えない。
///
/// ```compile_fail,E0382
/// use fandhe_silicon_core::ray_tracing::BlasHandle;
/// fn consume(_: BlasHandle) {}
/// let h = BlasHandle::__backend_new(5, 3, 1);
/// consume(h);
/// consume(h);
/// ```
#[derive(Debug)]
pub struct BlasHandle {
    generation: u64,
    id: u64,
    device_id: u64,
}

impl BlasHandle {
    /// 背後実装向けの組み立ての口。検査はしない。
    #[doc(hidden)]
    pub fn __backend_new(generation: u64, id: u64, device_id: u64) -> Self {
        Self {
            generation,
            id,
            device_id,
        }
    }

    /// 背後実装向けの読み出しの口（世代）。
    #[doc(hidden)]
    pub fn __backend_generation(&self) -> u64 {
        self.generation
    }

    /// 背後実装向けの読み出しの口（識別子）。
    #[doc(hidden)]
    pub fn __backend_id(&self) -> u64 {
        self.id
    }

    /// 背後実装向けの読み出しの口（device の識別子）。
    #[doc(hidden)]
    pub fn __backend_device_id(&self) -> u64 {
        self.device_id
    }
}

/// 加速構造の入力の頂点の形式。
///
/// 外の crate の `match` には `_` の腕が要る。
///
/// ```compile_fail,E0004
/// use fandhe_silicon_core::ray_tracing::AccelerationStructureVertexFormat as F;
/// fn name(f: F) -> &'static str {
///     match f {
///         F::Float32x3 => "float32x3",
///         F::Float32x2 => "float32x2",
///         F::Float16x2 => "float16x2",
///         F::Float16x4 => "float16x4",
///         F::Snorm16x2 => "snorm16x2",
///         F::Snorm16x4 => "snorm16x4",
///     }
/// }
/// ```
///
/// ```
/// use fandhe_silicon_core::ray_tracing::AccelerationStructureVertexFormat as F;
/// fn name(f: F) -> &'static str {
///     match f {
///         F::Float32x3 => "float32x3",
///         _ => "other",
///     }
/// }
/// assert_eq!(name(F::Float32x3), "float32x3");
/// assert_eq!(name(F::Snorm16x4), "other");
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum AccelerationStructureVertexFormat {
    /// 32 bit の浮動小数点数 3 成分。
    Float32x3,
    /// 32 bit の浮動小数点数 2 成分。
    Float32x2,
    /// 16 bit の浮動小数点数 2 成分。
    Float16x2,
    /// 16 bit の浮動小数点数 4 成分。
    Float16x4,
    /// 16 bit の符号付き正規化整数 2 成分。
    Snorm16x2,
    /// 16 bit の符号付き正規化整数 4 成分。
    Snorm16x4,
}

impl AccelerationStructureVertexFormat {
    /// 1 頂点のバイト長。
    ///
    /// ```
    /// use fandhe_silicon_core::ray_tracing::AccelerationStructureVertexFormat as F;
    /// assert_eq!(F::Float32x3.byte_size(), 12);
    /// ```
    #[must_use]
    pub const fn byte_size(self) -> u64 {
        match self {
            Self::Float32x3 => 12,
            Self::Float32x2 | Self::Float16x4 | Self::Snorm16x4 => 8,
            Self::Float16x2 | Self::Snorm16x2 => 4,
        }
    }

    /// 1 成分のバイト長。
    ///
    /// ```
    /// use fandhe_silicon_core::ray_tracing::AccelerationStructureVertexFormat as F;
    /// assert_eq!(F::Snorm16x2.component_byte_size(), 2);
    /// ```
    #[must_use]
    pub const fn component_byte_size(self) -> u64 {
        match self {
            Self::Float32x3 | Self::Float32x2 => 4,
            Self::Float16x2 | Self::Float16x4 | Self::Snorm16x2 | Self::Snorm16x4 => 2,
        }
    }

    /// 拡張の形式かを返す。`Float32x3` だけが `false`。
    ///
    /// ```
    /// use fandhe_silicon_core::ray_tracing::AccelerationStructureVertexFormat as F;
    /// assert!(F::Float16x2.is_extended());
    /// ```
    #[must_use]
    pub const fn is_extended(self) -> bool {
        match self {
            Self::Float32x3 => false,
            Self::Float32x2
            | Self::Float16x2
            | Self::Float16x4
            | Self::Snorm16x2
            | Self::Snorm16x4 => true,
        }
    }
}
