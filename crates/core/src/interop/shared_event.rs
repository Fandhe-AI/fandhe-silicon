//! 共有イベントを export・import するためのハンドル（TASK-2129 のポインタ）。
//!
//! 中身は型を消して持ち、同じ型を指定した取り出しにだけ渡す。`Clone`・`Copy` を実装せず、
//! 取り込みの操作が値を消費する。取り出さずに drop すると中身も drop する。
//! `__backend_new` は safe なので誰でも呼べる。この crate は中身の型も値も検査しない。

use super::PhysicalGpuId;
use std::any::Any;
use std::fmt;

/// export した共有イベントのハンドル。
///
/// `Debug` は中身を出さない。
///
/// 複製する書き方は、`clone` が存在しないためコンパイルできない。
///
/// ```compile_fail,E0599
/// use fandhe_silicon_core::interop::ExternalSharedEventHandle;
///
/// let handle = ExternalSharedEventHandle::__backend_new(0_u32, None);
/// let _copy = handle.clone();
/// ```
pub struct ExternalSharedEventHandle {
    payload: Box<dyn Any + Send + Sync>,
    source_gpu: Option<PhysicalGpuId>,
}

impl ExternalSharedEventHandle {
    /// 背後実装がハンドルを作る。中身の所有はハンドルに移る。中身は検査しない。
    #[doc(hidden)]
    pub fn __backend_new<T: Any + Send + Sync>(
        payload: T,
        source_gpu: Option<PhysicalGpuId>,
    ) -> Self {
        Self {
            payload: Box::new(payload),
            source_gpu,
        }
    }

    /// export 元の物理 GPU の識別子を読む。値を持たなければ `None`。
    #[doc(hidden)]
    pub fn __backend_source_gpu(&self) -> Option<&PhysicalGpuId> {
        self.source_gpu.as_ref()
    }

    /// ハンドルを消費して中身を取り出す。`T` が作った時の型と違えば `None` を返し、中身は drop する。
    #[doc(hidden)]
    pub fn __backend_into_payload<T: Any + Send + Sync>(self) -> Option<T> {
        // `Box<dyn Any + Send + Sync>` のまま `downcast` し、合わなければ戻り値の箱ごと捨てる。
        self.payload.downcast::<T>().ok().map(|payload| *payload)
    }
}

impl fmt::Debug for ExternalSharedEventHandle {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ExternalSharedEventHandle")
            .field("source_gpu", &self.source_gpu)
            .finish_non_exhaustive()
    }
}
