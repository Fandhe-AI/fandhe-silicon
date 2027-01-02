//! 上の層の device と queue（`lib.rs` から `pub use` される）。
//!
//! `&dyn Device` を借用で包み、`Queue` の各操作は呼ぶたびに `device.queue()` で得た
//! 契約の `CommandQueue` の操作をちょうど 1 回呼んで、結果を値のまま返す。
//! ただし `Queue` の `write_buffer` は契約の `memory()` の `upload` を 1 回呼び、値のまま返す。
//! `write_buffer_with` は契約の `memory()` の同名の操作を 1 回呼び、値のまま返す。
//! `UpperDevice` の `poll`・`wait` も契約の `Device` の操作を 1 回呼んで値のまま返す。
//! `UpperDevice::destroy` は借用ではなく値の `Box<dyn Device>` を受け取り、契約の `Device` の `destroy` を 1 回呼ぶ。
//! `UpperDevice` の `create_buffer` は契約の `memory()` の `allocate` を 1 回呼び、結果を `Buffer` に包んで返す。
//! `UpperDevice` の `push_error_scope`・`on_uncaptured_error` も契約の `errors()` の部品の操作を 1 回呼んで値のまま渡す。
//! `UpperDevice` の `set_device_lost_callback` は契約の `lost_notify` の口へ関数を 1 回渡し、口の無い device では `Unsupported` を返す。
//! `compute_ops`・`graphics_ops`（feature `graphics`）は契約の操作の口を返し、持たない device では `Unsupported` を返す。
//! 能力・上限・情報の問合せ（`query` から `backend` まで）は契約の同名の操作を 1 回呼び、値のまま返す。

use fandhe_silicon_core::capability::{
    BackendKind, CapabilityLevel, CapabilityQuery, FeatureId, KeyList, LimitsTable,
};
use fandhe_silicon_core::device::{Device, DeviceDiagnostics};
use fandhe_silicon_core::device_lost::LostCallback;
use fandhe_silicon_core::error::{CompletionState, CompletionStateEx, ContractError};
use fandhe_silicon_core::error_scope::{
    ErrorFilter, ErrorScope, ErrorScopes, UncapturedErrorCallback, UncapturedErrorNotify,
};
use fandhe_silicon_core::execution::{ComputeOps, GpuTiming};
#[cfg(feature = "graphics")]
use fandhe_silicon_core::graphics::GraphicsOps;
use fandhe_silicon_core::limit_value::LimitValueQuery;
use fandhe_silicon_core::memory::{BufferUsage, StagingWrite};
use fandhe_silicon_core::texture_format::TextureFormat;
use fandhe_silicon_core::texture_format_features::TextureFormatFeatures;
use fandhe_silicon_core::value_key::ValueKey;
use fandhe_silicon_exec::{Exec, OptIn};

use crate::buffer::Buffer;
use crate::encoder::{CommandBuffer, CommandEncoder, Recording, SubmitId};
use crate::exec_ops::UpperExec;

/// 契約の `Device` を借用で包む上の層の入口。持つのは `&dyn Device` だけ。
///
/// ```
/// use fandhe_silicon_core::device::Device;
/// use fandhe_silicon_core::error::ContractError;
/// use fandhe_silicon_upper::UpperDevice;
///
/// fn probe(dev: &dyn Device) -> Result<(), ContractError> {
///     let q = UpperDevice::new(dev).queue();
///     let id = q.submit(q.create_command_encoder().finish())?;
///     let _ = q.gpu_timing(id);
///     Ok(())
/// }
/// ```
///
/// `native-blocking-wait` を有効にしないビルドには `wait` が無い。
///
#[cfg_attr(not(feature = "native-blocking-wait"), doc = "```compile_fail,E0599")]
#[cfg_attr(feature = "native-blocking-wait", doc = "```")]
#[doc = "use fandhe_silicon_upper::UpperDevice;"]
#[doc = ""]
#[doc = "fn probe(d: &UpperDevice<'_>) {"]
#[doc = "    let _ = d.wait(None);"]
#[doc = "}"]
#[doc = "```"]
///
/// `graphics` を有効にしないビルドには `graphics_ops` が無い。
///
#[cfg_attr(not(feature = "graphics"), doc = "```compile_fail,E0599")]
#[cfg_attr(feature = "graphics", doc = "```")]
#[doc = "use fandhe_silicon_upper::UpperDevice;"]
#[doc = ""]
#[doc = "fn probe(d: &UpperDevice<'_>) {"]
#[doc = "    let _ = d.graphics_ops();"]
#[doc = "}"]
#[doc = "```"]
pub struct UpperDevice<'d> {
    pub(crate) device: &'d dyn Device,
}

impl<'d> UpperDevice<'d> {
    /// `device` を借用で包む。
    pub fn new(device: &'d dyn Device) -> Self {
        Self { device }
    }

    /// 契約の `allocate(byte_len, usage)` を 1 回呼び、返ったハンドルを `Buffer` に包む。
    ///
    /// # Errors
    ///
    /// 契約の `allocate` が返した値。
    pub fn create_buffer(
        &self,
        byte_len: u64,
        usage: BufferUsage,
    ) -> Result<Buffer, ContractError> {
        self.device
            .memory()
            .allocate(byte_len, usage)
            .map(Buffer::from_handle)
    }

    /// device の compute の操作の口を返す。返る借用は、包んだ device が生きる間使える。
    ///
    /// # Errors
    ///
    /// device が口を持たないときは `ContractError::Unsupported`（`op` は `"compute_ops"`、
    /// `backend` は device の `backend()`）。
    ///
    /// ```
    /// use fandhe_silicon_core::error::ContractError;
    /// use fandhe_silicon_core::execution::{BindingLayout, PipelineInput};
    /// use fandhe_silicon_upper::{ComputePipeline, UpperDevice};
    ///
    /// fn probe(
    ///     d: &UpperDevice<'_>,
    ///     input: PipelineInput<'_>,
    ///     layout: &BindingLayout,
    /// ) -> Result<(), ContractError> {
    ///     let _ = ComputePipeline::create_checked(
    ///         d.compute_ops()?,
    ///         input,
    ///         layout,
    ///         &[],
    ///         [1, 1, 1],
    ///         Vec::new(),
    ///     )?;
    ///     Ok(())
    /// }
    /// ```
    pub fn compute_ops(&self) -> Result<&'d dyn ComputeOps, ContractError> {
        self.device
            .compute()
            .ok_or_else(|| ContractError::Unsupported {
                op: "compute_ops",
                backend: self.device.backend(),
            })
    }

    /// device の描画の操作の口を返す。返る借用は、包んだ device が生きる間使える。
    /// feature `graphics` のビルドにある。
    ///
    /// # Errors
    ///
    /// device が口を持たないときは `ContractError::Unsupported`（`op` は `"graphics_ops"`、
    /// `backend` は device の `backend()`）。
    #[cfg(feature = "graphics")]
    pub fn graphics_ops(&self) -> Result<&'d dyn GraphicsOps, ContractError> {
        self.device
            .graphics()
            .ok_or_else(|| ContractError::Unsupported {
                op: "graphics_ops",
                backend: self.device.backend(),
            })
    }

    /// 契約の `query(feature)` を 1 回呼び、段階を値のまま返す。
    ///
    /// ```
    /// use fandhe_silicon_core::capability::{CapabilityLevel, FeatureId};
    /// use fandhe_silicon_core::error::UnsupportedReason;
    /// use fandhe_silicon_upper::UpperDevice;
    ///
    /// fn why_not(d: &UpperDevice<'_>, feature: FeatureId) -> Option<UnsupportedReason> {
    ///     match d.query(feature) {
    ///         CapabilityLevel::Unsupported => d.query_ex(feature).unsupported_reason,
    ///         _ => None,
    ///     }
    /// }
    /// ```
    pub fn query(&self, feature: FeatureId) -> CapabilityLevel {
        self.device.query(feature)
    }

    /// 契約の `query_ex(feature)` を 1 回呼び、段階・理由・根拠を値のまま返す。
    pub fn query_ex(&self, feature: FeatureId) -> CapabilityQuery {
        self.device.query_ex(feature)
    }

    /// 契約の `query_list(list)` を 1 回呼び、鍵と値の組の列を値のまま返す。
    pub fn query_list(&self, list: KeyList) -> Vec<(FeatureId, CapabilityQuery)> {
        self.device.query_list(list)
    }

    /// 契約の `texture_format_features(format)` を 1 回呼び、値のまま返す。
    pub fn texture_format_features(&self, format: TextureFormat) -> TextureFormatFeatures {
        self.device.texture_format_features(format)
    }

    /// 契約の `limits()` を 1 回呼び、返った借用をそのまま返す。借用は、包んだ device が生きる間使える。
    pub fn limits(&self) -> &'d LimitsTable {
        self.device.limits()
    }

    /// 契約の `query_value(key)` を 1 回呼び、値のまま返す。
    pub fn query_value(&self, key: ValueKey) -> LimitValueQuery {
        self.device.query_value(key)
    }

    /// 契約の `diagnostics()` を 1 回呼び、値のまま返す。
    pub fn diagnostics(&self) -> DeviceDiagnostics {
        self.device.diagnostics()
    }

    /// 契約の `backend()` を 1 回呼び、値のまま返す。
    pub fn backend(&self) -> BackendKind {
        self.device.backend()
    }

    /// 投入の窓口を返す。失敗しない。
    pub fn queue(&self) -> Queue<'d> {
        Queue {
            device: self.device,
        }
    }

    /// 契約の `poll_device` を 1 回呼び、値のまま返す。ほかの操作は呼ばない。
    pub fn poll(&self) -> CompletionStateEx {
        self.device.poll_device()
    }

    /// 契約の `wait_device(timeout)` を 1 回呼び、結果を値のまま返す。
    /// feature `native-blocking-wait` のビルドにだけある。
    #[cfg(feature = "native-blocking-wait")]
    pub fn wait(&self, timeout: Option<std::time::Duration>) -> Result<(), ContractError> {
        self.device.wait_device(timeout)
    }

    /// 契約の `errors()` の部品で `push_error_scope(filter)` を 1 回呼び、範囲の値をそのまま返す。
    ///
    /// 範囲を閉じるのは返った値の `pop`。返る値は `Send` でない。
    ///
    /// ```
    /// use fandhe_silicon_core::error_scope::ErrorFilter;
    /// use fandhe_silicon_upper::UpperDevice;
    ///
    /// fn probe(d: &UpperDevice<'_>) {
    ///     let scope = d.push_error_scope(ErrorFilter::Validation);
    ///     let _ = scope.pop();
    /// }
    /// ```
    ///
    /// 範囲の値を別のスレッドへ移すことはできない。
    ///
    /// ```compile_fail,E0277
    /// use fandhe_silicon_core::error_scope::ErrorFilter;
    /// use fandhe_silicon_upper::UpperDevice;
    ///
    /// fn probe(d: &UpperDevice<'_>) {
    ///     let scope = d.push_error_scope(ErrorFilter::Validation);
    ///     std::thread::scope(|s| {
    ///         s.spawn(move || {
    ///             let _ = scope.pop();
    ///         });
    ///     });
    /// }
    /// ```
    pub fn push_error_scope(&self, filter: ErrorFilter) -> ErrorScope<'d> {
        self.device.errors().push_error_scope(filter)
    }

    /// 契約の `errors()` の部品で `set_uncaptured_error_callback(handler)` を 1 回呼び、処理をそのまま渡す。
    ///
    /// 上の層は処理を保持しない。wasm32 以外では処理に `Send` を求める。
    ///
    #[cfg_attr(not(target_arch = "wasm32"), doc = "```compile_fail,E0277")]
    #[cfg_attr(target_arch = "wasm32", doc = "```")]
    #[doc = "use std::rc::Rc;"]
    #[doc = "use fandhe_silicon_core::error::ContractError;"]
    #[doc = "use fandhe_silicon_upper::UpperDevice;"]
    #[doc = ""]
    #[doc = "fn probe(d: &UpperDevice<'_>) {"]
    #[doc = "    let local = Rc::new(0u8);"]
    #[doc = "    d.on_uncaptured_error(Box::new(move |_: ContractError| {"]
    #[doc = "        let _ = &local;"]
    #[doc = "    }));"]
    #[doc = "}"]
    #[doc = "```"]
    pub fn on_uncaptured_error(&self, handler: UncapturedErrorCallback) {
        self.device.errors().set_uncaptured_error_callback(handler)
    }

    /// 契約の `lost_notify()` の口で `set_lost_callback(callback)` を 1 回呼び、関数をそのまま渡す。
    ///
    /// 上の層は関数を保持しない。wasm32 以外では関数に `Send` を求める。
    /// 関数が呼ばれる条件と、登録し直したときの置き換えは、包んだ device の口に従う。
    ///
    /// # Errors
    ///
    /// device が口を持たないときは `ContractError::Unsupported`（`op` は `"set_device_lost_callback"`、
    /// `backend` は device の `backend()`）。渡した関数は呼ばずに落とす。
    ///
    #[cfg_attr(not(target_arch = "wasm32"), doc = "```compile_fail,E0277")]
    #[cfg_attr(target_arch = "wasm32", doc = "```")]
    #[doc = "use std::rc::Rc;"]
    #[doc = "use fandhe_silicon_upper::UpperDevice;"]
    #[doc = ""]
    #[doc = "fn probe(d: &UpperDevice<'_>) {"]
    #[doc = "    let local = Rc::new(0u8);"]
    #[doc = "    let _ = d.set_device_lost_callback(Box::new(move |_| {"]
    #[doc = "        let _ = &local;"]
    #[doc = "    }));"]
    #[doc = "}"]
    #[doc = "```"]
    pub fn set_device_lost_callback(&self, callback: LostCallback) -> Result<(), ContractError> {
        let Some(notify) = self.device.lost_notify() else {
            return Err(ContractError::Unsupported {
                op: "set_device_lost_callback",
                backend: self.device.backend(),
            });
        };
        notify.set_lost_callback(callback);
        Ok(())
    }

    /// 既定がどちらの代わりの実行も許さない窓口を作る。呼ぶたびに新しい値で、契約の操作は呼ばない。
    pub fn exec(&self) -> UpperExec<'d> {
        UpperExec::from_exec(Exec::deny_by_default(self.device))
    }

    /// 渡した `default_opt_in` を既定にした窓口を作る。呼ぶたびに新しい値で、契約の操作は呼ばない。
    pub fn exec_with_default(&self, default_opt_in: OptIn) -> UpperExec<'d> {
        UpperExec::from_exec(Exec::new(self.device, default_opt_in))
    }

    /// `device` を受け取り、下の層の `Device::destroy` を 1 回呼ぶ。値を消費するので、呼べるのは 1 回だけ。
    ///
    /// `UpperDevice` は device を借りるだけなので、`UpperDevice` を落としても device は破棄されない。
    /// 破棄のときの背後実装ごとの動きは、下の層の `Device::destroy` を参照。
    ///
    /// バッファを破棄し、`UpperDevice` を使い終えた後に呼べる。
    ///
    /// ```
    /// use fandhe_silicon_core::device::Device;
    /// use fandhe_silicon_core::error::ContractError;
    /// use fandhe_silicon_core::memory::BufferUsage;
    /// use fandhe_silicon_upper::UpperDevice;
    ///
    /// fn probe(device: Box<dyn Device>) -> Result<(), ContractError> {
    ///     let upper = UpperDevice::new(&*device);
    ///     let buffer = upper.create_buffer(64, BufferUsage::STORAGE)?;
    ///     buffer.destroy(&upper);
    ///     let _ = upper.poll();
    ///     UpperDevice::destroy(device);
    ///     Ok(())
    /// }
    /// ```
    ///
    /// `UpperDevice` をこの後で使うコードでは呼べない。
    ///
    /// ```compile_fail,E0505
    /// use fandhe_silicon_core::device::Device;
    /// use fandhe_silicon_upper::UpperDevice;
    ///
    /// fn probe(device: Box<dyn Device>) {
    ///     let upper = UpperDevice::new(&*device);
    ///     UpperDevice::destroy(device);
    ///     let _ = upper.poll();
    /// }
    /// ```
    ///
    /// `Queue` をこの後で使うコードでも呼べない。
    ///
    /// ```compile_fail,E0505
    /// use fandhe_silicon_core::device::Device;
    /// use fandhe_silicon_upper::UpperDevice;
    ///
    /// fn probe(device: Box<dyn Device>) {
    ///     let queue = UpperDevice::new(&*device).queue();
    ///     UpperDevice::destroy(device);
    ///     let _ = queue.create_command_encoder();
    /// }
    /// ```
    ///
    /// 2 回は呼べない。
    ///
    /// ```compile_fail,E0382
    /// use fandhe_silicon_core::device::Device;
    /// use fandhe_silicon_upper::UpperDevice;
    ///
    /// fn probe(device: Box<dyn Device>) {
    ///     UpperDevice::destroy(device);
    ///     UpperDevice::destroy(device);
    /// }
    /// ```
    pub fn destroy(device: Box<dyn Device>) {
        device.destroy()
    }
}

/// 記録先の作成・投入・待ち・時刻の読み取り・バッファへの書き込みの窓口。持つのは `&dyn Device` だけ。
///
/// `native-blocking-wait` を有効にしないビルドには `wait_blocking` が無い。
///
#[cfg_attr(not(feature = "native-blocking-wait"), doc = "```compile_fail,E0599")]
#[cfg_attr(feature = "native-blocking-wait", doc = "```")]
#[doc = "use fandhe_silicon_upper::{Queue, SubmitId};"]
#[doc = ""]
#[doc = "fn probe(q: &Queue<'_>, id: SubmitId) {"]
#[doc = "    let _ = q.wait_blocking(id, None);"]
#[doc = "}"]
#[doc = "```"]
pub struct Queue<'d> {
    device: &'d dyn Device,
}

impl<'d> Queue<'d> {
    /// 契約の `create_encoder` を 1 回呼び、返った値を包んで返す。
    pub fn create_command_encoder(&self) -> CommandEncoder<'d> {
        CommandEncoder::from_recording(Recording {
            device: self.device,
            inner: self.device.queue().create_encoder(),
        })
    }

    /// 契約の `submit(encoder, &[])` を 1 回呼ぶ。`Ok` の印は `SubmitId` に包み、`Err` は値のまま返す。
    pub fn submit(&self, buffer: CommandBuffer<'d>) -> Result<SubmitId, ContractError> {
        self.device
            .queue()
            .submit(buffer.into_contract(), &[])
            .map(SubmitId::from_token)
    }

    /// 契約の `upload(buffer, offset, data)` を 1 回呼び、結果を値のまま返す。
    ///
    /// 上の層は `data` を保持しない。
    ///
    /// 終わっていない投入が使うバッファへの書き込みは、失敗を返すことがある。その投入の完了を待ってから呼び直す。
    ///
    /// # Errors
    ///
    /// 契約の `upload` が返した値。
    pub fn write_buffer(
        &self,
        buffer: &Buffer,
        offset: u64,
        data: &[u8],
    ) -> Result<(), ContractError> {
        self.device.memory().upload(buffer.handle(), offset, data)
    }

    /// 契約の `write_buffer_with(buffer, offset, size)` を 1 回呼び、返った値をそのまま返す。
    ///
    /// 宛先へ書くのは、返った値の `finish` を呼んだときだけ。呼ばずに落とすと、宛先は変わらない。
    /// 値はこの窓口と宛先のバッファを借り、device も借りたままになる。値を使う間は、窓口を束縛しておく。
    ///
    /// 確定した後は、バッファと device を破棄できる。
    ///
    /// ```
    /// use fandhe_silicon_core::device::Device;
    /// use fandhe_silicon_core::error::ContractError;
    /// use fandhe_silicon_upper::{Buffer, UpperDevice};
    ///
    /// fn probe(device: Box<dyn Device>, buffer: Buffer) -> Result<(), ContractError> {
    ///     let upper = UpperDevice::new(&*device);
    ///     let queue = upper.queue();
    ///     let mut write = queue.write_buffer_with(&buffer, 0, 4)?;
    ///     write.copy_from_slice(&[1, 2, 3, 4])?;
    ///     write.finish()?;
    ///     buffer.destroy(&upper);
    ///     UpperDevice::destroy(device);
    ///     Ok(())
    /// }
    /// ```
    ///
    /// 値が生きている間は、宛先のバッファを破棄できない。
    ///
    /// ```compile_fail,E0505
    /// use fandhe_silicon_upper::{Buffer, Queue, UpperDevice};
    ///
    /// fn probe(d: &UpperDevice<'_>, q: &Queue<'_>, buffer: Buffer) {
    ///     let write = q.write_buffer_with(&buffer, 0, 4);
    ///     buffer.destroy(d);
    ///     drop(write);
    /// }
    /// ```
    ///
    /// device も破棄できない。
    ///
    /// ```compile_fail,E0505
    /// use fandhe_silicon_core::device::Device;
    /// use fandhe_silicon_upper::{Buffer, UpperDevice};
    ///
    /// fn probe(device: Box<dyn Device>, buffer: Buffer) {
    ///     let queue = UpperDevice::new(&*device).queue();
    ///     let write = queue.write_buffer_with(&buffer, 0, 4);
    ///     UpperDevice::destroy(device);
    ///     drop(write);
    /// }
    /// ```
    ///
    /// # Errors
    ///
    /// 契約の `write_buffer_with` が返した値。確定のときの失敗は `StagingWrite::finish` が返す。
    pub fn write_buffer_with<'a>(
        &'a self,
        buffer: &'a Buffer,
        offset: u64,
        size: u64,
    ) -> Result<StagingWrite<'a>, ContractError> {
        self.device
            .memory()
            .write_buffer_with(buffer.handle(), offset, size)
    }

    /// 契約の `wait_blocking(token, timeout)` を 1 回呼び、結果を値のまま返す。
    #[cfg(feature = "native-blocking-wait")]
    pub fn wait_blocking(
        &self,
        id: SubmitId,
        timeout: Option<std::time::Duration>,
    ) -> Result<(), ContractError> {
        self.device.queue().wait_blocking(id.token(), timeout)
    }

    /// 契約の `gpu_timing(token)` を 1 回呼び、値のまま返す。ほかの操作は呼ばない。
    pub fn gpu_timing(&self, id: SubmitId) -> GpuTiming {
        self.device.queue().gpu_timing(id.token())
    }

    /// 契約の `poll(token)` を 1 回呼び、値のまま返す。ほかの操作は呼ばない。
    pub fn poll(&self, id: SubmitId) -> CompletionState {
        self.device.queue().poll(id.token())
    }

    /// 契約の `poll_ex(token)` を 1 回呼び、値のまま返す。ほかの操作は呼ばない。
    pub fn poll_ex(&self, id: SubmitId) -> CompletionStateEx {
        self.device.queue().poll_ex(id.token())
    }

    /// 契約の `on_complete(token, callback)` を 1 回呼び、閉包をそのまま渡す。
    ///
    /// 閉包は渡した `SubmitId` の投入についてだけ呼ばれ、ほかの投入の完了は伝えない。
    /// 上の層は印も閉包も保持しない。この版は閉包に `Send` を求める（wasm32 では求めない）。
    ///
    /// ```
    /// use std::sync::Arc;
    /// use std::sync::atomic::{AtomicBool, Ordering};
    /// use fandhe_silicon_core::error::CompletionState;
    /// use fandhe_silicon_upper::{Queue, SubmitId};
    ///
    /// fn probe(q: &Queue<'_>, id: SubmitId) {
    ///     let done = Arc::new(AtomicBool::new(false));
    ///     let flag = Arc::clone(&done);
    ///     q.on_submitted_work_done(
    ///         id,
    ///         Box::new(move |state: CompletionState| {
    ///             flag.store(true, Ordering::SeqCst);
    ///             let _ = state;
    ///         }),
    ///     );
    ///     let _ = done.load(Ordering::SeqCst);
    /// }
    /// ```
    ///
    /// `Send` でない値を捕まえた閉包は渡せない。
    ///
    /// ```compile_fail,E0277
    /// use std::rc::Rc;
    /// use fandhe_silicon_core::error::CompletionState;
    /// use fandhe_silicon_upper::{Queue, SubmitId};
    ///
    /// fn probe(q: &Queue<'_>, id: SubmitId) {
    ///     let local = Rc::new(0u8);
    ///     q.on_submitted_work_done(id, Box::new(move |_: CompletionState| {
    ///         let _ = &local;
    ///     }));
    /// }
    /// ```
    #[cfg(not(target_arch = "wasm32"))]
    pub fn on_submitted_work_done(
        &self,
        id: SubmitId,
        callback: Box<dyn FnOnce(CompletionState) + Send>,
    ) {
        self.device.queue().on_complete(id.token(), callback)
    }

    /// 契約の `on_complete(token, callback)` を 1 回呼び、閉包をそのまま渡す。
    ///
    /// 閉包は渡した `SubmitId` の投入についてだけ呼ばれ、ほかの投入の完了は伝えない。
    /// 上の層は印も閉包も保持しない。この版は閉包に `Send` を求めない。
    #[cfg(target_arch = "wasm32")]
    pub fn on_submitted_work_done(&self, id: SubmitId, callback: Box<dyn FnOnce(CompletionState)>) {
        self.device.queue().on_complete(id.token(), callback)
    }
}
