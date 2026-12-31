//! 上の層の記録先・投入前の値・投入の印（`lib.rs` から `pub use` される）。
//!
//! 契約の `CommandEncoder`・`SubmitToken`（`fandhe-silicon-core`）を所有で包む薄い型。
//! `device.rs` の `Queue` が作成・投入・時刻の読み取りで受け渡す。

use core::fmt;
use core::marker::PhantomData;

use fandhe_silicon_core::execution::{CommandEncoder as ContractEncoder, SubmitToken};
use fandhe_silicon_core::{device::Device, error::ContractError, query_set::QuerySetOps};

use crate::{buffer::Buffer, pass::ComputePass, query_set::QuerySet};

/// 契約の記録先と、それを作った device の借用の組。`CommandEncoder` と `pass.rs` のパスの型の間で値のまま移す。
///
/// device は、契約の queue と memory を得るために持つ。
pub(crate) struct Recording<'d> {
    pub(crate) device: &'d dyn Device,
    pub(crate) inner: ContractEncoder,
}

impl Recording<'_> {
    /// 契約の `write_timestamp` を 1 回呼ぶ。`CommandEncoder` とパスの型の同名の口から呼ぶ。
    pub(crate) fn write_timestamp(
        &mut self,
        query_sets: &dyn QuerySetOps,
        set: &QuerySet,
        index: u32,
    ) -> Result<(), ContractError> {
        query_sets.write_timestamp(&mut self.inner, set.handle(), index)
    }
}

impl fmt::Debug for Recording<'_> {
    /// `dyn Device` は `Debug` を持たないので、契約の記録先だけを出す。
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Recording")
            .field("inner", &self.inner)
            .finish_non_exhaustive()
    }
}

/// 契約の記録先を値で持ち回す記録先。`Queue::create_command_encoder` が作る。
///
/// `finish` は自身を消費するので、`finish` の後に同じ値を使うコードはコンパイルできない。
///
/// ```compile_fail,E0382
/// use fandhe_silicon_core::device::Device;
/// use fandhe_silicon_upper::UpperDevice;
///
/// fn probe(dev: &dyn Device) {
///     let q = UpperDevice::new(dev).queue();
///     let enc = q.create_command_encoder();
///     let _a = enc.finish();
///     let _b = enc.finish();
/// }
/// ```
///
/// `finish` の前の記録先は `Queue::submit` に渡せない。
///
/// ```compile_fail,E0308
/// use fandhe_silicon_core::device::Device;
/// use fandhe_silicon_upper::UpperDevice;
///
/// fn probe(dev: &dyn Device) {
///     let q = UpperDevice::new(dev).queue();
///     let enc = q.create_command_encoder();
///     let _ = q.submit(enc);
/// }
/// ```
///
/// device の借用を持つので `Send`・`Sync` を実装しない（`begin_compute_pass` で始めたパスの型も同じ）。
/// 別のスレッドへ渡すのは `finish` の後の `CommandBuffer` にする。
///
/// ```compile_fail,E0277
/// use fandhe_silicon_upper::CommandEncoder;
///
/// fn is_send<T: Send>(_: T) {}
///
/// fn probe(encoder: CommandEncoder<'_>) {
///     is_send(encoder);
/// }
/// ```
///
/// ```no_run
/// use fandhe_silicon_upper::CommandBuffer;
///
/// fn is_send_and_sync<T: Send + Sync>(_: T) {}
///
/// fn probe(buffer: CommandBuffer<'_>) {
///     is_send_and_sync(buffer);
/// }
/// ```
#[must_use]
#[derive(Debug)]
pub struct CommandEncoder<'d> {
    recording: Recording<'d>,
}

impl<'d> CommandEncoder<'d> {
    /// 記録先を包む。`Queue::create_command_encoder` とパスの `end` から呼ぶ。
    pub(crate) fn from_recording(recording: Recording<'d>) -> Self {
        Self { recording }
    }

    /// compute のパスを始める。中の契約の記録先をパスへ移すだけで、契約の操作は呼ばず、失敗しない。
    pub fn begin_compute_pass(self) -> ComputePass<'d> {
        ComputePass::from_recording(self.recording)
    }

    /// 契約の `copy_buffer_to_buffer` を 1 回呼び、結果を値のまま返す。
    ///
    /// # Errors
    ///
    /// 契約の操作が返した値。
    pub fn copy_buffer_to_buffer(
        &mut self,
        src: &Buffer,
        src_offset: u64,
        dst: &Buffer,
        dst_offset: u64,
        size: u64,
    ) -> Result<(), ContractError> {
        self.recording.device.memory().copy_buffer_to_buffer(
            &mut self.recording.inner,
            src.handle(),
            src_offset,
            dst.handle(),
            dst_offset,
            size,
        )
    }

    /// 契約の `clear_buffer` を 1 回呼び、結果を値のまま返す。
    ///
    /// # Errors
    ///
    /// 契約の操作が返した値。
    pub fn clear_buffer(
        &mut self,
        buffer: &Buffer,
        offset: u64,
        size: u64,
    ) -> Result<(), ContractError> {
        self.recording.device.memory().clear_buffer(
            &mut self.recording.inner,
            buffer.handle(),
            offset,
            size,
        )
    }

    /// 契約の `write_timestamp` を 1 回呼び、結果を値のまま返す。
    ///
    /// # Errors
    ///
    /// 契約の操作が返した値。
    pub fn write_timestamp(
        &mut self,
        query_sets: &dyn QuerySetOps,
        set: &QuerySet,
        index: u32,
    ) -> Result<(), ContractError> {
        self.recording.write_timestamp(query_sets, set, index)
    }

    /// 契約の `resolve_query_set` を 1 回呼び、結果を値のまま返す。
    ///
    /// # Errors
    ///
    /// 契約の操作が返した値。
    pub fn resolve_query_set(
        &mut self,
        query_sets: &dyn QuerySetOps,
        set: &QuerySet,
        first: u32,
        count: u32,
        dst: &Buffer,
        dst_offset: u64,
    ) -> Result<(), ContractError> {
        query_sets.resolve_query_set(
            &mut self.recording.inner,
            set.handle(),
            first,
            count,
            dst.handle(),
            dst_offset,
        )
    }

    /// 記録を終え、投入前の値を返す。中の値を移すだけで、契約の操作は呼ばず、失敗しない。
    pub fn finish(self) -> CommandBuffer<'d> {
        CommandBuffer {
            inner: self.recording.inner,
            _device: PhantomData,
        }
    }
}

/// `finish` で得た投入前の値。公開の操作は持たず、`Queue::submit` に渡す。
///
/// 投入すると消費されるので、同じ値を 2 回投入するコードはコンパイルできない。
///
/// ```compile_fail,E0382
/// use fandhe_silicon_core::device::Device;
/// use fandhe_silicon_upper::UpperDevice;
///
/// fn probe(dev: &dyn Device) {
///     let q = UpperDevice::new(dev).queue();
///     let buf = q.create_command_encoder().finish();
///     let _ = q.submit(buf);
///     let _ = q.submit(buf);
/// }
/// ```
#[must_use]
#[derive(Debug)]
pub struct CommandBuffer<'d> {
    inner: ContractEncoder,
    _device: PhantomData<&'d ()>,
}

impl CommandBuffer<'_> {
    /// 投入のために契約の記録先を取り出す。`Queue::submit` から呼ぶ。
    pub(crate) fn into_contract(self) -> ContractEncoder {
        self.inner
    }
}

/// 契約の投入の印を包んだ値。`Queue::submit` が返し、時刻の読み取り（と待ち）、および `Queue` の `poll`・`poll_ex`・`on_submitted_work_done` に渡す。
///
/// 取り出す口・作る口は持たない。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SubmitId {
    token: SubmitToken,
}

impl SubmitId {
    /// 契約の印を包む。`Queue::submit` から呼ぶ。
    pub(crate) fn from_token(token: SubmitToken) -> Self {
        Self { token }
    }

    /// 契約の印を取り出す。`Queue` の待ち・時刻の読み取り・`poll`・`poll_ex`・`on_submitted_work_done` から呼ぶ。
    pub(crate) fn token(self) -> SubmitToken {
        self.token
    }
}
