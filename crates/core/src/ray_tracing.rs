//! 加速構造の型（TASK-684・TASK-2085）。
//!
//! feature の条件なしで公開される。背後実装の API は呼ばず、BLAS を指す不透明な handle、
//! 加速構造の入力の頂点の形式の値の型、TLAS の値とそのインスタンスの型、
//! BLAS の圧縮の準備の状態の型と、加速構造のフラグ・ジオメトリのフラグ・更新の方式・
//! 索引の形式の値の型と、BLAS と TLAS の作成の記述の型と検査、BLAS の構築の記述の型と検査、
//! TLAS のインスタンスの検査を置く。

use core::ops::Range;

use crate::error::ContractError;

mod build;
mod compaction;
mod create;
mod flags;

pub use build::{
    BlasAabbGeometry, BlasBuildEntry, BlasGeometries, BlasIndexBuffer, BlasTransformBuffer,
    BlasTriangleGeometry, CreatedBlas, check_blas_builds,
};
pub use compaction::BlasCompaction;
pub use create::{
    BlasAabbSize, BlasCountLimits, BlasGeometrySizes, BlasIndexSize, BlasTriangleSize,
    CreateBlasDescriptor, CreateTlasDescriptor, check_create_blas, check_create_tlas,
    check_update_allowed, check_vertex_return_capability,
};
pub use flags::{
    AccelerationStructureFlags, AccelerationStructureGeometryFlags,
    AccelerationStructureIndexFormat, AccelerationStructureUpdateMode,
};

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

/// TLAS の槽に置くインスタンス。
///
/// BLAS の識別（世代・識別子・device の識別子）の写しと、公開の欄を持つ。BLAS は所有しない。
///
/// ```
/// use fandhe_silicon_core::ray_tracing::{BlasHandle, TlasInstance};
/// let blas = BlasHandle::__backend_new(5, 3, 1);
/// let transform = [1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0];
/// let mut instance = TlasInstance::new(&blas, transform, 7, 0xff);
/// drop(blas);
/// assert_eq!(instance.__backend_blas_id(), 3);
/// instance.set_blas(&BlasHandle::__backend_new(6, 4, 1));
/// assert_eq!(instance.__backend_blas_id(), 4);
/// assert_eq!((instance.transform, instance.custom_data, instance.mask), (transform, 7, 0xff));
/// ```
///
/// 構造体式は拒まれる。
///
/// ```compile_fail,E0451
/// use fandhe_silicon_core::ray_tracing::TlasInstance;
/// let _ = TlasInstance {
///     blas_generation: 5,
///     blas_id: 3,
///     blas_device_id: 1,
///     transform: [0.0; 12],
///     custom_data: 0,
///     mask: 0,
/// };
/// ```
#[derive(Debug, Clone, PartialEq)]
pub struct TlasInstance {
    blas_generation: u64,
    blas_id: u64,
    blas_device_id: u64,
    /// 行優先の 3×4 の変換行列。
    pub transform: [f32; 12],
    /// 利用者の値。
    pub custom_data: u32,
    /// インスタンスのマスク。
    pub mask: u8,
}

impl TlasInstance {
    /// `blas` の識別を写し、残りの欄を引数の値にしたインスタンスを作る。
    ///
    /// 値は検査しない。照らすのは [`check_tlas_instances`]。
    #[must_use]
    pub fn new(blas: &BlasHandle, transform: [f32; 12], custom_data: u32, mask: u8) -> Self {
        Self {
            blas_generation: blas.generation,
            blas_id: blas.id,
            blas_device_id: blas.device_id,
            transform,
            custom_data,
            mask,
        }
    }

    /// 指す BLAS を `blas` の識別に差し替える。ほかの欄は変えない。
    pub fn set_blas(&mut self, blas: &BlasHandle) {
        self.blas_generation = blas.generation;
        self.blas_id = blas.id;
        self.blas_device_id = blas.device_id;
    }

    /// 背後実装向けの読み出しの口（BLAS の世代）。
    #[doc(hidden)]
    pub fn __backend_blas_generation(&self) -> u64 {
        self.blas_generation
    }

    /// 背後実装向けの読み出しの口（BLAS の識別子）。
    #[doc(hidden)]
    pub fn __backend_blas_id(&self) -> u64 {
        self.blas_id
    }

    /// 背後実装向けの読み出しの口（BLAS の device の識別子）。
    #[doc(hidden)]
    pub fn __backend_blas_device_id(&self) -> u64 {
        self.blas_device_id
    }
}

/// カスタムデータの上限（この値は含まない）。
const CUSTOM_DATA_END: u32 = 1 << 24;

const ERR_CUSTOM_DATA: &str = "TLAS instance custom data must fit in 24 bits";
const ERR_TRANSFORM_NOT_FINITE: &str = "TLAS instance transform must be finite";
const ERR_VERTEX_RETURN_BLAS: &str =
    "TLAS with vertex return requires every BLAS to be created with vertex return";

/// TLAS の構築の前に、インスタンスの並びを照らす。
///
/// - `flags` は TLAS の作成のフラグ、`instances` は [`Tlas::get`] の並び。空の槽は飛ばす。
/// - `blas_flags` はインスタンスが指す BLAS の作成のフラグを返す。`flags` の中身に関わらず引く。
/// - 1 件でも外れたら全体を断る。外れが複数あるとき、どれを返すかは約束しない。
/// - `mask` は照らさない。
///
/// ```
/// use fandhe_silicon_core::ray_tracing::{
///     AccelerationStructureFlags as F, BlasHandle, TlasInstance, check_tlas_instances,
/// };
/// let blas = BlasHandle::__backend_new(5, 3, 1);
/// let instances = [None, Some(TlasInstance::new(&blas, [0.0; 12], 0, 0xff))];
/// assert!(check_tlas_instances(F::empty(), &instances, |_| Ok(F::empty())).is_ok());
/// let wanted = F::ALLOW_RAY_HIT_VERTEX_RETURN;
/// assert!(check_tlas_instances(wanted, &instances, |_| Ok(F::empty())).is_err());
/// ```
///
/// # Errors
///
/// - `blas_flags` の `Err` はそのまま返す。
/// - 次のときは `ContractError::InvalidArgument`:
///   `custom_data` が 24 ビットに収まらない、`transform` に有限でない値がある、
///   `flags` が `ALLOW_RAY_HIT_VERTEX_RETURN` を含み、指す BLAS のフラグが含まない。
pub fn check_tlas_instances<F>(
    flags: AccelerationStructureFlags,
    instances: &[Option<TlasInstance>],
    mut blas_flags: F,
) -> Result<(), ContractError>
where
    F: FnMut(&TlasInstance) -> Result<AccelerationStructureFlags, ContractError>,
{
    let vertex_return = flags.contains(AccelerationStructureFlags::ALLOW_RAY_HIT_VERTEX_RETURN);
    for instance in instances.iter().flatten() {
        if instance.custom_data >= CUSTOM_DATA_END {
            return Err(create::invalid(ERR_CUSTOM_DATA));
        }
        if !instance.transform.iter().all(|value| value.is_finite()) {
            return Err(create::invalid(ERR_TRANSFORM_NOT_FINITE));
        }
        let built = blas_flags(instance)?;
        if vertex_return && !built.contains(AccelerationStructureFlags::ALLOW_RAY_HIT_VERTEX_RETURN)
        {
            return Err(create::invalid(ERR_VERTEX_RETURN_BLAS));
        }
    }
    Ok(())
}

/// TLAS を表す値。識別とインスタンスの槽を持つ。
///
/// 欄は非公開で、`Clone`・`Copy` を実装しない。槽の中身は照らさない。
///
/// ```
/// use fandhe_silicon_core::ray_tracing::{BlasHandle, Tlas, TlasInstance};
/// let mut tlas = Tlas::__backend_new(5, 3, 1, 2)?;
/// let blas = BlasHandle::__backend_new(8, 7, 1);
/// if let Some(slot) = tlas.get_mut_single(0) {
///     *slot = Some(TlasInstance::new(&blas, [0.0; 12], 0, 0xff));
/// }
/// assert_eq!(tlas.get().len(), 2);
/// assert_eq!(tlas.lowest_unmodified(), 1);
/// # Ok::<(), fandhe_silicon_core::error::ContractError>(())
/// ```
///
/// 構造体式は拒まれる。
///
/// ```compile_fail,E0451
/// use fandhe_silicon_core::ray_tracing::Tlas;
/// let _ = Tlas {
///     generation: 5,
///     id: 3,
///     device_id: 1,
///     slots: Vec::new(),
///     lowest_unmodified: 0,
/// };
/// ```
///
/// `clone` は呼べない。
///
/// ```compile_fail,E0599
/// use fandhe_silicon_core::ray_tracing::Tlas;
/// let tlas = Tlas::__backend_new(5, 3, 1, 2)?;
/// let _ = tlas.clone();
/// # Ok::<(), fandhe_silicon_core::error::ContractError>(())
/// ```
///
/// 値で受ける関数に渡した後は使えない。
///
/// ```compile_fail,E0382
/// use fandhe_silicon_core::ray_tracing::Tlas;
/// fn consume(_: Tlas) {}
/// let tlas = Tlas::__backend_new(5, 3, 1, 2)?;
/// consume(tlas);
/// consume(tlas);
/// # Ok::<(), fandhe_silicon_core::error::ContractError>(())
/// ```
#[derive(Debug)]
pub struct Tlas {
    generation: u64,
    id: u64,
    device_id: u64,
    slots: Vec<Option<TlasInstance>>,
    lowest_unmodified: u32,
}

impl Tlas {
    /// 背後実装向けの組み立ての口。空の槽を `max_instances` 個持つ値を作る。
    ///
    /// `max_instances` の上限は呼ぶ側が先に照らす。識別の値は検査しない。
    ///
    /// # Errors
    ///
    /// 槽を確保できなければ `ContractError::AllocationFailed`。
    #[doc(hidden)]
    pub fn __backend_new(
        generation: u64,
        id: u64,
        device_id: u64,
        max_instances: u32,
    ) -> Result<Self, ContractError> {
        let slots = empty_slots(usize::try_from(max_instances).unwrap_or(usize::MAX))?;
        Ok(Self {
            generation,
            id,
            device_id,
            slots,
            lowest_unmodified: 0,
        })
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

    /// 全部の槽を返す。
    #[must_use]
    pub fn get(&self) -> &[Option<TlasInstance>] {
        &self.slots
    }

    /// `range` の槽を書き換えられる形で返す。
    ///
    /// 返すときは [`Self::lowest_unmodified`] を `range.end` 以上にする（空の範囲も同じ）。
    /// 向きが逆の範囲と、槽の数を超える範囲は `None` で、何も変えない。
    pub fn get_mut_slice(&mut self, range: Range<usize>) -> Option<&mut [Option<TlasInstance>]> {
        let end = u32::try_from(range.end).ok()?;
        let part = self.slots.get_mut(range)?;
        self.lowest_unmodified = self.lowest_unmodified.max(end);
        Some(part)
    }

    /// 位置 `index` の槽を書き換えられる形で返す。
    ///
    /// 返すときは [`Self::lowest_unmodified`] を `index + 1` 以上にする。
    /// 槽の数以上の位置は `None` で、何も変えない。
    pub fn get_mut_single(&mut self, index: usize) -> Option<&mut Option<TlasInstance>> {
        let end = u32::try_from(index).ok()?.checked_add(1)?;
        let slot = self.slots.get_mut(index)?;
        self.lowest_unmodified = self.lowest_unmodified.max(end);
        Some(slot)
    }

    /// 書き換えの口で返した槽の終わりの最大値。最初は 0 で、下がらない。
    #[must_use]
    pub fn lowest_unmodified(&self) -> u32 {
        self.lowest_unmodified
    }
}

/// 空の槽を `count` 個並べる。確保の失敗は `AllocationFailed`。
fn empty_slots(count: usize) -> Result<Vec<Option<TlasInstance>>, ContractError> {
    let mut slots = Vec::new();
    slots
        .try_reserve_exact(count)
        .map_err(|_| ContractError::AllocationFailed {
            requested_bytes: slot_bytes(count),
        })?;
    slots.resize_with(count, || None);
    Ok(slots)
}

/// 槽 `count` 個のバイト数。`u64` に入らなければ `u64::MAX`。
fn slot_bytes(count: usize) -> u64 {
    u64::try_from(count)
        .ok()
        .zip(u64::try_from(size_of::<Option<TlasInstance>>()).ok())
        .and_then(|(count, size)| count.checked_mul(size))
        .unwrap_or(u64::MAX)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slots_that_cannot_be_reserved_are_an_error() {
        assert!(matches!(
            empty_slots(usize::MAX),
            Err(ContractError::AllocationFailed { .. })
        ));
    }
}
