//! 上の層のバッファの包み（`lib.rs` から `pub use` される）。
//!
//! 契約の `BufferHandle`（`fandhe-silicon-core`）を値で持つ。
//! 読み戻し（`read_async`・`read_blocking`）・対応付けと解除（`map_write_async`・`unmap`）・
//! 書き込み用のビュー（`mapped_range_mut`）・`destroy` は、契約の操作を値のまま呼ぶ。
//! 作成は `UpperDevice::create_buffer`。

use fandhe_silicon_core::error::ContractError;
use fandhe_silicon_core::memory::{BufferHandle, MapMode, MappedRangeMut};

use crate::device::UpperDevice;

/// 契約の `BufferHandle` を所有で包む値。
///
/// 複製できない。`Drop` を実装しないので、落としても契約の操作は呼ばれず、確保した物は返らない。`destroy` を呼ぶと返る。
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
///
/// `native-blocking-wait` を有効にしないビルドには `read_blocking` が無い。
///
#[cfg_attr(not(feature = "native-blocking-wait"), doc = "```compile_fail,E0599")]
#[cfg_attr(feature = "native-blocking-wait", doc = "```")]
#[doc = "use fandhe_silicon_upper::{Buffer, UpperDevice};"]
#[doc = ""]
#[doc = "fn probe(d: &UpperDevice<'_>, b: &Buffer) {"]
#[doc = "    let _ = b.read_blocking(d, 0, 4);"]
#[doc = "}"]
#[doc = "```"]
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
    /// 確保した device と違う device を渡すと何も起きず、確保した物は確保した device の破棄まで残る。
    /// 値は消費するので、この値から返し直すことはできない。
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

    /// 契約の `download_async` を 1 回呼び、コールバックをそのまま渡す。
    ///
    /// 結果は契約が渡した値のまま。上の層はコールバックを保持しない。
    /// この版はコールバックに `Send` を求める（wasm32 では求めない）。
    ///
    /// ```
    /// use std::sync::Arc;
    /// use std::sync::atomic::{AtomicBool, Ordering};
    /// use fandhe_silicon_core::error::ContractError;
    /// use fandhe_silicon_upper::{Buffer, UpperDevice};
    ///
    /// fn probe(d: &UpperDevice<'_>, b: &Buffer) {
    ///     let done = Arc::new(AtomicBool::new(false));
    ///     let flag = Arc::clone(&done);
    ///     b.read_async(
    ///         d,
    ///         0,
    ///         4,
    ///         Box::new(move |_: Result<Vec<u8>, ContractError>| {
    ///             flag.store(true, Ordering::SeqCst);
    ///         }),
    ///     );
    ///     let _ = done.load(Ordering::SeqCst);
    /// }
    /// ```
    ///
    /// `Send` でない値を捕まえたコールバックは渡せない。
    ///
    /// ```compile_fail,E0277
    /// use std::rc::Rc;
    /// use fandhe_silicon_core::error::ContractError;
    /// use fandhe_silicon_upper::{Buffer, UpperDevice};
    ///
    /// fn probe(d: &UpperDevice<'_>, b: &Buffer) {
    ///     let local = Rc::new(0u8);
    ///     b.read_async(
    ///         d,
    ///         0,
    ///         4,
    ///         Box::new(move |_: Result<Vec<u8>, ContractError>| {
    ///             let _ = &local;
    ///         }),
    ///     );
    /// }
    /// ```
    #[cfg(not(target_arch = "wasm32"))]
    pub fn read_async(
        &self,
        device: &UpperDevice<'_>,
        offset: u64,
        len: u64,
        callback: Box<dyn FnOnce(Result<Vec<u8>, ContractError>) + Send>,
    ) {
        device
            .device
            .memory()
            .download_async(&self.handle, offset, len, callback)
    }

    /// 契約の `download_async` を 1 回呼び、コールバックをそのまま渡す。
    ///
    /// 結果は契約が渡した値のまま。上の層はコールバックを保持しない。
    /// この版はコールバックに `Send` を求めない。
    #[cfg(target_arch = "wasm32")]
    pub fn read_async(
        &self,
        device: &UpperDevice<'_>,
        offset: u64,
        len: u64,
        callback: Box<dyn FnOnce(Result<Vec<u8>, ContractError>)>,
    ) {
        device
            .device
            .memory()
            .download_async(&self.handle, offset, len, callback)
    }

    /// 契約の `download_blocking` を 1 回呼び、結果を値のまま返す。
    /// feature `native-blocking-wait` のビルドにだけある。
    ///
    /// # Errors
    ///
    /// 契約の `download_blocking` が返した値。
    #[cfg(feature = "native-blocking-wait")]
    pub fn read_blocking(
        &self,
        device: &UpperDevice<'_>,
        offset: u64,
        len: u64,
    ) -> Result<Vec<u8>, ContractError> {
        device
            .device
            .memory()
            .download_blocking(&self.handle, offset, len)
    }

    /// 契約の `map_async` を `MapMode::Write` で 1 回呼び、コールバックをそのまま渡す。
    ///
    /// 結果は契約が渡した値のまま。上の層はコールバックを保持しない。
    /// この版はコールバックに `Send` を求める（wasm32 では求めない）。
    ///
    /// ```
    /// use fandhe_silicon_core::error::ContractError;
    /// use fandhe_silicon_upper::{Buffer, UpperDevice};
    ///
    /// fn probe(d: &UpperDevice<'_>, b: &Buffer) {
    ///     b.map_write_async(d, 0, 4, Box::new(|_: Result<(), ContractError>| {}));
    /// }
    /// ```
    ///
    /// `Send` でない値を捕まえたコールバックは渡せない。
    ///
    /// ```compile_fail,E0277
    /// use std::rc::Rc;
    /// use fandhe_silicon_core::error::ContractError;
    /// use fandhe_silicon_upper::{Buffer, UpperDevice};
    ///
    /// fn probe(d: &UpperDevice<'_>, b: &Buffer) {
    ///     let local = Rc::new(0u8);
    ///     b.map_write_async(
    ///         d,
    ///         0,
    ///         4,
    ///         Box::new(move |_: Result<(), ContractError>| {
    ///             let _ = &local;
    ///         }),
    ///     );
    /// }
    /// ```
    #[cfg(not(target_arch = "wasm32"))]
    pub fn map_write_async(
        &self,
        device: &UpperDevice<'_>,
        offset: u64,
        len: u64,
        callback: Box<dyn FnOnce(Result<(), ContractError>) + Send>,
    ) {
        device
            .device
            .memory()
            .map_async(&self.handle, MapMode::Write, offset, len, callback)
    }

    /// 契約の `map_async` を `MapMode::Write` で 1 回呼び、コールバックをそのまま渡す。
    ///
    /// 結果は契約が渡した値のまま。上の層はコールバックを保持しない。
    /// この版はコールバックに `Send` を求めない。
    #[cfg(target_arch = "wasm32")]
    pub fn map_write_async(
        &self,
        device: &UpperDevice<'_>,
        offset: u64,
        len: u64,
        callback: Box<dyn FnOnce(Result<(), ContractError>)>,
    ) {
        device
            .device
            .memory()
            .map_async(&self.handle, MapMode::Write, offset, len, callback)
    }

    /// 契約の `mapped_range_mut` を 1 回呼び、書き込み用のビューをそのまま返す。
    ///
    /// ビューは、このバッファを排他で、`device` を共有で借りる。書き込みの向きの対応付けは
    /// [`Self::map_write_async`] で先に行う。
    ///
    /// ビューを落とした後は、対応付けの解除・破棄・device の破棄ができる。
    ///
    /// ```
    /// use fandhe_silicon_core::device::Device;
    /// use fandhe_silicon_core::error::ContractError;
    /// use fandhe_silicon_upper::{Buffer, UpperDevice};
    ///
    /// fn probe(device: Box<dyn Device>, mut buffer: Buffer) -> Result<(), ContractError> {
    ///     let upper = UpperDevice::new(&*device);
    ///     let mut view = buffer.mapped_range_mut(&upper, 0, 4)?;
    ///     view.copy_from_slice(&[1, 2, 3, 4])?;
    ///     drop(view);
    ///     buffer.unmap(&upper)?;
    ///     buffer.destroy(&upper);
    ///     UpperDevice::destroy(device);
    ///     Ok(())
    /// }
    /// ```
    ///
    /// ビューが生きている間は、そのバッファを破棄できない。
    ///
    /// ```compile_fail,E0505
    /// use fandhe_silicon_upper::{Buffer, UpperDevice};
    ///
    /// fn probe(d: &UpperDevice<'_>, mut buffer: Buffer) {
    ///     let view = buffer.mapped_range_mut(d, 0, 4);
    ///     buffer.destroy(d);
    ///     drop(view);
    /// }
    /// ```
    ///
    /// 対応付けの解除もできない。
    ///
    /// ```compile_fail,E0499
    /// use fandhe_silicon_upper::{Buffer, UpperDevice};
    ///
    /// fn probe(d: &UpperDevice<'_>, mut buffer: Buffer) {
    ///     let view = buffer.mapped_range_mut(d, 0, 4);
    ///     let _ = buffer.unmap(d);
    ///     drop(view);
    /// }
    /// ```
    ///
    /// 2 つ目の書き込み用のビューは取れない。
    ///
    /// ```compile_fail,E0499
    /// use fandhe_silicon_upper::{Buffer, UpperDevice};
    ///
    /// fn probe(d: &UpperDevice<'_>, mut buffer: Buffer) {
    ///     let first = buffer.mapped_range_mut(d, 0, 4);
    ///     let second = buffer.mapped_range_mut(d, 0, 4);
    ///     drop((first, second));
    /// }
    /// ```
    ///
    /// device の破棄もできない。
    ///
    /// ```compile_fail,E0505
    /// use fandhe_silicon_core::device::Device;
    /// use fandhe_silicon_upper::{Buffer, UpperDevice};
    ///
    /// fn probe(device: Box<dyn Device>, mut buffer: Buffer) {
    ///     let upper = UpperDevice::new(&*device);
    ///     let view = buffer.mapped_range_mut(&upper, 0, 4);
    ///     UpperDevice::destroy(device);
    ///     drop(view);
    /// }
    /// ```
    ///
    /// 束縛の組が生きている間は取れない。
    ///
    /// ```compile_fail,E0502
    /// use fandhe_silicon_upper::{BindGroup, BindGroupEntry, Buffer, UpperDevice};
    ///
    /// fn probe(d: &UpperDevice<'_>, mut buffer: Buffer) {
    ///     let group = BindGroup::new(&[BindGroupEntry { slot: 0, buffer: &buffer, offset: 0 }], &[]);
    ///     let _ = buffer.mapped_range_mut(d, 0, 4);
    ///     drop(group);
    /// }
    /// ```
    ///
    /// # Errors
    ///
    /// 契約の `mapped_range_mut` が返した値。
    pub fn mapped_range_mut<'a>(
        &'a mut self,
        device: &'a UpperDevice<'_>,
        offset: u64,
        len: u64,
    ) -> Result<MappedRangeMut<'a>, ContractError> {
        device
            .device
            .memory()
            .mapped_range_mut(&mut self.handle, offset, len)
    }

    /// 契約の `unmap` を 1 回呼び、結果を値のまま返す。
    ///
    /// 束縛の組が生きている間は呼べない。
    ///
    /// ```compile_fail,E0502
    /// use fandhe_silicon_upper::{BindGroup, BindGroupEntry, Buffer, UpperDevice};
    ///
    /// fn probe(d: &UpperDevice<'_>, mut buffer: Buffer) {
    ///     let group = BindGroup::new(&[BindGroupEntry { slot: 0, buffer: &buffer, offset: 0 }], &[]);
    ///     let _ = buffer.unmap(d);
    ///     drop(group);
    /// }
    /// ```
    ///
    /// 束縛の組を落とした後は呼べる。
    ///
    /// ```no_run
    /// use fandhe_silicon_upper::{BindGroup, BindGroupEntry, Buffer, UpperDevice};
    ///
    /// fn probe(d: &UpperDevice<'_>, mut buffer: Buffer) {
    ///     let group = BindGroup::new(&[BindGroupEntry { slot: 0, buffer: &buffer, offset: 0 }], &[]);
    ///     drop(group);
    ///     let _ = buffer.unmap(d);
    /// }
    /// ```
    ///
    /// # Errors
    ///
    /// 契約の `unmap` が返した値。
    pub fn unmap(&mut self, device: &UpperDevice<'_>) -> Result<(), ContractError> {
        device.device.memory().unmap(&mut self.handle)
    }
}
