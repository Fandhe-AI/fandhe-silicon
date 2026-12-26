//! 常駐の集合のハンドルと、常駐の優先度の値（TASK-1826・TASK-1824 のポインタ）。
//!
//! `MemoryOps` の常駐の操作が受け渡す型だけを置く。資源を常駐させる処理はここに無い。

use crate::error::ContractError;

/// 常駐の集合のハンドル。
///
/// 作るのは背後実装だけで、`Clone`・`Copy` を持たない。中身の番号は公開しない。
///
/// 欄は非公開なので、外から組み立てられない。
///
/// ```compile_fail,E0451
/// use fandhe_silicon_core::memory::ResidencySetHandle;
/// let _ = ResidencySetHandle { generation: 5, id: 3, device_id: 1 };
/// ```
///
/// `clone` は呼べない。
///
/// ```compile_fail,E0599
/// use fandhe_silicon_core::memory::ResidencySetHandle;
/// let set = ResidencySetHandle::__backend_new(5, 3, 1);
/// let _ = set.clone();
/// ```
///
/// 解放に渡した集合は、もう使えない。
///
/// ```compile_fail,E0382
/// use fandhe_silicon_core::memory::{MemoryOps, ResidencySetHandle};
///
/// fn f(ops: &dyn MemoryOps, set: ResidencySetHandle) {
///     ops.release_residency_set(set);
///     let _ = ops.residency_set_commit(&set);
/// }
/// ```
#[derive(Debug)]
pub struct ResidencySetHandle {
    generation: u64,
    id: u64,
    device_id: u64,
}

impl ResidencySetHandle {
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

    /// 背後実装向けの読み出しの口（所属する device の識別子）。
    #[doc(hidden)]
    pub fn __backend_device_id(&self) -> u64 {
        self.device_id
    }
}

/// 資源の常駐の優先度。0.0 以上 1.0 以下の有限の値だけを持つ。
///
/// 欄は非公開で、値は `new` の検査を通ったものだけになる。
///
/// ```compile_fail,E0423
/// use fandhe_silicon_core::memory::ResidencyPriority;
/// let _ = ResidencyPriority(2.0);
/// ```
#[derive(Clone, Copy, Debug, PartialEq, PartialOrd)]
pub struct ResidencyPriority(f32);

impl ResidencyPriority {
    /// `value` を優先度にする。0.0 より小さい値・1.0 より大きい値・NaN・無限大は `InvalidArgument`。
    pub fn new(value: f32) -> Result<Self, ContractError> {
        if (0.0..=1.0).contains(&value) {
            Ok(Self(value))
        } else {
            Err(ContractError::InvalidArgument(
                "residency priority must be between 0.0 and 1.0".into(),
            ))
        }
    }

    /// 作ったときの値。
    pub fn value(self) -> f32 {
        self.0
    }
}
