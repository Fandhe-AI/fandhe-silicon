//! 上の層のバッファの包み（`lib.rs` から `pub use` される）。
//!
//! 契約の `BufferHandle`（`fandhe-silicon-core`）を値で持つ。
//! ここで契約の操作を呼ぶのは `destroy` だけ。作成は `UpperDevice::create_buffer`。

use fandhe_silicon_core::memory::BufferHandle;

use crate::device::UpperDevice;

/// 契約の `BufferHandle` を所有で包む値。
///
/// 複製できない。`Drop` を実装しないので、落としても契約の操作は呼ばれない。
///
/// ```compile_fail,E0599
/// use fandhe_silicon_core::memory::BufferHandle;
/// use fandhe_silicon_upper::Buffer;
///
/// fn probe(h: BufferHandle) {
///     let b = Buffer::from_handle(h);
///     let _c = b.clone();
/// }
/// ```
///
/// 取り出しは `into_handle` で 1 回だけ。
///
/// ```compile_fail,E0382
/// use fandhe_silicon_core::memory::BufferHandle;
/// use fandhe_silicon_upper::Buffer;
///
/// fn probe(h: BufferHandle) {
///     let b = Buffer::from_handle(h);
///     let _a = b.into_handle();
///     let _b = b.into_handle();
/// }
/// ```
///
/// 包んだ handle は借りて読め、取り出して返せる。
///
/// ```no_run
/// use fandhe_silicon_core::memory::BufferHandle;
/// use fandhe_silicon_upper::Buffer;
///
/// fn probe(h: BufferHandle) -> BufferHandle {
///     let mut b = Buffer::from_handle(h);
///     let _ = b.handle().size();
///     let _ = b.handle_mut();
///     b.into_handle()
/// }
/// ```
#[derive(Debug)]
pub struct Buffer {
    handle: BufferHandle,
}

impl Buffer {
    /// handle を包む。値を移すだけで、契約の操作は呼ばず、失敗しない。
    pub fn from_handle(handle: BufferHandle) -> Self {
        Self { handle }
    }

    /// 包んだ handle を借りる。
    pub fn handle(&self) -> &BufferHandle {
        &self.handle
    }

    /// 包んだ handle を可変で借りる。
    pub fn handle_mut(&mut self) -> &mut BufferHandle {
        &mut self.handle
    }

    /// 包んだ handle を取り出す。自身を消費するので 1 回だけ呼べる。
    pub fn into_handle(self) -> BufferHandle {
        self.handle
    }

    /// 契約の `destroy` に、包んだ handle を値のまま渡す。自身を消費するので 1 回だけ呼べる。
    ///
    /// ```compile_fail,E0382
    /// use fandhe_silicon_upper::{Buffer, UpperDevice};
    ///
    /// fn probe(d: &UpperDevice<'_>, b: Buffer) {
    ///     b.destroy(d);
    ///     b.destroy(d);
    /// }
    /// ```
    ///
    /// 束縛の組が生きている間は破棄できない。
    ///
    /// ```compile_fail,E0505
    /// use fandhe_silicon_upper::{BindGroup, BindGroupEntry, Buffer, UpperDevice};
    ///
    /// fn probe(d: &UpperDevice<'_>, buffer: Buffer) {
    ///     let group = BindGroup::new(&[BindGroupEntry { slot: 0, buffer: &buffer, offset: 0 }], &[]);
    ///     buffer.destroy(d);
    ///     drop(group);
    /// }
    /// ```
    ///
    /// 束縛の組を落とした後は破棄できる。
    ///
    /// ```no_run
    /// use fandhe_silicon_core::error::ContractError;
    /// use fandhe_silicon_core::memory::BufferUsage;
    /// use fandhe_silicon_upper::{BindGroup, BindGroupEntry, UpperDevice};
    ///
    /// fn probe(d: &UpperDevice<'_>) -> Result<(), ContractError> {
    ///     let buffer = d.create_buffer(64, BufferUsage::STORAGE)?;
    ///     let group = BindGroup::new(&[BindGroupEntry { slot: 0, buffer: &buffer, offset: 0 }], &[]);
    ///     drop(group);
    ///     buffer.destroy(d);
    ///     Ok(())
    /// }
    /// ```
    pub fn destroy(self, device: &UpperDevice<'_>) {
        device.device.memory().destroy(self.handle)
    }
}
