//! 上の層の下-2 の窓口（`lib.rs` から `pub use` される）。
//!
//! 下-2 の `Exec` を 1 つ持つ。作る関数は `UpperDevice` にある。

use fandhe_silicon_exec::{Exec, OptIn};

/// 下-2 の `Exec` を 1 つ持つ窓口。既定の opt-in は作るときに決まり、変える関数は無い。
///
/// f32 の非正規化数の判定は値ごとに保持されるので、1 つ作って使い回す。
///
/// ```
/// use fandhe_silicon_core::device::Device;
/// use fandhe_silicon_upper::UpperDevice;
///
/// fn probe(dev: &dyn Device) {
///     let _ = UpperDevice::new(dev).exec().default_opt_in();
/// }
/// ```
pub struct UpperExec<'d> {
    inner: Exec<'d>,
}

impl<'d> UpperExec<'d> {
    /// `inner` を所有で包む。
    pub(crate) fn from_exec(inner: Exec<'d>) -> Self {
        Self { inner }
    }

    /// 作るときに決めた既定の opt-in を返す。
    pub fn default_opt_in(&self) -> OptIn {
        self.inner.default_opt_in()
    }
}
